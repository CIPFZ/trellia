//! 阅读状态与阅读时钟（K3，ADR-031 第 6～8 条）。不引用 egui、字体或窗口。
//!
//! 时间一律是宿主给出的单调时间戳。逐字进度按整数纳秒计算，不同帧率在同一时刻结果相同。

use std::sync::Arc;
use std::time::Duration;

use super::layout::Layout;

/// 应用交付的一句对白。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Line {
    /// 稳定的对白标识。
    pub id: &'static str,
    /// 等待点访问代次，每次抵达新等待点递增。
    pub visit: u64,
    /// 说话人，`None` 为旁白。
    pub speaker: Option<&'static str>,
    /// 已展开的正文。
    pub text: String,
    /// 读完后应用会交付选项。自动阅读不越过这一步。
    pub leads_to_choice: bool,
}

/// 一个选项。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    /// 稳定的选项标识。
    pub id: &'static str,
    /// 显示文字。
    pub label: &'static str,
}

/// 应用交付的选择点。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Choices {
    /// 选择点标识。
    pub id: &'static str,
    /// 访问代次。
    pub visit: u64,
    /// 当前可选项，按作者顺序。
    pub options: Vec<Choice>,
}

/// 应用向阅读控件交付的内容。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Delivery {
    /// 新对白。
    Line(Line),
    /// 选项（正文保留上一句）。
    Choices(Choices),
    /// 拒绝了代次为 `visit` 的选择，恢复原选项。
    Rejected {
        /// 被拒绝意图所属的代次。
        visit: u64,
    },
    /// 对话结束。
    Ended {
        /// 结局标识。
        ending: &'static str,
    },
}

/// 意图种类。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum IntentKind {
    /// 末页读完，请求下一等待点。
    Advance,
    /// 选择某个选项。
    Choose(&'static str),
}

/// 控件提交给应用的意图，带所属等待点与动作序号。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Intent {
    /// 等待点标识（对白或选择点）。
    pub point: &'static str,
    /// 访问代次。
    pub visit: u64,
    /// 本控件内单调递增的动作序号。
    pub seq: u64,
    /// 种类。
    pub kind: IntentKind,
}

/// 阅读阶段（K3 状态图）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// 尚无内容。
    Idle,
    /// 本页逐字显示。
    Reveal,
    /// 本页已显示。
    Full,
    /// 等待读者选择。
    Choice,
    /// 等待应用交付。
    Pending,
    /// 对话结束。
    Ended,
}

/// 可暂停的单调阅读时钟。每次推进只累加相邻时间戳之差，暂停与重设基准不计入。
#[derive(Clone, Debug, Default)]
pub(crate) struct Clock {
    elapsed: Duration,
    last: Option<Duration>,
    paused: bool,
}

impl Clock {
    /// 推进到 `now`。暂停中或首次调用只记录基准。
    pub fn advance_to(&mut self, now: Duration) {
        if !self.paused
            && let Some(last) = self.last
        {
            self.elapsed += now.saturating_sub(last);
        }
        self.last = Some(now);
    }

    /// 以 `now` 为新基准，不累加此前的间隔（返回历史、隐藏恢复）。
    pub fn rebase(&mut self, now: Duration) {
        self.paused = false;
        self.last = Some(now);
    }

    /// 暂停（历史打开）。
    pub fn pause(&mut self) {
        self.paused = true;
    }

    /// 已累计的阅读时间。
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }

    /// 是否暂停。
    pub fn paused(&self) -> bool {
        self.paused
    }
}

/// 阅读偏好。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Prefs {
    /// 每秒字素数，至少 1。
    pub cps: u32,
    /// 即时显示整页。
    pub instant: bool,
    /// 自动阅读。
    pub auto: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            cps: 20,
            instant: false,
            auto: false,
        }
    }
}

/// 统计，用于回放核对动作次数。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ReaderCounts {
    /// 补全本页。
    pub completes: u32,
    /// 翻页。
    pub page_turns: u32,
    /// 提交推进意图。
    pub advances: u32,
    /// 提交选择意图。
    pub choices: u32,
    /// 自动阅读触发。
    pub autos: u32,
    /// 被忽略的确认（等待应用、结束、历史打开）。
    pub ignored: u32,
    /// 拒绝后恢复。
    pub restored: u32,
}

/// UC-83 的完整展示内容。由宿主在投影时复制一次，控件只持有共享句柄。
#[cfg(feature = "story")]
#[derive(Clone, Debug)]
pub(super) struct StoryPage {
    pub visit: u64,
    pub speaker: Option<Arc<str>>,
    pub text: Option<Arc<str>>,
    pub choices: Vec<(Arc<str>, Arc<str>)>,
    pub ending: Option<String>,
    pub leads_to_choice: bool,
}

/// 记录上一次阅读位置，临时重排不会改变下一次重排的起点。
#[derive(Clone, Copy, Debug)]
struct Position {
    anchor: usize,
    after_turn: bool,
    phase: Phase,
}
/// 阅读状态。保存当前句、页、已显示字素、焦点和计时余量（K3“哪一层保存什么”）。
#[derive(Debug)]
pub(crate) struct Reader {
    position: Option<Position>,
    #[cfg(feature = "story")]
    story: Option<Arc<StoryPage>>,
    #[cfg(feature = "story")]
    pub(super) request: Option<trellia::story::Action>,
    #[cfg(feature = "story")]
    pending: bool,
    line: Option<Line>,
    choices: Option<Choices>,
    layout: Arc<Layout>,
    phase: Phase,
    page: usize,
    shown: u32,
    base_shown: u32,
    base_time: Duration,
    full_at: Duration,
    clock: Clock,
    prefs: Prefs,
    focus: usize,
    history: bool,
    seq: u64,
    ending: Option<&'static str>,
    intents: Vec<Intent>,
    /// 动作统计。
    pub counts: ReaderCounts,
}

const NANOS: u128 = 1_000_000_000;

impl Reader {
    /// 空阅读器。
    pub fn new(prefs: Prefs) -> Self {
        Self {
            position: None,
            #[cfg(feature = "story")]
            story: None,
            #[cfg(feature = "story")]
            request: None,
            #[cfg(feature = "story")]
            pending: false,
            line: None,
            choices: None,
            layout: Arc::default(),
            phase: Phase::Idle,
            page: 0,
            shown: 0,
            base_shown: 0,
            base_time: Duration::ZERO,
            full_at: Duration::ZERO,
            clock: Clock::default(),
            prefs: Prefs {
                cps: prefs.cps.max(1),
                ..prefs
            },
            focus: 0,
            history: false,
            seq: 0,
            ending: None,
            intents: Vec::new(),
            counts: ReaderCounts::default(),
        }
    }

    /// 当前阶段。
    pub fn phase(&self) -> Phase {
        #[cfg(feature = "story")]
        if self.pending {
            return Phase::Pending;
        }
        self.phase
    }
    /// 当前句。
    pub fn line(&self) -> Option<&Line> {
        self.line.as_ref()
    }
    /// 当前选项。
    pub fn choices(&self) -> Option<&Choices> {
        self.choices.as_ref()
    }
    pub(super) fn text(&self) -> Option<Arc<str>> {
        #[cfg(feature = "story")]
        if let Some(s) = &self.story {
            return s.text.clone();
        }
        self.line().map(|l| Arc::from(l.text.as_str()))
    }
    pub(super) fn speaker(&self) -> &str {
        #[cfg(feature = "story")]
        if let Some(s) = &self.story {
            return if s.text.is_some() {
                s.speaker.as_deref().unwrap_or("旁白")
            } else {
                ""
            };
        }
        self.line().map_or("", |l| l.speaker.unwrap_or("旁白"))
    }
    pub(super) fn choice_visit(&self) -> Option<u64> {
        #[cfg(feature = "story")]
        if let Some(s) = &self.story {
            return (!s.choices.is_empty()).then_some(s.visit);
        }
        self.choices().map(|c| c.visit)
    }
    pub(super) fn options(&self) -> Vec<(&str, &str)> {
        #[cfg(feature = "story")]
        if let Some(s) = &self.story {
            return s
                .choices
                .iter()
                .map(|(id, label)| (id.as_ref(), label.as_ref()))
                .collect();
        }
        self.choices().map_or_else(Vec::new, |c| {
            c.options.iter().map(|o| (o.id, o.label)).collect()
        })
    }

    #[cfg(feature = "story")]
    pub(super) fn show(&mut self, page: Arc<StoryPage>, layout: Arc<Layout>) {
        self.pending = false;
        self.request = None;
        self.position = None;
        self.history = false;
        self.layout = layout;
        self.focus = 0;
        self.story = Some(page.clone());
        self.page = 0;
        if page.ending.is_some() || !page.choices.is_empty() {
            self.prefs.auto = false;
            self.page = self.layout.pages.len().saturating_sub(1);
            self.shown = self.page_total();
            self.phase = if page.ending.is_some() {
                Phase::Ended
            } else {
                Phase::Choice
            };
        } else {
            self.start_page(0);
        }
    }
    #[cfg(feature = "story")]
    pub(super) fn wait(&mut self) {
        self.pending = true;
        self.clock.pause();
    }
    #[cfg(feature = "story")]
    pub(super) fn reject(&mut self) {
        self.pending = false;
        self.request = None;
        self.prefs.auto = false;
        self.counts.restored += 1;
    }
    #[cfg(feature = "story")]
    pub(super) fn pause(&mut self) {
        self.clock.pause();
    }
    /// 当前页下标。
    pub fn page(&self) -> usize {
        self.page
    }
    /// 本页已显示的字素数。
    pub fn shown(&self) -> u32 {
        self.shown
    }
    /// 当前排版。
    pub fn layout(&self) -> &Arc<Layout> {
        &self.layout
    }
    /// 选项焦点。
    pub fn focus(&self) -> usize {
        self.focus
    }
    /// 历史是否打开。
    pub fn history_open(&self) -> bool {
        self.history
    }
    /// 结局。
    pub fn ending(&self) -> Option<&str> {
        #[cfg(feature = "story")]
        if let Some(s) = &self.story {
            return s.ending.as_deref();
        }
        self.ending
    }
    /// 偏好。
    #[cfg(test)]
    pub fn prefs(&self) -> Prefs {
        self.prefs
    }
    /// 阅读时钟。
    pub fn clock(&self) -> &Clock {
        &self.clock
    }
    /// 已显示到的源字节终点（排版锚点）。
    pub fn anchor(&self) -> usize {
        self.layout.shown_end(self.page, self.shown)
    }
    /// 取走待交付的意图。
    pub fn take_intents(&mut self) -> Vec<Intent> {
        std::mem::take(&mut self.intents)
    }

    fn page_total(&self) -> u32 {
        self.layout.pages.get(self.page).map_or(0, |p| p.graphemes)
    }

    fn start_page(&mut self, shown: u32) {
        self.shown = shown;
        self.base_shown = shown;
        self.base_time = self.clock.elapsed();
        if self.prefs.instant || shown >= self.page_total() {
            self.set_full(self.clock.elapsed());
        } else {
            self.phase = Phase::Reveal;
        }
    }

    fn set_full(&mut self, at: Duration) {
        self.position = None;
        self.shown = self.page_total();
        self.phase = Phase::Full;
        self.full_at = at;
    }

    /// 应用交付内容。新对白废弃旧页、旧计时和旧选项。
    pub fn deliver(&mut self, delivery: Delivery, layout: impl FnOnce(&str) -> Arc<Layout>) {
        self.position = None;
        match delivery {
            Delivery::Line(line) => {
                self.layout = layout(&line.text);
                self.line = Some(line);
                self.choices = None;
                self.ending = None;
                self.page = 0;
                self.start_page(0);
            }
            Delivery::Choices(choices) => {
                self.choices = Some(choices);
                self.focus = 0;
                self.phase = Phase::Choice;
            }
            Delivery::Rejected { visit } => {
                if self.phase == Phase::Pending
                    && self.choices.as_ref().is_some_and(|c| c.visit == visit)
                {
                    self.phase = Phase::Choice;
                    self.counts.restored += 1;
                }
            }
            Delivery::Ended { ending } => {
                self.ending = Some(ending);
                self.phase = Phase::Ended;
            }
        }
    }

    /// 字号或宽度变化后换用新排版，以已显示的最后一个完整字素定位（K3）。
    pub fn relayout(&mut self, layout: Arc<Layout>) {
        let previous = self.position.unwrap_or_else(|| Position {
            anchor: self.anchor(),
            after_turn: self.phase == Phase::Reveal && self.shown == 0 && self.page > 0,
            phase: self.phase,
        });
        let anchor = previous.anchor;
        let was = previous.phase;
        self.layout = layout;
        let (mut page, mut shown) = self.layout.locate(anchor);
        if previous.after_turn
            && self
                .layout
                .pages
                .get(page + 1)
                .is_some_and(|p| p.source.start == anchor)
        {
            page += 1;
            shown = 0;
        }
        if matches!(was, Phase::Choice | Phase::Ended) {
            page = self.layout.pages.len().saturating_sub(1);
        }
        self.page = page;
        match was {
            Phase::Reveal | Phase::Full => {
                // 不重复计时：本页按已显示数继续，恰在页尾保持本页已显示。
                let full_at = self.full_at;
                self.start_page(shown);
                if was == Phase::Full && self.phase == Phase::Full {
                    self.full_at = full_at;
                }
            }
            _ => self.shown = self.page_total(),
        }
        self.position = Some(previous);
    }

    /// 确认（鼠标、回车、空格）。按处理前的状态决定行为。
    pub fn confirm(&mut self) {
        if self.history {
            self.counts.ignored += 1;
            return;
        }
        self.position = None;
        match self.phase() {
            Phase::Reveal => {
                self.set_full(self.clock.elapsed());
                self.counts.completes += 1;
            }
            Phase::Full => self.turn(),
            Phase::Choice => self.select(self.focus),
            Phase::Idle | Phase::Pending | Phase::Ended => self.counts.ignored += 1,
        }
    }

    fn turn(&mut self) {
        self.position = None;
        if self.page + 1 < self.layout.pages.len() {
            self.page += 1;
            self.start_page(0);
            self.counts.page_turns += 1;
            return;
        }
        #[cfg(feature = "story")]
        if self.story.is_some() {
            self.request = Some(trellia::story::Action::Advance);
            self.wait();
            self.counts.advances += 1;
            return;
        }
        if let Some(line) = &self.line {
            self.seq += 1;
            self.intents.push(Intent {
                point: line.id,
                visit: line.visit,
                seq: self.seq,
                kind: IntentKind::Advance,
            });
            self.phase = Phase::Pending;
            self.counts.advances += 1;
        }
    }

    /// 选择第 `index` 个选项。只在等待选择时有效。
    pub fn select(&mut self, index: usize) {
        if self.history || self.phase() != Phase::Choice {
            self.counts.ignored += 1;
            return;
        }
        #[cfg(feature = "story")]
        if let Some(page) = &self.story {
            if let Some((id, _)) = page.choices.get(index) {
                self.request = Some(trellia::story::Action::Choose(id.to_string()));
                self.focus = index;
                self.wait();
                self.counts.choices += 1;
            }
            return;
        }
        let Some(choices) = &self.choices else {
            return;
        };
        let Some(option) = choices.options.get(index) else {
            return;
        };
        self.seq += 1;
        self.intents.push(Intent {
            point: choices.id,
            visit: choices.visit,
            seq: self.seq,
            kind: IntentKind::Choose(option.id),
        });
        self.focus = index;
        self.phase = Phase::Pending;
        self.counts.choices += 1;
    }

    /// 移动选项焦点，循环。
    pub fn move_focus(&mut self, forward: bool) {
        let n = self.options().len();
        if self.phase() != Phase::Choice || n == 0 || self.history {
            return;
        }
        self.focus = if forward {
            (self.focus + 1) % n
        } else {
            (self.focus + n - 1) % n
        };
    }

    /// 打开历史：暂停逐字和自动计时。
    pub fn open_history(&mut self) {
        self.history = true;
        self.clock.pause();
    }

    /// 关闭历史：以 `now` 为新时间基准，保留进度与焦点。
    pub fn close_history(&mut self, now: Duration) {
        if self.history {
            self.history = false;
            self.clock.rebase(now);
        }
    }

    /// 宿主确认时钟中断（明确隐藏后恢复）：重设基准，不补算。
    pub fn interrupt(&mut self, now: Duration) {
        if !self.history {
            self.clock.rebase(now);
        }
    }

    /// 修改偏好。改速度时以当前可见数重设基准；开启即时显示立刻补全本页。
    pub fn set_prefs(&mut self, prefs: Prefs) {
        let prefs = Prefs {
            cps: prefs.cps.max(1),
            ..prefs
        };
        if prefs.cps != self.prefs.cps {
            self.base_shown = self.shown;
            self.base_time = self.clock.elapsed();
        }
        if prefs.auto && !self.prefs.auto && self.phase == Phase::Full {
            self.full_at = self.clock.elapsed();
        }
        self.prefs = prefs;
        if prefs.instant && self.phase == Phase::Reveal {
            self.set_full(self.clock.elapsed());
        }
    }

    fn shown_at(&self, t: Duration) -> u32 {
        let dt = t.saturating_sub(self.base_time).as_nanos();
        let n = dt * u128::from(self.prefs.cps) / NANOS;
        u32::try_from(n)
            .unwrap_or(u32::MAX)
            .saturating_add(self.base_shown)
    }

    fn time_of(&self, shown: u32) -> Duration {
        // 第 shown 个字素出现的最早时刻：ceil((shown - base) / cps)。
        let k = u128::from(shown.saturating_sub(self.base_shown));
        let cps = u128::from(self.prefs.cps);
        let ns = (k * NANOS).div_ceil(cps);
        self.base_time + Duration::from_nanos(u64::try_from(ns).unwrap_or(u64::MAX))
    }

    fn auto_delay(&self) -> Duration {
        Duration::from_millis(1000 + 50 * u64::from(self.page_total())).min(Duration::from_secs(5))
    }

    fn auto_allowed(&self) -> bool {
        let last = self.page + 1 >= self.layout.pages.len();
        #[cfg(feature = "story")]
        if let Some(s) = &self.story {
            return self.prefs.auto && !(last && s.leads_to_choice);
        }
        self.prefs.auto && !(last && self.line.as_ref().is_some_and(|l| l.leads_to_choice))
    }

    /// 只推进阅读时钟、不改变可见范围。宿主在应用交付前调用，使新对白从本帧起计时。
    pub fn sync(&mut self, now: Duration) {
        self.clock.advance_to(now);
    }

    /// 每个外帧首遍调用一次：推进时钟，更新可见范围，执行到期的自动阅读。
    pub fn tick(&mut self, now: Duration) {
        self.clock.advance_to(now);
        if self.history || self.clock.paused() {
            return;
        }
        let t = self.clock.elapsed();
        if self.phase == Phase::Reveal {
            let total = self.page_total();
            let shown = self.shown_at(t).min(total);
            if shown > self.shown {
                self.position = None;
            }
            self.shown = self.shown.max(shown);
            if self.shown >= total {
                let at = self.time_of(total);
                self.set_full(at);
            }
        }
        if self.phase == Phase::Full && self.auto_allowed() && t >= self.full_at + self.auto_delay()
        {
            self.counts.autos += 1;
            self.turn();
        }
    }

    /// 下一次需要刷新的阅读时刻（阅读时钟坐标）。静止等待时返回 `None`。
    pub fn next_deadline(&self) -> Option<Duration> {
        if self.history || self.clock.paused() {
            return None;
        }
        match self.phase {
            Phase::Reveal => Some(self.time_of(self.shown + 1)),
            Phase::Full if self.auto_allowed() => Some(self.full_at + self.auto_delay()),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::{Cells, layout};
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    fn line(text: &str, choice: bool) -> Delivery {
        Delivery::Line(Line {
            id: "S1",
            visit: 1,
            speaker: None,
            text: text.into(),
            leads_to_choice: choice,
        })
    }

    fn reader_with(text: &str, width: f32, height: f32) -> Reader {
        let mut r = Reader::new(Prefs::default());
        r.tick(Duration::ZERO);
        r.deliver(line(text, false), |t| {
            Arc::new(layout(t, width, height, &mut Cells))
        });
        r
    }

    const SIX: &str = "小狐e\u{301}👩\u{200D}🌾🇨🇳！";

    #[test]
    fn twenty_per_second_reveals_three_at_150ms_and_six_at_300ms() {
        let mut r = reader_with(SIX, 100.0, 10.0);
        r.tick(49 * MS);
        assert_eq!(r.shown(), 0);
        r.tick(50 * MS);
        assert_eq!(r.shown(), 1);
        r.tick(150 * MS);
        assert_eq!((r.shown(), r.anchor()), (3, 9));
        r.tick(300 * MS);
        assert_eq!((r.shown(), r.phase()), (6, Phase::Full));
        assert_eq!(r.anchor(), 31);
    }

    #[test]
    fn complete_at_150ms_shows_rest_and_stays_on_page() {
        let mut r = reader_with(SIX, 100.0, 10.0);
        r.tick(150 * MS);
        r.confirm();
        assert_eq!((r.shown(), r.phase(), r.page()), (6, Phase::Full, 0));
        assert!(r.take_intents().is_empty());
        r.confirm();
        assert_eq!(r.phase(), Phase::Pending);
        assert_eq!(r.take_intents()[0].kind, IntentKind::Advance);
        r.confirm();
        assert_eq!(r.counts.ignored, 1, "等待应用时忽略重复推进");
    }

    fn samples(r: &mut Reader, rate_hz: u32, until: Duration) -> Vec<(Duration, u32)> {
        let mut out = Vec::new();
        let mut i = 0u64;
        loop {
            let t = Duration::from_nanos(i * 1_000_000_000 / u64::from(rate_hz));
            if t > until {
                return out;
            }
            r.tick(t);
            out.push((t, r.shown()));
            i += 1;
        }
    }

    #[test]
    fn refresh_rates_agree_at_common_instants() {
        let text = "一二三四五六七八九十一二三四五六七八九十";
        let expected = |t: Duration| (t.as_nanos() * 20 / 1_000_000_000).min(20) as u32;
        for hz in [30, 60, 144] {
            let mut r = reader_with(text, 100.0, 10.0);
            for (t, shown) in samples(&mut r, hz, Duration::from_secs(1)) {
                assert_eq!(shown, expected(t), "{hz} Hz @ {t:?}");
            }
        }
        // 不规则增量：只要时间戳相同，结果相同。
        let mut r = reader_with(text, 100.0, 10.0);
        let mut t = Duration::ZERO;
        for (k, step) in [7u64, 33, 1, 120, 16, 5, 250, 9, 40, 3]
            .iter()
            .cycle()
            .enumerate()
        {
            t += Duration::from_millis(*step);
            if t > Duration::from_secs(1) || k > 200 {
                break;
            }
            r.tick(t);
            assert_eq!(r.shown(), expected(t), "irregular @ {t:?}");
        }
        // 公共时刻 1/6 s 的倍数在三种帧率下都有一帧。
        for hz in [30u64, 60, 144] {
            let t = Duration::from_nanos(hz / 6 * 1_000_000_000 / hz);
            assert_eq!(expected(t), 3);
        }
    }

    #[test]
    fn pages_turn_only_after_full_and_last_page_requests_host() {
        let mut r = reader_with("一二三四五六七八九十", 3.0, 2.0);
        assert_eq!(r.layout().pages.len(), 2);
        r.confirm();
        assert_eq!((r.page(), r.phase()), (0, Phase::Full));
        r.confirm();
        assert_eq!((r.page(), r.phase(), r.shown()), (1, Phase::Reveal, 0));
        r.confirm();
        r.confirm();
        assert_eq!(r.phase(), Phase::Pending);
        let c = r.counts;
        assert_eq!((c.completes, c.page_turns, c.advances), (2, 1, 1));
    }

    #[test]
    fn simultaneous_last_glyph_and_confirm_completes_only() {
        let mut r = reader_with("一二", 100.0, 10.0);
        // 输入先按处理前的状态解释，然后才推进时钟。
        r.tick(99 * MS);
        r.confirm();
        r.tick(100 * MS);
        assert_eq!((r.phase(), r.page()), (Phase::Full, 0));
        assert!(r.take_intents().is_empty());
    }

    #[test]
    fn choices_need_a_fresh_confirm_and_rejection_restores_focus() {
        let mut r = reader_with("一", 100.0, 10.0);
        r.confirm();
        r.confirm();
        assert_eq!(r.phase(), Phase::Pending);
        r.take_intents();
        let options = vec![
            Choice {
                id: "signal",
                label: "举灯回信",
            },
            Choice {
                id: "bottle",
                label: "放出漂流瓶",
            },
        ];
        r.deliver(
            Delivery::Choices(Choices {
                id: "C2",
                visit: 2,
                options,
            }),
            |_| unreachable!(),
        );
        assert_eq!((r.phase(), r.focus()), (Phase::Choice, 0));
        assert!(r.take_intents().is_empty(), "出现选项的那次确认已消费");
        r.move_focus(true);
        r.confirm();
        let intents = r.take_intents();
        assert_eq!(intents[0].kind, IntentKind::Choose("bottle"));
        assert_eq!((intents[0].point, intents[0].visit), ("C2", 2));
        r.deliver(Delivery::Rejected { visit: 1 }, |_| unreachable!());
        assert_eq!(r.phase(), Phase::Pending, "其他代次的拒绝无效");
        r.deliver(Delivery::Rejected { visit: 2 }, |_| unreachable!());
        assert_eq!((r.phase(), r.focus()), (Phase::Choice, 1));
    }

    #[test]
    fn history_pauses_clock_and_returns_with_new_base() {
        let mut r = reader_with("一二三四五六", 100.0, 10.0);
        r.tick(100 * MS);
        assert_eq!(r.shown(), 2);
        r.open_history();
        assert_eq!(r.next_deadline(), None);
        r.tick(10_000 * MS);
        r.confirm();
        assert_eq!((r.shown(), r.phase()), (2, Phase::Reveal));
        r.close_history(10_000 * MS);
        r.tick(10_050 * MS);
        assert_eq!(r.shown(), 3);
        // 隐藏恢复同样不补算。
        r.interrupt(60_000 * MS);
        r.tick(60_000 * MS);
        assert_eq!(r.shown(), 3);
    }

    #[test]
    fn auto_read_waits_for_full_page_stops_before_choice_and_new_line_drops_old_deadline() {
        let mut r = Reader::new(Prefs {
            auto: true,
            ..Prefs::default()
        });
        r.tick(Duration::ZERO);
        let lay = |t: &str| Arc::new(layout(t, 100.0, 10.0, &mut Cells));
        r.deliver(line("一二", false), lay);
        assert_eq!(r.next_deadline(), Some(50 * MS));
        r.tick(100 * MS);
        assert_eq!(r.phase(), Phase::Full);
        let due = r.next_deadline().expect("自动阅读期限");
        assert_eq!(due, 100 * MS + Duration::from_millis(1100));
        r.tick(due - MS);
        assert_eq!(r.phase(), Phase::Full);
        r.tick(due);
        assert_eq!((r.phase(), r.counts.autos), (Phase::Pending, 1));
        r.take_intents();
        // 新对白到达：旧期限失效，按新页重新计时。
        r.deliver(line("三四五", true), lay);
        r.tick(due + 10 * MS);
        assert_eq!(r.phase(), Phase::Reveal);
        r.tick(due + 1_000 * MS);
        assert_eq!(r.phase(), Phase::Full);
        assert_eq!(r.next_deadline(), None, "末页之后是选择，自动阅读停止");
        r.tick(due + 60_000 * MS);
        assert_eq!(r.phase(), Phase::Full);
    }

    #[test]
    fn relayout_keeps_shown_graphemes_and_page_end() {
        let mut r = reader_with("一二三四五六七八九十", 3.0, 2.0);
        r.tick(200 * MS);
        assert_eq!((r.page(), r.shown()), (0, 4));
        r.relayout(Arc::new(layout(
            "一二三四五六七八九十",
            5.0,
            1.0,
            &mut Cells,
        )));
        assert_eq!((r.page(), r.shown(), r.phase()), (0, 4, Phase::Reveal));
        r.tick(250 * MS);
        assert_eq!((r.page(), r.shown(), r.phase()), (0, 5, Phase::Full));
        // 恰在页尾：变窄后仍保持“本页已显示”，不重复计时。
        r.relayout(Arc::new(layout(
            "一二三四五六七八九十",
            5.0,
            1.0,
            &mut Cells,
        )));
        assert_eq!((r.page(), r.phase()), (0, Phase::Full));
        r.relayout(Arc::new(layout(
            "一二三四五六七八九十",
            2.0,
            1.0,
            &mut Cells,
        )));
        // 锚点落在新页中间：从已显示的位置继续逐字。
        assert_eq!((r.page(), r.shown(), r.phase()), (2, 1, Phase::Reveal));
    }

    #[test]
    fn speed_change_and_instant_mode() {
        let mut r = reader_with("一二三四五六七八九十", 100.0, 10.0);
        r.tick(100 * MS);
        assert_eq!(r.shown(), 2);
        r.set_prefs(Prefs {
            cps: 10,
            ..r.prefs()
        });
        r.tick(199 * MS);
        assert_eq!(r.shown(), 2);
        r.tick(200 * MS);
        assert_eq!(r.shown(), 3);
        r.set_prefs(Prefs {
            instant: true,
            ..r.prefs()
        });
        assert_eq!((r.shown(), r.phase()), (10, Phase::Full));
    }
}

#[cfg(test)]
mod page_side {
    use super::super::layout::{Cells, layout};
    use super::*;
    #[test]
    fn zero_progress_after_turn_survives_reflow() {
        let text = "一二三四";
        let mut reader = Reader::new(Prefs::default());
        reader.deliver(
            Delivery::Line(Line {
                id: "A",
                visit: 1,
                speaker: None,
                text: text.into(),
                leads_to_choice: false,
            }),
            |s| Arc::new(layout(s, 2., 1., &mut Cells)),
        );
        reader.confirm();
        reader.relayout(Arc::new(layout(text, 2., 1., &mut Cells)));
        assert_eq!((reader.page(), reader.phase()), (0, Phase::Full));
        reader.confirm();
        reader.relayout(Arc::new(layout(text, 2., 1., &mut Cells)));
        assert_eq!((reader.page(), reader.shown()), (1, 0));
    }
}
