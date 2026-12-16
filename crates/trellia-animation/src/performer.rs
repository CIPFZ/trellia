//! ADR-035：循环待机加可替换单次回应的交互实例（G3.2～G3.4）。
//!
//! 一次推进先在候选状态上按边界切分，校验通知预算，全部成功后才提交。
//! 过渡起点保存在三个可复用缓冲中，已提交的那份在推进期间只读。
use crate::character::{A, InteractionDef, Local, Mask, O, R, S, T, V};
use crate::clock::rank;
use crate::{Affine2, Character, Error, Event, MAX_NOTICES, Pose, Vec2};
use std::f64::consts::{PI, TAU};
use std::sync::Arc;

/// 通知所属的层（G3.4）。待机先于回应交付。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// 循环待机。
    Idle,
    /// 单次回应。
    Response,
}

/// 回应层的阶段（G3.2）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    /// 只有待机。
    Idle,
    /// 回应正在播放，可能仍在进入过渡中。
    Active,
    /// 回应已结束或被取消，正在淡回待机。
    Return,
}

/// 宿主控制（G3.2）。同一时刻按 宿主取消 → 显式替换或重启 → 普通触发 裁决。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Control {
    /// 普通触发，只在仅待机且未暂停时接受。
    Trigger(u32),
    /// 从当前合成姿态淡回待机。
    Cancel,
    /// 显式切换到指定触发的回应，允许打断与重启。
    Replace(u32),
    /// 从零重播当前回应，仅待机时忽略。
    Restart,
    /// 冻结两层与过渡。
    Pause,
    /// 解除冻结，不追赶暂停期间的时间。
    Resume,
    /// 回到初态：待机从零开始，回应清空，解除暂停，保留实例外观。
    Reset,
}

/// 一条有序控制（G3.4）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    /// 目标实例，须与执行者一致。
    pub instance: u32,
    /// 实例内严格递增的操作序号，已消费的序号被忽略。
    pub seq: u64,
    /// 演出时刻，落在本次推进的 `[T, U]`。
    pub at: u64,
    /// 宿主观察到的回应代次，不同时视为过期并忽略。None 表示不检查。
    pub expect: Option<u64>,
    /// 控制类型。
    pub control: Control,
}

/// 一条控制的处理结果（G3.4）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Verdict {
    /// 已生效。
    Accepted,
    /// 序号已消费。
    Consumed,
    /// 目标代次过期。
    Stale,
    /// 回应或淡回期间的普通触发，不排队。
    Busy,
    /// 暂停期间的普通触发，不缓存。
    Paused,
    /// 未知触发。
    Unknown,
    /// 无需执行，或该层本时刻已接受过一次切换。
    Redundant,
}

/// 与输入顺序一一对应的结果（G3.4）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ack {
    /// 操作序号。
    pub seq: u64,
    /// 处理结果。
    pub verdict: Verdict,
}

/// 可追溯的演出通知（G3.4）。比较不同分帧时忽略 step。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cue {
    /// 实例标识。
    pub instance: u32,
    /// 所属层。
    pub layer: Layer,
    /// 该层的播放代次。
    pub generation: u64,
    /// 动作标识。
    pub clip: u32,
    /// 循环轮次，单次片段为零。
    pub cycle: i64,
    /// 片段内时刻。
    pub at: u32,
    /// 演出时刻。
    pub time: u64,
    /// 交付这条通知的推进序号。
    pub step: u64,
    /// 标记或完成。
    pub event: Event,
}

/// 一次成功推进的结果（G3.4）。
#[derive(Clone, Copy, Debug)]
pub struct Advance<'a> {
    /// 按演出时间、层序与片段内顺序排列的通知。
    pub cues: &'a [Cue],
    /// 按输入顺序的控制结果。
    pub acks: &'a [Ack],
}

/// 一次成功推进并在候选状态上求得姿态的结果（G3.4）。
#[derive(Clone, Copy, Debug)]
pub struct Frame<'a> {
    /// 按演出时间、层序与片段内顺序排列的通知。
    pub cues: &'a [Cue],
    /// 按输入顺序的控制结果。
    pub acks: &'a [Ack],
    /// 与上述通知一起提交的姿态。
    pub pose: &'a Pose,
}

/// 只读诊断（G3.2）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    /// 已提交的演出时刻。
    pub time: u64,
    /// 是否暂停。
    pub paused: bool,
    /// 回应阶段。
    pub phase: Phase,
    /// 待机动作。
    pub idle_clip: u32,
    /// 待机相位。
    pub idle_position: u32,
    /// 待机轮次。
    pub idle_cycle: i64,
    /// 待机播放代次，重置后递增。
    pub idle_generation: u64,
    /// 最近一次回应的代次，从未回应时为零。
    pub generation: u64,
    /// 播放或淡回中的触发。
    pub trigger: Option<u32>,
    /// 播放或淡回中的动作。
    pub clip: Option<u32>,
    /// 回应片段内时刻。
    pub position: u32,
    /// 回应层对画面的影响，0 为纯待机，1 为完全接管。
    pub weight: f32,
}

#[derive(Clone, Copy, Debug)]
struct Clock {
    position: u32,
    cycle: i64,
    initial: bool,
}
const START: Clock = Clock {
    position: 0,
    cycle: 0,
    initial: true,
};

#[derive(Clone, Copy, Debug)]
struct Reply {
    response: usize,
    clip: usize,
    generation: u64,
    position: u32,
    initial: bool,
}

#[derive(Clone, Copy, Debug)]
struct State {
    time: u64,
    paused: bool,
    idle: Clock,
    idle_generation: u64,
    phase: Phase,
    reply: Option<Reply>,
    elapsed: u32,
    blend: Option<usize>,
    generation: u64,
    consumed: Option<u64>,
    step: u64,
}

/// 被接管属性的过渡起点。target 位表示朝回应过渡，否则朝实时待机释放。
#[derive(Debug, Default)]
struct Blend {
    from: Local,
    on: Mask,
    target: Mask,
    joint_t0: Vec<[u32; 3]>,
    slot_t0: Vec<[u32; 3]>,
    order_t0: u32,
    turns: Vec<f64>,
}
// 打断时复制过渡起点，逐字段复用已有缓冲，稳态不分配。
impl Clone for Blend {
    fn clone(&self) -> Self {
        Self {
            from: self.from.clone(),
            on: self.on.clone(),
            target: self.target.clone(),
            joint_t0: self.joint_t0.clone(),
            slot_t0: self.slot_t0.clone(),
            order_t0: self.order_t0,
            turns: self.turns.clone(),
        }
    }
    fn clone_from(&mut self, source: &Self) {
        self.from.clone_from(&source.from);
        self.on.clone_from(&source.on);
        self.target.clone_from(&source.target);
        self.joint_t0.clone_from(&source.joint_t0);
        self.slot_t0.clone_from(&source.slot_t0);
        self.order_t0 = source.order_t0;
        self.turns.clone_from(&source.turns);
    }
}

/// 求值工作区。与状态无关，推进期间可随意覆盖。
#[derive(Clone, Debug, Default)]
struct Work {
    idle: Local,
    reply: Local,
    reached: Mask,
    next: Local,
    next_reached: Mask,
    on: Mask,
    current: Local,
}

/// 本次推进的有序控制与游标。
struct Batch<'a> {
    ops: &'a [Op],
    next: usize,
    consumed: Option<u64>,
    deliver: bool,
}
impl Batch<'_> {
    fn live(&self, op: &Op) -> bool {
        !self.consumed.is_some_and(|c| op.seq <= c)
    }
}

/// 边界上推迟交付的通知区间。
#[derive(Clone, Copy, Default)]
struct Pending {
    idle: Option<(i128, i128, u64)>,
    reply: Option<(usize, usize)>,
}

/// 一条循环待机与一个可替换单次回应的播放实例（ADR-035）。共享只读角色，独占时钟和缓冲。
#[derive(Clone, Debug)]
pub struct Performer {
    character: Arc<Character>,
    instance: u32,
    state: State,
    blends: [Blend; 3],
    work: Work,
    overrides: Vec<Option<usize>>,
    order: Option<Vec<usize>>,
    pose: Pose,
    /// 候选姿态，成功后与 pose 交换，失败时丢弃。
    staged: Pose,
    cues: Vec<Cue>,
    acks: Vec<Ack>,
}

fn weight(t: u32, t0: u32, end: u32) -> f32 {
    if end <= t0 {
        1.
    } else {
        (f64::from(t.saturating_sub(t0)) / f64::from(end - t0)).clamp(0., 1.) as f32
    }
}
fn half(t: u32, t0: u32, end: u32) -> bool {
    end <= t0 || 2 * u64::from(t.saturating_sub(t0)) >= u64::from(end - t0)
}
fn turn(from: f32, to: f32) -> f64 {
    let diff = f64::from(to) - f64::from(from);
    -TAU * ((diff + PI) / TAU).floor()
}
fn lerp2(from: Vec2, to: Vec2, w: f32) -> Vec2 {
    from + (to - from) * w
}
fn lerp_scale(from: Vec2, to: Vec2, w: f32, half: bool) -> Vec2 {
    // 符号相反的分量不插值，避免穿过零时部件消失或重复镜像。
    let pick = |a: f32, b: f32| {
        if a * b < 0. {
            if half { b } else { a }
        } else {
            a + (b - a) * w
        }
    };
    Vec2::new(pick(from.x, to.x), pick(from.y, to.y))
}

impl Performer {
    /// 创建处于仅待机的实例，回应为空。创建后即可查询初态（ADR-035）。
    /// # Errors
    /// 角色没有交互预设时返回错误。
    pub fn new(character: Arc<Character>, instance: u32) -> Result<Self, Error> {
        if character.interaction.is_none() {
            return Err(Error::Invalid(format!(
                "角色 {} 没有交互预设，无法创建交互实例",
                character.id
            )));
        }
        let (j, s) = (character.joints.len(), character.slots.len());
        let blend = Blend {
            joint_t0: vec![[0; 3]; j],
            slot_t0: vec![[0; 3]; s],
            turns: vec![0.; j],
            ..Blend::default()
        };
        let mut blends = [blend.clone(), blend.clone(), blend];
        for b in &mut blends {
            character.rest(&mut b.from);
            b.on.reset(j, s);
            b.target.reset(j, s);
        }
        let mut work = Work::default();
        for l in [
            &mut work.idle,
            &mut work.reply,
            &mut work.next,
            &mut work.current,
        ] {
            character.rest(l);
        }
        for m in [&mut work.reached, &mut work.next_reached, &mut work.on] {
            m.reset(j, s);
        }
        Ok(Self {
            overrides: vec![None; s],
            character,
            instance,
            state: State {
                time: 0,
                paused: false,
                idle: START,
                idle_generation: 1,
                phase: Phase::Idle,
                reply: None,
                elapsed: 0,
                blend: None,
                generation: 0,
                consumed: None,
                step: 0,
            },
            blends,
            work,
            order: None,
            pose: Pose::default(),
            staged: Pose::default(),
            cues: Vec::new(),
            acks: Vec::new(),
        })
    }

    /// 实例标识（ADR-035）。
    #[must_use]
    pub fn instance(&self) -> u32 {
        self.instance
    }
    /// 共享的只读角色（ADR-035）。
    #[must_use]
    pub fn character(&self) -> &Arc<Character> {
        &self.character
    }

    /// 当前状态，不推进时间（ADR-035）。
    #[must_use]
    pub fn status(&self) -> Status {
        let s = &self.state;
        let c = &self.character;
        let i = self.interaction();
        let idle = &c.clips[i.idle];
        let reply = s.reply;
        let def = reply.map(|r| &i.responses[r.response]);
        let weight = match (s.phase, reply, def) {
            (Phase::Active, Some(r), Some(d)) => weight(r.position, 0, d.enter),
            (Phase::Return, _, Some(d)) => 1. - weight(s.elapsed, 0, d.exit),
            _ => 0.,
        };
        Status {
            time: s.time,
            paused: s.paused,
            phase: s.phase,
            idle_clip: idle.id,
            idle_position: s.idle.position,
            idle_cycle: s.idle.cycle,
            idle_generation: s.idle_generation,
            generation: s.generation,
            trigger: def.map(|d| d.trigger),
            clip: reply.map(|r| c.clips[r.clip].id),
            position: reply.map_or(0, |r| r.position),
            weight,
        }
    }

    /// 覆盖本实例某插槽的附件，None 恢复合成值。不强行显示隐藏插槽（ADR-035）。
    /// # Errors
    /// 未知插槽或不属于该插槽的附件不会改变已有覆盖。
    pub fn set_attachment(&mut self, slot: u32, attachment: Option<u32>) -> Result<(), Error> {
        let i = self.character.slot_index(slot)?;
        self.overrides[i] = attachment
            .map(|a| {
                self.character.slots[i]
                    .attachments
                    .iter()
                    .position(|v| v.id == a)
                    .ok_or_else(|| Error::Invalid(format!("插槽 {slot} 缺附件 {a}")))
            })
            .transpose()?;
        Ok(())
    }
    /// 用完整插槽排列覆盖本实例的遮挡顺序，None 恢复合成值（ADR-035）。
    /// # Errors
    /// 未知、重复或缺少插槽时保持原覆盖。
    pub fn set_order(&mut self, order: Option<&[u32]>) -> Result<(), Error> {
        self.order = order.map(|o| self.character.resolve_order(o)).transpose()?;
        Ok(())
    }

    /// 求当前姿态。不消耗时间、不交付通知，可在多遍布局中重复调用（ADR-035）。
    /// # Errors
    /// 放置或合成非有限时拒绝输出，[Self::pose] 保持上次成功的姿态。
    pub fn evaluate(&mut self, placement: Affine2) -> Result<&Pose, Error> {
        let state = self.state;
        self.stage(&state, placement)?;
        std::mem::swap(&mut self.pose, &mut self.staged);
        Ok(&self.pose)
    }

    /// 最近一次成功求得并提交的姿态，供绘制与拾取（ADR-035）。尚未求值时为空。
    #[must_use]
    pub fn pose(&self) -> &Pose {
        &self.pose
    }

    /// 在候选状态上求姿态写入暂存缓冲，不改动已提交的状态与姿态。
    fn stage(&mut self, state: &State, placement: Affine2) -> Result<(), Error> {
        if !placement.is_finite() {
            return Err(Error::Invalid("放置变换无效".into()));
        }
        self.compose(state);
        let result = self.character.world(
            &self.work.current,
            placement,
            &mut self.staged,
            &self.overrides,
            self.order.as_deref(),
        );
        result.map_err(|e| match e {
            Error::Invalid(m) => Error::Invalid(format!("时刻 {} 的姿态：{m}", state.time)),
            other => other,
        })
    }

    /// 推进非负演出增量并按时刻处理有序控制（ADR-035）。不求姿态，供只需逻辑结果的调用方。
    /// 全部成功才提交两层时钟、代次、过渡和已消费序号。需要画面时用 [Self::advance_with_pose]。
    /// # Errors
    /// 控制越界、逆序或属于其他实例时返回 Invalid；时间溢出返回 Overflow；
    /// 通知超过 [MAX_NOTICES] 返回 TooManyNotices，可按时间拆分重试。失败时状态与姿态不变。
    pub fn advance(&mut self, dt: u64, ops: &[Op]) -> Result<Advance<'_>, Error> {
        self.commit(dt, ops, true, None)?;
        Ok(Advance {
            cues: &self.cues,
            acks: &self.acks,
        })
    }

    /// 与 [Self::advance] 相同，另在候选状态上用实际放置求姿态（ADR-035）。
    /// 时钟、代次、已消费序号、回执、通知与姿态只在姿态有限时一起提交；
    /// 失败时什么都不交付，[Self::pose] 仍是上次画面，可携原输入重试。
    /// # Errors
    /// 同 advance，另有放置无效或合成溢出。
    pub fn advance_with_pose(
        &mut self,
        dt: u64,
        ops: &[Op],
        placement: Affine2,
    ) -> Result<Frame<'_>, Error> {
        self.commit(dt, ops, true, Some(placement))?;
        Ok(Frame {
            cues: &self.cues,
            acks: &self.acks,
            pose: &self.pose,
        })
    }

    /// 与 [Self::advance] 相同的状态推进，但不生成也不计数通知，用于回看与静默重演（ADR-035）。
    /// # Errors
    /// 同 advance，通知预算除外。
    pub fn rehearse(&mut self, dt: u64, ops: &[Op]) -> Result<(), Error> {
        self.commit(dt, ops, false, None)?;
        self.acks.clear();
        Ok(())
    }

    /// 静默预览：同 [Self::rehearse]，姿态有限才提交状态与姿态（ADR-035）。
    /// # Errors
    /// 同 rehearse，另有放置无效或合成溢出。
    pub fn rehearse_with_pose(
        &mut self,
        dt: u64,
        ops: &[Op],
        placement: Affine2,
    ) -> Result<&Pose, Error> {
        self.commit(dt, ops, false, Some(placement))?;
        self.acks.clear();
        Ok(&self.pose)
    }

    /// 计划、校验，再按需在候选状态上求姿态；任何一步失败都不改动已提交内容。
    fn commit(
        &mut self,
        dt: u64,
        ops: &[Op],
        notify: bool,
        placement: Option<Affine2>,
    ) -> Result<(), Error> {
        self.cues.clear();
        self.acks.clear();
        let mut result = self.run(dt, ops, notify);
        if let (Ok(state), Some(placement)) = (&result, placement) {
            let state = *state;
            if let Err(e) = self.stage(&state, placement) {
                result = Err(e);
            }
        }
        match result {
            Ok(state) => {
                self.state = state;
                if placement.is_some() {
                    std::mem::swap(&mut self.pose, &mut self.staged);
                }
                if !notify {
                    self.cues.clear();
                }
                Ok(())
            }
            Err(e) => {
                self.cues.clear();
                self.acks.clear();
                Err(e)
            }
        }
    }

    fn interaction(&self) -> &InteractionDef {
        // 构造时已确认存在。
        self.character
            .interaction
            .as_ref()
            .unwrap_or_else(|| unreachable!("交互实例必有预设"))
    }

    // ---------- 合成 ----------

    /// 求 state 下覆盖前的合成局部值，写入 work.current。work.idle、work.reply 同时就绪。
    fn compose(&mut self, st: &State) {
        let c = &*self.character;
        let i = c.interaction.as_ref().unwrap_or_else(|| unreachable!());
        let w = &mut self.work;
        c.rest(&mut w.idle);
        c.apply(i.idle, st.idle.position, &mut w.idle, None);
        w.current.clone_from(&w.idle);
        let blend = st.blend.map(|b| &self.blends[b]);
        match (st.phase, st.reply) {
            (Phase::Active, Some(r)) => {
                let enter = i.responses[r.response].enter;
                w.reached.reset(c.joints.len(), c.slots.len());
                c.apply(r.clip, r.position, &mut w.reply, Some(&mut w.reached));
                match blend {
                    Some(b) if r.position < enter => {
                        mix(b, &w.reply, &w.idle, &mut w.current, r.position, enter);
                    }
                    _ => take(&w.reached, &w.reply, &mut w.current),
                }
            }
            (Phase::Return, Some(r)) => {
                if let Some(b) = blend {
                    let exit = i.responses[r.response].exit;
                    mix(b, &w.reply, &w.idle, &mut w.current, st.elapsed, exit);
                }
            }
            _ => {}
        }
    }

    /// 当前仍由回应层控制或正在释放的属性写入 work.on。须先 compose。
    fn controlled(&mut self, st: &State) {
        let c = &*self.character;
        let i = c.interaction.as_ref().unwrap_or_else(|| unreachable!());
        let out = &mut self.work.on;
        out.reset(c.joints.len(), c.slots.len());
        match (st.phase, st.reply, st.blend) {
            (Phase::Active, Some(r), _) if r.position >= i.responses[r.response].enter => {
                out.clone_from(&self.work.reached);
            }
            (Phase::Active | Phase::Return, Some(_), Some(b)) => out.clone_from(&self.blends[b].on),
            _ => {}
        }
    }

    /// 既不是已提交状态、也不是候选状态正在使用的缓冲。
    fn free(&self, st: &State) -> usize {
        (0..3)
            .find(|&i| Some(i) != self.state.blend && Some(i) != st.blend)
            .unwrap_or_else(|| unreachable!("三个缓冲至少一个空闲"))
    }

    /// 从 st 当前合成值切换到新回应，进入时长内逐属性过渡。
    fn begin(&mut self, st: &mut State, response: usize) -> Result<(), Error> {
        self.compose(st);
        self.controlled(st);
        let c = Arc::clone(&self.character);
        let i = c.interaction.as_ref().unwrap_or_else(|| unreachable!());
        let def = &i.responses[response];
        let generation = st.generation.checked_add(1).ok_or(Error::Overflow)?;
        let dst = self.free(st);
        st.generation = generation;
        st.phase = Phase::Active;
        st.reply = Some(Reply {
            response,
            clip: def.clip,
            generation,
            position: 0,
            initial: true,
        });
        st.elapsed = 0;
        st.blend = None;
        if def.enter == 0 {
            return Ok(());
        }
        let w = &mut self.work;
        w.next_reached.reset(c.joints.len(), c.slots.len());
        c.apply(def.clip, 0, &mut w.next, Some(&mut w.next_reached));
        let b = &mut self.blends[dst];
        let (on, reached) = (&w.on, &w.next_reached);
        for j in 0..c.joints.len() {
            b.on.joints[j] = on.joints[j] | reached.joints[j];
            b.target.joints[j] = reached.joints[j];
            b.joint_t0[j] = [0; 3];
            b.from.joints[j] = w.current.joints[j];
            let to = if reached.joints[j] & R != 0 {
                w.next.joints[j].rotation
            } else {
                w.idle.joints[j].rotation
            };
            b.turns[j] = turn(w.current.joints[j].rotation, to);
        }
        for s in 0..c.slots.len() {
            b.on.slots[s] = on.slots[s] | reached.slots[s];
            b.target.slots[s] = reached.slots[s];
            b.slot_t0[s] = [0; 3];
            b.from.slots[s] = w.current.slots[s];
        }
        b.on.order = on.order || reached.order;
        b.target.order = reached.order;
        b.order_t0 = 0;
        b.from.order = w.current.order;
        st.blend = Some(dst);
        Ok(())
    }

    /// 从 st 当前合成值淡回实时待机。
    fn retreat(&mut self, st: &mut State) {
        self.compose(st);
        self.controlled(st);
        let exit = st
            .reply
            .map_or(0, |r| self.interaction().responses[r.response].exit);
        let dst = self.free(st);
        st.phase = Phase::Return;
        st.elapsed = 0;
        st.blend = None;
        if exit == 0 {
            st.phase = Phase::Idle;
            st.reply = None;
            return;
        }
        let b = &mut self.blends[dst];
        let w = &self.work;
        b.from.clone_from(&w.current);
        b.on.clone_from(&w.on);
        b.target.reset(w.on.joints.len(), w.on.slots.len());
        for (j, t0) in b.joint_t0.iter_mut().enumerate() {
            *t0 = [0; 3];
            b.turns[j] = turn(w.current.joints[j].rotation, w.idle.joints[j].rotation);
        }
        b.slot_t0.fill([0; 3]);
        b.order_t0 = 0;
        st.blend = Some(dst);
    }

    /// 进入过渡中首键到达：以此刻显示值为起点，用剩余进入时长朝回应过渡。
    fn arrive(&mut self, st: &mut State) {
        let Some(r) = st.reply else { return };
        let Some(src) = st.blend else { return };
        self.compose(st);
        let c = Arc::clone(&self.character);
        let k = r.position;
        let clip = &c.clips[r.clip];
        let dst = self.free(st);
        let (from, to) = if src < dst {
            let (l, r) = self.blends.split_at_mut(dst);
            (&l[src], &mut r[0])
        } else {
            let (l, r) = self.blends.split_at_mut(src);
            (&r[0], &mut l[dst])
        };
        to.clone_from(from);
        let w = &self.work;
        let mut joint = |target: usize, bit: u8, slot: usize| {
            to.on.joints[target] |= bit;
            to.target.joints[target] |= bit;
            to.joint_t0[target][slot] = k;
            let (cur, next) = (&w.current.joints[target], &w.reply.joints[target]);
            match bit {
                T => to.from.joints[target].translation = cur.translation,
                R => {
                    to.from.joints[target].rotation = cur.rotation;
                    to.turns[target] = turn(cur.rotation, next.rotation);
                }
                _ => to.from.joints[target].scale = cur.scale,
            }
        };
        for x in clip.translation.iter().filter(|x| x.keys[0].at == k) {
            joint(x.target, T, 0);
        }
        for x in clip.rotation.iter().filter(|x| x.keys[0].at == k) {
            joint(x.target, R, 1);
        }
        for x in clip.scale.iter().filter(|x| x.keys[0].at == k) {
            joint(x.target, S, 2);
        }
        let mut slot = |target: usize, bit: u8, n: usize| {
            to.on.slots[target] |= bit;
            to.target.slots[target] |= bit;
            to.slot_t0[target][n] = k;
            let cur = w.current.slots[target];
            let f = &mut to.from.slots[target];
            match bit {
                A => f.attachment = cur.attachment,
                V => f.visible = cur.visible,
                _ => f.opacity = cur.opacity,
            }
        };
        for x in clip.attachment.iter().filter(|x| x.keys[0].at == k) {
            slot(x.target, A, 0);
        }
        for x in clip.visibility.iter().filter(|x| x.keys[0].at == k) {
            slot(x.target, V, 1);
        }
        for x in clip.opacity.iter().filter(|x| x.keys[0].at == k) {
            slot(x.target, O, 2);
        }
        if clip.order.first().is_some_and(|x| x.at == k) {
            to.on.order = true;
            to.target.order = true;
            to.order_t0 = k;
            to.from.order = w.current.order;
        }
        st.blend = Some(dst);
    }

    // ---------- 推进 ----------

    fn run(&mut self, dt: u64, ops: &[Op], deliver: bool) -> Result<State, Error> {
        let mut st = self.state;
        let end = st.time.checked_add(dt).ok_or(Error::Overflow)?;
        let mut last: Option<(u64, u64)> = None;
        for op in ops {
            let here = |s: String| Error::Invalid(format!("操作 {}：{s}", op.seq));
            if op.instance != self.instance {
                return Err(here(format!(
                    "属于实例 {}，不是 {}",
                    op.instance, self.instance
                )));
            }
            if st.consumed.is_some_and(|c| op.seq <= c) {
                continue;
            }
            if op.at < st.time {
                return Err(here(format!("时刻 {} 早于已提交的 {}", op.at, st.time)));
            }
            if op.at > end {
                return Err(here(format!("时刻 {} 超出本次终点 {end}", op.at)));
            }
            if let Some((seq, at)) = last {
                if op.seq <= seq {
                    return Err(here(format!("序号未严格大于前一操作 {seq}")));
                }
                if op.at < at {
                    return Err(here(format!("时刻 {} 早于前一操作的 {at}", op.at)));
                }
            }
            last = Some((op.seq, op.at));
        }
        st.step = st.step.checked_add(1).ok_or(Error::Overflow)?;
        if deliver {
            self.acks.extend(ops.iter().map(|op| Ack {
                seq: op.seq,
                verdict: Verdict::Consumed,
            }));
        }
        let mut batch = Batch {
            ops,
            next: 0,
            consumed: st.consumed,
            deliver,
        };
        let mut t = st.time;
        self.boundary(&mut st, t, &mut batch, None)?;
        while t < end {
            let mut b = end;
            if let Some(op) = ops[batch.next..].iter().find(|op| batch.live(op)) {
                b = b.min(op.at);
            }
            if !st.paused {
                let i = self.interaction();
                match (st.phase, st.reply) {
                    (Phase::Active, Some(r)) => {
                        let def = &i.responses[r.response];
                        let d = self.character.clips[r.clip].duration;
                        b = b.min(t.saturating_add(u64::from(d - r.position)));
                        if let Some(&k) = def.arrivals.iter().find(|&&k| k > r.position) {
                            b = b.min(t.saturating_add(u64::from(k - r.position)));
                        }
                    }
                    (Phase::Return, Some(r)) => {
                        let exit = i.responses[r.response].exit;
                        b = b.min(t.saturating_add(u64::from(exit - st.elapsed)));
                    }
                    _ => {}
                }
            }
            let pending = self.segment(&mut st, t, b, deliver)?;
            t = b;
            st.time = t;
            self.boundary(&mut st, t, &mut batch, Some(pending))?;
        }
        st.time = end;
        if let Some((seq, _)) = last {
            st.consumed = Some(seq);
        }
        Ok(st)
    }

    /// 推进 (t, b]：交付严格早于 b 的通知，返回恰在 b 的待定区间。
    fn segment(&mut self, st: &mut State, t: u64, b: u64, deliver: bool) -> Result<Pending, Error> {
        let mut pending = Pending::default();
        if st.paused || b == t {
            return Ok(pending);
        }
        let len = b - t;
        let c = Arc::clone(&self.character);
        let i = c.interaction.as_ref().unwrap_or_else(|| unreachable!());
        let idle = &c.clips[i.idle];
        let d = i128::from(idle.duration);
        let start = i128::from(st.idle.cycle) * d + i128::from(st.idle.position);
        let stop = start + i128::from(len);
        let split = |abs: i128| -> Result<(i64, u32), Error> {
            Ok((
                i64::try_from(abs.div_euclid(d)).map_err(|_| Error::Overflow)?,
                abs.rem_euclid(d) as u32,
            ))
        };
        let (cycle, position) = split(stop)?;
        let before = split(stop - 1)?;
        let first = if st.idle.initial {
            0
        } else {
            rank(&idle.markers, st.idle.cycle, st.idle.position)
        };
        let lt = rank(&idle.markers, before.0, before.1);
        let le = rank(&idle.markers, cycle, position);
        pending.idle = Some((lt, le, st.idle_generation));
        let mut reply_range = (0, 0);
        let mut reply_clip = None;
        match (st.phase, st.reply.as_mut()) {
            (Phase::Active, Some(r)) => {
                let clip = &c.clips[r.clip];
                let new = r.position + u32::try_from(len).map_err(|_| Error::Overflow)?;
                let from = if r.initial {
                    0
                } else {
                    clip.markers.partition_point(|m| m.at <= r.position)
                };
                let lt = clip.markers.partition_point(|m| m.at < new);
                let le = clip.markers.partition_point(|m| m.at <= new);
                reply_range = (from, lt);
                pending.reply = Some((lt, le));
                reply_clip = Some((*r, clip));
                r.position = new;
                r.initial = false;
            }
            (Phase::Return, _) => {
                st.elapsed += u32::try_from(len).map_err(|_| Error::Overflow)?;
            }
            _ => {}
        }
        if deliver {
            // 多轮标记的总数可能超过 usize，缩窄后再检查会绕过交付预算。
            let count = (lt - first).max(0) + (reply_range.1 - reply_range.0) as i128;
            self.budget(count, None)?;
            let n = idle.markers.len() as i128;
            let (mut x, mut y) = (first, reply_range.0);
            loop {
                let idle_next = (x < lt).then(|| {
                    let m = idle.markers[x.rem_euclid(n) as usize];
                    let round = x.div_euclid(n) as i64;
                    let abs = i128::from(round) * d + i128::from(m.at);
                    (t + (abs - start) as u64, round, m)
                });
                let reply_next = reply_clip.filter(|_| y < reply_range.1).map(|(r, clip)| {
                    let m = clip.markers[y];
                    (
                        t + u64::from(m.at - if r.initial { 0 } else { r.position }),
                        r,
                        clip,
                        m,
                    )
                });
                match (idle_next, reply_next) {
                    (Some((time, round, m)), other) if other.is_none_or(|(rt, ..)| time <= rt) => {
                        self.cues.push(Cue {
                            instance: self.instance,
                            layer: Layer::Idle,
                            generation: st.idle_generation,
                            clip: idle.id,
                            cycle: round,
                            at: m.at,
                            time,
                            step: st.step,
                            event: Event::Marker(m.id),
                        });
                        x += 1;
                    }
                    (_, Some((time, r, clip, m))) => {
                        self.cues.push(Cue {
                            instance: self.instance,
                            layer: Layer::Response,
                            generation: r.generation,
                            clip: clip.id,
                            cycle: 0,
                            at: m.at,
                            time,
                            step: st.step,
                            event: Event::Marker(m.id),
                        });
                        y += 1;
                    }
                    _ => break,
                }
            }
        }
        st.idle = Clock {
            position,
            cycle,
            initial: false,
        };
        Ok(pending)
    }

    /// 检查通知预算。instant 为同一时刻的批次：若此前通知也都在该时刻，拆分无效。
    fn budget(&self, count: i128, instant: Option<u64>) -> Result<(), Error> {
        if self.cues.len() as i128 + count <= MAX_NOTICES as i128 {
            return Ok(());
        }
        // 编译期已拒绝能确定的同刻超限，此处防御运行时的不可拆分集合，避免调用方无限重试。
        if let Some(time) = instant
            && self.cues.iter().all(|c| c.time == time)
        {
            return Err(Error::Invalid(format!(
                "演出时刻 {time} 的同刻通知超过 {MAX_NOTICES} 条，无法拆分"
            )));
        }
        Err(Error::TooManyNotices)
    }

    /// 处理演出时刻 b：释放到期淡回、首键到达、同刻控制，再交付推迟的通知与完成。
    /// pending 为 None 表示已提交的边界，只处理控制。
    fn boundary(
        &mut self,
        st: &mut State,
        b: u64,
        batch: &mut Batch,
        pending: Option<Pending>,
    ) -> Result<(), Error> {
        let committed = pending.is_none();
        let pending = pending.unwrap_or_default();
        let deliver = batch.deliver;
        let ops = batch.ops;
        let c = Arc::clone(&self.character);
        let i = c.interaction.as_ref().unwrap_or_else(|| unreachable!());
        if !committed {
            // 先释放已到期的淡回，再让同刻控制看到仅待机。
            if let (Phase::Return, Some(r)) = (st.phase, st.reply)
                && st.elapsed >= i.responses[r.response].exit
            {
                st.phase = Phase::Idle;
                st.reply = None;
                st.blend = None;
            }
            if let (Phase::Active, Some(r), Some(_)) = (st.phase, st.reply, st.blend)
                && i.responses[r.response].arrivals.contains(&r.position)
            {
                self.arrive(st);
            }
        }
        let first = batch.next;
        while batch.next < ops.len() && (!batch.live(&ops[batch.next]) || ops[batch.next].at == b) {
            batch.next += 1;
        }
        let mut reset = false;
        let mut interrupted = false;
        let mut switched = false;
        let was_active = st.phase == Phase::Active;
        // 状态控制按输入顺序，切换按优先级。
        for rank in 0..4 {
            for k in first..batch.next {
                let op = ops[k];
                if !batch.live(&op) || op.at != b {
                    continue;
                }
                let level = match op.control {
                    Control::Reset | Control::Pause | Control::Resume => 0,
                    Control::Cancel => 1,
                    Control::Replace(_) | Control::Restart => 2,
                    Control::Trigger(_) => 3,
                };
                if level != rank {
                    continue;
                }
                let verdict = if op.expect.is_some_and(|g| g != st.generation) {
                    Verdict::Stale
                } else {
                    match op.control {
                        Control::Reset => {
                            st.idle = START;
                            st.idle_generation =
                                st.idle_generation.checked_add(1).ok_or(Error::Overflow)?;
                            interrupted |= st.phase == Phase::Active;
                            st.phase = Phase::Idle;
                            st.reply = None;
                            st.blend = None;
                            st.paused = false;
                            reset = true;
                            Verdict::Accepted
                        }
                        Control::Pause if st.paused => Verdict::Redundant,
                        Control::Pause => {
                            st.paused = true;
                            Verdict::Accepted
                        }
                        Control::Resume if !st.paused => Verdict::Redundant,
                        Control::Resume => {
                            st.paused = false;
                            Verdict::Accepted
                        }
                        Control::Cancel if switched || st.phase != Phase::Active => {
                            Verdict::Redundant
                        }
                        Control::Cancel => {
                            switched = true;
                            interrupted = true;
                            self.retreat(st);
                            Verdict::Accepted
                        }
                        Control::Replace(trigger) => {
                            match i.responses.iter().position(|r| r.trigger == trigger) {
                                None => Verdict::Unknown,
                                Some(_) if switched => Verdict::Redundant,
                                Some(r) => {
                                    switched = true;
                                    interrupted |= st.phase == Phase::Active;
                                    self.begin(st, r)?;
                                    Verdict::Accepted
                                }
                            }
                        }
                        Control::Restart => match st.reply {
                            _ if switched => Verdict::Redundant,
                            None => Verdict::Redundant,
                            Some(r) => {
                                switched = true;
                                interrupted |= st.phase == Phase::Active;
                                self.begin(st, r.response)?;
                                Verdict::Accepted
                            }
                        },
                        Control::Trigger(trigger) => {
                            match i.responses.iter().position(|r| r.trigger == trigger) {
                                None => Verdict::Unknown,
                                Some(_) if switched => Verdict::Redundant,
                                Some(_) if st.paused => Verdict::Paused,
                                Some(_) if st.phase != Phase::Idle => Verdict::Busy,
                                Some(r) => {
                                    switched = true;
                                    self.begin(st, r)?;
                                    Verdict::Accepted
                                }
                            }
                        }
                    }
                };
                if deliver {
                    self.acks[k].verdict = verdict;
                }
            }
        }
        let interrupted = interrupted && was_active;
        // 推迟到边界的通知：待机在前，回应末端标记后接完成。
        if let (false, Some((lt, le, generation))) = (reset, pending.idle)
            && deliver
            && le > lt
        {
            let idle = &c.clips[i.idle];
            self.budget(le - lt, Some(b))?;
            let n = idle.markers.len() as i128;
            for x in lt..le {
                let m = idle.markers[x.rem_euclid(n) as usize];
                self.cues.push(Cue {
                    instance: self.instance,
                    layer: Layer::Idle,
                    generation,
                    clip: idle.id,
                    cycle: x.div_euclid(n) as i64,
                    at: m.at,
                    time: b,
                    step: st.step,
                    event: Event::Marker(m.id),
                });
            }
        }
        if committed || interrupted || !was_active {
            return Ok(());
        }
        let Some(r) = st.reply else { return Ok(()) };
        let clip = &c.clips[r.clip];
        if deliver && let Some((lt, le)) = pending.reply {
            self.budget((le - lt) as i128, Some(b))?;
            for m in &clip.markers[lt..le] {
                self.cues.push(Cue {
                    instance: self.instance,
                    layer: Layer::Response,
                    generation: r.generation,
                    clip: clip.id,
                    cycle: 0,
                    at: m.at,
                    time: b,
                    step: st.step,
                    event: Event::Marker(m.id),
                });
            }
        }
        if r.position == clip.duration {
            if deliver {
                self.budget(1, Some(b))?;
                self.cues.push(Cue {
                    instance: self.instance,
                    layer: Layer::Response,
                    generation: r.generation,
                    clip: clip.id,
                    cycle: 0,
                    at: clip.duration,
                    time: b,
                    step: st.step,
                    event: Event::Complete,
                });
            }
            self.retreat(st);
        }
        Ok(())
    }
}

/// 进入或淡回过渡中，按各属性起点与权重混合。
fn mix(b: &Blend, reply: &Local, idle: &Local, out: &mut Local, t: u32, end: u32) {
    for (j, bits) in b.on.joints.iter().enumerate() {
        if *bits == 0 {
            continue;
        }
        let to_reply = b.target.joints[j];
        let target = |bit: u8| {
            if to_reply & bit != 0 {
                &reply.joints[j]
            } else {
                &idle.joints[j]
            }
        };
        let from = &b.from.joints[j];
        let t0 = b.joint_t0[j];
        let o = &mut out.joints[j];
        if bits & T != 0 {
            o.translation = lerp2(
                from.translation,
                target(T).translation,
                weight(t, t0[0], end),
            );
        }
        if bits & R != 0 {
            let w = f64::from(weight(t, t0[1], end));
            let to = f64::from(target(R).rotation) + b.turns[j];
            let f = f64::from(from.rotation);
            o.rotation = (f + (to - f) * w) as f32;
        }
        if bits & S != 0 {
            o.scale = lerp_scale(
                from.scale,
                target(S).scale,
                weight(t, t0[2], end),
                half(t, t0[2], end),
            );
        }
    }
    for (s, bits) in b.on.slots.iter().enumerate() {
        if *bits == 0 {
            continue;
        }
        let to_reply = b.target.slots[s];
        let target = |bit: u8| {
            if to_reply & bit != 0 {
                reply.slots[s]
            } else {
                idle.slots[s]
            }
        };
        let from = b.from.slots[s];
        let t0 = b.slot_t0[s];
        let o = &mut out.slots[s];
        if bits & A != 0 {
            o.attachment = if half(t, t0[0], end) {
                target(A).attachment
            } else {
                from.attachment
            };
        }
        if bits & V != 0 {
            o.visible = if half(t, t0[1], end) {
                target(V).visible
            } else {
                from.visible
            };
        }
        if bits & O != 0 {
            let w = weight(t, t0[2], end);
            o.opacity = (from.opacity + (target(O).opacity - from.opacity) * w).clamp(0., 1.);
        }
    }
    if b.on.order {
        let to = if b.target.order {
            reply.order
        } else {
            idle.order
        };
        out.order = if half(t, b.order_t0, end) {
            to
        } else {
            b.from.order
        };
    }
}

/// 进入结束后，已到达首键的回应属性直接接管。
fn take(reached: &Mask, reply: &Local, out: &mut Local) {
    for (j, bits) in reached.joints.iter().enumerate() {
        let (o, r) = (&mut out.joints[j], &reply.joints[j]);
        if bits & T != 0 {
            o.translation = r.translation;
        }
        if bits & R != 0 {
            o.rotation = r.rotation;
        }
        if bits & S != 0 {
            o.scale = r.scale;
        }
    }
    for (s, bits) in reached.slots.iter().enumerate() {
        let (o, r) = (&mut out.slots[s], &reply.slots[s]);
        if bits & A != 0 {
            o.attachment = r.attachment;
        }
        if bits & V != 0 {
            o.visible = r.visible;
        }
        if bits & O != 0 {
            o.opacity = r.opacity;
        }
    }
    if reached.order {
        out.order = reply.order;
    }
}

impl Performer {
    /// 为后续提交保留隐藏插槽与完整层序（UC-21、24）。
    pub fn inspect_slots(&mut self) {
        self.pose.inspect_slots();
        self.staged.inspect_slots();
    }
}
mod source;
