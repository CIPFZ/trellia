//! UC-88。桌面专用本地目录的有界观察、复核、非阻塞独占与单记录无覆盖发布。
//! 所有写者须协作并约定同一锁名。宿主负责授权、布局、累计预算和内容验证。
//! 不提供恢复决策、任意删除、远程盘保证或恶意目录置换防护。
#![forbid(unsafe_code)]

mod fault;
mod lock;
mod platform;
mod publish;
#[cfg(test)]
mod tests;

pub use fault::{Fault, Reason, Stage};
pub use lock::{Lease, LockMode};
use platform::{Key, handle, named};
pub use publish::{Cleanup, Failure, Link, Linked, Plan, Prepared, Publication, Receipt, Verified};
use std::{
    ffi::OsString,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

/// UC-88。可跨平台使用的单个文件名。名字不同仍可能指向同一对象。
#[derive(Clone, PartialEq, Eq)]
pub struct Name(String);

impl Name {
    /// UC-88。接受 1～128 字节 ASCII 字母数字、点、短横线和下划线。
    ///
    /// # Errors
    /// 拒绝其他字符、尾点及 Windows 设备名。
    pub fn parse(s: &str) -> Result<Self, Fault> {
        if !(1..=128).contains(&s.len())
            || s.ends_with('.')
            || platform::device(s)
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
        {
            return Err(Stage::Name.fault(Reason::InvalidName));
        }
        Ok(Self(s.to_owned()))
    }
}

struct Root {
    file: File,
    path: PathBuf,
    key: Key,
}

/// UC-88。保活根的只读观察入口。每次操作仍要按名复核。
pub struct Directory(Arc<Root>);

/// UC-88。普通文件的存活句柄及观察值，同时保活根。
pub struct Object {
    root: Arc<Root>,
    file: File,
    key: Key,
    len: u64,
    readonly: bool,
}

/// UC-88。读到的完整字节与对应对象，不证明内容语义。
pub struct Record {
    object: Object,
    bytes: Vec<u8>,
}

impl Record {
    /// UC-88。读取时核实的对象。
    #[must_use]
    pub fn object(&self) -> &Object {
        &self.object
    }
    /// UC-88。读取时核实长度的字节。
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

impl Object {
    /// UC-88。观察时的字节数。
    #[must_use]
    pub fn len(&self) -> u64 {
        self.len
    }
    /// UC-88。观察时长度是否为零。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// UC-88。观察时的只读属性，不能据此推断写权限。
    #[must_use]
    pub fn is_readonly(&self) -> bool {
        self.readonly
    }
    /// UC-88。按存活句柄重新取链接数，不核对名字。
    ///
    /// # Errors
    /// 无法取得或核实对象信息时返回错误。
    pub fn links(&self) -> Result<u64, Fault> {
        let info = handle(&self.file, false, Stage::Inspect)?;
        if info.key != self.key {
            return Err(Stage::Inspect.fault(Reason::Changed));
        }
        Ok(info.links)
    }
    /// UC-88。仅比较存活证据的根和对象身份，不比较字节。
    #[must_use]
    pub fn same_file(&self, other: &Object) -> bool {
        self.root.key == other.root.key && self.key == other.key
    }
}

fn budget<T>(limit: usize, stage: Stage) -> Result<(), Fault> {
    if limit >= isize::MAX as usize / size_of::<T>() {
        return Err(stage.fault(Reason::Limit));
    }
    Ok(())
}

fn bounded(mut source: impl Read, max: usize) -> Result<Vec<u8>, Fault> {
    let mut data = Vec::new();
    let mut buf = [0; 8192];
    loop {
        let take = buf.len().min(max - data.len() + 1);
        let n = match source.read(&mut buf[..take]) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            result => result.map_err(|e| Stage::Read.io(e))?,
        };
        if n == 0 {
            return Ok(data);
        }
        if n > max - data.len() {
            return Err(Stage::Read.fault(Reason::Limit));
        }
        data.try_reserve(n)
            .map_err(|_| Stage::Read.fault(Reason::Limit))?;
        data.extend_from_slice(&buf[..n]);
    }
}

impl Directory {
    /// UC-88。打开已有可信本地绝对目录，不创建目录或探针。
    ///
    /// # Errors
    /// 根路径、父跳、可识别的网络路径、链接跳转或无法核实的目录均拒绝。
    pub fn open(path: &Path) -> Result<Self, Fault> {
        platform::validate(path)?;
        // 尾部斜杠和 /. 会令 Unix 跟随最后一级链接。按组件重建后再做任何 I/O。
        let path: PathBuf = path.components().collect();
        let (file, info) = platform::open(&path, true, Stage::Root)?;
        let dir = Self(Arc::new(Root {
            file,
            path,
            key: info.key,
        }));
        dir.check_root(Stage::Root)?;
        Ok(dir)
    }

    fn check_root(&self, stage: Stage) -> Result<(), Fault> {
        if handle(&self.0.file, true, stage)?.key != self.0.key
            || named(&self.0.path, true, stage)?.key != self.0.key
        {
            return Err(stage.fault(Reason::Changed));
        }
        Ok(())
    }

    /// UC-88。按原始目录项计数并返回原生名字，不排序或过滤。
    ///
    /// # Errors
    /// 预算不可表示、看到额外一项、根变化或列举失败。
    pub fn list(&self, max_entries: usize) -> Result<Vec<OsString>, Fault> {
        let stage = Stage::List;
        budget::<OsString>(max_entries, stage)?;
        self.check_root(stage)?;
        let mut result = Vec::new();
        for entry in fs::read_dir(&self.0.path).map_err(|e| stage.io(e))? {
            let entry = entry.map_err(|e| stage.io(e))?;
            if result.len() == max_entries {
                return Err(stage.fault(Reason::Limit));
            }
            result
                .try_reserve(1)
                .map_err(|_| stage.fault(Reason::Limit))?;
            result.push(entry.file_name());
        }
        self.check_root(stage)?;
        Ok(result)
    }

    fn observe(&self, name: &Name, stage: Stage) -> Result<Object, Fault> {
        self.check_root(stage)?;
        let (file, info) = platform::open(&self.0.path.join(&name.0), false, stage)?;
        Ok(Object {
            root: self.0.clone(),
            file,
            key: info.key,
            len: info.meta.len(),
            readonly: info.meta.permissions().readonly(),
        })
    }

    /// UC-88。核实普通文件，不读取内容。
    ///
    /// # Errors
    /// 打开失败或根、类型、身份不符。
    pub fn inspect(&self, name: &Name) -> Result<Object, Fault> {
        let obj = self.observe(name, Stage::Inspect)?;
        self.check_object(name, &obj, Stage::Inspect)?;
        Ok(obj)
    }

    /// UC-88。至多多探测一字节，返回整个文件。
    ///
    /// # Errors
    /// 超限、预算不可表示、读取失败、根、类型、身份或长度不符。
    pub fn read(&self, name: &Name, max_bytes: usize) -> Result<Record, Fault> {
        let stage = Stage::Read;
        budget::<u8>(max_bytes, stage)?;
        let object = self.observe(name, stage)?;
        if object.len > max_bytes as u64 {
            return Err(stage.fault(Reason::Limit));
        }
        let bytes = bounded(&object.file, max_bytes)?;
        let len = self.check_object(name, &object, stage)?;
        if len != object.len || len != bytes.len() as u64 {
            return Err(stage.fault(Reason::Changed));
        }
        Ok(Record { object, bytes })
    }

    fn check_object(&self, name: &Name, obj: &Object, stage: Stage) -> Result<u64, Fault> {
        self.check_root(stage)?;
        let actual = handle(&obj.file, false, stage)?;
        let by_name = named(&self.0.path.join(&name.0), false, stage)?;
        if obj.root.key != self.0.key
            || actual.key != obj.key
            || by_name.key != obj.key
            || by_name.meta.len() != actual.meta.len()
        {
            return Err(stage.fault(Reason::Changed));
        }
        self.check_root(stage)?;
        Ok(actual.meta.len())
    }

    /// UC-88。复核同根、同物与类型。原值及允许的链接数由宿主另核对。
    ///
    /// # Errors
    /// 无法证明名字仍指向该根下的同一普通文件。
    pub fn recheck(&self, name: &Name, object: &Object) -> Result<(), Fault> {
        self.check_object(name, object, Stage::Recheck).map(|_| ())
    }

    /// UC-88。同步同一目录并复核，不创建探针，不代表发布回执。
    ///
    /// # Errors
    /// 身份不符、同步失败或权限不足。Windows 要求可写目录句柄。
    pub fn sync(&self) -> Result<(), Fault> {
        let stage = Stage::Sync;
        self.check_root(stage)?;
        #[cfg(windows)]
        let file = {
            let (file, info) = platform::open(&self.0.path, true, stage)?;
            if info.key != self.0.key {
                return Err(stage.fault(Reason::Changed));
            }
            file
        };
        #[cfg(unix)]
        let file = &self.0.file;
        file.sync_all().map_err(|e| stage.io(e))?;
        self.check_root(stage)
    }
}
