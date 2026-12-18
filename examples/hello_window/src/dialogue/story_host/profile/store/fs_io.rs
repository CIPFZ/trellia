//! UC-86。本地目录、文件身份、限量读取和同步。
use super::*;
use std::{
    fs::{self, Metadata, OpenOptions, TryLockError},
    io::{self, Read, Write},
};

pub(super) type Key = (u64, u64);
pub(super) struct Info {
    pub(super) meta: Metadata,
    #[cfg(windows)]
    identity: winapi_util::file::Information,
}

// 使用持有的原始句柄取身份，只按路径重查会让同名换件通过。
pub(super) fn by_handle(f: &File, dir: bool) -> Result<Info> {
    Ok(Info {
        meta: checked(f.metadata()?, dir)?,
        #[cfg(windows)]
        identity: winapi_util::file::information(f)?,
    })
}
#[cfg(unix)]
pub(super) fn key(m: &Info) -> Result<Key> {
    use std::os::unix::fs::MetadataExt;
    if m.meta.ino() == 0 {
        return Err(Error::Invalid);
    }
    Ok((m.meta.dev(), m.meta.ino()))
}
#[cfg(windows)]
pub(super) fn key(m: &Info) -> Result<Key> {
    let index = m.identity.file_index();
    if index == 0 {
        return Err(Error::Invalid);
    }
    Ok((m.identity.volume_serial_number(), index))
}
#[cfg(unix)]
pub(super) fn links(m: &Info) -> Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(m.meta.nlink())
}
#[cfg(windows)]
pub(super) fn links(m: &Info) -> Result<u64> {
    let n = m.identity.number_of_links();
    if n == 0 {
        return Err(Error::Invalid);
    }
    Ok(n)
}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Self {
        match e.kind() {
            io::ErrorKind::AlreadyExists => Self::Conflict,
            io::ErrorKind::PermissionDenied | io::ErrorKind::ReadOnlyFilesystem => Self::ReadOnly,
            _ => Self::Failed,
        }
    }
}
fn checked(m: Metadata, dir: bool) -> Result<Metadata> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err(Error::Invalid);
        }
    }
    if (dir && m.is_dir()) || (!dir && m.is_file()) {
        Ok(m)
    } else {
        Err(Error::Invalid)
    }
}
pub(super) fn stat(p: &Path) -> Result<Info> {
    inspect(p, false)
}
fn inspect(p: &Path, dir: bool) -> Result<Info> {
    let m = checked(fs::symlink_metadata(p)?, dir)?;
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // 目录同样按句柄核对身份，打开重解析点本身并拒绝。
        let _ = m;
        let f = OpenOptions::new()
            .read(true)
            .access_mode(0x80)
            .custom_flags(0x02200000)
            .open(p)?;
        by_handle(&f, dir)
    }
    #[cfg(unix)]
    Ok(Info { meta: m })
}

pub(super) fn directory(path: &Path) -> Result<Info> {
    if !valid_path(path) {
        return Err(Error::Invalid);
    }
    let mut dir = PathBuf::new();
    for part in path.components() {
        dir.push(part);
        if !matches!(part, std::path::Component::Normal(_)) {
            continue;
        }
        checked(fs::symlink_metadata(&dir)?, true)?;
    }
    inspect(path, true)
}
pub(super) fn open_directory(path: &Path) -> Result<File> {
    let expected = key(&directory(path)?)?;
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x02200000);
    }
    let file = options.open(path)?;
    if key(&by_handle(&file, true)?)? != expected {
        return Err(Error::Conflict);
    }
    Ok(file)
}
pub(super) fn filename(name: std::ffi::OsString) -> Result<String> {
    let name = name.into_string().map_err(|_| Error::Invalid)?;
    if !matches!(
        name.as_str(),
        LOCK | ANCHOR | TEMP | "profile.0" | "profile.1" | "profile.2"
    ) {
        return Err(Error::Invalid);
    }
    Ok(name)
}
pub(super) fn layout(dir: &Path) -> Result<Vec<String>> {
    let mut names = vec![];
    for e in fs::read_dir(dir)? {
        let e = e?;
        if names.len() == 6 {
            return Err(Error::Invalid);
        }
        let name = filename(e.file_name())?;
        let m = stat(&e.path())?;
        if name == LOCK && m.meta.len() != 0 {
            return Err(Error::Invalid);
        }
        if name == TEMP && m.meta.len() > codec::RECORD as u64 {
            return Err(Error::Invalid);
        }
        names.push(name);
    }
    names.sort();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return Err(Error::Invalid);
    }
    Ok(names)
}
pub(super) fn create(path: &Path) -> Result<File> {
    let mut op = OpenOptions::new();
    op.create_new(true).read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        op.mode(0o600);
    }
    Ok(op.open(path)?)
}
pub(super) fn acquire(path: &Path, initial: bool, access: Arc<()>) -> Result<Arc<Lease>> {
    let file = if initial {
        create(path)?
    } else {
        stat(path)?;
        File::open(path)?
    };
    file.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => Error::Busy,
        TryLockError::Error(ref io) if cfg!(windows) && io.raw_os_error() == Some(33) => {
            Error::Busy
        }
        _ => Error::ReadOnly,
    })?;
    let lock = Arc::new(Lease {
        file,
        access,
        #[cfg(test)]
        usage: Default::default(),
    });
    lock.check(path)?;
    Ok(lock)
}
pub(super) fn read(p: &Path, max: usize) -> Result<(File, Vec<u8>)> {
    let k = key(&stat(p)?)?;
    let f = File::open(p)?;
    let m = by_handle(&f, false)?;
    if k != key(&m)? || m.meta.len() > max as u64 {
        return Err(Error::Invalid);
    }
    let mut b = Vec::new();
    (&f).take(max as u64 + 1).read_to_end(&mut b)?;
    if b.len() > max || k != key(&stat(p)?)? || m.meta.len() != b.len() as u64 {
        return Err(Error::Invalid);
    }
    Ok((f, b))
}
impl Drop for Lease {
    fn drop(&mut self) {
        // 最后一个持有者退出时显式解锁，避免子进程临时继承的描述符延长独占。
        // 若系统拒绝解锁，仍由 File 关闭句柄，下一次打开仍须成功取得独占。
        let _ = self.file.unlock();
    }
}

impl Lease {
    pub(super) fn check(&self, path: &Path) -> Result<()> {
        let actual = by_handle(&self.file, false)?;
        if links(&actual)? != 1 || actual.meta.len() != 0 || key(&actual)? != key(&stat(path)?)? {
            return Err(Error::Conflict);
        }
        Ok(())
    }
    pub(super) fn write(&self, f: &mut File, mut b: &[u8]) -> Result<()> {
        while !b.is_empty() {
            let n = f.write(b)?;
            if n == 0 {
                return Err(Error::Failed);
            }
            #[cfg(test)]
            self.usage[0].fetch_add(n as u64, SeqCst);
            b = &b[n..];
        }
        Ok(())
    }
    pub(super) fn sync(&self, f: &File, _dir: bool) -> Result<()> {
        f.sync_all()?;
        #[cfg(test)]
        self.usage[1 + usize::from(_dir)].fetch_add(1, SeqCst);
        Ok(())
    }
}
pub(super) fn sync_dir(dir: &Path, expected: Key, lock: &Lease) -> Result<()> {
    let mut op = OpenOptions::new();
    op.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        op.write(true).custom_flags(0x02000000);
    }
    let f = op.open(dir)?;
    if key(&by_handle(&f, true)?)? != expected {
        return Err(Error::Conflict);
    }
    lock.sync(&f, true)
}
