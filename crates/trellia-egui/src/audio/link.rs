//! 输出流的失效检测、有限退避重建与单一在途打开（ADR-028）。
//!
//! 只在主线程按调用方给出的时刻推进，不读系统时钟，便于无设备测试。

use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use super::output::{OpenFailure, StreamSignal};

/// 首次失败后各次追加尝试的等待秒数。用尽后停止定时唤醒。
const BACKOFF_SECS: [u64; 6] = [1, 2, 4, 8, 16, 30];
/// 两次打开尝试开始时刻的最小间隔，限制焦点抖动和显式重试。
const MIN_GAP: Duration = Duration::from_secs(1);
/// 超过该时长仍未返回的打开尝试被放弃，其迟到结果随通道关闭直接释放。
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);
/// 持续健康超过该时长后失效，才视为新的设备事件并恢复完整重试预算。
const STABLE: Duration = Duration::from_secs(10);

/// 可被监视的已打开输出流。
pub(crate) trait LiveStream: Send + 'static {
    fn signal(&self) -> &StreamSignal;
    fn describe(&self) -> String;
}

/// 启动一次后台打开，返回结果通道。
pub(crate) type Launch<T> =
    Box<dyn FnMut() -> Result<Receiver<Result<T, OpenFailure>>, OpenFailure>>;

/// 一次维护带来的播放状态变化。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Change {
    None,
    /// 旧流已失效并释放，调用方停止其上的全部播放器。
    Lost,
    /// 新流就绪，调用方按最新意图恢复播放。
    Restored,
}

struct Pending<T> {
    rx: Receiver<Result<T, OpenFailure>>,
    started: Instant,
}

pub(crate) struct Link<T> {
    live: Option<T>,
    live_since: Option<Instant>,
    pending: Option<Pending<T>>,
    next_try: Option<Instant>,
    retries_left: usize,
    last_start: Option<Instant>,
    retry_requested: bool,
    last_failure: Option<OpenFailure>,
    launch: Option<Launch<T>>,
}

impl<T: LiveStream> Link<T> {
    /// 以启动时同步打开的结果开始。失败时按退避表安排第一次追加尝试。
    pub fn new(initial: Result<T, OpenFailure>, launch: Launch<T>, now: Instant) -> Self {
        let mut link = Self::idle(Some(launch));
        match initial {
            Ok(live) => {
                link.live = Some(live);
                link.live_since = Some(now);
            }
            Err(failure) => {
                link.last_failure = Some(failure);
                link.retries_left = BACKOFF_SECS.len();
                link.schedule_after_failure(now);
            }
        }
        link
    }

    /// 没有设备也不会重试的链路（测试用静默后端）。
    #[cfg(test)]
    pub fn disabled() -> Self {
        Self::idle(None)
    }

    fn idle(launch: Option<Launch<T>>) -> Self {
        Self {
            live: None,
            live_since: None,
            pending: None,
            next_try: None,
            retries_left: 0,
            last_start: None,
            retry_requested: false,
            last_failure: None,
            launch,
        }
    }

    pub fn live(&self) -> Option<&T> {
        self.live.as_ref()
    }

    /// 请求在下次维护时开始新一轮尝试。设备正常或已有尝试在途时无效果。
    pub fn request_retry(&mut self) {
        self.retry_requested = true;
    }

    /// 推进一次。`resumed` 为窗口恢复焦点或可见的提示，与显式重试等价。
    /// 返回状态变化和下次需要维护的最早时刻。
    pub fn maintain(&mut self, now: Instant, resumed: bool) -> (Change, Option<Instant>) {
        let mut change = Change::None;
        if let Some(kind) = self.live.as_ref().and_then(|l| l.signal().broken()) {
            log::warn!("音频输出流失效（{kind:?}），已停止当前播放并准备重建");
            self.live = None;
            change = Change::Lost;
            let stable = self
                .live_since
                .take()
                .is_some_and(|t| now.saturating_duration_since(t) >= STABLE);
            if stable {
                self.start_round(now);
            } else {
                // 刚建好又失效：沿用本轮剩余预算，避免反复建流。
                self.schedule_after_failure(now);
            }
        }
        if std::mem::take(&mut self.retry_requested) | resumed
            && self.live.is_none()
            && self.pending.is_none()
            && self.launch.is_some()
        {
            self.start_round(now);
        }
        if let Some(pending) = &self.pending {
            match pending.rx.try_recv() {
                Ok(Ok(live)) => {
                    self.pending = None;
                    log::info!("音频输出已恢复（{}）", live.describe());
                    self.live = Some(live);
                    self.live_since = Some(now);
                    self.last_failure = None;
                    change = Change::Restored;
                }
                Ok(Err(failure)) => {
                    self.pending = None;
                    self.failed(failure, now);
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.failed(OpenFailure::plain("打开线程意外退出"), now);
                }
                Err(TryRecvError::Empty) => {
                    if now.saturating_duration_since(pending.started) >= OPEN_TIMEOUT {
                        // 丢弃接收端：迟到的流在打开线程中发送失败并就地释放。
                        self.pending = None;
                        self.failed(OpenFailure::plain("打开默认输出超时，已放弃本次尝试"), now);
                    }
                }
            }
        }
        if self.live.is_none() && self.pending.is_none() && self.next_try.is_some_and(|t| t <= now)
        {
            self.next_try = None;
            self.last_start = Some(now);
            if let Some(launch) = &mut self.launch {
                match launch() {
                    Ok(rx) => self.pending = Some(Pending { rx, started: now }),
                    Err(failure) => self.failed(failure, now),
                }
            }
        }
        let due = match &self.pending {
            Some(p) => Some(p.started + OPEN_TIMEOUT),
            None => self.next_try,
        };
        (change, due)
    }

    fn start_round(&mut self, now: Instant) {
        self.retries_left = BACKOFF_SECS.len();
        let earliest = self.last_start.map_or(now, |t| t + MIN_GAP);
        self.next_try = Some(earliest.max(now));
    }

    fn failed(&mut self, failure: OpenFailure, now: Instant) {
        if self.last_failure.as_ref() == Some(&failure) {
            log::debug!("音频设备重试失败: {failure}");
        } else {
            log::warn!("音频设备重试失败: {failure}");
        }
        self.last_failure = Some(failure);
        self.schedule_after_failure(now);
    }

    fn schedule_after_failure(&mut self, now: Instant) {
        if self.retries_left == 0 {
            self.next_try = None;
            log::warn!(
                "音频设备定时重试已停止。窗口重新获得焦点或恢复可见、或游戏调用 \
                 AudioQueue::retry_output() 时再次尝试"
            );
            return;
        }
        let i = BACKOFF_SECS.len() - self.retries_left;
        self.retries_left -= 1;
        self.next_try = Some(now + Duration::from_secs(BACKOFF_SECS[i]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rodio::{CpalError, CpalErrorKind};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::mpsc::{Sender, channel};

    /// 测试替身：记录释放次数并共享回调信号。
    struct Fake {
        signal: Arc<StreamSignal>,
        drops: Arc<AtomicUsize>,
    }

    impl std::fmt::Debug for Fake {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("Fake")
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl LiveStream for Fake {
        fn signal(&self) -> &StreamSignal {
            &self.signal
        }
        fn describe(&self) -> String {
            "替身".into()
        }
    }

    type Senders = Rc<RefCell<Vec<Sender<Result<Fake, OpenFailure>>>>>;

    struct Rig {
        link: Link<Fake>,
        senders: Senders,
        total: Rc<RefCell<usize>>,
        drops: Arc<AtomicUsize>,
        t0: Instant,
    }

    impl Rig {
        fn new(initial_ok: bool) -> Self {
            let senders = Senders::default();
            let drops = Arc::new(AtomicUsize::new(0));
            let total = Rc::new(RefCell::new(0));
            let (shared, count) = (Rc::clone(&senders), Rc::clone(&total));
            let launch: Launch<Fake> = Box::new(move || {
                let (tx, rx) = channel();
                shared.borrow_mut().push(tx);
                *count.borrow_mut() += 1;
                Ok(rx)
            });
            let t0 = Instant::now();
            let initial = if initial_ok {
                Ok(fake(&drops))
            } else {
                Err(OpenFailure::plain("启动失败"))
            };
            Self {
                link: Link::new(initial, launch, t0),
                senders,
                total,
                drops,
                t0,
            }
        }

        fn secs(&self, t: Instant) -> u64 {
            t.duration_since(self.t0).as_secs()
        }

        /// 让启动失败后的六次追加尝试全部失败，返回最后一次失败结果送达的时刻。
        fn exhaust(&mut self) -> u64 {
            let mut now = 0;
            for _ in BACKOFF_SECS {
                let due = self.link.maintain(self.at(now), false).1.expect("应安排");
                now = self.secs(due);
                self.link.maintain(self.at(now), false);
                self.complete(false).expect("结果送达");
            }
            now
        }

        fn at(&self, secs: u64) -> Instant {
            self.t0 + Duration::from_secs(secs)
        }

        /// 累计发起的打开尝试次数。
        fn launches(&self) -> usize {
            *self.total.borrow()
        }

        fn complete(&self, ok: bool) -> Result<(), Result<Fake, OpenFailure>> {
            let tx = self.senders.borrow_mut().pop().expect("没有在途尝试");
            let result = if ok {
                Ok(fake(&self.drops))
            } else {
                Err(OpenFailure::plain("仍然失败"))
            };
            tx.send(result).map_err(|e| e.0)
        }

        fn break_live(&self, kind: CpalErrorKind) {
            self.link
                .live()
                .expect("没有活动流")
                .signal
                .report(&CpalError::new(kind));
        }
    }

    fn fake(drops: &Arc<AtomicUsize>) -> Fake {
        Fake {
            signal: Arc::default(),
            drops: Arc::clone(drops),
        }
    }

    #[test]
    fn startup_failure_backs_off_six_times_then_stops_waking() {
        let mut r = Rig::new(false);
        let mut now = 0;
        let mut waits = Vec::new();
        for _ in 0..6 {
            let (_, due) = r.link.maintain(r.at(now), false);
            let due = due.expect("应安排下一次尝试");
            let wait = due.duration_since(r.at(now)).as_secs();
            waits.push(wait);
            assert_eq!(
                r.link.maintain(r.at(now + wait - 1), false),
                (Change::None, Some(due)),
                "期限前不尝试"
            );
            now += wait;
            let launched = r.launches();
            let (_, due) = r.link.maintain(r.at(now), false);
            assert_eq!(r.launches(), launched + 1);
            assert_eq!(
                due,
                Some(r.at(now) + OPEN_TIMEOUT),
                "在途期间只等结果或超时"
            );
            r.complete(false).expect("结果送达");
        }
        assert_eq!(waits, BACKOFF_SECS);
        assert_eq!(r.link.maintain(r.at(now), false), (Change::None, None));
        assert_eq!(
            r.link.maintain(r.at(now + 3600), false),
            (Change::None, None)
        );
        assert_eq!(r.launches(), 6, "用尽后不再定时尝试");
    }

    #[test]
    fn exhausted_round_restarts_on_resume_or_explicit_retry() {
        let mut r = Rig::new(false);
        let mut now = r.exhaust();
        assert_eq!(r.link.maintain(r.at(now), false).1, None);
        // 焦点恢复：距上次开始已超过最小间隔，立即尝试
        now += 100;
        r.link.maintain(r.at(now), true);
        assert_eq!(r.launches(), 7);
        r.complete(false).expect("结果送达");
        assert_eq!(
            r.link.maintain(r.at(now), false).1,
            Some(r.at(now + 1)),
            "新一轮重新从 1 秒开始"
        );
        // 显式重试：不早于上次开始后 1 秒
        r.link.request_retry();
        assert_eq!(r.link.maintain(r.at(now), false).1, Some(r.at(now + 1)));
        assert_eq!(r.launches(), 7);
        r.link.maintain(r.at(now + 1), false);
        assert_eq!(r.launches(), 8);
        r.complete(true).expect("结果送达");
        assert_eq!(
            r.link.maintain(r.at(now + 1), false),
            (Change::Restored, None)
        );
    }

    #[test]
    fn single_attempt_in_flight_and_hints_ignored_while_live() {
        let mut r = Rig::new(false);
        r.link.maintain(r.at(1), false);
        assert_eq!(r.launches(), 1);
        for s in 2..5 {
            r.link.request_retry();
            r.link.maintain(r.at(s), true);
        }
        assert_eq!(r.launches(), 1, "在途时不再发起");
        r.complete(true).expect("结果送达");
        assert_eq!(r.link.maintain(r.at(5), false).0, Change::Restored);
        r.link.request_retry();
        assert_eq!(r.link.maintain(r.at(6), true), (Change::None, None));
        assert_eq!(r.launches(), 1, "设备正常时忽略重试");
    }

    #[test]
    fn runtime_loss_releases_stream_and_reopens() {
        let mut r = Rig::new(true);
        r.break_live(CpalErrorKind::DeviceChanged);
        r.break_live(CpalErrorKind::Xrun);
        assert_eq!(r.link.maintain(r.at(60), false), (Change::None, None));
        assert_eq!(r.drops.load(Ordering::SeqCst), 0, "健康流随路由切换不重建");
        r.break_live(CpalErrorKind::DeviceNotAvailable);
        let (change, due) = r.link.maintain(r.at(61), false);
        assert_eq!(change, Change::Lost);
        assert_eq!(r.drops.load(Ordering::SeqCst), 1, "失效流立即释放");
        assert_eq!(r.launches(), 1, "稳定流失效后立即开始新一轮");
        assert_eq!(due, Some(r.at(61) + OPEN_TIMEOUT));
        r.complete(true).expect("结果送达");
        assert_eq!(r.link.maintain(r.at(62), false).0, Change::Restored);
        assert!(r.link.live().is_some());
    }

    #[test]
    fn flapping_stream_keeps_spending_the_same_budget() {
        let mut r = Rig::new(true);
        r.break_live(CpalErrorKind::StreamInvalidated);
        let mut now = 20;
        r.link.maintain(r.at(now), false);
        let mut launches = 1;
        loop {
            r.complete(true).expect("结果送达");
            assert_eq!(r.link.maintain(r.at(now), false).0, Change::Restored);
            r.break_live(CpalErrorKind::StreamInvalidated);
            let (change, due) = r.link.maintain(r.at(now + 1), false);
            assert_eq!(change, Change::Lost);
            let Some(due) = due else { break };
            now = r.secs(due);
            r.link.maintain(r.at(now), false);
            launches += 1;
            assert_eq!(r.launches(), launches);
        }
        assert_eq!(launches, 1 + BACKOFF_SECS.len());
        assert_eq!(r.drops.load(Ordering::SeqCst), launches + 1);
    }

    #[test]
    fn abandoned_attempt_result_is_isolated_and_released() {
        let mut r = Rig::new(false);
        r.link.maintain(r.at(1), false);
        let stale = r.senders.borrow_mut().remove(0);
        let (_, due) = r.link.maintain(r.at(1) + OPEN_TIMEOUT, false);
        assert!(r.link.live().is_none());
        assert_eq!(due, Some(r.at(1) + OPEN_TIMEOUT + Duration::from_secs(2)));
        // 超时尝试迟到的结果无法送达，替身随发送失败释放
        let late = stale.send(Ok(fake(&r.drops))).expect_err("接收端已放弃");
        drop(late);
        assert_eq!(r.drops.load(Ordering::SeqCst), 1);
        r.link.maintain(due.expect("已安排"), false);
        r.complete(true).expect("新尝试送达");
        assert_eq!(
            r.link.maintain(due.expect("已安排"), false).0,
            Change::Restored
        );
    }

    #[test]
    fn dropping_link_releases_live_and_pending_streams() {
        let r = Rig::new(true);
        let drops = Arc::clone(&r.drops);
        drop(r.link);
        assert_eq!(drops.load(Ordering::SeqCst), 1);

        let mut r = Rig::new(false);
        r.link.maintain(r.at(1), false);
        r.link = Link::disabled();
        let late = r.complete(true).expect_err("退出后结果无人接收");
        drop(late);
        assert_eq!(r.drops.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn launch_error_and_lost_thread_count_as_failures() {
        let senders = Senders::default();
        let shared = Rc::clone(&senders);
        let mut first = true;
        let launch: Launch<Fake> = Box::new(move || {
            if std::mem::take(&mut first) {
                return Err(OpenFailure::plain("无法创建线程"));
            }
            let (tx, rx) = channel();
            shared.borrow_mut().push(tx);
            Ok(rx)
        });
        let t0 = Instant::now();
        let secs = |s| t0 + Duration::from_secs(s);
        let mut link = Link::new(Err(OpenFailure::plain("启动失败")), launch, t0);
        assert_eq!(link.maintain(secs(1), false).1, Some(secs(3)));
        link.maintain(secs(3), false);
        senders.borrow_mut().clear();
        assert_eq!(link.maintain(secs(3), false).1, Some(secs(7)));
    }

    #[test]
    fn disabled_link_never_schedules() {
        let mut link = Link::<Fake>::disabled();
        link.request_retry();
        let t = Instant::now();
        assert_eq!(link.maintain(t, true), (Change::None, None));
    }
}
