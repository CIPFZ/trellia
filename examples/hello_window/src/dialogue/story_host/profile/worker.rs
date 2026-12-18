//! UC-86。每个窗口一个串行线程。空闲时持锁对象归前台，任务中随工作项转移。
use super::*;
use std::sync::{
    Mutex, Weak,
    atomic::{AtomicBool, Ordering::SeqCst},
    mpsc::{self, Receiver, SyncSender, TryRecvError},
};

pub(super) enum Job {
    Open(PathBuf, Arc<Chapter>),
    Create(store::Empty, Arc<Chapter>, Vec<u8>),
    Publish(Box<Transfer>),
    Check(Box<Transfer>),
}
pub(super) struct Transfer {
    pub store: Box<Store>,
    pub tag: Tag,
    pub old: State,
    pub new: State,
}
pub(super) enum Delivery {
    Empty(store::Empty),
    Opened(Box<Store>, State),
    Ack(Box<Transfer>, Result<(), Error>),
}
impl Transfer {
    // 只有原任务已经返回，才允许在同一锁内核对完整代并尝试有限清理。
    fn check(&mut self) -> Result<(), Error> {
        let found = self.store.verify().map_err(|_| Error::Conflict)?;
        if found == self.new {
            self.store.maintain().map_err(|_| Error::Cleanup)
        } else if found == self.old && self.store.maintain().is_ok() {
            Err(Error::Failed)
        } else {
            Err(Error::Conflict)
        }
    }
}

fn run(job: Job, permit: Option<&Permit>) -> Result<Delivery, Error> {
    match job {
        Job::Open(path, chapter) => {
            if let Some(empty) = store::inspect(&path)? {
                return Ok(Delivery::Empty(empty));
            }
            let (mut store, state) = Store::open(&path, chapter)?;
            if !store.writable() {
                return Err(Error::ReadOnly);
            }
            store.maintain()?;
            Ok(Delivery::Opened(Box::new(store), state))
        }
        Job::Create(empty, chapter, bytes) => {
            let (store, state) =
                Store::create(empty, chapter, bytes, permit.ok_or(Error::Invalid)?)?;
            Ok(Delivery::Opened(Box::new(store), state))
        }
        Job::Publish(mut tx) => {
            let result = tx
                .store
                .commit(&tx.old, &tx.new, permit.ok_or(Error::Invalid)?);
            let outcome = match result {
                Err(Error::Failed | Error::Cancelled) => tx.check(),
                other => other,
            };
            Ok(Delivery::Ack(tx, outcome))
        }
        Job::Check(mut tx) => {
            let result = tx.check();
            Ok(Delivery::Ack(tx, result))
        }
    }
}
type Outcome = Result<Delivery, Error>;
struct Replies {
    tx: Option<SyncSender<Outcome>>,
    ready: Arc<AtomicBool>,
    #[cfg(test)]
    gate: Arc<(Mutex<()>, std::sync::Condvar)>,
    root: Weak<Context>,
}
impl Replies {
    fn wake(&self) {
        self.ready.store(true, SeqCst);
        #[cfg(test)]
        {
            let (lock, signal) = self.gate.as_ref();
            let _guard = lock.lock().unwrap();
            signal.notify_one();
        }
        if let Some(ctx) = self.root.upgrade() {
            ctx.request_repaint_of(egui::ViewportId::ROOT)
        }
    }
}
impl Drop for Replies {
    fn drop(&mut self) {
        self.tx.take();
        self.wake();
    }
}
pub(super) struct Worker {
    #[cfg(test)]
    pub thread: Option<std::thread::JoinHandle<()>>,
    pub root: Arc<Context>,
    tx: SyncSender<(Job, Option<Permit>)>,
    rx: Mutex<Receiver<Outcome>>,
    ready: Arc<AtomicBool>,
    #[cfg(test)]
    gate: Arc<(Mutex<()>, std::sync::Condvar)>,
    permit: Option<Permit>,
    busy: bool,
}
impl Worker {
    pub fn start(ctx: &Context) -> Result<Self, Error> {
        let root = Arc::new(ctx.clone());
        let (tx, jobs) = mpsc::sync_channel::<(Job, Option<Permit>)>(1);
        let (sender, rx) = mpsc::sync_channel(1);
        let ready = Arc::new(AtomicBool::new(false));
        #[cfg(test)]
        let gate = Arc::new((Mutex::new(()), std::sync::Condvar::new()));
        let replies = Replies {
            #[cfg(test)]
            gate: gate.clone(),
            tx: Some(sender),
            ready: ready.clone(),
            root: Arc::downgrade(&root),
        };
        let thread = std::thread::Builder::new()
            .name("game-profile".into())
            .spawn(move || {
                while let Ok((job, permit)) = jobs.recv() {
                    let result = run(job, permit.as_ref());
                    if replies
                        .tx
                        .as_ref()
                        .is_none_or(|tx| tx.try_send(result).is_err())
                    {
                        break;
                    }
                    replies.wake();
                }
            })
            .map_err(|_| Error::Failed)?;
        #[cfg(not(test))]
        drop(thread);
        Ok(Self {
            #[cfg(test)]
            thread: Some(thread),
            root,
            tx,
            rx: Mutex::new(rx),
            ready,
            #[cfg(test)]
            gate,
            permit: None,
            busy: false,
        })
    }
    pub fn send(&mut self, job: Job, permit: Option<Permit>) -> Result<(), Error> {
        if self.busy {
            return Err(Error::Conflict);
        }
        self.ready.store(false, SeqCst);
        self.tx
            .try_send((job, permit.clone()))
            .map_err(|_| Error::Conflict)?;
        self.busy = true;
        self.permit = permit;
        Ok(())
    }
    pub fn ready(&self) -> bool {
        self.busy && self.ready.load(SeqCst)
    }
    pub fn poll(&mut self) -> Option<Outcome> {
        if !self.ready() {
            return None;
        }
        let outcome = match self.rx.get_mut().ok()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err(if self.permit.as_ref().is_some_and(Permit::publishing) {
                    Error::Unknown
                } else {
                    Error::Conflict
                })
            }
        };
        self.busy = false;
        self.permit = None;
        Some(outcome)
    }
    #[cfg(test)]
    pub fn wait(&self) {
        let (lock, signal) = self.gate.as_ref();
        drop(
            signal
                .wait_while(lock.lock().unwrap(), |_| self.busy && !self.ready())
                .unwrap(),
        );
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        if let Some(p) = self.permit.take() {
            p.cancel();
        }
    }
}
