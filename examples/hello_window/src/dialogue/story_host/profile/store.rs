//! UC-86 私有资料。文件写入只由独占资料的后台线程执行。
use std::{
    fs::File,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering::SeqCst},
    },
};
use trellia::story::Chapter;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub(super) enum Kind {
    Init,
    Step,
    Back,
    Restart,
    Save,
    Load,
    Confirm,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Error {
    Busy,
    Invalid,
    Conflict,
    ReadOnly,
    Failed,
    Unknown,
    Cleanup,
    Cancelled,
    Incomplete,
    Entropy,
}
type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct State {
    pub(super) player: u64,
    pub(super) generation: u64,
    pub(super) v: u64,
    pub(super) n: u64,
    pub(super) first: u64,
    pub(super) current: Vec<u8>,
    pub(super) bookmark: Option<Vec<u8>>,
    pub(super) bookmark_v: u64,
    pub(super) kind: Kind,
}
impl State {
    pub(super) fn next(&self, kind: Kind, current: Vec<u8>) -> Result<Self> {
        let mut candidate = Self {
            v: self.v.checked_add(1).ok_or(Error::Invalid)?,
            kind,
            current,
            ..self.clone()
        };
        match kind {
            Kind::Init => return Err(Error::Invalid),
            Kind::Confirm => {
                candidate.n = self.n.checked_add(1).ok_or(Error::Invalid)?;
                candidate.first = 1;
            }
            Kind::Save => {
                if candidate.current != self.current {
                    return Err(Error::Invalid);
                }
                candidate.bookmark = Some(self.current.clone());
                candidate.bookmark_v = self.v;
            }
            Kind::Load if self.bookmark.as_ref() != Some(&candidate.current) => {
                return Err(Error::Invalid);
            }
            _ => {}
        }
        Ok(candidate)
    }
}

#[derive(Clone, Debug)]
pub(super) struct Permit(Arc<AtomicU8>, std::sync::Weak<()>);
impl Permit {
    pub(super) fn new(lock: &Arc<Lease>) -> Self {
        Self::bound(&lock.access)
    }
    fn bound(access: &Arc<()>) -> Self {
        Self(Arc::new(AtomicU8::new(0)), Arc::downgrade(access))
    }
    fn valid(&self, lock: &Arc<()>) -> bool {
        self.1.ptr_eq(&Arc::downgrade(lock)) && self.0.load(SeqCst) == 0
    }
    pub(super) fn cancel(&self) -> bool {
        self.0.compare_exchange(0, 1, SeqCst, SeqCst).is_ok()
    }
    pub(super) fn publishing(&self) -> bool {
        self.0.load(SeqCst) == 2
    }
    fn enter(&self) -> Result<()> {
        self.0
            .compare_exchange(0, 2, SeqCst, SeqCst)
            .map(|_| ())
            .map_err(|_| Error::Cancelled)
    }
}

const ANCHOR: &str = "profile.id";
const LOCK: &str = "profile.lock";
const TEMP: &str = "profile.tmp";
mod codec;
mod identity;
mod path;
pub(super) use path::valid_path;
mod engine;
mod fs_io;
#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(super) struct Lease {
    file: File,
    access: Arc<()>,
    #[cfg(test)]
    usage: [std::sync::atomic::AtomicU64; 3],
}
#[cfg(test)]
impl Lease {
    pub(super) fn usage(&self) -> (u64, u64, u64) {
        (
            self.usage[0].load(SeqCst),
            self.usage[1].load(SeqCst),
            self.usage[2].load(SeqCst),
        )
    }
}
#[derive(Debug)]
pub(super) struct Store {
    dir: PathBuf,
    chapter: Arc<Chapter>,
    lock: Arc<Lease>,
    writable: bool,
    root: File,
    anchor: File,
    id: (u64, u64),
    stable: engine::Set,
    candidate: Option<engine::Publication>,
    owned: Option<(File, Vec<u8>)>,
    #[cfg(test)]
    probe: Option<tests::Probe>,
}
impl Store {
    #[cfg(test)]
    pub(super) fn set_probe(
        &mut self,
        f: impl Fn(&'static str) -> Result<()> + Send + Sync + 'static,
    ) {
        self.probe = Some(tests::Probe(Arc::new(f)));
    }
    pub(super) fn lease(&self) -> Arc<Lease> {
        self.lock.clone()
    }
    pub(super) fn writable(&self) -> bool {
        self.writable
    }
}

#[derive(Debug)]
pub(super) struct Empty {
    dir: PathBuf,
    root: File,
    access: Arc<()>,
    #[cfg(test)]
    fill: Option<identity::Fill>,
    #[cfg(test)]
    probe: Option<tests::Probe>,
}
impl Empty {
    pub(super) fn permit(&self) -> Permit {
        Permit::bound(&self.access)
    }
}
pub(super) fn inspect(path: &Path) -> Result<Option<Empty>> {
    let root = fs_io::open_directory(path)?;
    if !fs_io::layout(path)?.is_empty() {
        return Ok(None);
    }
    if root.metadata()?.permissions().readonly() {
        return Err(Error::ReadOnly);
    }
    Ok(Some(Empty {
        dir: path.into(),
        root,
        access: Arc::new(()),
        #[cfg(test)]
        fill: None,
        #[cfg(test)]
        probe: None,
    }))
}
