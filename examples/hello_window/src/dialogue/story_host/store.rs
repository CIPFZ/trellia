//! UC-85。仅内置章的手动槽。调用方提供可信本地专用目录，所有写者遵守同一锁协议。
//! 以硬链接发布新代。目录同步只能证实平台接受了同步请求，不能保证突然掉电后仍可见。
use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, File, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::SeqCst},
    },
};
use trellia::story::{Chapter, Snapshot};
use trellia_storage::{
    Cleanup, Directory, Failure, Fault, Lease, Link, LockMode, Name, Plan, Reason, Stage,
};

#[cfg(test)]
mod tests;

const LOCK: &str = "fog-v1.lock";
const LIMIT: usize = 1024 * 1024;
const GENERATIONS: usize = 64;
const TEMPORARIES: usize = 16;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Error {
    Invalid,
    Unavailable,
    Disconnected,
    ReadOnly,
    Conflict,
    Busy,
    Cancelled,
    Cleanup,
    Unconfirmed(u64),
    UnconfirmedCleanup(u64),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid => f.write_str("请检查本地专用目录的绝对路径、文件布局或存档内容"),
            Self::Disconnected => f.write_str("存档任务失联"),
            Self::Unavailable => f.write_str("无法访问存档，请检查目录和权限"),
            Self::ReadOnly => f.write_str("存档目录只读或已满"),
            Self::Conflict => f.write_str("存档目录有变动，请刷新"),
            Self::Busy => f.write_str("另一实例正在保存"),
            Self::Cancelled => f.write_str("已取消"),
            Self::Cleanup => f.write_str("未保存，临时文件清理异常"),
            Self::Unconfirmed(n) => write!(f, "保存未能确认，请核对第 {n} 代"),
            Self::UnconfirmedCleanup(n) => {
                write!(f, "保存未能确认，临时文件清理异常，请核对第 {n} 代")
            }
        }
    }
}

impl From<io::Error> for Error {
    fn from(_: io::Error) -> Self {
        Self::Unavailable
    }
}

type Result<T> = std::result::Result<T, Error>;

// 每个意图独占一个许可。先公布代号，后竞争唯一一次从待定到发布的状态转移。
#[derive(Default, Debug)]
struct State {
    target: AtomicU64,
    phase: AtomicU8, // 0 待定，1 撤销，2 已进入发布段
}

#[derive(Clone, Default, Debug)]
pub(super) struct Permit(Arc<State>);

impl Permit {
    pub(super) fn cancel(&self) -> bool {
        self.0.phase.compare_exchange(0, 1, SeqCst, SeqCst) != Err(2)
    }
    pub(super) fn publishing(&self) -> Option<u64> {
        (self.0.phase.load(SeqCst) == 2).then(|| self.0.target.load(SeqCst))
    }
    pub(super) fn cancelled(&self) -> bool {
        self.0.phase.load(SeqCst) == 1
    }
    fn begin(&self, generation: u64) -> Result<()> {
        if self
            .0
            .target
            .compare_exchange(0, generation, SeqCst, SeqCst)
            .is_err()
            || self.0.phase.compare_exchange(0, 2, SeqCst, SeqCst).is_err()
        {
            return Err(Error::Cancelled);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub(super) struct Listing {
    pub(super) generations: Vec<u64>,
    pub(super) writable: bool,
    pub(super) full: bool,
    root_mode: u32,
    lock: Option<Mark>,
    files: BTreeMap<u64, Mark>,
    temps: BTreeMap<u64, Mark>,
}

impl Listing {
    pub(super) fn temporary_summary(&self) -> Option<String> {
        if self.temps.is_empty() {
            return None;
        }
        let (mut empty, mut orphan, mut shared, mut unknown) = (0, 0, 0, 0);
        for t in self.temps.values() {
            if self.files.values().any(|m| t.key == m.key) {
                shared += 1;
            } else if t.links != 1 {
                unknown += 1;
            } else if t.len == 0 {
                empty += 1;
            } else {
                orphan += 1;
            }
        }
        Some(format!(
            "临时件 · 空{empty} 孤立{orphan} 同物{shared} 未知{unknown}"
        ))
    }
    pub(super) fn remaining(&self) -> (usize, usize) {
        (
            GENERATIONS - self.files.len(),
            TEMPORARIES - self.temps.len(),
        )
    }
    pub(super) fn head(&self) -> u64 {
        self.generations.first().copied().unwrap_or(0)
    }
}

#[derive(Debug)]
pub(super) struct Saved {
    pub(super) generation: u64,
    pub(super) temp_left: bool,
    pub(super) writable: bool,
    pub(super) listing: Listing,
}

fn formal(n: u64) -> String {
    format!("fog-v1-g{n:020}.ron")
}
fn temporary(n: u64) -> String {
    format!(".fog-v1-t{n:020}.tmp")
}
fn number(name: &str, prefix: &str, suffix: &str) -> Result<u64> {
    name.strip_prefix(prefix)
        .and_then(|s| s.strip_suffix(suffix))
        .filter(|s| s.len() == 20 && s.bytes().all(|b| b.is_ascii_digit()))
        .and_then(|s| s.parse().ok())
        .filter(|&n| n != 0)
        .ok_or(Error::Invalid)
}

// 旧件只观察元数据，不要求打开每份正文，也不为 80 个名字长期持有句柄。
// 观察值仅作分时复核，不是原子快照。根、独占及新件另由存储库保活。
#[derive(Debug, Clone, Eq, PartialEq)]
struct Mark {
    key: (u64, u64),
    links: u64,
    len: u64,
    mode: u32,
    readonly: bool,
    modified: std::time::SystemTime,
    #[cfg(unix)]
    changed: (i64, i64),
    #[cfg(windows)]
    created: u64,
}

#[cfg(unix)]
fn mode(m: &Metadata) -> u32 {
    use std::os::unix::fs::MetadataExt;
    m.mode()
}
#[cfg(windows)]
fn mode(m: &Metadata) -> u32 {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes()
}

impl Mark {
    fn named(path: &Path) -> Result<Self> {
        let m = fs::symlink_metadata(path)?;
        if !m.is_file() {
            return Err(Error::Invalid);
        }
        #[cfg(unix)]
        {
            Self::new(&m)
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            if mode(&m) & 0x400 != 0 {
                return Err(Error::Invalid);
            }
            let f = OpenOptions::new()
                .access_mode(0x80)
                .custom_flags(0x0020_0000)
                .open(path)?;
            Self::handle(&f)
        }
    }

    fn handle(file: &File) -> Result<Self> {
        let m = file.metadata()?;
        if !m.is_file() {
            return Err(Error::Invalid);
        }
        Self::new(
            &m,
            #[cfg(windows)]
            file,
        )
    }

    fn new(m: &Metadata, #[cfg(windows)] file: &File) -> Result<Self> {
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        use std::os::windows::fs::MetadataExt;
        #[cfg(unix)]
        let (key, links) = ((m.dev(), m.ino()), m.nlink());
        #[cfg(windows)]
        let (key, links) = {
            if mode(m) & 0x400 != 0 {
                return Err(Error::Invalid);
            }
            let id = winapi_util::file::information(file)?;
            (
                (id.volume_serial_number(), id.file_index()),
                id.number_of_links(),
            )
        };
        if key.1 == 0 || links == 0 {
            return Err(Error::Invalid);
        }
        Ok(Self {
            key,
            links,
            len: m.len(),
            mode: mode(m),
            readonly: m.permissions().readonly(),
            modified: m.modified()?,
            #[cfg(unix)]
            changed: (m.ctime(), m.ctime_nsec()),
            #[cfg(windows)]
            created: m.creation_time(),
        })
    }
}

fn name(s: &str) -> Result<Name> {
    Name::parse(s).map_err(fault)
}
fn fault(f: Fault) -> Error {
    match f.reason {
        Reason::InvalidName
        | Reason::InvalidType
        | Reason::InvalidPath
        | Reason::Limit
        | Reason::Mismatch => Error::Invalid,
        Reason::Conflict | Reason::Changed | Reason::Missing => Error::Conflict,
        Reason::Busy => Error::Busy,
        Reason::Denied | Reason::Unsupported
            if matches!(
                f.stage,
                Stage::Lock | Stage::CreateTemp | Stage::Write | Stage::FileSync
            ) =>
        {
            Error::ReadOnly
        }
        _ => Error::Unavailable,
    }
}

#[derive(Clone)]
pub(super) struct Store {
    dir: PathBuf,
    root: Arc<Directory>,
    disabled: Arc<AtomicBool>,
}

impl Store {
    pub(super) fn open(path: &Path) -> Result<(Self, Listing)> {
        let store = Self {
            root: Arc::new(Directory::open(path).map_err(fault)?),
            dir: path.components().collect(),
            disabled: Arc::default(),
        };
        let listing = store.scan()?;
        Ok((store, listing))
    }

    pub(super) fn disabled(&self) -> bool {
        self.disabled.load(SeqCst)
    }

    pub(super) fn disable(&self) {
        self.disabled.store(true, SeqCst);
    }

    pub(super) fn scan(&self) -> Result<Listing> {
        self.layout(true)
    }

    fn layout(&self, sync: bool) -> Result<Listing> {
        let names = self
            .root
            .list(GENERATIONS + TEMPORARIES + 1)
            .map_err(fault)?;
        let md = fs::symlink_metadata(&self.dir)?;
        let mut files = BTreeMap::new();
        let mut temps = BTreeMap::new();
        let mut lock = None;
        let mut seen_temps = 0;
        for entry in names {
            let name = entry.to_str().ok_or(Error::Invalid)?;
            let path = self.dir.join(name);
            if name == LOCK {
                let info = Mark::named(&path)?;
                if info.len != 0 || lock.replace(info).is_some() {
                    return Err(Error::Invalid);
                }
            } else if name.starts_with(".fog-v1-t") {
                let token = number(name, ".fog-v1-t", ".tmp")?;
                seen_temps += 1;
                if seen_temps > TEMPORARIES {
                    return Err(Error::Invalid);
                }
                // 另一写者可能刚清理自己的临时名。只对此类名容忍消失，仍计扫描预算。
                let mark = match Mark::named(&path) {
                    Err(Error::Unavailable)
                        if fs::symlink_metadata(&path)
                            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound) =>
                    {
                        continue;
                    }
                    result => result?,
                };
                if temps.insert(token, mark).is_some() {
                    return Err(Error::Invalid);
                }
            } else {
                let n = number(name, "fog-v1-g", ".ron")?;
                if files.insert(n, Mark::named(&path)?).is_some() || files.len() > GENERATIONS {
                    return Err(Error::Invalid);
                }
            }
        }
        let generations: Vec<_> = files.keys().rev().copied().collect();
        let full = files.len() == GENERATIONS
            || temps.len() == TEMPORARIES
            || generations.first() == Some(&u64::MAX);
        if md.permissions().readonly()
            || lock.as_ref().is_some_and(|m| m.readonly || m.links != 1)
            || (sync && !self.disabled() && self.root.sync().is_err())
        {
            self.disable();
        }
        Ok(Listing {
            generations,
            files,
            temps,
            lock,
            root_mode: mode(&md),
            full,
            writable: !full && !self.disabled(),
        })
    }

    pub(super) fn load(&self, chapter: &Chapter, generation: u64) -> Result<Snapshot> {
        if !self.scan()?.files.contains_key(&generation) {
            return Err(Error::Invalid);
        }
        let record = self
            .root
            .read(&name(&formal(generation))?, LIMIT)
            .map_err(fault)?;
        Snapshot::decode(chapter, record.bytes()).map_err(|_| Error::Invalid)
    }

    pub(super) fn review(&self, expected: &Listing) -> Result<()> {
        if !expected.writable || self.disabled() {
            return Err(Error::ReadOnly);
        }
        let now = self.scan()?;
        if self.disabled() {
            return Err(Error::ReadOnly);
        }
        if &now != expected {
            return Err(Error::Conflict);
        }
        Ok(())
    }

    // 已有锁在取独占前和持有后都要真正打开读写。库只要求现有锁可读。
    fn authorize(&self, expected: &Mark) -> Result<File> {
        let path = self.dir.join(LOCK);
        if Mark::named(&path)? != *expected {
            return Err(Error::Conflict);
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| match e.kind() {
                io::ErrorKind::PermissionDenied
                | io::ErrorKind::Unsupported
                | io::ErrorKind::ReadOnlyFilesystem => Error::ReadOnly,
                _ => Error::Unavailable,
            })?;
        if Mark::handle(&file)? != *expected {
            return Err(Error::Conflict);
        }
        Ok(file)
    }

    fn acquire(&self, expected: &Listing) -> Result<(Lease, File, Mark)> {
        let prior = expected
            .lock
            .as_ref()
            .map(|m| self.authorize(m))
            .transpose()?;
        let mode = if prior.is_some() {
            LockMode::Existing
        } else {
            LockMode::CreateNew
        };
        let lease = self.root.try_lock(&name(LOCK)?, mode).map_err(fault)?;
        let lock = Mark::named(&self.dir.join(LOCK))?;
        if lock.readonly || lock.links != 1 || lock.len != 0 {
            return Err(Error::ReadOnly);
        }
        if expected.lock.as_ref().is_some_and(|seen| seen != &lock) {
            return Err(Error::Conflict);
        }
        if let Some(file) = prior
            && Mark::handle(&file)? != lock
        {
            return Err(Error::Conflict);
        }
        let auth = self.authorize(&lock)?;
        lease.check().map_err(fault)?;
        Ok((lease, auth, lock))
    }

    // 只容许本次新增的锁、临时件和正式代。到达上限可完成本次写入。
    fn held(
        &self,
        expected: &Listing,
        lock: &Mark,
        temp: Option<u64>,
        new: Option<u64>,
        sync: bool,
    ) -> Result<Listing> {
        let now = self.layout(sync)?;
        if self.disabled() {
            return Err(Error::ReadOnly);
        }
        let matches =
            |before: &BTreeMap<u64, Mark>, after: &BTreeMap<u64, Mark>, added: Option<u64>| {
                after.len() == before.len() + usize::from(added.is_some())
                    && added.is_none_or(|n| !before.contains_key(&n) && after.contains_key(&n))
                    && before.iter().all(|(n, m)| after.get(n) == Some(m))
            };
        if now.lock.as_ref() != Some(lock)
            || expected.root_mode != now.root_mode
            || !matches(&expected.files, &now.files, new)
            || !matches(&expected.temps, &now.temps, temp)
        {
            return Err(Error::Conflict);
        }
        Ok(now)
    }

    pub(super) fn save(
        &self,
        chapter: &Chapter,
        snapshot: &Snapshot,
        expected: &Listing,
        permit: &Permit,
    ) -> Result<Saved> {
        if permit.cancelled() {
            return Err(Error::Cancelled);
        }
        let bytes = snapshot.encode().map_err(|_| Error::Invalid)?;
        self.review(expected)?;
        if permit.cancelled() {
            return Err(Error::Cancelled);
        }
        let (mut lease, auth, lock) = self.acquire(expected).inspect_err(|e| {
            if *e == Error::ReadOnly {
                self.disable();
            }
        })?;
        let result = self.publish(chapter, bytes, expected, permit, (&mut lease, auth, lock));
        // 在 Lease 释放之前让所有共享此访问的持有者看见停写状态。
        self.finish(result)
    }

    fn finish(&self, mut result: Result<Saved>) -> Result<Saved> {
        match &mut result {
            Ok(saved) if saved.temp_left => {
                self.disable();
                saved.writable = false;
                saved.listing.writable = false;
            }
            Err(
                Error::ReadOnly
                | Error::Unconfirmed(_)
                | Error::UnconfirmedCleanup(_)
                | Error::Cleanup,
            ) => self.disable(),
            _ => {}
        }
        result
    }

    fn publish(
        &self,
        chapter: &Chapter,
        bytes: Vec<u8>,
        expected: &Listing,
        permit: &Permit,
        (lease, auth, lock): (&mut Lease, File, Mark),
    ) -> Result<Saved> {
        let generation = expected.head().checked_add(1).ok_or(Error::ReadOnly)?;
        let token = (1..=TEMPORARIES as u64)
            .find(|i| !expected.temps.contains_key(i))
            .ok_or(Error::ReadOnly)?;
        let plan = Plan::new(
            name(&temporary(token))?,
            name(&formal(generation))?,
            bytes,
            LIMIT,
        )
        .map_err(fault)?;
        let translate = |f: Failure| {
            let primary = match (f.link, f.fault.reason) {
                (Link::NotCalled, _) => fault(f.fault),
                (Link::Rejected, Reason::Conflict) => Error::Conflict,
                (Link::Rejected, Reason::Unsupported) => Error::ReadOnly,
                _ => Error::Unconfirmed(generation),
            };
            cleanup_error(primary, f.cleanup)
        };
        self.held(expected, &lock, None, None, true)?;
        let prepared = lease.prepare(plan).map_err(translate)?;
        let authorize = || {
            Snapshot::decode(chapter, prepared.bytes()).map_err(|_| Error::Invalid)?;
            self.held(expected, &lock, Some(token), None, true)?;
            self.root
                .recheck(prepared.temp(), prepared.temp_object())
                .map_err(fault)?;
            if Mark::handle(&auth)? != lock || Mark::named(&self.dir.join(LOCK))? != lock {
                return Err(Error::Conflict);
            }
            // 最后一次核实授权句柄后才释放。独占仍由 Lease 持有。
            drop(auth);
            if self.disabled() {
                return Err(Error::ReadOnly);
            }
            permit.begin(generation)?;
            self.held(expected, &lock, Some(token), None, false)?;
            Ok(())
        };
        if let Err(e) = authorize() {
            return Err(cleanup_error(e, prepared.abort()));
        }
        let mut linked = prepared.publish().map_err(translate)?;
        let temp_left = linked.cleanup_temp() != Cleanup::Removed;
        let verified = linked.verify().map_err(translate)?;
        if Snapshot::decode(chapter, verified.bytes()).is_err() {
            return Err(translate(verified.stop()));
        }
        let Ok(listing) = self.held(
            expected,
            &lock,
            temp_left.then_some(token),
            Some(generation),
            false,
        ) else {
            return Err(translate(verified.stop()));
        };
        let receipt = verified.confirm().map_err(translate)?;
        Ok(Saved {
            generation,
            temp_left: receipt.cleanup != Cleanup::Removed,
            writable: listing.writable,
            listing,
        })
    }
}

fn cleanup_error(primary: Error, cleanup: Cleanup) -> Error {
    match (primary, cleanup) {
        (_, Cleanup::Removed | Cleanup::NotCreated) => primary,
        (Error::Unconfirmed(n), _) => Error::UnconfirmedCleanup(n),
        _ => Error::Cleanup,
    }
}
