//! ADR-030，F4/F5 的输入数据和编译期约束。
use crate::{Affine2, Error, Vec2};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::Arc,
};

/// 局部平移、连续弧度和缩放（F4）。默认单位变换。
#[derive(Clone, Copy, Debug)]
pub struct Transform {
    /// 父空间中的偏移。
    pub translation: Vec2,
    /// Y 向下时正角顺时针。
    pub rotation: f32,
    /// 允许镜像和零缩放。
    pub scale: Vec2,
}
impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: Vec2::ZERO,
            rotation: 0.,
            scale: Vec2::ONE,
        }
    }
}
impl Transform {
    pub(super) fn matrix(self) -> Affine2 {
        Affine2::from_scale_angle_translation(self.scale, self.rotation, self.translation)
    }
    fn valid(self) -> bool {
        self.translation.is_finite() && self.scale.is_finite() && self.rotation.is_finite()
    }
}

/// 到下一键的曲线（F5）。
#[derive(Clone, Copy, Debug)]
pub enum Curve {
    /// 保留当前值。
    Hold,
    /// 按原值插值，旋转不折回最短角。
    Linear,
    /// 三次平滑缓入缓出。
    Smooth,
}
/// 连续属性的一键（F5）。
#[derive(Clone, Copy, Debug)]
pub struct Key<T> {
    /// 片段内整数时刻，可等于时长。
    pub at: u32,
    /// 该时刻的值。
    pub value: T,
    /// 本键到下一键的曲线。
    pub curve: Curve,
}
/// 到达时立即切换并保持的值（F5）。
#[derive(Clone, Copy, Debug)]
pub struct Step<T> {
    /// 生效时刻。
    pub at: u32,
    /// 离散属性值。
    pub value: T,
}

/// 一个关节及其单片段局部轨道（F4/F5）。
#[derive(Clone, Debug)]
pub struct Joint {
    /// 稳定关节标识。
    pub id: u32,
    /// 父关节标识，根为 None。
    pub parent: Option<u32>,
    /// 无轨道与首键前的值。
    pub rest: Transform,
    /// 局部位置键。
    pub translation: Vec<Key<Vec2>>,
    /// 连续弧度键。
    pub rotation: Vec<Key<f32>>,
    /// 局部缩放键。
    pub scale: Vec<Key<Vec2>>,
}
impl Joint {
    /// 创建单位静止关节（F4）。
    #[must_use]
    pub fn new(id: u32, parent: Option<u32>) -> Self {
        Self {
            id,
            parent,
            rest: Transform::default(),
            translation: vec![],
            rotation: vec![],
            scale: vec![],
        }
    }
}

/// 附件使用未裁剪原图像素，图集源矩形由宿主另行绑定（F4）。
#[derive(Clone, Copy, Debug)]
pub struct Attachment {
    /// 稳定附件标识，在整个角色内唯一。
    pub id: u32,
    /// 未裁剪尺寸。
    pub original_size: Vec2,
    /// 原图对齐点，可在裁剪框外。
    pub anchor: Vec2,
    /// 保留区域在原图中的左上角。
    pub crop: Vec2,
    /// 保留区域尺寸。
    pub size: Vec2,
    /// 以对齐点为局部零点的安装变换。
    pub mount: Transform,
}
impl Attachment {
    /// 创建未裁剪、按原尺寸安装的附件（F4）。
    #[must_use]
    pub fn new(id: u32, size: Vec2, anchor: Vec2) -> Self {
        Self {
            id,
            original_size: size,
            anchor,
            crop: Vec2::ZERO,
            size,
            mount: Transform::default(),
        }
    }
}

/// 绑定关节的插槽及其互斥附件（F4/F5）。
#[derive(Clone, Debug)]
pub struct Slot {
    /// 稳定插槽标识。
    pub id: u32,
    /// 绑定的关节标识。
    pub joint: u32,
    /// 可切换的附件。
    pub attachments: Vec<Attachment>,
    /// 初始附件标识，None 表示空槽。
    pub rest: Option<u32>,
    /// 初始可见性。
    pub visible: bool,
    /// 初始不透明度。
    pub opacity: f32,
    /// 离散附件切换，None 表示清空。
    pub changes: Vec<Step<Option<u32>>>,
    /// 可见性键。
    pub visibility: Vec<Step<bool>>,
    /// 不透明度键，值在闭区间 `[0,1]`。
    pub fade: Vec<Key<f32>>,
}
impl Slot {
    /// 创建可见插槽，使用给定初始附件（F4）。
    #[must_use]
    pub fn new(id: u32, joint: u32, attachment: Attachment) -> Self {
        Self {
            id,
            joint,
            attachments: vec![attachment],
            rest: Some(attachment.id),
            visible: true,
            opacity: 1.,
            changes: vec![],
            visibility: vec![],
            fade: vec![],
        }
    }
}

/// 纯演出标记，含义由宿主解释（F5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Marker {
    /// 位置。循环时不得等于时长。
    pub at: u32,
    /// 可重复的提示标识。
    pub id: u32,
}

/// 待校验的角色与一个片段（ADR-030）。同一属性的键须严格递增。
#[derive(Clone, Debug)]
pub struct Definition {
    /// 正时长，单位见 [crate::UNITS_PER_SECOND]。
    pub duration: u32,
    /// 是否循环。
    pub looping: bool,
    /// 输入顺序任意。
    pub joints: Vec<Joint>,
    /// 插槽与附件。
    pub slots: Vec<Slot>,
    /// 从后向前提交的全部插槽标识。
    pub order: Vec<u32>,
    /// 遮挡切换，每键为完整排列。
    pub orders: Vec<Step<Vec<u32>>>,
    /// 可乱序输入，同刻按输入顺序交付。
    pub markers: Vec<Marker>,
}
impl Definition {
    /// 空角色，可用于独立的演出时钟（F5）。
    #[must_use]
    pub fn new(duration: u32, looping: bool) -> Self {
        Self {
            duration,
            looping,
            joints: vec![],
            slots: vec![],
            order: vec![],
            orders: vec![],
            markers: vec![],
        }
    }
}

#[derive(Debug)]
pub(super) struct BoundSlot {
    pub id: u32,
    pub joint: usize,
    pub attachments: Vec<Attachment>,
    pub rest: Option<usize>,
    pub changes: Vec<Step<Option<usize>>>,
    pub visible: bool,
    pub visibility: Vec<Step<bool>>,
    pub opacity: f32,
    pub fade: Vec<Key<f32>>,
}

/// 已校验且可共享的只读定义（ADR-030）。索引不作为持久标识。
#[derive(Debug)]
pub struct Character {
    pub(super) joints: Vec<(Option<usize>, Joint)>,
    pub(super) slots: Vec<BoundSlot>,
    pub(super) order: Vec<usize>,
    pub(super) orders: Vec<Step<Vec<usize>>>,
    pub(super) markers: Vec<Marker>,
    pub(super) duration: u32,
    pub(super) looping: bool,
}

fn times(
    kind: &str,
    id: u32,
    limit: u32,
    keys: impl Iterator<Item = (u32, bool)>,
) -> Result<(), Error> {
    let mut previous = None;
    for (at, valid) in keys {
        if at > limit || previous.is_some_and(|p| p >= at) || !valid {
            return Err(Error::Invalid(format!(
                "{kind} {id} 的键无效或未严格递增，时刻 {at}"
            )));
        }
        previous = Some(at);
    }
    Ok(())
}
fn index(ids: impl Iterator<Item = u32>, kind: &str) -> Result<BTreeMap<u32, usize>, Error> {
    let mut result = BTreeMap::new();
    for (i, id) in ids.enumerate() {
        if result.insert(id, i).is_some() {
            return Err(Error::Invalid(format!("{kind} {id} 重复")));
        }
    }
    Ok(result)
}

fn hierarchy(joints: Vec<Joint>, duration: u32) -> Result<Vec<(Option<usize>, Joint)>, Error> {
    let ids = index(joints.iter().map(|j| j.id), "关节")?;
    let mut children = vec![vec![]; joints.len()];
    let mut queue = VecDeque::new();
    for (i, j) in joints.iter().enumerate() {
        if !j.rest.valid() {
            return Err(Error::Invalid(format!("关节 {} 静止值无效", j.id)));
        }
        times(
            "关节平移",
            j.id,
            duration,
            j.translation.iter().map(|k| (k.at, k.value.is_finite())),
        )?;
        times(
            "关节旋转",
            j.id,
            duration,
            j.rotation.iter().map(|k| (k.at, k.value.is_finite())),
        )?;
        times(
            "关节缩放",
            j.id,
            duration,
            j.scale.iter().map(|k| (k.at, k.value.is_finite())),
        )?;
        if let Some(parent) = j.parent {
            let &p = ids
                .get(&parent)
                .ok_or_else(|| Error::Invalid(format!("关节 {} 缺父 {parent}", j.id)))?;
            children[p].push(i);
        } else {
            queue.push_back((None, i));
        }
    }
    // 非递归拓扑排序，深层定义不消耗递归栈。
    let mut pending: Vec<_> = joints.into_iter().map(Some).collect();
    let mut result = Vec::with_capacity(pending.len());
    while let Some((parent, i)) = queue.pop_front() {
        let next = result.len();
        if let Some(j) = pending[i].take() {
            result.push((parent, j));
            queue.extend(children[i].iter().map(|&c| (Some(next), c)));
        }
    }
    if let Some(j) = pending.iter().flatten().next() {
        return Err(Error::Invalid(format!("关节 {} 的父链成环", j.id)));
    }
    Ok(result)
}

fn bind(
    slot: Slot,
    joints: &BTreeMap<u32, usize>,
    seen: &mut BTreeSet<u32>,
    duration: u32,
) -> Result<BoundSlot, Error> {
    let id = slot.id;
    let joint = *joints
        .get(&slot.joint)
        .ok_or_else(|| Error::Invalid(format!("插槽 {id} 缺关节 {}", slot.joint)))?;
    for a in &slot.attachments {
        if !seen.insert(a.id) {
            return Err(Error::Invalid(format!("插槽 {id} 附件 {} 重复", a.id)));
        }
        if !a.mount.valid()
            || !a.anchor.is_finite()
            || !a.original_size.is_finite()
            || !a.crop.is_finite()
            || !a.size.is_finite()
            || a.crop.min_element() < 0.
            || a.size.min_element() <= 0.
            || !(a.crop.as_dvec2() + a.size.as_dvec2())
                .cmple(a.original_size.as_dvec2())
                .all()
        {
            return Err(Error::Invalid(format!(
                "插槽 {id} 附件 {} 裁剪或安装无效",
                a.id
            )));
        }
    }
    if !(0.0..=1.).contains(&slot.opacity) {
        return Err(Error::Invalid(format!("插槽 {id} 不透明度无效")));
    }
    times(
        "插槽不透明度",
        id,
        duration,
        slot.fade
            .iter()
            .map(|k| (k.at, (0.0..=1.).contains(&k.value))),
    )?;
    times(
        "插槽可见性",
        id,
        duration,
        slot.visibility.iter().map(|k| (k.at, true)),
    )?;
    times(
        "插槽附件",
        id,
        duration,
        slot.changes.iter().map(|k| (k.at, true)),
    )?;
    let ids = index(slot.attachments.iter().map(|a| a.id), "附件")?;
    let resolve = |key| {
        ids.get(&key)
            .copied()
            .ok_or_else(|| Error::Invalid(format!("插槽 {id} 缺附件 {key}")))
    };
    let rest = slot.rest.map(resolve).transpose()?;
    let changes = slot
        .changes
        .into_iter()
        .map(|k| {
            Ok(Step {
                at: k.at,
                value: k.value.map(resolve).transpose()?,
            })
        })
        .collect::<Result<_, Error>>()?;
    Ok(BoundSlot {
        id,
        joint,
        attachments: slot.attachments,
        rest,
        changes,
        visible: slot.visible,
        visibility: slot.visibility,
        opacity: slot.opacity,
        fade: slot.fade,
    })
}

fn order(ids: &BTreeMap<u32, usize>, values: &[u32], at: u32) -> Result<Vec<usize>, Error> {
    let mut seen = BTreeSet::new();
    if values.len() != ids.len() {
        return Err(Error::Invalid(format!("时刻 {at} 的顺序长度不符")));
    }
    values
        .iter()
        .map(|id| {
            ids.get(id)
                .copied()
                .filter(|i| seen.insert(*i))
                .ok_or_else(|| Error::Invalid(format!("时刻 {at} 的顺序含未知或重复插槽 {id}")))
        })
        .collect()
}

impl Character {
    /// 校验角色并生成父先子后的紧凑索引（ADR-030）。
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
        let slots = d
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
        Ok(Arc::new(Self {
            joints,
            slots,
            order: order(&slot_ids, &d.order, 0)?,
            orders,
            markers: d.markers,
            duration: d.duration,
            looping: d.looping,
        }))
    }
    pub(super) fn resolve_order(&self, values: &[u32]) -> Result<Vec<usize>, Error> {
        order(&index(self.slots.iter().map(|s| s.id), "插槽")?, values, 0)
    }
}
