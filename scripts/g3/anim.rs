//! G3.7 离线探针。由 build.py 复制为 target 下 trellia-animation 副本的二进制，不进入正式构建。
//! 用法：anim time <场景> <实例数> <秒>，或 anim memory（需链接分配观察器）。
//! G2 场景只用两边都有的旧接口；带 g3 配置时增加兼容、双层与频繁打断。
#![forbid(unsafe_code)]

use std::hint::black_box;
use std::sync::Arc;
use std::time::{Duration, Instant};

use trellia_animation::*;

const JOINTS: u32 = 20;
const SLOTS: u32 = 20;
const DT: u64 = 120;

/// 用分配大小在观察器输出中划分区段。
#[inline(never)]
fn mark(n: usize) {
    black_box(Vec::<u8>::with_capacity(black_box(n)));
}

fn key<T>(at: u32, value: T) -> Key<T> {
    Key {
        at,
        value,
        curve: Curve::Linear,
    }
}
fn angles(phase: f32) -> Vec<Key<f32>> {
    (0..=4)
        .map(|i| key(i * 1800, ((i as f32 + phase) * 1.3).sin() * 0.4))
        .collect()
}
fn offsets() -> Vec<Key<Vec2>> {
    vec![
        key(0, Vec2::ZERO),
        key(3600, Vec2::new(0., -2.)),
        key(7200, Vec2::ZERO),
    ]
}
fn swaps(slot: u32) -> Vec<Step<Option<u32>>> {
    vec![
        Step {
            at: 1800,
            value: Some(slot * 2),
        },
        Step {
            at: 5400,
            value: Some(slot * 2 - 1),
        },
    ]
}
fn joint(id: u32) -> Joint {
    let mut j = Joint::new(id, (id > 1).then_some(id / 2));
    j.rest.translation = Vec2::new(10., -5.);
    j.rest.rotation = 0.1;
    j
}
fn slot(id: u32) -> Slot {
    let mut s = Slot::new(id, id, Attachment::new(id * 2 - 1, Vec2::splat(20.), Vec2::splat(10.)));
    s.attachments
        .push(Attachment::new(id * 2, Vec2::splat(20.), Vec2::splat(10.)));
    s
}

/// G2 单片段：20 关节各有旋转与平移，20 插槽各换两次附件，每轮两个标记。
fn legacy(markers: bool) -> Arc<Character> {
    let mut d = Definition::new(7200, true);
    for id in 1..=JOINTS {
        let mut j = joint(id);
        j.rotation = angles(id as f32);
        j.translation = offsets();
        d.joints.push(j);
    }
    for id in 1..=SLOTS {
        let mut s = slot(id);
        s.changes = swaps(id);
        d.slots.push(s);
    }
    d.order = (1..=SLOTS).collect();
    if markers {
        d.markers = vec![Marker { at: 0, id: 1 }, Marker { at: 3600, id: 2 }];
    }
    Character::compile(d).unwrap()
}

/// 1 ns 精度的固定直方图，超出范围的样本另存，内存不随测量时长增长。
struct Samples {
    bins: Vec<u32>,
    over: Vec<u64>,
    count: u64,
    sum: u64,
}
impl Samples {
    fn new() -> Self {
        Self {
            bins: vec![0; 1 << 18],
            over: Vec::new(),
            count: 0,
            sum: 0,
        }
    }
    fn push(&mut self, ns: u64) {
        match self.bins.get_mut(ns as usize) {
            Some(b) => *b += 1,
            None => self.over.push(ns),
        }
        self.count += 1;
        self.sum += ns;
    }
    fn quantile(&mut self, p: f64) -> u64 {
        let rank = ((self.count - 1) as f64 * p).round() as u64;
        let mut seen = 0;
        for (ns, &c) in self.bins.iter().enumerate() {
            seen += u64::from(c);
            if seen > rank {
                return ns as u64;
            }
        }
        self.over.sort_unstable();
        self.over[(rank - seen) as usize]
    }
    fn max(&mut self) -> u64 {
        self.quantile(1.)
    }
}

/// 预热 2 秒后连续测量；每帧计整批实例的推进、标记与世界姿态，单位 ns。
fn measure(name: &str, n: usize, secs: u64, mut frame: impl FnMut(u64) -> usize) {
    let mut i = 0;
    let warm = Instant::now();
    while warm.elapsed() < Duration::from_secs(2) {
        black_box(frame(i));
        i += 1;
    }
    let mut s = Samples::new();
    let start = Instant::now();
    let mut parts = 0;
    while start.elapsed() < Duration::from_secs(secs) {
        let t = Instant::now();
        parts = black_box(frame(i));
        s.push(t.elapsed().as_nanos() as u64);
        i += 1;
    }
    let total = start.elapsed();
    let mean = s.sum as f64 / s.count as f64;
    let (p50, p95, p99, max) = (s.quantile(0.5), s.quantile(0.95), s.quantile(0.99), s.max());
    println!(
        "{{\"scenario\":\"{name}\",\"instances\":{n},\"frames\":{},\"seconds\":{:.3},\"p50\":{},\"p95\":{},\"p99\":{},\"max\":{},\"mean\":{mean:.1},\"parts\":{parts}}}",
        s.count,
        total.as_secs_f64(),
        p50,
        p95,
        p99,
        max
    );
}

fn place(k: usize) -> Affine2 {
    Affine2::from_translation(Vec2::new((k % 10) as f32 * 90., (k / 10) as f32 * 60.))
}

fn time_legacy(n: usize, secs: u64) {
    let c = legacy(true);
    let mut players: Vec<Player> = (0..n).map(|_| Player::new(c.clone())).collect();
    for (k, p) in players.iter_mut().enumerate() {
        p.seek((k as u32 * 997) % 7200).unwrap();
    }
    measure("g2", n, secs, |_| {
        let mut parts = 0;
        for (k, p) in players.iter_mut().enumerate() {
            black_box(p.advance(DT).unwrap().len());
            parts += p.evaluate(place(k)).unwrap().parts().len();
        }
        parts
    });
}

#[cfg(g3)]
mod g3 {
    use super::*;

    pub const IDLE: u32 = 10;
    pub const CLICK: u32 = 100;

    /// 待机与前述 G2 片段相同；回应覆盖后 10 个关节旋转与后 10 个插槽附件。
    pub fn model(clips: u32, markers: bool) -> Model {
        let mut idle = Clip::new(IDLE, 7200, true);
        for id in 1..=JOINTS {
            idle.tracks.push(Track::Rotation {
                joint: id,
                keys: angles(id as f32),
            });
            idle.tracks.push(Track::Translation {
                joint: id,
                keys: offsets(),
            });
        }
        for id in 1..=SLOTS {
            idle.tracks.push(Track::Attachment {
                slot: id,
                keys: swaps(id),
            });
        }
        if markers {
            idle.markers = vec![Marker { at: 0, id: 1 }, Marker { at: 3600, id: 2 }];
        }
        let mut list = vec![idle];
        let mut writes = Vec::new();
        for c in 1..clips {
            let mut wave = Clip::new(IDLE + c * 10, 7200, false);
            for id in 11..=JOINTS {
                wave.tracks.push(Track::Rotation {
                    joint: id,
                    keys: angles(id as f32 + c as f32),
                });
            }
            for id in 11..=SLOTS {
                wave.tracks.push(Track::Attachment {
                    slot: id,
                    keys: swaps(id),
                });
            }
            if markers {
                wave.markers = vec![Marker { at: 1800, id: 3 }];
            }
            list.push(wave);
        }
        if clips > 1 {
            writes.extend((11..=JOINTS).map(Property::Rotation));
            writes.extend((11..=SLOTS).map(Property::Attachment));
        }
        Model {
            id: 1,
            joints: (1..=JOINTS).map(joint).collect(),
            slots: (1..=SLOTS).map(slot).collect(),
            order: (1..=SLOTS).collect(),
            clips: list,
            interaction: Some(Interaction {
                idle: IDLE,
                responses: (1..clips)
                    .map(|c| Response {
                        trigger: CLICK + c - 1,
                        clip: IDLE + c * 10,
                        enter: 360,
                        exit: 720,
                        writes: writes.clone(),
                    })
                    .collect(),
            }),
        }
    }

    pub fn op(k: usize, seq: u64, at: u64, control: Control) -> Op {
        Op {
            instance: k as u32,
            seq,
            at,
            expect: None,
            control,
        }
    }

    /// 让世界姿态溢出的放置，用于失败与重试场景。
    fn overflow() -> Affine2 {
        Affine2::from_scale(Vec2::splat(1e38))
    }

    /// 每帧一次带姿态推进；静默预览与失败重试场景用对应入口，ops 相同。
    fn step(name: &str, p: &mut Performer, ops: &[Op], at: Affine2) -> usize {
        match name {
            "rehearse" => p.rehearse_with_pose(DT, ops, at).unwrap().parts().len(),
            "retry" => {
                // 先以溢出放置失败（不提交），再携同一输入重试成功。
                assert!(p.advance_with_pose(DT, ops, overflow()).is_err());
                let f = p.advance_with_pose(DT, ops, at).unwrap();
                black_box(f.cues.len());
                f.pose.parts().len()
            }
            _ => {
                // 与窗口相同的原子路径：推进、候选姿态与通知一起提交。
                let f = p.advance_with_pose(DT, ops, at).unwrap();
                black_box(f.cues.len());
                f.pose.parts().len()
            }
        }
    }

    /// 双层持续回应（每帧尝试触发，空闲即接受）、每 10 帧主动替换、静默预览或每帧失败后重试。
    pub fn time(name: &str, n: usize, secs: u64) {
        let c = Character::build(model(2, true)).unwrap();
        let mut list: Vec<Performer> = (0..n)
            .map(|k| Performer::new(c.clone(), k as u32).unwrap())
            .collect();
        for (k, p) in list.iter_mut().enumerate() {
            p.rehearse((k as u64 * 997) % 7200, &[]).unwrap();
        }
        let replace = name == "interrupt";
        let mut ops = Vec::with_capacity(1);
        measure(name, n, secs, |i| {
            let mut parts = 0;
            for (k, p) in list.iter_mut().enumerate() {
                ops.clear();
                let at = p.status().time;
                if !replace {
                    ops.push(op(k, i + 1, at, Control::Trigger(CLICK)));
                } else if (i + k as u64) % 10 == 0 {
                    ops.push(op(k, i + 1, at, Control::Replace(CLICK)));
                }
                parts += step(name, p, &ops, place(k));
            }
            parts
        });
    }

    /// 共享结构与每实例字节、稳态分配、反复替换后的留存。
    pub fn memory() {
        for clips in [1u32, 10, 50] {
            // 模型在 build 中被消耗并释放，区段差值即编译后的共享结构。
            mark(131071);
            let c = Character::build(model(clips, true)).unwrap();
            mark(131069);
            let mut p = Performer::new(c.clone(), 1).unwrap();
            mark(131063);
            // 前两次带姿态推进：交替使用的两份姿态缓冲各自达到稳态大小。
            for _ in 0..2 {
                black_box(p.advance_with_pose(DT, &[], place(1)).unwrap().pose.parts().len());
            }
            mark(131019);
            eprintln!("clips={clips}");
            drop(p);
            drop(c);
        }
        for markers in [false, true] {
            let c = Character::build(model(2, markers)).unwrap();
            let mut p = Performer::new(c, 1).unwrap();
            let mut ops = Vec::with_capacity(1);
            let mut frame = |i: u64, p: &mut Performer| {
                ops.clear();
                let at = p.status().time;
                ops.push(op(1, i + 1, at, Control::Trigger(CLICK)));
                let f = p.advance_with_pose(DT, &ops, place(1)).unwrap();
                black_box((f.cues.len(), f.pose.parts().len()));
            };
            for i in 0..1000 {
                frame(i, &mut p);
            }
            mark(131059);
            for i in 1000..11_000 {
                frame(i, &mut p);
            }
            mark(131057);
            eprintln!("steady markers={markers}");
        }
        let c = Character::build(model(2, true)).unwrap();
        let mut p = Performer::new(c, 1).unwrap();
        for i in 0..100 {
            let at = p.status().time;
            p.advance_with_pose(DT, &[op(1, i + 1, at, Control::Replace(CLICK))], place(1))
                .unwrap();
        }
        mark(131053);
        for i in 100..10_100 {
            let at = p.status().time;
            let f = p
                .advance_with_pose(DT, &[op(1, i + 1, at, Control::Replace(CLICK))], place(1))
                .unwrap();
            black_box(f.pose.parts().len());
        }
        mark(131051);
        // 第二批：确认不随替换次数增长。
        for i in 10_100..20_100 {
            let at = p.status().time;
            let f = p
                .advance_with_pose(DT, &[op(1, i + 1, at, Control::Replace(CLICK))], place(1))
                .unwrap();
            black_box(f.pose.parts().len());
        }
        mark(131049);
        eprintln!("replace generation={}", p.status().generation);
        // 静默预览与每帧失败后重试的稳态。
        for name in ["rehearse", "retry"] {
            let c = Character::build(model(2, true)).unwrap();
            let mut p = Performer::new(c, 1).unwrap();
            let mut frame = |i: u64, p: &mut Performer| {
                let at = p.status().time;
                let ops = [op(1, i + 1, at, Control::Trigger(CLICK))];
                black_box(step(name, p, &ops, place(1)));
            };
            for i in 0..1000 {
                frame(i, &mut p);
            }
            mark(131017);
            for i in 1000..11_000 {
                frame(i, &mut p);
            }
            mark(131013);
            eprintln!("steady {name} t={}", p.status().time);
        }
    }
}

/// 旧入口的结构与每实例字节，两边相同的区段标记。
fn memory_legacy() {
    mark(131047);
    let c = legacy(true);
    mark(131041);
    let p = Player::new(c.clone());
    mark(131039);
    drop(p);
    drop(c);
    let c = legacy(false);
    let mut p = Player::new(c);
    for _ in 0..1000 {
        black_box(p.advance(DT).unwrap().len());
        black_box(p.evaluate(place(1)).unwrap().parts().len());
    }
    mark(131033);
    for _ in 0..10_000 {
        black_box(p.advance(DT).unwrap().len());
        black_box(p.evaluate(place(1)).unwrap().parts().len());
    }
    mark(131029);
    eprintln!("legacy");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        ["time", scenario, n, secs] => {
            let (n, secs) = (n.parse().unwrap(), secs.parse().unwrap());
            match *scenario {
                "g2" => time_legacy(n, secs),
                #[cfg(g3)]
                "dual" | "interrupt" | "rehearse" | "retry" => g3::time(scenario, n, secs),
                _ => panic!("此构建没有场景 {scenario}"),
            }
        }
        ["memory"] => {
            memory_legacy();
            #[cfg(g3)]
            g3::memory();
        }
        ["sizes"] => {
            println!(
                "{{\"Pose\":{},\"Player\":{}{}}}",
                std::mem::size_of::<Pose>(),
                std::mem::size_of::<Player>(),
                if cfg!(g3) { sizes_g3() } else { String::new() }
            );
        }
        _ => panic!("用法：time 场景 实例数 秒 | memory | sizes"),
    }
}

fn sizes_g3() -> String {
    #[cfg(g3)]
    {
        format!(",\"Performer\":{}", std::mem::size_of::<Performer>())
    }
    #[cfg(not(g3))]
    String::new()
}
