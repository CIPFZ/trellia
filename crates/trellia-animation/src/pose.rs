//! F4 空间合成与 F5 纯属性采样。
use crate::{Affine2, Character, Curve, Error, Key, Step, Transform, Vec2};
use std::ops::{Add, Mul};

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

/// 可复用的采样结果，包含隐藏部件的关节（F4）。
#[derive(Default, Debug, PartialEq)]
pub struct Pose {
    joints: Vec<(u32, Affine2)>,
    parts: Vec<Part>,
}
impl Pose {
    /// 查询关节的逻辑变换（F4）。
    #[must_use]
    pub fn joint(&self, id: u32) -> Option<Affine2> {
        self.joints.iter().find(|j| j.0 == id).map(|j| j.1)
    }
    /// 从后至前的附件。拾取时应反向遍历（F4）。
    #[must_use]
    pub fn parts(&self) -> &[Part] {
        &self.parts
    }
}

fn sample<T: Copy + Mul<f32, Output = T> + Add<Output = T>>(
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

fn step<T>(keys: &[Step<T>], at: u32) -> Option<&T> {
    let end = keys.partition_point(|k| k.at <= at);
    keys[..end].last().map(|k| &k.value)
}

impl Character {
    /// 任意顺序预览 `[0,D]`，不读写播放头，不交付通知（F5）。
    /// # Errors
    /// 超出时长或变换非有限时拒绝采样。
    pub fn sample(&self, at: u32, placement: Affine2, out: &mut Pose) -> Result<(), Error> {
        self.evaluate(at, placement, out, &[], None)
    }
    pub(super) fn evaluate(
        &self,
        at: u32,
        placement: Affine2,
        out: &mut Pose,
        overrides: &[Option<usize>],
        order: Option<&[usize]>,
    ) -> Result<(), Error> {
        out.joints.clear();
        out.parts.clear();
        if at > self.duration || !placement.is_finite() {
            return Err(Error::Invalid(format!("采样时刻 {at} 或放置变换无效")));
        }
        out.joints.reserve(self.joints.len());
        out.parts.reserve(self.slots.len());
        for (parent, j) in &self.joints {
            let local = Transform {
                translation: sample(&j.translation, at, j.rest.translation),
                rotation: sample(&j.rotation, at, j.rest.rotation),
                scale: sample(&j.scale, at, j.rest.scale),
            };
            let world = parent.map_or(placement, |i| out.joints[i].1) * local.matrix();
            if !world.is_finite() {
                out.joints.clear();
                return Err(Error::Invalid(format!("关节 {} 合成溢出", j.id)));
            }
            out.joints.push((j.id, world));
        }
        let order = order.unwrap_or_else(|| step(&self.orders, at).unwrap_or(&self.order));
        for &i in order {
            let s = &self.slots[i];
            if !step(&s.visibility, at).copied().unwrap_or(s.visible) {
                continue;
            }
            let Some(idx) = overrides
                .get(i)
                .copied()
                .flatten()
                .or_else(|| step(&s.changes, at).copied().unwrap_or(s.rest))
            else {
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
                out.parts.clear();
                out.joints.clear();
                return Err(Error::Invalid(format!("附件 {} 合成溢出", a.id)));
            }
            out.parts.push(Part {
                slot: s.id,
                attachment: a.id,
                origin,
                u,
                v,
                opacity: sample(&s.fade, at, s.opacity),
                crop: a.crop,
                size: a.size,
            });
        }
        Ok(())
    }
}
