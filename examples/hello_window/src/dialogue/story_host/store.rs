//! UC-85。仅内置章的手动槽。调用方提供可信本地专用目录，所有写者遵守同一锁协议。
//! 以硬链接发布新代。目录同步只能证实平台接受了同步请求，不能保证突然掉电后仍可见。
use std::{
    fmt,
    fs::{self, File, Metadata, OpenOptions, TryLockError},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::SeqCst},
    },
};
use trellia::story::{Chapter, Snapshot};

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
    temps: Vec<u64>,
}

impl Listing {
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

#[cfg(unix)]
fn key(m: &Metadata) -> (u64, u64) {
    use std::os::unix::fs::MetadataExt;
    (m.dev(), m.ino())
}
#[cfg(windows)]
fn key(m: &Metadata) -> (u64, u64) {
    // 仅作额外变化检测。创建时间不能代替文件身份，不抵御恶意并发置换。
    use std::os::windows::fs::MetadataExt;
    (m.creation_time(), u64::from(m.is_dir()))
}
fn check(m: Metadata, dir: bool) -> Result<Metadata> {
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

fn meta(path: &Path) -> Result<Metadata> {
    check(fs::symlink_metadata(path)?, false)
}

fn check_dir(path: &Path) -> Result<Metadata> {
    if !path.is_absolute()
        || path.parent().is_none()
        || path.as_os_str().as_encoded_bytes().starts_with(b"//")
    {
        return Err(Error::Invalid);
    }
    let mut prefix = PathBuf::new();
    for part in path.components() {
        match part {
            Component::ParentDir => return Err(Error::Invalid),
            #[cfg(windows)]
            Component::Prefix(p) if !matches!(p.kind(), std::path::Prefix::Disk(_)) => {
                return Err(Error::Invalid);
            }
            #[cfg(windows)]
            Component::Normal(p) => {
                let name = p.to_str().ok_or(Error::Invalid)?;
                let stem = name
                    .split('.')
                    .next()
                    .unwrap_or("")
                    .trim_end()
                    .to_ascii_uppercase();
                if name.contains(':')
                    || name.ends_with([' ', '.'])
                    || matches!(
                        stem.as_str(),
                        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                    )
                    || ["COM", "LPT"].iter().any(|p| {
                        stem.strip_prefix(p)
                            .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
                    })
                {
                    return Err(Error::Invalid);
                }
            }
            _ => {}
        }
        prefix.push(part);
        if matches!(part, Component::Normal(_)) {
            check(fs::symlink_metadata(&prefix)?, true)?;
        }
    }
    check(fs::symlink_metadata(path)?, true)
}

#[derive(Clone, Debug)]
pub(super) struct Store {
    dir: PathBuf,
    key: (u64, u64),
    disabled: Arc<AtomicBool>,
}

impl Store {
    pub(super) fn open(path: &Path) -> Result<(Self, Listing)> {
        let dir = check_dir(path)?;
        let store = Self {
            dir: path.into(),
            key: key(&dir),
            disabled: Arc::default(),
        };
        let listing = store.scan()?;
        Ok((store, listing))
    }

    pub(super) fn disable(&self) {
        self.disabled.store(true, SeqCst);
    }

    fn directory(&self) -> Result<Metadata> {
        let md = check_dir(&self.dir)?;
        if key(&md) != self.key {
            return Err(Error::Conflict);
        }
        Ok(md)
    }

    fn confirm(&self) -> Result<()> {
        let sync = |file: File| -> Result<()> {
            if key(&check(file.metadata()?, true)?) != self.key {
                return Err(Error::Conflict);
            }
            file.sync_all()?;
            Ok(())
        };
        #[cfg(unix)]
        {
            sync(File::open(&self.dir)?)
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            // FILE_FLAG_BACKUP_SEMANTICS 允许打开目录。必须实测目录同步。
            let open = |write| {
                OpenOptions::new()
                    .read(true)
                    .write(write)
                    .custom_flags(0x02000000)
                    .open(&self.dir)
            };
            // 仅在无法打开读写句柄时尝试只读句柄。实际同步失败不得重试为成功。
            sync(open(true).or_else(|_| open(false))?)
        }
    }

    pub(super) fn scan(&self) -> Result<Listing> {
        let md = self.directory()?;
        let mut generations = Vec::new();
        let mut temps = Vec::new();
        let mut seen_temps = 0;
        let mut read_only = md.permissions().readonly();
        for (i, entry) in fs::read_dir(&self.dir)?.enumerate() {
            if i > GENERATIONS + TEMPORARIES {
                return Err(Error::Invalid);
            }
            let entry = entry?;
            let name = entry.file_name();
            let name = name.to_str().ok_or(Error::Invalid)?;
            if name == LOCK {
                let info = meta(&entry.path())?;
                if info.len() != 0 {
                    return Err(Error::Invalid);
                }
                read_only |= info.permissions().readonly();
            } else if name.starts_with(".fog-v1-t") {
                let token = number(name, ".fog-v1-t", ".tmp")?;
                seen_temps += 1;
                if seen_temps > TEMPORARIES {
                    return Err(Error::Invalid);
                }
                // 遵守协议的写者可能刚刚清理自己的临时名。仅对此类名容忍消失，仍计入扫描预算。
                match fs::symlink_metadata(entry.path()) {
                    Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                    m => {
                        check(m?, false)?;
                    }
                }
                temps.push(token);
            } else {
                generations.push(number(name, "fog-v1-g", ".ron")?);
                meta(&entry.path())?;
            }
        }
        generations.sort_unstable_by(|a, b| b.cmp(a));
        temps.sort_unstable();
        if generations.len() > GENERATIONS || generations.windows(2).any(|w| w[0] == w[1]) {
            return Err(Error::Invalid);
        }
        let full = generations.len() == GENERATIONS
            || temps.len() == TEMPORARIES
            || generations.first() == Some(&u64::MAX);
        if read_only || (!self.disabled.load(SeqCst) && self.confirm().is_err()) {
            self.disable();
        }
        Ok(Listing {
            generations,
            temps,
            full,
            writable: !full && !self.disabled.load(SeqCst),
        })
    }

    pub(super) fn load(&self, chapter: &Chapter, generation: u64) -> Result<Snapshot> {
        if !self.scan()?.generations.contains(&generation) {
            return Err(Error::Invalid);
        }
        decode(&self.dir.join(formal(generation)), chapter, None)
    }
}

fn decode(path: &Path, chapter: &Chapter, plan: Option<&[u8]>) -> Result<Snapshot> {
    let before = meta(path)?;
    let file = File::open(path)?;
    let opened = check(file.metadata()?, false)?;
    if key(&opened) != key(&before) {
        return Err(Error::Invalid);
    }
    let mut bytes = Vec::new();
    file.take((LIMIT + 1) as u64).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT || bytes.len() as u64 != opened.len() || plan.is_some_and(|p| p != bytes)
    {
        return Err(Error::Invalid);
    }
    Snapshot::decode(chapter, &bytes).map_err(|_| Error::Invalid)
}

fn create(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.read(true).write(true).create_new(true).open(path)
}

fn write_error(err: io::Error) -> Error {
    match err.kind() {
        io::ErrorKind::AlreadyExists => Error::Conflict,
        io::ErrorKind::PermissionDenied
        | io::ErrorKind::Unsupported
        | io::ErrorKind::ReadOnlyFilesystem => Error::ReadOnly,
        _ => Error::Unavailable,
    }
}

fn check_lock(dir: &Path, file: &File) -> Result<()> {
    let m = check(file.metadata()?, false)?;
    if m.len() != 0 || key(&m) != key(&meta(&dir.join(LOCK))?) {
        return Err(Error::Conflict);
    }
    Ok(())
}

#[derive(Debug)]
struct SlotLock {
    file: File,
}

#[cfg(any(unix, windows))]
impl Drop for SlotLock {
    fn drop(&mut self) {
        // 避免复制的描述符延长独占。解锁失败时仍由 File 关闭句柄。
        let _ = self.file.unlock();
    }
}

fn lock(dir: &Path) -> Result<SlotLock> {
    let path = dir.join(LOCK);
    let file = match create(&path) {
        Ok(f) => f,
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {
            meta(&path)?;
            OpenOptions::new()
                .read(true)
                .write(true)
                .open(&path)
                .map_err(write_error)?
        }
        Err(e) => return Err(write_error(e)),
    };
    check_lock(dir, &file)?;
    file.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => Error::Busy,
        TryLockError::Error(e) if cfg!(windows) && e.raw_os_error() == Some(33) => Error::Busy,
        TryLockError::Error(_) => Error::ReadOnly,
    })?;
    Ok(SlotLock { file })
}

struct Temp<'a> {
    store: &'a Store,
    path: PathBuf,
    key: (u64, u64),
    armed: bool,
}

impl Temp<'_> {
    fn owned(&self) -> bool {
        self.store.directory().is_ok() && meta(&self.path).is_ok_and(|m| key(&m) == self.key)
    }
    fn finish(&mut self, result: Result<()>) -> Result<bool> {
        // 清理失败可能覆盖原错误。先让所有槽持有者记住缺失的写入能力。
        if result == Err(Error::ReadOnly) {
            self.store.disable();
        }
        let temp_left = !self.cleanup();
        match result {
            Ok(()) => Ok(temp_left),
            Err(Error::Unconfirmed(n)) if temp_left => Err(Error::UnconfirmedCleanup(n)),
            Err(_) if temp_left => Err(Error::Cleanup),
            Err(e) => Err(e),
        }
    }
    fn cleanup(&mut self) -> bool {
        self.armed = false;
        self.owned() && fs::remove_file(&self.path).is_ok()
    }
}
impl Drop for Temp<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.cleanup();
        }
    }
}

impl Store {
    pub(super) fn save(
        &self,
        chapter: &Chapter,
        snapshot: &Snapshot,
        expected: &Listing,
        permit: &Permit,
    ) -> Result<Saved> {
        if !expected.writable || self.disabled.load(SeqCst) {
            return Err(Error::ReadOnly);
        }
        let plan = snapshot.encode().map_err(|_| Error::Invalid)?;
        // 首次建锁也会改变目录，先只读复核。取锁后仍须重新检查。
        self.recheck(expected)?;
        self.publish(chapter, &plan, expected, permit)
            .inspect_err(|e| {
                if matches!(
                    e,
                    Error::ReadOnly | Error::Unconfirmed(_) | Error::UnconfirmedCleanup(_)
                ) {
                    self.disable();
                }
            })
    }

    fn recheck(&self, expected: &Listing) -> Result<Listing> {
        let listing = self.scan()?;
        if listing.generations != expected.generations || listing.temps != expected.temps {
            return Err(Error::Conflict);
        }
        if !listing.writable {
            return Err(Error::ReadOnly);
        }
        Ok(listing)
    }

    fn publish(
        &self,
        chapter: &Chapter,
        plan: &[u8],
        expected: &Listing,
        permit: &Permit,
    ) -> Result<Saved> {
        let held = lock(&self.dir)?;
        let mut listing = self.recheck(expected)?;
        let generation = listing.head().checked_add(1).ok_or(Error::ReadOnly)?;
        let final_name = self.dir.join(formal(generation));
        // 在 16 个固定名字中选一个空位。只创建新文件，绝不复用残留物。
        let token = (1..=TEMPORARIES as u64)
            .find(|i| !listing.temps.contains(i))
            .ok_or(Error::ReadOnly)?;
        let path = self.dir.join(temporary(token));
        let mut file = create(&path).map_err(write_error)?;
        let mut temp = Temp {
            store: self,
            path,
            key: key(&file.metadata().map_err(|_| Error::Cleanup)?),
            armed: true,
        };
        let link = || -> Result<()> {
            file.write_all(plan).map_err(write_error)?;
            file.sync_all().map_err(write_error)?;
            drop(file);
            decode(&temp.path, chapter, Some(plan))?;
            listing.temps.push(token);
            listing.temps.sort_unstable();
            let current = self.scan()?;
            if current.generations != listing.generations
                || current.temps != listing.temps
                || !temp.owned()
            {
                return Err(Error::Conflict);
            }
            check_lock(&self.dir, &held.file)?;
            if self.disabled.load(SeqCst) {
                return Err(Error::ReadOnly);
            }
            permit.begin(generation)?;
            fs::hard_link(&temp.path, &final_name).map_err(|e| match e.kind() {
                io::ErrorKind::AlreadyExists => Error::Conflict,
                io::ErrorKind::Unsupported => Error::ReadOnly,
                _ if cfg!(windows) && matches!(e.raw_os_error(), Some(80 | 183)) => Error::Conflict,
                _ => Error::Unconfirmed(generation),
            })
        };
        let result = link();
        let temp_left = temp.finish(result)?;
        let uncertain = if temp_left {
            Error::UnconfirmedCleanup(generation)
        } else {
            Error::Unconfirmed(generation)
        };
        // 发布后任何失败都不能报“未保存”。锁持续到重读正式名及目录确认结束。
        decode(&final_name, chapter, Some(plan)).map_err(|_| uncertain)?;
        let listing = self.scan().map_err(|_| uncertain)?;
        if self.disabled.load(SeqCst) || listing.head() != generation {
            return Err(uncertain);
        }
        Ok(Saved {
            generation,
            temp_left,
            writable: listing.writable,
            listing,
        })
    }
}
