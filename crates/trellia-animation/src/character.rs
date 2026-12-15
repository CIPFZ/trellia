//! 已编译角色：一份共享结构、多条绑定后的片段和交互预设（ADR-030、ADR-035）。
use crate::definition::{BoundSlot, bind, hierarchy, index, order, times};
use crate::{
    Attachment, Clip, Curve, Definition, Error, Interaction, Key, MAX_NOTICES, Marker, Model,
    Property, Step, Track, Transform, Vec2,
};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::{Add, Mul};
use std::sync::Arc;

#[derive(Debug)]
pub(crate) struct JointDef {
    pub id: u32,
    pub parent: Option<usize>,
    pub rest: Transform,
}

#[derive(Debug)]
pub(crate) struct SlotDef {
    pub id: u32,
    pub joint: usize,
    pub attachments: Vec<Attachment>,
    pub rest: Option<usize>,
    pub visible: bool,
    pub opacity: f32,
}

/// 已解析到稠密下标的一条轨道。
#[derive(Debug)]
pub(crate) struct Bound<T> {
    pub target: usize,
    pub keys: Vec<T>,
}

#[derive(Debug, Default)]
pub(crate) struct ClipDef {
    pub id: u32,
    pub duration: u32,
    pub looping: bool,
    pub translation: Vec<Bound<Key<Vec2>>>,
    pub rotation: Vec<Bound<Key<f32>>>,
    pub scale: Vec<Bound<Key<Vec2>>>,
    pub attachment: Vec<Bound<Step<Option<usize>>>>,
    pub visibility: Vec<Bound<Step<bool>>>,
    pub opacity: Vec<Bound<Key<f32>>>,
    pub order: Vec<Step<Vec<usize>>>,
    /// 按时刻稳定排序。
    pub markers: Vec<Marker>,
    /// 同一时刻最多的标记数。
    pub burst: usize,
}

#[derive(Debug)]
pub(crate) struct ResponseDef {
    pub trigger: u32,
    pub clip: usize,
    pub enter: u32,
    pub exit: u32,
    /// 进入过程中才出现的首键时刻，严格递增且位于 (0, enter)。
    pub arrivals: Vec<u32>,
}

#[derive(Debug)]
pub(crate) struct InteractionDef {
    pub idle: usize,
    pub responses: Vec<ResponseDef>,
}

/// 已校验且可共享的只读角色（ADR-030、ADR-035）。下标只在本版本内有效，不作为持久标识。
#[derive(Debug)]
pub struct Character {
    pub(crate) id: u32,
    pub(crate) joints: Vec<JointDef>,
    pub(crate) slots: Vec<SlotDef>,
    pub(crate) order: Vec<usize>,
    pub(crate) clips: Vec<ClipDef>,
    pub(crate) default: usize,
    pub(crate) interaction: Option<InteractionDef>,
}

/// 片段的只读摘要（G3.1）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipInfo {
    /// 动作标识。
    pub id: u32,
    /// 时长。
    pub duration: u32,
    /// 是否循环。
    pub looping: bool,
    /// 标记条数。
    pub markers: usize,
}

// ---------- 局部姿态 ----------

pub(crate) const T: u8 = 1;
pub(crate) const R: u8 = 2;
pub(crate) const S: u8 = 4;
pub(crate) const A: u8 = 1;
pub(crate) const V: u8 = 2;
pub(crate) const O: u8 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SlotLocal {
    pub attachment: Option<usize>,
    pub visible: bool,
    pub opacity: f32,
}

/// 整份顺序的来源。只引用共享数据，不复制排列。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum OrderRef {
    #[default]
    Rest,
    Step(usize, usize),
}

/// 合成前后的局部属性，长度与结构一致。
#[derive(Debug, Default)]
pub(crate) struct Local {
    pub joints: Vec<Transform>,
    pub slots: Vec<SlotLocal>,
    pub order: OrderRef,
}
// 手写 clone_from：派生实现会整体重建，每帧合成都要重新分配缓冲。
impl Clone for Local {
    fn clone(&self) -> Self {
        Self {
            joints: self.joints.clone(),
            slots: self.slots.clone(),
            order: self.order,
        }
    }
    fn clone_from(&mut self, source: &Self) {
        self.joints.clone_from(&source.joints);
        self.slots.clone_from(&source.slots);
        self.order = source.order;
    }
}

/// 每个属性是否由某层写入。
#[derive(Debug, Default)]
pub(crate) struct Mask {
    pub joints: Vec<u8>,
    pub slots: Vec<u8>,
    pub order: bool,
}
impl Clone for Mask {
    fn clone(&self) -> Self {
        Self {
            joints: self.joints.clone(),
            slots: self.slots.clone(),
            order: self.order,
        }
    }
    fn clone_from(&mut self, source: &Self) {
        self.joints.clone_from(&source.joints);
        self.slots.clone_from(&source.slots);
        self.order = source.order;
    }
}
impl Mask {
    pub(crate) fn reset(&mut self, joints: usize, slots: usize) {
        self.joints.clear();
        self.joints.resize(joints, 0);
        self.slots.clear();
        self.slots.resize(slots, 0);
        self.order = false;
    }
}

pub(crate) fn sample<T: Copy + Mul<f32, Output = T> + Add<Output = T>>(
    keys: &[Key<T>],
    at: u32,
    rest: T,
) -> T {
    let (before, after) = keys.split_at(keys.partition_point(|k| k.at <= at));
    let Some(a) = before.last() else { return rest };
    let Some(b) = after.first() else {
        return a.value;
    };
    let t = (at - a.at) as f32 / (b.at - a.at) as f32;
    let u = match a.curve {
        Curve::Hold => return a.value,
        Curve::Linear => t,
        Curve::Smooth => t * t * (3. - 2. * t),
    };
    a.value * (1. - u) + b.value * u
}

pub(crate) fn step<T>(keys: &[Step<T>], at: u32) -> Option<(usize, &T)> {
    let end = keys.partition_point(|k| k.at <= at);
    end.checked_sub(1).map(|i| (i, &keys[i].value))
}

impl Character {
    /// 校验旧的单片段定义并生成父先子后的紧凑索引（ADR-030）。
    /// 结果含一个标识为 0 的默认片段。
    /// # Errors
    /// 时长、轨道、层级、标识、安装或顺序无效时返回具体上下文。
    pub fn compile(mut d: Definition) -> Result<Arc<Self>, Error> {
        if d.duration == 0 {
            return Err(Error::Invalid("时长必须为正".into()));
        }
        let joints = hierarchy(d.joints, d.duration)?;
        let joint_ids = index(joints.iter().map(|(_, j)| j.id), "关节")?;
        let slot_ids = index(d.slots.iter().map(|s| s.id), "插槽")?;
        let mut seen = BTreeSet::new();
        let slots: Vec<BoundSlot> = d
            .slots
            .into_iter()
            .map(|s| bind(s, &joint_ids, &mut seen, d.duration))
            .collect::<Result<_, _>>()?;
        times(
            "绘制顺序",
            0,
            d.duration,
            d.orders.iter().map(|k| (k.at, true)),
        )?;
        let orders = d
            .orders
            .into_iter()
            .map(|k| {
                Ok(Step {
                    at: k.at,
                    value: order(&slot_ids, &k.value, k.at)?,
                })
            })
            .collect::<Result<_, Error>>()?;
        for m in &d.markers {
            if m.at > d.duration || (d.looping && m.at == d.duration) {
                return Err(Error::Invalid(format!("标记 {} 越界，时刻 {}", m.id, m.at)));
            }
        }
        d.markers.sort_by_key(|m| m.at);
        let rest_order = order(&slot_ids, &d.order, 0)?;
        let mut clip = ClipDef {
            id: 0,
            duration: d.duration,
            looping: d.looping,
            order: orders,
            burst: burst(&d.markers),
            markers: d.markers,
            ..ClipDef::default()
        };
        let mut defs = Vec::with_capacity(joints.len());
        for (i, (parent, j)) in joints.into_iter().enumerate() {
            push(&mut clip.translation, i, j.translation);
            push(&mut clip.rotation, i, j.rotation);
            push(&mut clip.scale, i, j.scale);
            defs.push(JointDef {
                id: j.id,
                parent,
                rest: j.rest,
            });
        }
        let slots = slots
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                push(&mut clip.attachment, i, s.changes);
                push(&mut clip.visibility, i, s.visibility);
                push(&mut clip.opacity, i, s.fade);
                SlotDef {
                    id: s.id,
                    joint: s.joint,
                    attachments: s.attachments,
                    rest: s.rest,
                    visible: s.visible,
                    opacity: s.opacity,
                }
            })
            .collect();
        Ok(Arc::new(Self {
            id: 0,
            joints: defs,
            slots,
            order: rest_order,
            clips: vec![clip],
            default: 0,
            interaction: None,
        }))
    }

    /// 校验一份角色版本，把全部片段绑定到同一结构（ADR-035）。
    /// 默认片段为交互待机，无交互时为第一个片段。
    /// # Errors
    /// 结构、片段、轨道、标记或交互预设无效时返回角色、动作、对象、属性和键位置。
    pub fn build(model: Model) -> Result<Arc<Self>, Error> {
        let id = model.id;
        let structure = |e: Error| match e {
            Error::Invalid(s) => Error::Invalid(format!("角色 {id} 结构：{s}")),
            e => e,
        };
        for j in &model.joints {
            if !(j.translation.is_empty() && j.rotation.is_empty() && j.scale.is_empty()) {
                return Err(Error::Invalid(format!(
                    "角色 {id} 结构：关节 {} 含轨道，应放入动作片段",
                    j.id
                )));
            }
        }
        for s in &model.slots {
            if !(s.changes.is_empty() && s.visibility.is_empty() && s.fade.is_empty()) {
                return Err(Error::Invalid(format!(
                    "角色 {id} 结构：插槽 {} 含轨道，应放入动作片段",
                    s.id
                )));
            }
        }
        let joints = hierarchy(model.joints, u32::MAX).map_err(structure)?;
        let joint_ids = index(joints.iter().map(|(_, j)| j.id), "关节").map_err(structure)?;
        let slot_ids = index(model.slots.iter().map(|s| s.id), "插槽").map_err(structure)?;
        let mut seen = BTreeSet::new();
        let slots = model
            .slots
            .into_iter()
            .map(|s| {
                let b = bind(s, &joint_ids, &mut seen, u32::MAX)?;
                Ok(SlotDef {
                    id: b.id,
                    joint: b.joint,
                    attachments: b.attachments,
                    rest: b.rest,
                    visible: b.visible,
                    opacity: b.opacity,
                })
            })
            .collect::<Result<Vec<_>, Error>>()
            .map_err(structure)?;
        let rest_order = order(&slot_ids, &model.order, 0).map_err(structure)?;
        if model.clips.is_empty() {
            return Err(Error::Invalid(format!("角色 {id}：至少需要一个动作片段")));
        }
        let ids = Ids {
            character: id,
            joints: &joint_ids,
            slots: &slot_ids,
            owners: &slots,
        };
        let mut clip_ids = BTreeMap::new();
        let mut clips = Vec::with_capacity(model.clips.len());
        for clip in model.clips {
            if clip_ids.insert(clip.id, clips.len()).is_some() {
                return Err(Error::Invalid(format!("角色 {id} 动作 {} 重复", clip.id)));
            }
            clips.push(ids.clip(clip)?);
        }
        let mut character = Self {
            id,
            joints: joints
                .into_iter()
                .map(|(parent, j)| JointDef {
                    id: j.id,
                    parent,
                    rest: j.rest,
                })
                .collect(),
            slots,
            order: rest_order,
            clips,
            default: 0,
            interaction: None,
        };
        if let Some(i) = model.interaction {
            let interaction = character.interaction(i, &clip_ids, &joint_ids, &slot_ids)?;
            character.default = interaction.idle;
            character.interaction = Some(interaction);
        }
        Ok(Arc::new(character))
    }

    fn interaction(
        &self,
        i: Interaction,
        clips: &BTreeMap<u32, usize>,
        joints: &BTreeMap<u32, usize>,
        slots: &BTreeMap<u32, usize>,
    ) -> Result<InteractionDef, Error> {
        let id = self.id;
        let invalid = |s: String| Error::Invalid(format!("角色 {id} 交互：{s}"));
        let &idle = clips
            .get(&i.idle)
            .ok_or_else(|| invalid(format!("缺少默认待机动作 {}", i.idle)))?;
        if !self.clips[idle].looping {
            return Err(invalid(format!("待机动作 {} 必须循环", i.idle)));
        }
        let mut triggers = BTreeSet::new();
        let mut responses = Vec::with_capacity(i.responses.len());
        let mut worst = 0;
        for r in i.responses {
            let t = r.trigger;
            if !triggers.insert(t) {
                return Err(invalid(format!("触发 {t} 重复")));
            }
            let &clip = clips
                .get(&r.clip)
                .ok_or_else(|| invalid(format!("触发 {t} 指向不存在的动作 {}", r.clip)))?;
            let c = &self.clips[clip];
            if c.looping {
                return Err(invalid(format!("触发 {t} 的动作 {} 必须单次播放", r.clip)));
            }
            if r.enter > c.duration {
                return Err(invalid(format!(
                    "触发 {t} 的进入时长 {} 超过动作 {} 的时长 {}",
                    r.enter, r.clip, c.duration
                )));
            }
            let mut writes = BTreeSet::new();
            for p in &r.writes {
                let exists = match *p {
                    Property::Translation(j) | Property::Rotation(j) | Property::Scale(j) => {
                        joints.contains_key(&j)
                    }
                    Property::Attachment(s) | Property::Visibility(s) | Property::Opacity(s) => {
                        slots.contains_key(&s)
                    }
                    Property::Order => true,
                };
                if !exists {
                    return Err(invalid(format!("触发 {t} 的可写属性引用不存在的{p}")));
                }
                if !writes.insert(*p) {
                    return Err(invalid(format!("触发 {t} 的可写属性重复：{p}")));
                }
            }
            let mut arrivals = Vec::new();
            for (p, first) in self.properties(clip) {
                if !writes.contains(&p) {
                    return Err(invalid(format!(
                        "触发 {t} 的动作 {} 写入未声明的属性：{p}",
                        r.clip
                    )));
                }
                if first > 0 && first < r.enter {
                    arrivals.push(first);
                }
            }
            arrivals.sort_unstable();
            arrivals.dedup();
            worst = worst.max(c.burst + 1);
            responses.push(ResponseDef {
                trigger: t,
                clip,
                enter: r.enter,
                exit: r.exit,
                arrivals,
            });
        }
        // 同一演出时刻不可拆分：待机最多一批同刻标记，加回应同刻标记与完成。
        if self.clips[idle].burst + worst > MAX_NOTICES {
            return Err(invalid(format!(
                "同一时刻最多可能产生 {} 条通知，超过 {MAX_NOTICES}",
                self.clips[idle].burst + worst
            )));
        }
        Ok(InteractionDef { idle, responses })
    }

    /// 片段写入的属性及其首键时刻，按轨道类型列出。
    pub(crate) fn properties(&self, clip: usize) -> impl Iterator<Item = (Property, u32)> + '_ {
        let c = &self.clips[clip];
        let j = |i: usize| self.joints[i].id;
        let s = |i: usize| self.slots[i].id;
        c.translation
            .iter()
            .map(move |b| (Property::Translation(j(b.target)), b.keys[0].at))
            .chain(
                c.rotation
                    .iter()
                    .map(move |b| (Property::Rotation(j(b.target)), b.keys[0].at)),
            )
            .chain(
                c.scale
                    .iter()
                    .map(move |b| (Property::Scale(j(b.target)), b.keys[0].at)),
            )
            .chain(
                c.attachment
                    .iter()
                    .map(move |b| (Property::Attachment(s(b.target)), b.keys[0].at)),
            )
            .chain(
                c.visibility
                    .iter()
                    .map(move |b| (Property::Visibility(s(b.target)), b.keys[0].at)),
            )
            .chain(
                c.opacity
                    .iter()
                    .map(move |b| (Property::Opacity(s(b.target)), b.keys[0].at)),
            )
            .chain(c.order.first().map(|k| (Property::Order, k.at)))
    }

    /// 角色标识，旧定义为 0（ADR-035）。
    #[must_use]
    pub fn id(&self) -> u32 {
        self.id
    }
    /// 全部片段，按输入顺序（ADR-035）。
    pub fn clips(&self) -> impl Iterator<Item = ClipInfo> + '_ {
        self.clips.iter().map(|c| ClipInfo {
            id: c.id,
            duration: c.duration,
            looping: c.looping,
            markers: c.markers.len(),
        })
    }
    /// 默认片段：交互待机，或旧定义的唯一片段（ADR-035）。
    #[must_use]
    pub fn default_clip(&self) -> u32 {
        self.clips[self.default].id
    }
    /// 回应预设的触发标识，按输入顺序。无交互时为空（ADR-035）。
    pub fn triggers(&self) -> impl Iterator<Item = u32> + '_ {
        self.interaction
            .iter()
            .flat_map(|i| i.responses.iter().map(|r| r.trigger))
    }
    pub(crate) fn clip_index(&self, clip: u32) -> Result<usize, Error> {
        self.clips
            .iter()
            .position(|c| c.id == clip)
            .ok_or_else(|| Error::Invalid(format!("角色 {} 没有动作 {clip}", self.id)))
    }
    pub(crate) fn slot_index(&self, slot: u32) -> Result<usize, Error> {
        self.slots
            .iter()
            .position(|s| s.id == slot)
            .ok_or_else(|| Error::Invalid(format!("未知插槽 {slot}")))
    }
    pub(crate) fn resolve_order(&self, values: &[u32]) -> Result<Vec<usize>, Error> {
        order(&index(self.slots.iter().map(|s| s.id), "插槽")?, values, 0)
    }
    pub(crate) fn order_of(&self, r: OrderRef) -> &[usize] {
        match r {
            OrderRef::Rest => &self.order,
            OrderRef::Step(c, i) => &self.clips[c].order[i].value,
        }
    }

    /// 写入静止姿态，复用已有容量。
    pub(crate) fn rest(&self, out: &mut Local) {
        out.joints.clear();
        out.joints.extend(self.joints.iter().map(|j| j.rest));
        out.slots.clear();
        out.slots.extend(self.slots.iter().map(|s| SlotLocal {
            attachment: s.rest,
            visible: s.visible,
            opacity: s.opacity,
        }));
        out.order = OrderRef::Rest;
    }

    /// 用片段在 at 处已经到达首键的轨道覆盖 out，并在 mask 中标记。
    pub(crate) fn apply(&self, clip: usize, at: u32, out: &mut Local, mut mask: Option<&mut Mask>) {
        let c = &self.clips[clip];
        let mut mark = |joint: Option<usize>, slot: Option<usize>, bit: u8| {
            if let Some(m) = mask.as_deref_mut() {
                match (joint, slot) {
                    (Some(j), _) => m.joints[j] |= bit,
                    (_, Some(s)) => m.slots[s] |= bit,
                    _ => m.order = true,
                }
            }
        };
        for b in &c.translation {
            if b.keys[0].at <= at {
                let j = &mut out.joints[b.target];
                j.translation = sample(&b.keys, at, j.translation);
                mark(Some(b.target), None, T);
            }
        }
        for b in &c.rotation {
            if b.keys[0].at <= at {
                let j = &mut out.joints[b.target];
                j.rotation = sample(&b.keys, at, j.rotation);
                mark(Some(b.target), None, R);
            }
        }
        for b in &c.scale {
            if b.keys[0].at <= at {
                let j = &mut out.joints[b.target];
                j.scale = sample(&b.keys, at, j.scale);
                mark(Some(b.target), None, S);
            }
        }
        for b in &c.attachment {
            if let Some((_, &v)) = step(&b.keys, at) {
                out.slots[b.target].attachment = v;
                mark(None, Some(b.target), A);
            }
        }
        for b in &c.visibility {
            if let Some((_, &v)) = step(&b.keys, at) {
                out.slots[b.target].visible = v;
                mark(None, Some(b.target), V);
            }
        }
        for b in &c.opacity {
            if b.keys[0].at <= at {
                let s = &mut out.slots[b.target];
                s.opacity = sample(&b.keys, at, s.opacity);
                mark(None, Some(b.target), O);
            }
        }
        if let Some((i, _)) = step(&c.order, at) {
            out.order = OrderRef::Step(clip, i);
            mark(None, None, 0);
        }
    }
}

fn push<T>(tracks: &mut Vec<Bound<T>>, target: usize, keys: Vec<T>) {
    if !keys.is_empty() {
        tracks.push(Bound { target, keys });
    }
}

fn burst(markers: &[Marker]) -> usize {
    markers
        .chunk_by(|a, b| a.at == b.at)
        .map(<[Marker]>::len)
        .max()
        .unwrap_or(0)
}

struct Ids<'a> {
    character: u32,
    joints: &'a BTreeMap<u32, usize>,
    slots: &'a BTreeMap<u32, usize>,
    owners: &'a [SlotDef],
}

impl Ids<'_> {
    fn clip(&self, clip: Clip) -> Result<ClipDef, Error> {
        let (cid, d) = (clip.id, clip.duration);
        let here = format!("角色 {} 动作 {cid}", self.character);
        let invalid = |s: String| Error::Invalid(format!("{here} {s}"));
        if d == 0 {
            return Err(invalid("时长必须为正".into()));
        }
        let mut out = ClipDef {
            id: cid,
            duration: d,
            looping: clip.looping,
            ..ClipDef::default()
        };
        let mut seen = BTreeSet::new();
        for (n, track) in clip.tracks.into_iter().enumerate() {
            let p = track.property();
            let what = format!("轨道 {n}（{p}）");
            if !seen.insert(p) {
                return Err(invalid(format!("{what}与前面的轨道重复")));
            }
            let joint = |id: u32| {
                self.joints
                    .get(&id)
                    .copied()
                    .ok_or_else(|| invalid(format!("{what}引用不存在的关节 {id}")))
            };
            let slot = |id: u32| {
                self.slots
                    .get(&id)
                    .copied()
                    .ok_or_else(|| invalid(format!("{what}引用不存在的插槽 {id}")))
            };
            let check = |keys: &mut dyn Iterator<Item = (u32, Result<(), String>)>| {
                let mut previous = None;
                let mut empty = true;
                for (i, (at, value)) in keys.enumerate() {
                    empty = false;
                    let fail = |why: String| invalid(format!("{what}第 {i} 键（时刻 {at}）{why}"));
                    if at > d {
                        return Err(fail(format!("超出时长 {d}")));
                    }
                    if previous.is_some_and(|p| p >= at) {
                        return Err(fail("未严格递增".into()));
                    }
                    value.map_err(fail)?;
                    previous = Some(at);
                }
                if empty {
                    return Err(invalid(format!("{what}没有关键帧")));
                }
                Ok(())
            };
            let finite2 = |v: Vec2| {
                if v.is_finite() {
                    Ok(())
                } else {
                    Err(format!("数值 {v} 非有限"))
                }
            };
            match track {
                Track::Translation { joint: id, keys } | Track::Scale { joint: id, keys } => {
                    let target = joint(id)?;
                    check(&mut keys.iter().map(|k| (k.at, finite2(k.value))))?;
                    let list = if matches!(p, Property::Translation(_)) {
                        &mut out.translation
                    } else {
                        &mut out.scale
                    };
                    list.push(Bound { target, keys });
                }
                Track::Rotation { joint: id, keys } => {
                    let target = joint(id)?;
                    check(&mut keys.iter().map(|k| {
                        let ok = if k.value.is_finite() {
                            Ok(())
                        } else {
                            Err(format!("数值 {} 非有限", k.value))
                        };
                        (k.at, ok)
                    }))?;
                    out.rotation.push(Bound { target, keys });
                }
                Track::Opacity { slot: id, keys } => {
                    let target = slot(id)?;
                    check(&mut keys.iter().map(|k| {
                        let ok = if (0.0..=1.).contains(&k.value) {
                            Ok(())
                        } else {
                            Err(format!("不透明度 {} 不在 [0,1]", k.value))
                        };
                        (k.at, ok)
                    }))?;
                    out.opacity.push(Bound { target, keys });
                }
                Track::Visibility { slot: id, keys } => {
                    let target = slot(id)?;
                    check(&mut keys.iter().map(|k| (k.at, Ok(()))))?;
                    out.visibility.push(Bound { target, keys });
                }
                Track::Attachment { slot: id, keys } => {
                    let target = slot(id)?;
                    let owner = &self.owners[target];
                    let resolve = |a: u32| -> Result<usize, String> {
                        if let Some(i) = owner.attachments.iter().position(|x| x.id == a) {
                            return Ok(i);
                        }
                        match self
                            .owners
                            .iter()
                            .find(|s| s.attachments.iter().any(|x| x.id == a))
                        {
                            Some(s) => {
                                Err(format!("附件 {a} 属于插槽 {}，不能装在插槽 {id}", s.id))
                            }
                            None => Err(format!("未知附件 {a}")),
                        }
                    };
                    check(
                        &mut keys
                            .iter()
                            .map(|k| (k.at, k.value.map_or(Ok(()), |a| resolve(a).map(drop)))),
                    )?;
                    let keys = keys
                        .into_iter()
                        .map(|k| Step {
                            at: k.at,
                            value: k.value.map(|a| resolve(a).unwrap_or_default()),
                        })
                        .collect();
                    out.attachment.push(Bound { target, keys });
                }
                Track::Order { keys } => {
                    check(&mut keys.iter().map(|k| {
                        let ok = order(self.slots, &k.value, k.at)
                            .map(drop)
                            .map_err(|e| e.to_string());
                        (k.at, ok)
                    }))?;
                    out.order = keys
                        .into_iter()
                        .map(|k| {
                            Ok(Step {
                                at: k.at,
                                value: order(self.slots, &k.value, k.at)?,
                            })
                        })
                        .collect::<Result<_, Error>>()?;
                }
            }
        }
        let mut markers = clip.markers;
        for m in &markers {
            if m.at > d || (clip.looping && m.at == d) {
                return Err(invalid(format!(
                    "标记 {} 越界，时刻 {}，{}",
                    m.id,
                    m.at,
                    if clip.looping {
                        "循环片段须早于时长"
                    } else {
                        "单次片段不得超过时长"
                    }
                )));
            }
        }
        markers.sort_by_key(|m| m.at);
        out.burst = burst(&markers);
        out.markers = markers;
        Ok(out)
    }
}
