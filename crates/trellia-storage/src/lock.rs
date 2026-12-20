//! UC-88。单一持有者，竞争失败者从不解锁。
use super::*;
use std::fs::{OpenOptions, TryLockError};

/// UC-88。宿主授权的打开方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LockMode {
    /// 只打开已有锁。
    Existing,
    /// 只独占创建新锁。
    CreateNew,
    /// 打开已有锁，缺失时允许新建。
    OpenOrCreate,
}

/// UC-88。持有根和非阻塞独占。释放时不删除文件。
#[must_use = "丢弃将释放独占"]
pub struct Lease {
    directory: Directory,
    pub(super) name: Name,
    #[cfg(test)]
    pub(super) inject: fn(Stage, &Path) -> io::Result<usize>,
    pub(super) file: File,
    held: bool,
}

fn check_lock(info: &platform::Info) -> Result<(), Fault> {
    if info.links != 1 || info.meta.len() != 0 {
        return Err(Stage::Lock.fault(Reason::Changed));
    }
    Ok(())
}

impl Directory {
    /// UC-88。非阻塞取独占。每个专用目录必须约定同一固定锁名。
    ///
    /// # Errors
    /// 占用、碰撞、权限不足、锁不是空普通单链接文件或身份复核失败。
    /// 新建成功后失败将设置 [Fault::lock_created]，不自动清理。
    pub fn try_lock(&self, name: &Name, mode: LockMode) -> Result<Lease, Fault> {
        let stage = Stage::Lock;
        self.check_root(stage)?;
        let path = self.0.path.join(&name.0);
        if mode != LockMode::Existing {
            let mut op = OpenOptions::new();
            op.create_new(true).read(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                op.mode(0o600);
            }
            match op.open(&path) {
                Ok(file) => return self.acquire(name, file, true),
                Err(e)
                    if mode == LockMode::OpenOrCreate
                        && e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(stage.io(e)),
            }
        }
        let (file, info) = platform::open(&path, false, stage)?;
        check_lock(&info)?;
        self.acquire(name, file, false)
    }

    pub(super) fn acquire(&self, name: &Name, file: File, created: bool) -> Result<Lease, Fault> {
        file.try_lock().map_err(|error| {
            let mut fault = match error {
                TryLockError::WouldBlock => Stage::Lock.io(io::ErrorKind::WouldBlock.into()),
                TryLockError::Error(e) => Stage::Lock.io(e),
            };
            if fault.io_kind == Some(io::ErrorKind::WouldBlock)
                || (cfg!(windows) && fault.raw_os_error == Some(33))
            {
                fault.reason = Reason::Busy;
            }
            fault.lock_created = created;
            fault
        })?;
        // 只有真正取得锁后才构造会显式解锁的持有者。
        let lease = Lease {
            directory: Directory(self.0.clone()),
            name: name.clone(),
            file,
            held: true,
            #[cfg(test)]
            inject: |_, _| Ok(usize::MAX),
        };
        lease.check().map_err(|e| Fault {
            lock_created: created,
            ..e
        })?;
        Ok(lease)
    }
}

impl Lease {
    /// UC-88。持有期间的只读观察入口。
    #[must_use]
    pub fn directory(&self) -> &Directory {
        &self.directory
    }

    /// UC-88。核对根、锁名、原句柄与空普通单链接条件。
    ///
    /// # Errors
    /// 无法核实身份或约束已改变。
    pub fn check(&self) -> Result<(), Fault> {
        let stage = Stage::Lock;
        self.directory.check_root(stage)?;
        let actual = handle(&self.file, false, stage)?;
        let expected = named(&self.directory.0.path.join(&self.name.0), false, stage)?;
        check_lock(&actual)?;
        check_lock(&expected)?;
        if actual.key != expected.key {
            return Err(stage.fault(Reason::Changed));
        }
        self.directory.check_root(stage)
    }

    fn unlock(&mut self) -> Result<(), Fault> {
        self.held = false;
        self.file.unlock().map_err(|e| Stage::Unlock.io(e))
    }

    /// UC-88。显式解锁并关闭句柄。直接丢弃也尝试一次解锁。
    ///
    /// # Errors
    /// 系统拒绝解锁时不保证可立即重开。
    pub fn release(mut self) -> Result<(), Fault> {
        self.unlock()
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if self.held {
            let _ = self.unlock();
        }
    }
}
