//! A2 独立无窗口测量进程。仅由 run.py 离线链接，普通构建不包含此文件。
#![forbid(unsafe_code)]

use std::io::{self, Write};
use std::time::{Duration, Instant};
use trellia::prelude::*;

fn setup(case: &str) -> HeadlessRunner {
    if case == "sprites" {
        return HeadlessRunner::new(sprites::build_app(1000));
    }
    assert!(matches!(case, "battle" | "paused"));
    let mut runner = HeadlessRunner::new(lane_demo::build_app(42));
    if case == "paused" {
        // 在同一对局状态进入暂停，再预热整整 10 秒。
        for frame in 1..=600 {
            step(&mut runner, "battle", frame);
        }
        runner.press_key(Key::Escape);
    }
    runner
}

fn step(runner: &mut HeadlessRunner, case: &str, frame: u64) {
    match (case, frame) {
        ("battle", 1) => runner.click(lane_demo::cell_click_pos(0)),
        ("battle", 400) => runner.click(lane_demo::cell_click_pos(1)),
        _ => {
            assert!(!runner.frame().exit_requested);
        }
    }
}

// 让外部采样器读取进程计数器。整个采集区间内不写逐帧文件。
fn boundary(label: &str) -> io::Result<()> {
    println!("{label}");
    io::stdout().flush()?;
    let mut ack = String::new();
    io::stdin().read_line(&mut ack)?;
    assert_eq!(ack, "ok\n");
    Ok(())
}

fn main() -> io::Result<()> {
    let case = std::env::args().nth(1).expect("缺少场景");
    let mut runner = setup(&case);
    let mut rows = Vec::with_capacity(1800);
    let mut last = Instant::now();
    for (offset, count, label) in [(0, 600, "warmup"), (600, 1800, "start")] {
        boundary(label)?;
        let epoch = Instant::now();
        for index in 0..count {
            let frame = offset + index + 1;
            let begin = Instant::now();
            step(&mut runner, &case, frame);
            let elapsed = begin.elapsed().as_nanos();
            let world = runner.app().world();
            let time = world.resources.expect::<Time>();
            let scene = world
                .resources
                .expect::<SceneStack>()
                .top_name()
                .expect("缺少场景");
            if offset > 0 {
                rows.push((
                    frame,
                    begin.duration_since(epoch).as_nanos(),
                    elapsed,
                    begin.duration_since(last).as_nanos(),
                    time.fixed_tick,
                    scene,
                    runner.last_draw_list().len(),
                ));
            }
            last = begin;
            // 按绝对期限唤醒，等待时间在单帧计时之外，不改变传给引擎的 dt。
            let deadline = epoch + Duration::from_nanos((index + 1) * 1_000_000_000 / 60);
            std::thread::sleep(deadline.saturating_duration_since(Instant::now()));
        }
    }
    boundary("done")?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(
        out,
        "frame,start_ns,frame_ns,interval_ns,tick,scene,commands"
    )?;
    for (frame, start, elapsed, interval, tick, scene, cmds) in rows {
        writeln!(
            out,
            "{frame},{start},{elapsed},{interval},{tick},{scene},{cmds}"
        )?;
    }
    out.flush()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workloads_match_examples() {
        for (case, scene, tick) in [
            ("sprites", "Sprites", 2400),
            ("battle", "Battle", 2400),
            ("paused", "Paused", 601),
        ] {
            let mut runner = setup(case);
            for frame in 1..=2400 {
                step(&mut runner, case, frame);
            }
            let world = runner.app().world();
            assert_eq!(
                world.resources.expect::<SceneStack>().top_name(),
                Some(scene)
            );
            assert_eq!(world.resources.expect::<Time>().fixed_tick, tick);
            if case == "sprites" {
                assert_eq!(
                    runner
                        .last_draw_list()
                        .iter()
                        .filter(|c| matches!(c.kind, DrawKind::Sprite { .. }))
                        .count(),
                    1000
                );
            } else {
                assert_eq!(world.query::<&lane_demo::rules::Turret>().iter().count(), 2);
            }
        }
    }
}
