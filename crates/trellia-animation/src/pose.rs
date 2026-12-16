//! F4 空间合成。所有入口先得到局部属性，再统一做一次层级变换（ADR-030、ADR-035）。
use crate::character::Local;
use crate::{Affine2, Character, Error, Transform, Vec2};

/// 按提交顺序输出的可见附件（F4）。图像与 UV 由宿主解析。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Part {
    /// 稳定插槽标识。
    pub slot: u32,
    /// 稳定附件标识。
    pub attachment: u32,
    /// 保留区域左上角的逻辑位置。
    pub origin: Vec2,
    /// 对应完整保留宽度的向量。
    pub u: Vec2,
    /// 对应完整保留高度的向量。
    pub v: Vec2,
    /// 线性不透明度。
    pub opacity: f32,
    crop: Vec2,
    size: Vec2,
}
impl Part {
    /// 将逻辑点反算回未裁剪原图。右、下边界不含，退化或病态变换返回 None（F4）。
    #[must_use]
    pub fn pick(&self, p: Vec2) -> Option<Vec2> {
        let (u, v) = (self.u.as_dvec2(), self.v.as_dvec2());
        let det = u.perp_dot(v);
        // 相对边长判断，微小的等比缩放仍可逆。
        if !det.is_finite() || det.abs() <= 1e-6 * u.length_squared().max(v.length_squared()) {
            return None;
        }
        let delta = p.as_dvec2() - self.origin.as_dvec2();
        let s = delta.perp_dot(v) / det;
        let t = u.perp_dot(delta) / det;
        if !(0.0..1.).contains(&s) || !(0.0..1.).contains(&t) {
            return None;
        }
        Some(self.crop + self.size * Vec2::new(s as f32, t as f32))
    }
}

/// 完整层序中的当前插槽（UC-21、24）。隐藏和空槽仍可查看。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotState {
    /// 稳定标识（UC-21）。
    pub id: u32,
    /// 当前附件（UC-24）。
    pub attachment: Option<u32>,
    /// 轨道可见性（UC-24）。
    pub visible: bool,
    /// 当前不透明度（UC-24）。
    pub opacity: f32,
}

/// 可复用的采样结果，包含隐藏部件的关节（F4）。
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Pose {
    joints: Vec<(u32, Affine2)>,
    locals: Vec<Transform>,
    parts: Vec<Part>,
    slots: Option<Vec<SlotState>>,
}
impl Pose {
    /// 开启完整插槽检查。普通姿态不分配这份列表（UC-21）。
    #[must_use]
    pub fn inspected() -> Self {
        Self {
            slots: Some(Vec::new()),
            ..Self::default()
        }
    }
    /// 后至前的完整插槽，未开启检查时为空（UC-21）。
    #[must_use]
    pub fn slots(&self) -> &[SlotState] {
        self.slots.as_deref().unwrap_or_default()
    }
    /// 查询关节的逻辑变换（F4）。
    #[must_use]
    pub fn joint(&self, id: u32) -> Option<Affine2> {
        self.joints.iter().find(|j| j.0 == id).map(|j| j.1)
    }
    /// 查询合成后的局部平移、连续弧度与缩放（ADR-035）。
    #[must_use]
    pub fn local(&self, id: u32) -> Option<Transform> {
        let i = self.joints.iter().position(|j| j.0 == id)?;
        self.locals.get(i).copied()
    }
    /// 从后至前的附件。拾取时应反向遍历（F4）。
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
    /// 按绘制逆序找到第一个包含该点、不透明度为正的部件，返回其下标与原图坐标（ADR-035）。
    #[must_use]
    pub fn hit(&self, p: Vec2) -> Option<(usize, Vec2)> {
        self.parts
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, part)| part.opacity > 0.)
            .find_map(|(i, part)| part.pick(p).map(|q| (i, q)))
    }
}

impl Character {
    /// 任意顺序预览默认片段的 `[0,D]`，不读写播放头，不交付通知（F5）。
    /// # Errors
    /// 超出时长或变换非有限时拒绝采样。
    pub fn sample(&self, at: u32, placement: Affine2, out: &mut Pose) -> Result<(), Error> {
        self.sample_index(self.default, at, placement, out, &mut Local::default())
    }
    /// 静默采样指定片段的 `[0,D]`（ADR-035）。
    /// # Errors
    /// 未知片段、超出时长或变换非有限时拒绝采样。
    pub fn sample_clip(
        &self,
        clip: u32,
        at: u32,
        placement: Affine2,
        out: &mut Pose,
    ) -> Result<(), Error> {
        let clip = self.clip_index(clip)?;
        self.sample_index(clip, at, placement, out, &mut Local::default())
    }

    /// 采样单个片段的局部属性后合成。overrides 与 order 为实例覆盖。
    pub(crate) fn sample_index(
        &self,
        clip: usize,
        at: u32,
        placement: Affine2,
        out: &mut Pose,
        local: &mut Local,
    ) -> Result<(), Error> {
        self.sample_with(clip, at, placement, out, local, (&[], None))
    }
    pub(crate) fn sample_with(
        &self,
        clip: usize,
        at: u32,
        placement: Affine2,
        out: &mut Pose,
        local: &mut Local,
        (overrides, order): (&[Option<usize>], Option<&[usize]>),
    ) -> Result<(), Error> {
        out.clear();
        if at > self.clips[clip].duration || !placement.is_finite() {
            return Err(Error::Invalid(format!("采样时刻 {at} 或放置变换无效")));
        }
        self.rest(local);
        self.apply(clip, at, local, None);
        self.world(local, placement, out, overrides, order)
    }

    /// 由局部属性和实例覆盖求世界姿态与可见部件。放置变换须已检查。
    pub(crate) fn world(
        &self,
        local: &Local,
        placement: Affine2,
        out: &mut Pose,
        overrides: &[Option<usize>],
        order: Option<&[usize]>,
    ) -> Result<(), Error> {
        out.clear();
        out.joints.reserve(self.joints.len());
        out.locals.reserve(self.joints.len());
        out.parts.reserve(self.slots.len());
        for (j, l) in self.joints.iter().zip(&local.joints) {
            let world = j.parent.map_or(placement, |i| out.joints[i].1) * l.matrix();
            if !world.is_finite() {
                out.clear();
                return Err(Error::Invalid(format!("关节 {} 合成溢出", j.id)));
            }
            out.joints.push((j.id, world));
            out.locals.push(*l);
        }
        let order = order.unwrap_or_else(|| self.order_of(local.order));
        for &i in order {
            let s = &self.slots[i];
            let state = local.slots[i];
            let binding = overrides.get(i).copied().flatten().or(state.attachment);
            if let Some(slots) = &mut out.slots {
                slots.push(SlotState {
                    id: s.id,
                    attachment: binding.map(|k| s.attachments[k].id),
                    visible: state.visible,
                    opacity: state.opacity,
                });
            }
            if !state.visible {
                continue;
            }
            let Some(idx) = binding else {
                continue;
            };
            let a = &s.attachments[idx];
            let m = out.joints[s.joint].1 * a.mount.matrix();
            let origin = m.transform_point2(a.crop - a.anchor);
            let u = m.matrix2.x_axis * a.size.x;
            let v = m.matrix2.y_axis * a.size.y;
            if !origin.is_finite()
                || !(origin + u).is_finite()
                || !(origin + v).is_finite()
                || !(origin + u + v).is_finite()
            {
                out.clear();
                return Err(Error::Invalid(format!("附件 {} 合成溢出", a.id)));
            }
            out.parts.push(Part {
                slot: s.id,
                attachment: a.id,
                origin,
                u,
                v,
                opacity: state.opacity,
                crop: a.crop,
                size: a.size,
            });
        }
        Ok(())
    }
}

impl Pose {
    pub(crate) fn inspect_slots(&mut self) {
        self.slots.get_or_insert_with(Vec::new);
    }
    fn clear(&mut self) {
        self.joints.clear();
        self.locals.clear();
        self.parts.clear();
        if let Some(slots) = &mut self.slots {
            slots.clear();
        }
    }
}
