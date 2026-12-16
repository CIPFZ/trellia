//! 每次派发独占一个结果通道和一份完成凭据（ADR-039）。
use std::sync::{Arc, OnceLock, Weak, mpsc};
use std::time::{Duration, Instant};

use super::output::{OpenFailure, Waker};

pub(super) const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
pub(super) enum Finish {
    Skipped,
    Aborted(Option<Instant>),
    Returned {
        start: Instant,
        end: Instant,
        success: bool,
    },
}

/// 只有窗口持有接收资格。撤销时同时释放已入队的流。
pub(super) struct Pending<T> {
    pub dispatched: Instant,
    pub done: Arc<OnceLock<Finish>>,
    pub result: Option<Inbox<T>>,
}

pub(super) struct Inbox<T> {
    pub rx: mpsc::Receiver<Result<T, OpenFailure>>,
    _valid: Arc<()>,
}

impl<T> Pending<T> {
    pub fn new(dispatched: Instant) -> (Self, Worker<T>) {
        let (tx, rx) = mpsc::channel();
        let valid = Arc::new(());
        let pending = Self {
            dispatched,
            done: Arc::default(),
            result: Some(Inbox {
                rx,
                _valid: valid.clone(),
            }),
        };
        let worker = Worker {
            tx,
            done: pending.done.clone(),
            valid: Arc::downgrade(&valid),
            deadline: dispatched + OPEN_TIMEOUT,
            finish: Finish::Aborted(None),
            wake: Weak::new(),
        };
        (pending, worker)
    }
}

/// 不可复制。调用展开也必须先离开调用栈，才由 Drop 发布完成并唤醒。
pub(super) struct Worker<T> {
    tx: mpsc::Sender<Result<T, OpenFailure>>,
    done: Arc<OnceLock<Finish>>,
    valid: Weak<()>,
    deadline: Instant,
    finish: Finish,
    pub wake: Weak<Waker>,
}

impl<T> Worker<T> {
    pub fn run(
        mut self,
        mut clock: impl FnMut() -> Instant,
        open: impl FnOnce() -> Result<T, OpenFailure>,
    ) {
        if self.enter(clock()) {
            let result = open();
            let end = clock();
            drop(self.send(result, end));
        }
    }

    pub fn enter(&mut self, start: Instant) -> bool {
        if start >= self.deadline || self.valid.upgrade().is_none() {
            self.finish = Finish::Skipped;
            return false;
        }
        self.finish = Finish::Aborted(Some(start));
        true
    }

    pub fn send(
        &mut self,
        result: Result<T, OpenFailure>,
        end: Instant,
    ) -> Result<(), mpsc::SendError<Result<T, OpenFailure>>> {
        let Finish::Aborted(Some(start)) = self.finish else {
            unreachable!("尚未开始打开")
        };
        self.finish = Finish::Returned {
            start,
            end,
            success: result.is_ok(),
        };
        self.tx.send(result)
    }
}

impl<T> Drop for Worker<T> {
    fn drop(&mut self) {
        let _ = self.done.set(self.finish);
        if let Some(wake) = self.wake.upgrade() {
            wake.wake();
        }
    }
}
