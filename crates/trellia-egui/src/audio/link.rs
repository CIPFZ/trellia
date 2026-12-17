//! 输出流的失效检测、有限退避重建与单一在途打开（ADR-028、ADR-039）。
//!
//! 只在主线程按调用方给出的时刻推进，不读系统时钟，便于无设备测试。

use std::time::{Duration, Instant};

use super::attempt::{Finish, OPEN_TIMEOUT, Pending};
use super::output::{OpenFailure, StreamSignal};

/// 首次失败后各次追加尝试的等待秒数。用尽后停止定时唤醒。
const BACKOFF_SECS: [u64; 6] = [1, 2, 4, 8, 16, 30];
/// 两次打开尝试开始时刻的最小间隔，限制焦点抖动和显式重试。
const MIN_GAP: Duration = Duration::from_secs(1);
/// 持续健康满该时长后失效，才视为新的设备事件并恢复完整重试预算。
const STABLE: Duration = Duration::from_secs(10);

/// 可被监视的已打开输出流。
pub(super) trait LiveStream: Send + 'static {
    fn signal(&self) -> &StreamSignal;
    fn describe(&self) -> String;
}

/// 派发即占用链路，返回结果接收端与独立完成凭据。
pub(super) type Launch<T> = Box<dyn FnMut(Instant) -> Result<Pending<T>, OpenFailure>>;

/// 一次维护带来的播放状态变化。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Change {
    None,
    /// 旧流已失效并释放，调用方停止其上的全部播放器。
    Lost,
    /// 新流就绪，调用方按最新意图恢复播放。
    Restored,
}

pub(super) struct Link<T> {
    live: Option<T>,
    live_since: Option<Instant>,
    pending: Option<Pending<T>>,
    next_try: Option<Instant>,
    retries_left: usize,
    // 实际起点加最小间隔。尚无起点时使用派发或异常确认时间。
    earliest: Option<Instant>,
    retry_requested: bool,
    last_failure: Option<OpenFailure>,
    launch: Option<Launch<T>>,
}

impl<T: LiveStream> Link<T> {
    /// 以启动时同步打开的结果开始。失败时按退避表安排第一次追加尝试。
    pub fn new(
        initial: Result<T, OpenFailure>,
        launch: Launch<T>,
        start: Instant,
        returned: Instant,
    ) -> Self {
        let mut link = Self::idle(Some(launch));
        link.earliest = Some(start + MIN_GAP);
        link.retries_left = BACKOFF_SECS.len();
        if let Err(failure) = link.adopt(initial, returned) {
            log::error!("音频设备初始化失败，降级为静默后端: {failure}");
            link.last_failure = Some(failure);
            link.schedule_after_failure(returned);
        } else if let Some(live) = &link.live {
            log::info!("音频输出已打开（{}）", live.describe());
        }
        link
    }

    fn adopt(&mut self, result: Result<T, OpenFailure>, at: Instant) -> Result<(), OpenFailure> {
        let live = result?;
        if !live.signal().activate() {
            live.signal().deactivate();
            return Err(OpenFailure::plain("音频输出在采纳前已失效"));
        }
        self.live = Some(live);
        self.live_since = Some(at);
        self.last_failure = None;
        Ok(())
    }

    pub fn needs_maintenance(&self) -> bool {
        self.pending
            .as_ref()
            .is_some_and(|p| p.done.get().is_some())
            || self
                .live
                .as_ref()
                .is_some_and(|l| l.signal().broken().is_some())
    }

    pub fn close(&mut self) {
        if let Some(live) = self.live.take() {
            live.signal().deactivate();
        }
        *self = Self::idle(None);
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
            earliest: None,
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
        // 提示按入口状态消费，不能在同一遍失效或收尾后重新生效。
        if (std::mem::take(&mut self.retry_requested) || resumed)
            && self.live.is_none()
            && self.pending.is_none()
            && self.launch.is_some()
        {
            self.start_round(now);
        }
        let mut change = Change::None;
        if let Some(live) = &self.live
            && let Some(kind) = live.signal().broken()
        {
            live.signal().deactivate();
            log::warn!("音频输出流失效（{kind:?}），已停止当前播放并准备重建");
            self.live = None;
            change = Change::Lost;
            if self
                .live_since
                .take()
                .is_some_and(|t| now.saturating_duration_since(t) >= STABLE)
            {
                self.start_round(now);
            } else {
                self.schedule_after_failure(now);
            }
        }
        if let Some(mut pending) = self.pending.take() {
            let deadline = pending.dispatched + OPEN_TIMEOUT;
            // 先看完成凭据。未观察到完成时，期限一到就永久撤销结果资格。
            if let Some(&finish) = pending.done.get() {
                change = self.settle(pending, finish, now);
            } else {
                if pending.result.is_some() && now >= deadline {
                    pending.result = None;
                    self.timeout(pending.dispatched, now, "等待打开任务收尾");
                }
                let due = if pending.result.is_some() {
                    Some(deadline)
                } else {
                    self.next_try.filter(|&t| t > now)
                };
                self.pending = Some(pending);
                return (change, due);
            }
        }
        if let Some(due) = self.next_try {
            let due = self.earliest.map_or(due, |t| due.max(t));
            if now < due {
                return (change, Some(due));
            }
            self.next_try = None;
            // 未能创建线程或没有进入调用时仍限制派发频率。
            self.earliest = Some(now + MIN_GAP);
            if let Some(launch) = &mut self.launch {
                match launch(now) {
                    Ok(pending) => {
                        self.pending = Some(pending);
                        return (change, Some(now + OPEN_TIMEOUT));
                    }
                    Err(failure) => self.failed(failure, now),
                }
            }
        }
        (change, self.next_try)
    }

    fn settle(&mut self, pending: Pending<T>, finish: Finish, now: Instant) -> Change {
        let deadline = pending.dispatched + OPEN_TIMEOUT;
        let (start, timed_out) = match finish {
            Finish::Returned { start, end, .. } => (start, end >= deadline),
            Finish::Aborted(start) => (start.unwrap_or(now), now >= deadline),
            Finish::Skipped => (pending.dispatched, true),
        };
        self.earliest = Some(start + MIN_GAP);
        if pending.result.is_none() || timed_out {
            if pending.result.is_some() {
                self.timeout(pending.dispatched, now, "完成时已过期");
            }
            let outcome = match finish {
                Finish::Skipped => "未进入调用",
                Finish::Aborted(_) => "异常退出",
                Finish::Returned { success: true, .. } => "已丢弃迟到流",
                Finish::Returned { success: false, .. } => "迟到失败",
            };
            log::info!("音频后台打开收尾：{outcome}");
            return Change::None;
        }
        let result = pending
            .result
            .and_then(|inbox| inbox.rx.try_recv().ok())
            .unwrap_or_else(|| Err(OpenFailure::plain("打开线程意外退出")));
        match self.adopt(result, now) {
            Ok(()) => {
                if let Some(live) = &self.live {
                    log::info!("音频输出已恢复（{}）", live.describe());
                }
                Change::Restored
            }
            Err(failure) => {
                self.failed(failure, now);
                Change::None
            }
        }
    }

    fn timeout(&mut self, dispatched: Instant, now: Instant, reason: &str) {
        log::warn!(
            "后台打开默认输出超时，第 {} 次，耗时 {:?}，剩余追加预算 {}，{reason}",
            BACKOFF_SECS.len() + 1 - self.retries_left,
            now.saturating_duration_since(dispatched),
            self.retries_left
        );
        self.schedule_after_failure(now);
    }

    fn start_round(&mut self, now: Instant) {
        self.retries_left = BACKOFF_SECS.len();
        self.next_try = Some(now);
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
    use super::super::{attempt::Worker, output::Waker};
    use super::*;
    use rodio::{CpalError, CpalErrorKind};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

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

    type Senders = Rc<RefCell<Vec<(Worker<Fake>, Instant)>>>;

    struct Rig {
        link: Link<Fake>,
        senders: Senders,
        total: Rc<RefCell<usize>>,
        drops: Arc<AtomicUsize>,
        t0: Instant,
    }

    impl Rig {
        fn new(initial_ok: bool) -> Self {
            Self::timed(initial_ok, Duration::ZERO, true)
        }

        fn timed(initial_ok: bool, elapsed: Duration, immediate: bool) -> Self {
            let senders = Senders::default();
            let drops = Arc::new(AtomicUsize::new(0));
            let total = Rc::new(RefCell::new(0));
            let (shared, count) = (Rc::clone(&senders), Rc::clone(&total));
            let launch: Launch<Fake> = Box::new(move |now| {
                let (rx, mut tx) = Pending::new(now);
                if immediate {
                    assert!(tx.enter(now));
                }
                shared.borrow_mut().push((tx, now));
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
                link: Link::new(initial, launch, t0, t0 + elapsed),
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
            let (mut tx, at) = self.senders.borrow_mut().pop().expect("没有在途尝试");
            let result = if ok {
                Ok(fake(&self.drops))
            } else {
                Err(OpenFailure::plain("仍然失败"))
            };
            let sent = tx.send(result, at);
            drop(tx);
            sent.map_err(|e| e.0)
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
        assert_eq!(now, 61);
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
        let (mut stale, _) = r.senders.borrow_mut().remove(0);
        let (_, due) = r.link.maintain(r.at(1) + OPEN_TIMEOUT, false);
        assert!(r.link.live().is_none());
        assert_eq!(due, Some(r.at(1) + OPEN_TIMEOUT + Duration::from_secs(2)));
        // 超时尝试迟到的结果无法送达，替身随发送失败释放
        let late = stale
            .send(Ok(fake(&r.drops)), r.at(12))
            .expect_err("接收端已放弃");
        drop(late);
        drop(stale);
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
        let launch: Launch<Fake> = Box::new(move |now| {
            if std::mem::take(&mut first) {
                return Err(OpenFailure::plain("无法创建线程"));
            }
            let (rx, mut tx) = Pending::new(now);
            assert!(tx.enter(now));
            shared.borrow_mut().push((tx, now));
            Ok(rx)
        });
        let t0 = Instant::now();
        let secs = |s| t0 + Duration::from_secs(s);
        let mut link = Link::new(Err(OpenFailure::plain("启动失败")), launch, t0, t0);
        assert_eq!(link.maintain(secs(1), false).1, Some(secs(3)));
        link.maintain(secs(3), false);
        senders.borrow_mut().clear();
        assert_eq!(link.maintain(secs(3), false).1, Some(secs(7)));
    }

    #[test]
    fn failed_spawn_still_limits_explicit_retries() {
        let start = Instant::now();
        let mut link = Link::<Fake>::new(
            Err(OpenFailure::plain("启动失败")),
            Box::new(|_| Err(OpenFailure::plain("不能启动线程"))),
            start,
            start,
        );
        let at = start + MIN_GAP;
        assert_eq!(link.maintain(at, false).1, Some(at + 2 * MIN_GAP));
        link.request_retry();
        assert_eq!(link.maintain(at, true).1, Some(at + MIN_GAP));
        assert_eq!(
            link.maintain(at + Duration::from_millis(999), false).1,
            Some(at + MIN_GAP)
        );
        assert_eq!(link.maintain(at + MIN_GAP, false).1, Some(at + 2 * MIN_GAP));
    }

    #[test]
    fn disabled_link_never_schedules() {
        let mut link = Link::<Fake>::disabled();
        link.request_retry();
        let t = Instant::now();
        assert_eq!(link.maintain(t, true), (Change::None, None));
    }

    #[test]
    fn adr039_startup_gap() {
        let mut counts = Vec::new();
        for hint in ["explicit", "focus", "visible"] {
            for ms in [0, 999, 1000] {
                let mut r = Rig::new(false);
                let mut wake = crate::AudioWake::default();
                let mut raw = egui::RawInput::default();
                match hint {
                    "explicit" => r.link.request_retry(),
                    "focus" => raw.focused = false,
                    _ => {
                        raw.viewports
                            .get_mut(&egui::ViewportId::ROOT)
                            .unwrap()
                            .minimized = Some(true)
                    }
                }
                wake.observe(&raw);
                wake.observe(&egui::RawInput::default());
                assert_eq!(wake.resumed, hint != "explicit");
                r.link
                    .maintain(r.t0 + Duration::from_millis(ms), wake.resumed);
                counts.push(r.launches());
                println!("{hint} {ms}ms launches={}", r.launches());
            }
        }
        assert_eq!(counts, [0, 0, 1].repeat(3));
    }

    #[test]
    fn startup_return_sets_backoff_and_stability_but_not_gap() {
        for (elapsed, hinted) in [(200, 1000), (1500, 1500)] {
            for hint in [false, true] {
                let mut r = Rig::timed(false, Duration::from_millis(elapsed), true);
                let returned = r.t0 + Duration::from_millis(elapsed);
                let due = r.t0 + Duration::from_millis(if hint { hinted } else { elapsed + 1000 });
                assert_eq!(r.link.next_try, Some(returned + MIN_GAP));
                if hint {
                    r.link.request_retry();
                }
                let wake = r.link.maintain(returned, false).1;
                println!(
                    "elapsed={elapsed} hint={hint} launches={} due={:?}",
                    r.launches(),
                    due - r.t0
                );
                if returned < due {
                    assert_eq!(wake, Some(due));
                    r.link.maintain(due - Duration::from_millis(1), false);
                    assert_eq!(r.launches(), 0);
                    r.link.maintain(due, false);
                }
                assert_eq!(r.launches(), 1);
                assert_eq!(r.senders.borrow()[0].1, due);
            }
        }
        for lifetime in [9, 10] {
            let mut r = Rig::timed(true, Duration::from_secs(15), true);
            r.break_live(CpalErrorKind::StreamInvalidated);
            r.link.request_retry();
            let lost = r.at(15 + lifetime);
            let (change, due) = r.link.maintain(lost, true);
            assert_eq!(change, Change::Lost);
            assert_eq!(r.launches(), usize::from(lifetime == 10));
            assert_eq!(
                due,
                Some(
                    lost + if lifetime == 10 {
                        OPEN_TIMEOUT
                    } else {
                        MIN_GAP
                    }
                )
            );
        }
    }

    #[test]
    fn delayed_entry_limits_next_hint_and_failure_starts_at_confirmation() {
        let mut r = Rig::timed(false, Duration::ZERO, false);
        assert_eq!(r.link.maintain(r.at(1), false).1, Some(r.at(11)));
        let (mut worker, _) = r.senders.borrow_mut().pop().unwrap();
        assert!(worker.enter(r.at(4)));
        worker
            .send(Err(OpenFailure::plain("失败")), r.at(4))
            .unwrap();
        drop(worker);
        let confirmed = r.at(4) + Duration::from_millis(200);
        assert_eq!(
            r.link.maintain(confirmed, true).1,
            Some(confirmed + Duration::from_secs(2))
        );
        r.link.request_retry();
        assert_eq!(r.link.maintain(confirmed, true).1, Some(r.at(5)));
        assert_eq!(r.launches(), 1);
        r.link.maintain(r.at(5), false);
        assert_eq!(r.launches(), 2);
    }

    #[test]
    fn deadline_uses_return_and_stability_uses_adoption() {
        for end in [10999, 11000, 11001] {
            for lifetime in [9, 10] {
                let mut r = Rig::new(false);
                r.link.maintain(r.at(1), false);
                let (mut worker, _) = r.senders.borrow_mut().pop().unwrap();
                worker
                    .send(Ok(fake(&r.drops)), r.t0 + Duration::from_millis(end))
                    .unwrap();
                drop(worker);
                let change = r.link.maintain(r.at(20), false);
                if end >= 11000 {
                    assert_eq!(change, (Change::None, Some(r.at(22))));
                    assert_eq!(r.drops.load(Ordering::SeqCst), 1);
                    assert!(r.link.live().is_none());
                } else {
                    assert_eq!(change, (Change::Restored, None));
                    r.break_live(CpalErrorKind::DeviceNotAvailable);
                    let lost = r.at(20 + lifetime);
                    assert_eq!(
                        r.link.maintain(lost, true),
                        (
                            Change::Lost,
                            Some(lost + Duration::from_secs(if lifetime == 9 { 2 } else { 10 }))
                        )
                    );
                    assert_eq!(r.launches(), if lifetime == 9 { 1 } else { 2 });
                }
            }
        }
    }

    #[test]
    fn queued_success_without_completion_is_revoked_and_released() {
        let mut r = Rig::new(false);
        r.link.maintain(r.at(1), false);
        let (mut worker, _) = r.senders.borrow_mut().pop().unwrap();
        worker.send(Ok(fake(&r.drops)), r.at(10)).unwrap();
        assert!(!r.link.needs_maintenance());
        assert_eq!(
            r.link.maintain(r.at(10), false),
            (Change::None, Some(r.at(11)))
        );
        assert_eq!(
            r.link.maintain(r.at(11), false),
            (Change::None, Some(r.at(13)))
        );
        assert_eq!(r.drops.load(Ordering::SeqCst), 1);
        drop(worker);
        assert!(r.link.needs_maintenance());
        assert_eq!(
            r.link.maintain(r.at(12), true),
            (Change::None, Some(r.at(13)))
        );
        assert!(!r.link.needs_maintenance());
        assert_eq!(r.drops.load(Ordering::SeqCst), 1);
        assert!(r.link.live().is_none());
    }

    #[test]
    fn final_timeout_waits_without_budget_and_reactivates_only_when_idle() {
        let mut r = Rig::new(false);
        for s in [1, 3, 7, 15, 31, 61] {
            r.link.maintain(r.at(s), false);
            assert_eq!(r.senders.borrow()[0].1, r.at(s));
            if s < 61 {
                r.complete(false).unwrap();
                r.link.maintain(r.at(s), false);
            }
        }
        for s in 71..=131 {
            r.link.request_retry();
            assert_eq!(r.link.maintain(r.at(s), true), (Change::None, None));
        }
        assert!(r.complete(false).is_err());
        assert_eq!(r.link.maintain(r.at(132), true), (Change::None, None));
        assert_eq!(r.link.maintain(r.at(192), false), (Change::None, None));
        assert_eq!(r.launches(), 6);
        r.link.maintain(r.at(192), true);
        assert_eq!(r.launches(), 7);
    }

    #[test]
    fn adr039_unfinished_opens() {
        use std::sync::mpsc::sync_channel;
        for end in [12, 13, 16, 3600] {
            let mut r = Rig::timed(false, Duration::ZERO, false);
            let active = Arc::new(AtomicUsize::new(0));
            let entries = Arc::new(AtomicUsize::new(0));
            let exits = Arc::new(AtomicUsize::new(0));
            let call = {
                let (active, entries, exits, drops) = (
                    active.clone(),
                    entries.clone(),
                    exits.clone(),
                    r.drops.clone(),
                );
                move |wait: &dyn Fn()| {
                    assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0, "打开重叠");
                    entries.fetch_add(1, Ordering::SeqCst);
                    wait();
                    exits.fetch_add(1, Ordering::SeqCst);
                    assert_eq!(active.fetch_sub(1, Ordering::SeqCst), 1);
                    Ok(fake(&drops))
                }
            };
            let (entered, started) = sync_channel(0);
            let (release, gate) = sync_channel(0);
            let (wake, calls) = window_waker();
            let start = r.at(1);
            let returned = r.at(end);
            r.link.maintain(start, false);
            let (mut worker, _) = r.senders.borrow_mut().pop().unwrap();
            worker.wake = Arc::downgrade(&wake);
            let blocked = call.clone();
            let thread = std::thread::spawn(move || {
                let mut times = [start, returned].into_iter();
                worker.run(
                    || times.next().unwrap(),
                    || {
                        blocked(&|| {
                            entered.send(()).unwrap();
                            gate.recv().unwrap();
                        })
                    },
                );
            });
            started.recv().unwrap();
            let mut rows = Vec::new();
            for s in 1..=end {
                if s > 1 {
                    r.link.request_retry();
                }
                let (_, due) = r.link.maintain(r.at(s), true);
                assert_eq!(
                    due,
                    match s {
                        1..=10 => Some(r.at(11)),
                        11..=12 => Some(r.at(13)),
                        _ => None,
                    }
                );
                let eligible =
                    usize::from(r.link.pending.as_ref().is_some_and(|p| p.result.is_some()));
                let row = (s, r.launches(), active.load(Ordering::SeqCst), eligible);
                assert_eq!(row, (s, 1, 1, usize::from(s < 11)));
                if [1, 10, 11, 13].contains(&s) {
                    rows.push(row);
                }
            }
            assert_eq!(Arc::strong_count(&wake), 1);
            release.send(()).unwrap();
            thread.join().unwrap();
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            assert_eq!(r.drops.load(Ordering::SeqCst), 1);
            assert!(r.link.needs_maintenance());
            let next = end.max(13);
            if end < 13 {
                assert_eq!(
                    r.link.maintain(returned, true),
                    (Change::None, Some(r.at(13)))
                );
            }
            let at = r.at(next);
            assert_eq!(
                r.link.maintain(at, false),
                (Change::None, Some(at + OPEN_TIMEOUT))
            );
            assert_eq!(r.launches(), 2);
            let (worker, dispatched) = r.senders.borrow_mut().pop().unwrap();
            assert_eq!(dispatched, at);
            worker.run(|| at, || call(&|| {}));
            assert_eq!(r.link.maintain(at, false), (Change::Restored, None));
            assert_eq!(r.link.maintain(at, false), (Change::None, None));
            assert_eq!(r.drops.load(Ordering::SeqCst), 1);
            assert_eq!(
                (entries.load(Ordering::SeqCst), exits.load(Ordering::SeqCst)),
                (2, 2)
            );
            println!(
                "(s, dispatch, open, eligible) {rows:?} end={end} next={next} entries=2 exits=2 peak=1 drops=1"
            );
        }
    }

    fn window_waker() -> (Arc<Waker>, Arc<AtomicUsize>) {
        let ctx = egui::Context::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let log = calls.clone();
        ctx.set_request_repaint_callback(move |_| {
            log.fetch_add(1, Ordering::SeqCst);
        });
        let wake = Arc::new(Waker::default());
        wake.attach(ctx);
        (wake, calls)
    }
    #[test]
    fn skipped_or_panicking_worker_completes_once() {
        for closed in [false, true] {
            let mut r = Rig::timed(false, Duration::ZERO, false);
            r.link.maintain(r.at(1), false);
            let (worker, _) = r.senders.borrow_mut().pop().unwrap();
            let done = r.link.pending.as_ref().unwrap().done.clone();
            if closed {
                r.link.close();
            }
            worker.run(
                || r.at(if closed { 2 } else { 11 }),
                || panic!("已失去打开资格"),
            );
            assert!(matches!(done.get(), Some(Finish::Skipped)));
            let due = if closed { None } else { Some(r.at(13)) };
            assert_eq!(r.link.maintain(r.at(11), true), (Change::None, due));
        }
        for entered in [false, true] {
            let mut r = Rig::timed(false, Duration::ZERO, false);
            let (wake, calls) = window_waker();
            r.link.maintain(r.at(1), false);
            let (mut worker, _) = r.senders.borrow_mut().pop().unwrap();
            worker.wake = Arc::downgrade(&wake);
            let start = r.at(2);
            let thread = std::thread::spawn(move || {
                worker.run(
                    || {
                        assert!(entered, "模拟进入前展开");
                        start
                    },
                    || panic!("模拟打开时展开"),
                )
            });
            assert!(thread.join().is_err());
            assert_eq!(calls.load(Ordering::SeqCst), 1);
            assert!(r.link.needs_maintenance());
            assert_eq!(
                r.link.maintain(r.at(4), true),
                (Change::None, Some(r.at(6)))
            );
            let next = if entered { 4 } else { 5 };
            r.link.maintain(r.at(4), true);
            r.link.maintain(r.at(next), false);
            assert_eq!(r.senders.borrow()[0].1, r.at(next));
        }
    }

    #[test]
    fn closing_does_not_wait_or_forward_old_completion() {
        use std::sync::mpsc::sync_channel;
        let mut r = Rig::timed(false, Duration::ZERO, false);
        let (wake, old_calls) = window_waker();
        let (entered, started) = sync_channel(0);
        let (release, gate) = sync_channel(0);
        let at = r.at(1);
        r.link.maintain(at, false);
        let (mut worker, _) = r.senders.borrow_mut().pop().unwrap();
        worker.wake = Arc::downgrade(&wake);
        let drops = r.drops.clone();
        let thread = std::thread::spawn(move || {
            worker.run(
                || at,
                || {
                    entered.send(()).unwrap();
                    gate.recv().unwrap();
                    Ok(fake(&drops))
                },
            )
        });
        started.recv().unwrap();
        wake.close();
        r.link.close();
        r.link.request_retry();
        assert_eq!(r.link.maintain(r.at(20), true), (Change::None, None));
        let (new_wake, new_calls) = window_waker();
        let fresh = Rig::new(true);
        release.send(()).unwrap();
        thread.join().unwrap();
        assert_eq!(r.drops.load(Ordering::SeqCst), 1);
        assert_eq!(old_calls.load(Ordering::SeqCst), 0);
        assert_eq!(new_calls.load(Ordering::SeqCst), 0);
        assert!(fresh.link.live().is_some());
        assert_eq!(r.launches(), 1);
        new_wake.wake();
        assert_eq!(new_calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_adopted_live_signal_can_wake_or_consume_budget() {
        let mut r = Rig::new(false);
        let (wake, calls) = window_waker();
        let lost = CpalError::new(CpalErrorKind::StreamInvalidated);
        let candidate = || Fake {
            signal: Arc::new(StreamSignal::new(Arc::downgrade(&wake))),
            drops: r.drops.clone(),
        };
        r.link.maintain(r.at(1), false);
        let broken = candidate();
        broken.signal.report(&lost);
        let (mut worker, at) = r.senders.borrow_mut().pop().unwrap();
        worker.send(Ok(broken), at).unwrap();
        drop(worker);
        assert_eq!(r.link.maintain(at, true), (Change::None, Some(r.at(3))));
        assert_eq!(r.drops.load(Ordering::SeqCst), 1);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
        r.link.maintain(r.at(3), false);
        let live = candidate();
        let old = live.signal.clone();
        let (mut worker, at) = r.senders.borrow_mut().pop().unwrap();
        worker.send(Ok(live), at).unwrap();
        drop(worker);
        assert_eq!(r.link.maintain(at, false), (Change::Restored, None));
        assert_eq!(Arc::strong_count(&wake), 1);
        old.report(&lost);
        old.report(&lost);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(r.link.needs_maintenance());
        assert_eq!(
            r.link.maintain(r.at(4), true),
            (Change::Lost, Some(r.at(8)))
        );
        r.link.maintain(r.at(8), false);
        r.complete(true).unwrap();
        assert_eq!(r.link.maintain(r.at(8), false), (Change::Restored, None));
        old.report(&lost);
        assert_eq!(r.link.maintain(r.at(9), false), (Change::None, None));
        assert_eq!(r.launches(), 3);
    }
    #[test]
    fn frozen_completion_survives_three_passes_until_next_maintenance() {
        use crate::{EguiApp, RepaintPolicy};
        use std::sync::Mutex;
        use trellia_assets::Assets;
        use trellia_audio::{AudioBackend, AudioClip, AudioPlugin, AudioQueue, AudioRequest};
        use trellia_core::{App, SimulationControl, Vec2};

        struct Backend {
            rig: Rig,
            handled: usize,
            maintained: usize,
        }
        impl AudioBackend for Backend {
            fn handle(&mut self, req: AudioRequest, _: &Assets<AudioClip>) {
                assert!(matches!(req, AudioRequest::StopMusic));
                self.handled += 1;
            }
            fn maintain(&mut self, _: Instant, resumed: bool) -> Option<Instant> {
                self.maintained += 1;
                self.rig.link.maintain(self.rig.at(13), resumed).1
            }
        }
        let ctx = egui::Context::default();
        ctx.add_plugin(trellia_scene::EguiInput::default());
        ctx.options_mut(|o| o.max_passes = 3.try_into().unwrap());
        let wake = Arc::new(Waker::default());
        wake.attach(ctx.clone());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let log = calls.clone();
        ctx.set_request_repaint_callback(move |info| {
            if info.viewport_id == egui::ViewportId::ROOT && info.delay.is_zero() {
                log.lock().unwrap().push(info.current_cumulative_pass_nr);
            }
        });
        let mut app = App::new();
        app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280., 720.)))
            .add_plugin(AudioPlugin)
            .insert_resource(RepaintPolicy::WhenFrozen);
        app.world_mut()
            .resources
            .expect_mut::<SimulationControl>()
            .set_debug_paused(true);
        let mut rig = Rig::new(false);
        rig.link.maintain(rig.at(1), false);
        let (mut worker, _) = rig.senders.borrow_mut().pop().unwrap();
        worker.wake = Arc::downgrade(&wake);
        rig.link.maintain(rig.at(11), false);
        let mut win = EguiApp::with_audio(
            app,
            String::new(),
            Backend {
                rig,
                handled: 0,
                maintained: 0,
            },
        );
        win.audio_pending = |b| b.rig.link.needs_maintenance();
        let frame = eframe::Frame::_new_kittest();
        for _ in 0..3 {
            ctx.run_ui(Default::default(), |ui| {
                win.ui_at(ui, &frame, win.audio.rig.at(13))
            })
            .textures_delta
            .clear();
        }
        assert!(win.audio_wake.due.is_none());
        win.audio.maintained = 0;
        win.app
            .world_mut()
            .resources
            .expect_mut::<AudioQueue>()
            .stop_music();
        calls.lock().unwrap().clear();
        let mut task = Some(worker);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            win.ui_at(ui, &frame, win.audio.rig.at(13));
            if ctx.current_pass_index() == 0 {
                assert_eq!((win.audio.handled, win.audio.maintained), (1, 1));
                let mut worker = task.take().unwrap();
                assert!(
                    worker
                        .send(Err(OpenFailure::plain("迟到")), win.audio.rig.at(13))
                        .is_err()
                );
                drop(worker);
                assert_eq!(calls.lock().unwrap().len(), 1);
            }
            if ctx.current_pass_index() < 2 {
                ctx.request_discard("完成后重排");
            }
        });
        out.textures_delta.clear();
        assert_eq!(out.platform_output.num_completed_passes, 3);
        assert_eq!((win.audio.handled, win.audio.maintained), (1, 1));
        assert!(win.audio.rig.link.needs_maintenance());
        let n = ctx.cumulative_pass_nr_for(egui::ViewportId::ROOT);
        assert!(calls.lock().unwrap().iter().any(|&p| p + 1 == n || p == n));
        ctx.run_ui(Default::default(), |ui| {
            win.ui_at(ui, &frame, win.audio.rig.at(13))
        })
        .textures_delta
        .clear();
        assert_eq!((win.audio.handled, win.audio.maintained), (1, 2));
        assert!(!win.audio.rig.link.needs_maintenance());
        assert_eq!(win.audio.rig.launches(), 2);
        assert_eq!(win.audio_wake.due, Some(win.audio.rig.at(23)));
    }
}
