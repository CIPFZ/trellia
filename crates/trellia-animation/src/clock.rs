//! F5：精确有理余量与有界的未回绕区间查询。
use crate::character::Local;
use crate::{Affine2, Character, Error, MAX_NOTICES, Marker, Pose};
use std::sync::Arc;

/// 演出通知，不参与固定步规则（F5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// 定义中的标记标识。
    Marker(u32),
    /// 单次正播自然到达末端。
    Complete,
}
/// 由宿主按播放器区分，批内以返回顺序为准（F5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Notice {
    /// 实例内有效推进序号，重启不复用。
    pub step: u64,
    /// 有符号轮次，可倒放过起点。
    pub cycle: i64,
    /// 标记或完成的片段内时刻。
    pub at: u32,
    /// 具体事件。
    pub event: Event,
}

#[derive(Clone, Copy)]
pub(crate) struct Fraction {
    num: u64,
    den: u64,
}
impl Fraction {
    pub(crate) const ZERO: Self = Self { num: 0, den: 1 };
    // 先拆出整部，再以 u128 计算不超过 96 位的公分母。
    pub(crate) fn shift(
        self,
        dt: u64,
        speed: (u32, u32),
        reverse: bool,
    ) -> Result<(i128, Self), Error> {
        let scale = u128::from(speed.1);
        let delta = u128::from(dt) * u128::from(speed.0);
        let whole = (delta / scale) as i128;
        let den = u128::from(self.den) * scale;
        let start = u128::from(self.num) * scale;
        let add = delta % scale * u128::from(self.den);
        let (whole, num) = if reverse {
            if start < add {
                (-whole - 1, start + den - add)
            } else {
                (-whole, start - add)
            }
        } else {
            (whole + ((start + add) / den) as i128, (start + add) % den)
        };
        if num == 0 {
            return Ok((whole, Self::ZERO));
        }
        let (mut a, mut b) = (den, num);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let den = u64::try_from(den / a).map_err(|_| Error::Overflow)?;
        Ok((
            whole,
            Self {
                num: (num / a) as u64,
                den,
            },
        ))
    }
}

/// 标记在未回绕时间上的序号：此前（含 t）共有多少条标记（ADR-030）。
pub(crate) fn rank(markers: &[Marker], round: i64, t: u32) -> i128 {
    i128::from(round) * markers.len() as i128 + markers.partition_point(|m| m.at <= t) as i128
}

/// 单片段播放实例。共享只读定义，独占时钟、姿态和交付缓冲（ADR-030）。
pub struct Player {
    character: Arc<Character>,
    clip: usize,
    local: Local,
    position: u32,
    cycle: i64,
    speed: (u32, u32),
    remainder: Fraction,
    initial: bool,
    step: u64,
    notices: Vec<Notice>,
    overrides: Vec<Option<usize>>,
    order: Option<Vec<usize>>,
    pose: Pose,
    staged: Pose,
    /// 暂停不消耗余量或初次进入（F5）。
    pub paused: bool,
    /// 倒放只改变位置，不产生通知（F5）。
    pub reverse: bool,
}
impl Player {
    /// 从零开始正播默认片段，默认一倍速（F5）。
    #[must_use]
    pub fn new(character: Arc<Character>) -> Self {
        let clip = character.default;
        Self::at_clip(character, clip)
    }
    /// 播放同一角色的指定片段，语义与 [Self::new] 相同（ADR-035）。
    /// # Errors
    /// 角色没有该片段时返回错误。
    pub fn with_clip(character: Arc<Character>, clip: u32) -> Result<Self, Error> {
        let clip = character.clip_index(clip)?;
        Ok(Self::at_clip(character, clip))
    }
    fn at_clip(character: Arc<Character>, clip: usize) -> Self {
        Self {
            overrides: vec![None; character.slots.len()],
            character,
            clip,
            local: Local::default(),
            position: 0,
            cycle: 0,
            speed: (1, 1),
            remainder: Fraction::ZERO,
            initial: true,
            step: 0,
            notices: vec![],
            order: None,
            pose: Pose::default(),
            staged: Pose::default(),
            paused: false,
            reverse: false,
        }
    }
    /// 当前片段内时间，舍去不足一单位的小数（F5）。
    #[must_use]
    pub fn position(&self) -> u32 {
        self.position
    }
    /// 当前轮次（F5）。
    #[must_use]
    pub fn cycle(&self) -> i64 {
        self.cycle
    }
    /// 修改非负分数速度，原分数余量保持不变（F5）。
    /// # Errors
    /// 分母为零时拒绝修改。
    pub fn set_speed(&mut self, num: u32, den: u32) -> Result<(), Error> {
        if den == 0 {
            return Err(Error::Invalid("速度分母为零".into()));
        }
        self.speed = (num, den);
        Ok(())
    }
    /// 定位到 `[0,D]`，取消初次进入并重置轮次、余量。循环的 D 映射到零（F5）。
    /// # Errors
    /// 位置大于时长时保持原状态。
    pub fn seek(&mut self, at: u32) -> Result<(), Error> {
        let c = &self.character.clips[self.clip];
        if at > c.duration {
            return Err(Error::Invalid(format!("定位时刻 {at} 越界")));
        }
        self.position = if c.looping { at % c.duration } else { at };
        self.cycle = 0;
        self.initial = false;
        self.remainder = Fraction::ZERO;
        Ok(())
    }
    /// 用原速度从头正向重播，清除暂停，保留实例外观（F5）。
    pub fn restart(&mut self) {
        self.position = 0;
        self.cycle = 0;
        self.remainder = Fraction::ZERO;
        self.initial = true;
        self.paused = false;
        self.reverse = false;
    }
    /// 覆盖本实例某插槽的附件，None 恢复轨道控制（F4）。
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
    /// 用完整插槽排列覆盖本实例的遮挡顺序，None 恢复轨道（F4）。
    /// # Errors
    /// 未知、重复或缺少插槽时保持原覆盖。
    pub fn set_order(&mut self, order: Option<&[u32]>) -> Result<(), Error> {
        self.order = order.map(|o| self.character.resolve_order(o)).transpose()?;
        Ok(())
    }
    /// 为后续姿态保留完整层序（UC-21）。
    pub fn inspect_slots(&mut self) {
        self.pose.inspect_slots();
        self.staged.inspect_slots();
    }
    /// 最后一次成功求值的画面（UC-21）。
    #[must_use]
    pub fn pose(&self) -> &Pose {
        &self.pose
    }
    /// 使用当前时刻和覆盖求姿态，复用实例缓冲，不交付通知（F4/F5）。
    /// # Errors
    /// 放置或合成非有限时拒绝输出。
    pub fn evaluate(&mut self, placement: Affine2) -> Result<&Pose, Error> {
        self.evaluate_at(self.position, placement)?;
        Ok(&self.pose)
    }
    fn evaluate_at(&mut self, position: u32, placement: Affine2) -> Result<(), Error> {
        self.character.sample_with(
            self.clip,
            position,
            placement,
            &mut self.staged,
            &mut self.local,
            (&self.overrides, self.order.as_deref()),
        )?;
        std::mem::swap(&mut self.pose, &mut self.staged);
        Ok(())
    }

    /// 推进宿主提供的非负时长并返回本次有序通知（F5）。
    /// # Errors
    /// 整数溢出或超过 [MAX_NOTICES] 时整个增量未消费。
    pub fn advance(&mut self, dt: u64) -> Result<&[Notice], Error> {
        self.commit(dt, None)
    }
    /// 时钟、姿态与有序通知一起提交，失败后允许原样重试（UC-22～24）。
    /// # Errors
    /// 超预算、时钟或世界变换溢出时保留原位置、余量与画面。
    pub fn advance_with_pose(&mut self, dt: u64, placement: Affine2) -> Result<&[Notice], Error> {
        self.commit(dt, Some(placement))
    }
    fn commit(&mut self, dt: u64, placement: Option<Affine2>) -> Result<&[Notice], Error> {
        if self.paused || dt == 0 || self.speed.0 == 0 {
            if let Some(p) = placement {
                self.evaluate_at(self.position, p)?;
            }
            return Ok(&[]);
        }
        let c = &self.character.clips[self.clip];
        let d = i128::from(c.duration);
        let (delta, mut frac) = self.remainder.shift(dt, self.speed, self.reverse)?;
        let start = i128::from(self.cycle) * d + i128::from(self.position);
        let mut end = start + delta;
        if !c.looping {
            if end < 0 || end >= d {
                frac = Fraction::ZERO;
            }
            end = end.clamp(0, d);
        }
        let (cycle, pos) = if c.looping {
            (
                i64::try_from(end.div_euclid(d)).map_err(|_| Error::Overflow)?,
                end.rem_euclid(d) as u32,
            )
        } else {
            (0, end as u32)
        };
        let step = self.step.checked_add(1).ok_or(Error::Overflow)?;
        self.notices.clear();
        if !self.reverse {
            // 将两端映射到有序标记流中的序号，工作量只与交付条数相关。
            let n = c.markers.len() as i128;
            let first = if self.initial {
                0
            } else {
                rank(&c.markers, self.cycle, self.position)
            };
            let last = rank(&c.markers, cycle, pos);
            let complete = !c.looping && self.position < c.duration && pos == c.duration;
            if last - first + i128::from(complete) > MAX_NOTICES as i128 {
                return Err(Error::TooManyNotices);
            }
            for i in first..last {
                let m = c.markers[i.rem_euclid(n) as usize];
                self.notices.push(Notice {
                    step,
                    cycle: i.div_euclid(n) as i64,
                    at: m.at,
                    event: Event::Marker(m.id),
                });
            }
            if complete {
                self.notices.push(Notice {
                    step,
                    cycle: 0,
                    at: pos,
                    event: Event::Complete,
                });
            }
        }
        if let Some(p) = placement {
            self.evaluate_at(pos, p)?;
        }
        self.initial = false;
        self.cycle = cycle;
        self.position = pos;
        self.remainder = frac;
        self.step = step;
        Ok(&self.notices)
    }
}
