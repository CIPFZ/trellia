//! 无窗口回放：宿主给出明确的增量与有序控制，输出可逐行比较的记录（G3.6）。
use trellia_animation::{Affine2, Control, Event, Layer, Op, Performer, Phase};

use crate::load::Package;

/// 回放与窗口共用的实例编号。
pub const INSTANCE: u32 = 1;

/// 宿主控制。`Click` 映射为清单中的第一个触发。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// 一次有效点击。
    Click,
    /// 指定触发。
    Trigger(u32),
    /// 取消当前回应。
    Cancel,
    /// 主动替换为指定触发，`None` 为第一个触发。
    Replace(Option<u32>),
    /// 重启当前回应。
    Restart,
    /// 暂停。
    Pause,
    /// 恢复。
    Resume,
    /// 回到初态。
    Reset,
}
impl Action {
    /// 解析 `click`、`trigger=100`、`cancel`、`replace[=100]`、`restart`、`pause`、`resume`、`reset`。
    ///
    /// # Errors
    /// 未知动作或编号无效。
    pub fn parse(s: &str) -> Result<Self, String> {
        let id = |v: &str| v.parse::<u32>().map_err(|e| format!("触发编号 {v}：{e}"));
        Ok(match s.split_once('=') {
            Some(("trigger", v)) => Self::Trigger(id(v)?),
            Some(("replace", v)) => Self::Replace(Some(id(v)?)),
            None => match s {
                "click" => Self::Click,
                "cancel" => Self::Cancel,
                "replace" => Self::Replace(None),
                "restart" => Self::Restart,
                "pause" => Self::Pause,
                "resume" => Self::Resume,
                "reset" => Self::Reset,
                _ => return Err(format!("未知控制 {s}")),
            },
            _ => return Err(format!("未知控制 {s}")),
        })
    }

    /// 解析为演出控制。点击与缺省替换取第一个触发。
    ///
    /// # Errors
    /// 角色没有任何触发。
    pub fn control(self, pkg: &Package) -> Result<Control, String> {
        let first = || {
            pkg.triggers
                .first()
                .map(|t| t.0)
                .ok_or_else(|| "角色没有触发，无法点击".to_owned())
        };
        Ok(match self {
            Self::Click => Control::Trigger(first()?),
            Self::Trigger(t) => Control::Trigger(t),
            Self::Cancel => Control::Cancel,
            Self::Replace(t) => Control::Replace(match t {
                Some(t) => t,
                None => first()?,
            }),
            Self::Restart => Control::Restart,
            Self::Pause => Control::Pause,
            Self::Resume => Control::Resume,
            Self::Reset => Control::Reset,
        })
    }
}

/// 采样哪些帧边界。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Samples {
    /// 每个帧边界。
    All,
    /// 指定时刻，必须落在帧边界上。
    At(Vec<u64>),
}

/// 一次回放的输入。测试输入来自宿主，不写入角色目录。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// 依次循环使用的帧增量，至少一个为正。
    pub steps: Vec<u64>,
    /// 回放终点。
    pub until: u64,
    /// 按时刻排序的控制，同刻保持给定顺序。
    pub ops: Vec<(u64, Action)>,
    /// 采样点。
    pub samples: Samples,
}
impl Script {
    /// 一秒内固定频率的帧增量，余量逐帧累计，总和恰为一秒。频率为零时为空，由 [Self::validate] 拒绝。
    #[must_use]
    pub fn hz(hz: u64) -> Vec<u64> {
        let per = u64::from(trellia_animation::UNITS_PER_SECOND);
        (1..=hz)
            .map(|k| per * k / hz - per * (k - 1) / hz)
            .collect()
    }

    /// 解析命令行参数（不含目录）。
    ///
    /// # Errors
    /// 参数缺失、重复或格式错误。
    pub fn parse(args: &[String]) -> Result<Self, String> {
        let mut steps = None;
        let mut until = None;
        let mut ops = Vec::new();
        let mut samples = Samples::All;
        let mut it = args.iter();
        let num = |v: &str| v.parse::<u64>().map_err(|e| format!("{v}：{e}"));
        let list = |v: &str| v.split(',').map(num).collect::<Result<Vec<_>, _>>();
        while let Some(flag) = it.next() {
            let mut value = || it.next().cloned().ok_or(format!("{flag} 缺少参数"));
            match flag.as_str() {
                "--until" => until = Some(num(&value()?)?),
                "--step" => steps = Some(vec![num(&value()?)?]),
                "--steps" => steps = Some(list(&value()?)?),
                "--hz" => steps = Some(Self::hz(num(&value()?)?)),
                "--op" => {
                    let v = value()?;
                    let (at, action) = v.split_once(':').ok_or(format!("{v} 应为 时刻:控制"))?;
                    ops.push((num(at)?, Action::parse(action)?));
                }
                "--sample" => {
                    let v = value()?;
                    samples = if v == "all" {
                        Samples::All
                    } else {
                        Samples::At(list(&v)?)
                    };
                }
                _ => return Err(format!("未知参数 {flag}")),
            }
        }
        ops.sort_by_key(|o| o.0);
        let script = Self {
            steps: steps.unwrap_or_else(|| vec![120]),
            until: until.ok_or("缺少 --until")?,
            ops,
            samples,
        };
        script.validate()?;
        Ok(script)
    }

    /// 命令行与 [replay] 共用的校验：帧增量非空且至少一个为正，控制按时刻排列。
    ///
    /// # Errors
    /// 违反上述任一条。
    pub fn validate(&self) -> Result<(), String> {
        if self.steps.is_empty() {
            return Err("帧增量为空（频率为零？）".into());
        }
        if !self.steps.iter().any(|&s| s > 0) {
            return Err("帧增量至少要有一个为正".into());
        }
        if let Some(w) = self.ops.windows(2).find(|w| w[1].0 < w[0].0) {
            return Err(format!(
                "控制时刻 {} 排在 {} 之后，应按时刻排列",
                w[1].0, w[0].0
            ));
        }
        Ok(())
    }
}

fn num(v: f32) -> String {
    let s = format!("{v:.6}");
    if s == "-0.000000" {
        "0.000000".into()
    } else {
        s
    }
}

fn phase(p: Phase) -> &'static str {
    match p {
        Phase::Idle => "仅待机",
        Phase::Active => "播放",
        Phase::Return => "淡回",
    }
}

/// 一帧边界上的可比较状态，姿态取本帧与通知一起提交的那一份。
fn sample(p: &Performer, pkg: &Package, t: u64) -> Result<String, String> {
    let s = p.status();
    let mut line = format!(
        "t={t} 待机 {}:{}/{} 阶段={}",
        s.idle_clip,
        s.idle_position,
        s.idle_cycle,
        phase(s.phase)
    );
    if let Some(clip) = s.clip {
        line += &format!(
            " 回应 {clip}:{} 代次={} 权重={}",
            s.position,
            s.generation,
            num(s.weight)
        );
    }
    if s.paused {
        line += " 暂停";
    }
    let pose = p.pose();
    for &id in &pkg.joints {
        let l = pose.local(id).ok_or(format!("关节 {id} 缺失"))?;
        line += &format!(
            " | 关节{id} ({},{}) {}° ({},{})",
            num(l.translation.x),
            num(l.translation.y),
            num(l.rotation.to_degrees()),
            num(l.scale.x),
            num(l.scale.y)
        );
    }
    line += " | 部件";
    for part in pose.parts() {
        line += &format!(" {}:{}", part.slot, part.attachment);
    }
    Ok(line)
}

/// 按脚本回放，返回逐行记录。每帧在候选状态上求姿态，成功才提交并交付通知。
///
/// # Errors
/// 脚本未通过 [Script::validate]、角色没有交互预设、控制无效、推进或姿态失败、采样点未落在帧边界。
pub fn replay(pkg: &Package, script: &Script) -> Result<Vec<String>, String> {
    script.validate()?;
    let mut p = Performer::new(pkg.character.clone(), INSTANCE).map_err(|e| e.to_string())?;
    let mut ops = Vec::with_capacity(script.ops.len());
    for (seq, &(at, action)) in script.ops.iter().enumerate() {
        ops.push(Op {
            instance: INSTANCE,
            seq: seq as u64 + 1,
            at,
            expect: None,
            control: action.control(pkg)?,
        });
    }
    let wanted = |t: u64| match &script.samples {
        Samples::All => true,
        Samples::At(list) => list.contains(&t),
    };
    let mut lines = vec![format!(
        "# 角色 {} {} 实例 {INSTANCE} 终点 {}",
        pkg.character.id(),
        pkg.name,
        script.until
    )];
    let mut hit = Vec::new();
    let (mut t, mut sent, mut frame) = (0u64, 0usize, 0usize);
    let mut first = true;
    let (mut cues, mut completes) = (0usize, 0usize);
    loop {
        // 首帧为零长，只交付时刻 0 的控制；之后每帧交付到其终点为止的控制。
        let dt = if first {
            0
        } else {
            let d = script.steps[frame % script.steps.len()].min(script.until - t);
            frame += 1;
            d
        };
        let end = t + dt;
        let count = ops[sent..].iter().take_while(|o| o.at <= end).count();
        let batch = &ops[sent..sent + count];
        sent += count;
        let out = p
            .advance_with_pose(dt, batch, Affine2::IDENTITY)
            .map_err(|e| format!("t={end} 推进失败：{e}"))?;
        for ack in out.acks {
            let op = &batch[batch.iter().position(|o| o.seq == ack.seq).unwrap_or(0)];
            lines.push(format!(
                "t={end} 操作 {}@{} {:?} → {:?}",
                ack.seq, op.at, op.control, ack.verdict
            ));
        }
        for c in out.cues {
            let layer = match c.layer {
                Layer::Idle => "待机",
                Layer::Response => "回应",
            };
            let what = match c.event {
                Event::Marker(id) => {
                    cues += 1;
                    let name = pkg.cues.get(&id).map_or("", String::as_str);
                    format!("标记 {id} {name}")
                }
                Event::Complete => {
                    completes += 1;
                    "完成".to_owned()
                }
            };
            lines.push(format!(
                "t={} 提示 {layer} 代次={} 动作={} 轮次={} 时刻={} {}",
                c.time,
                c.generation,
                c.clip,
                c.cycle,
                c.at,
                what.trim_end()
            ));
        }
        t = end;
        if (first || dt > 0) && wanted(t) && hit.last() != Some(&t) {
            hit.push(t);
            lines.push(sample(&p, pkg, t)?);
        }
        first = false;
        if t >= script.until {
            break;
        }
    }
    if sent < ops.len() {
        return Err(format!("控制 {} 晚于终点 {}", ops[sent].seq, script.until));
    }
    if let Samples::At(list) = &script.samples
        && let Some(miss) = list.iter().find(|t| !hit.contains(t))
    {
        return Err(format!("采样时刻 {miss} 未落在帧边界"));
    }
    lines.push(format!(
        "# 结束 t={t} 帧 {frame} 标记 {cues} 完成 {completes}"
    ));
    Ok(lines)
}
