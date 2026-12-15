//! 按需读取稀疏键和运行时实际使用的过渡掩码，普通播放不记录额外历史。
use super::*;
use crate::Property;
#[derive(Clone, Copy)]
enum Target {
    Joint(usize, usize),
    Slot(usize, usize),
    Order,
}
impl Target {
    fn active(self, m: &Mask) -> bool {
        match self {
            Self::Joint(j, k) => m.joints[j] & (1 << k) != 0,
            Self::Slot(s, k) => m.slots[s] & (1 << k) != 0,
            Self::Order => m.order,
        }
    }
    fn start(self, b: &Blend) -> u32 {
        match self {
            Self::Joint(j, k) => b.joint_t0[j][k],
            Self::Slot(s, k) => b.slot_t0[s][k],
            Self::Order => b.order_t0,
        }
    }
    fn value(self, c: &Character, v: &Local) -> String {
        match self {
            Self::Joint(j, 0) => format!("{:?}", v.joints[j].translation),
            Self::Joint(j, 1) => format!("{:.1}°", v.joints[j].rotation.to_degrees()),
            Self::Joint(j, _) => format!("{:?}", v.joints[j].scale),
            Self::Slot(s, 0) => format!(
                "{:?}",
                v.slots[s].attachment.map(|i| c.slots[s].attachments[i].id)
            ),
            Self::Slot(s, 1) => v.slots[s].visible.to_string(),
            Self::Slot(s, _) => format!("{:.2}", v.slots[s].opacity),
            Self::Order => format!(
                "{:?}",
                c.order_of(v.order)
                    .iter()
                    .map(|&i| c.slots[i].id)
                    .collect::<Vec<_>>()
            ),
        }
    }
}
impl Character {
    fn target(&self, prop: Property) -> Option<Target> {
        let joint = |id, k| {
            self.joints
                .iter()
                .position(|j| j.id == id)
                .map(|j| Target::Joint(j, k))
        };
        let slot = |id, k| {
            self.slots
                .iter()
                .position(|s| s.id == id)
                .map(|s| Target::Slot(s, k))
        };
        match prop {
            Property::Translation(id) => joint(id, 0),
            Property::Rotation(id) => joint(id, 1),
            Property::Scale(id) => joint(id, 2),
            Property::Attachment(id) => slot(id, 0),
            Property::Visibility(id) => slot(id, 1),
            Property::Opacity(id) => slot(id, 2),
            Property::Order => Some(Target::Order),
        }
    }
    /// 查询选定属性在片段内是否已到首键（UC-22、24）。
    #[must_use]
    pub fn writes(&self, id: u32, at: u32, prop: Property) -> bool {
        let Some(c) = self.clips.iter().find(|c| c.id == id) else {
            return false;
        };
        match self.target(prop) {
            Some(Target::Joint(j, 0)) => c
                .translation
                .iter()
                .any(|b| b.target == j && b.keys[0].at <= at),
            Some(Target::Joint(j, 1)) => c
                .rotation
                .iter()
                .any(|b| b.target == j && b.keys[0].at <= at),
            Some(Target::Joint(j, _)) => {
                c.scale.iter().any(|b| b.target == j && b.keys[0].at <= at)
            }
            Some(Target::Slot(s, 0)) => c
                .attachment
                .iter()
                .any(|b| b.target == s && b.keys[0].at <= at),
            Some(Target::Slot(s, 1)) => c
                .visibility
                .iter()
                .any(|b| b.target == s && b.keys[0].at <= at),
            Some(Target::Slot(s, _)) => c
                .opacity
                .iter()
                .any(|b| b.target == s && b.keys[0].at <= at),
            Some(Target::Order) => c.order.first().is_some_and(|k| k.at <= at),
            None => false,
        }
    }
}
impl Performer {
    /// 按已提交状态检查属性来源与过渡。临时采样目标，不修改播放实例（UC-22、24）。
    #[must_use]
    pub fn source(&self, prop: Property) -> String {
        let c = &self.character;
        let Some(target) = c.target(prop) else {
            return "无此属性".into();
        };
        if matches!(target,Target::Slot(s,0) if self.overrides[s].is_some())
            || (prop == Property::Order && self.order.is_some())
        {
            return "实例覆盖".into();
        }
        let st = self.state;
        let i = self.interaction();
        let base = if c.writes(c.clips[i.idle].id, st.idle.position, prop) {
            "待机"
        } else {
            "静止值"
        };
        let Some(r) = st.reply else {
            return base.into();
        };
        let def = &i.responses[r.response];
        let (t, end) = if st.phase == Phase::Return {
            (st.elapsed, def.exit)
        } else {
            (r.position, def.enter)
        };
        if t < end
            && let Some(b) = st.blend.map(|k| &self.blends[k])
        {
            if !target.active(&b.on) {
                return base.into();
            }
            let reply = target.active(&b.target);
            let mut local = Local::default();
            c.rest(&mut local);
            if reply {
                c.apply(r.clip, r.position, &mut local, None)
            } else {
                c.apply(i.idle, st.idle.position, &mut local, None)
            }
            let from = target.value(c, &b.from);
            let to = target.value(c, &local);
            let t0 = target.start(b);
            let side = if matches!(target, Target::Slot(_, 0 | 1) | Target::Order) {
                if half(t, t0, end) {
                    " · 目标生效"
                } else {
                    " · 起点生效"
                }
            } else {
                ""
            };
            return format!(
                "过渡 {from} → {} {to} · {:.0}%{side}",
                if reply { "回应" } else { base },
                100. * weight(t, t0, end)
            );
        }
        if st.phase == Phase::Active && c.writes(c.clips[r.clip].id, r.position, prop) {
            "回应".into()
        } else {
            base.into()
        }
    }
}
