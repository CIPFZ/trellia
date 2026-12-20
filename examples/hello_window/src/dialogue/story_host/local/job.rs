//! 单次投递。每个任务独占一对端点，任务号、代号和原票保留在接收端。
use super::*;
use std::sync::{
    Mutex, Weak,
    mpsc::{self, Receiver, SyncSender, TryRecvError},
};
use trellia::egui::{Context, ViewportId};

pub(super) enum Work {
    List,
    Select(u64),
    Review(Box<Snapshot>, Listing),
    Save(Box<Snapshot>, Listing),
}
pub(super) enum Output {
    List(Listing),
    Preview(Box<Snapshot>, String, String),
    Plan(Box<Snapshot>),
    Saved(store::Saved),
}
type Delivery = Result<Output, Error>;

struct Sender {
    tx: Option<SyncSender<Delivery>>,
    root: Weak<Context>,
}
impl Drop for Sender {
    fn drop(&mut self) {
        // 先让断线可见，线程异常同样能唤醒。此时已退出存储过程，无锁。
        self.tx.take();
        if let Some(ctx) = self.root.upgrade() {
            ctx.request_repaint_of(ViewportId::ROOT);
        }
    }
}
pub(super) struct Job {
    pub(super) stamp: Stamp,
    pub(super) permit: Permit,
    pub(super) cancelled: bool,
    rx: Mutex<Receiver<Delivery>>,
    #[cfg(test)]
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Job {
    pub(super) fn launch(
        stamp: Stamp,
        store: Store,
        work: Work,
        root: &Arc<Context>,
    ) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let sender = Sender {
            tx: Some(tx),
            root: Arc::downgrade(root),
        };
        let permit = Permit::default();
        let permission = permit.clone();
        let chapter = stamp.chapter.clone();
        let handle = std::thread::Builder::new()
            .name("story-slot".into())
            .spawn(move || {
                let result = if permission.cancelled() {
                    Err(Error::Cancelled)
                } else {
                    match work {
                        Work::Review(snapshot, listing) => {
                            store.review(&listing).map(|()| Output::Plan(snapshot))
                        }
                        Work::List => store.scan().map(Output::List),
                        Work::Select(g) => store.load(&chapter, g).and_then(|snapshot| {
                            let preview =
                                Session::resume(chapter, &snapshot).map_err(|_| Error::Invalid)?;
                            let point = preview.view().point();
                            let text = if point.is_end() {
                                "结局"
                            } else if point.options().next().is_some() {
                                "请选择"
                            } else {
                                point.text().ok_or(Error::Invalid)?
                            };
                            Ok(Output::Preview(
                                Box::new(snapshot),
                                point.node().into(),
                                text.into(),
                            ))
                        }),
                        Work::Save(snapshot, listing) => store
                            .save(&chapter, &snapshot, &listing, &permission)
                            .map(Output::Saved),
                    }
                };
                if let Some(tx) = &sender.tx {
                    let _ = tx.try_send(result);
                }
            })?;
        #[cfg(not(test))]
        drop(handle);
        Ok(Self {
            stamp,
            permit,
            cancelled: false,
            rx: Mutex::new(rx),
            #[cfg(test)]
            handle: Some(handle),
        })
    }
    pub(super) fn poll(&mut self) -> Option<Delivery> {
        let rx = self.rx.get_mut().unwrap_or_else(|p| p.into_inner());
        match rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(self
                .permit
                .publishing()
                .map_or(Error::Disconnected, Error::Unconfirmed))),
        }
    }
    #[cfg(test)]
    pub(super) fn join(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap();
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.permit.cancel();
    }
}

#[test]
fn p4_disconnect_precedes_worker_wake_and_close_revokes_it() {
    use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
    for closed in [false, true] {
        let root = Arc::new(Context::default());
        let keep_context = root.as_ref().clone();
        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let rx = Mutex::new(rx);
        let sender = Sender {
            tx: Some(tx),
            root: Arc::downgrade(&root),
        };
        root.set_request_repaint_callback(move |info| {
            assert_eq!(info.viewport_id, ViewportId::ROOT);
            assert!(matches!(
                rx.lock().unwrap().try_recv(),
                Err(TryRecvError::Disconnected)
            ));
            count.fetch_add(1, SeqCst);
        });
        if closed {
            drop(root);
        }
        std::thread::spawn(move || drop(sender)).join().unwrap();
        assert_eq!(calls.load(SeqCst), usize::from(!closed));
        drop(keep_context);
    }
}
