//! G3.7：真实小狐狸目录的回放表、分段一致性、打断、A10 拾取与窗口路径一致（ADR-036）。
use std::path::{Path, PathBuf};

use character_player::{Action, Budget, Package, Samples, Script, open, pick, replay};
use trellia_animation::{Affine2, Performer, Vec2};

fn fox_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox")
}
fn fox() -> Package {
    open(&fox_dir(), &Budget::default()).unwrap()
}

/// 复制样例并改写清单中的一段文字，用于构造变体。
fn variant(name: &str, from: &str, to: &str) -> Package {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("g3-replay")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("images")).unwrap();
    for e in std::fs::read_dir(fox_dir().join("images")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dir.join("images").join(e.file_name())).unwrap();
    }
    let text = std::fs::read_to_string(fox_dir().join("character.ron")).unwrap();
    assert!(text.contains(from), "样例中找不到 {from}");
    std::fs::write(dir.join("character.ron"), text.replacen(from, to, 1)).unwrap();
    open(&dir, &Budget::default()).unwrap()
}

fn run(pkg: &Package, steps: Vec<u64>, until: u64, ops: &[(u64, Action)]) -> Vec<String> {
    let script = Script {
        steps,
        until,
        ops: ops.to_vec(),
        samples: Samples::All,
    };
    replay(pkg, &script).unwrap()
}

/// 采样行：时刻、待机相位、阶段、躯干纵向偏移、肘角、腕角、眼睛、手型。
#[derive(Debug, PartialEq)]
struct Row {
    t: u64,
    idle: u32,
    phase: String,
    torso: f32,
    elbow: f32,
    wrist: f32,
    eyes: u32,
    hand: u32,
}

fn field<'a>(line: &'a str, key: &str) -> &'a str {
    let rest = &line[line
        .find(key)
        .unwrap_or_else(|| panic!("{line} 缺少 {key}"))
        + key.len()..];
    rest.split([' ', '|']).next().unwrap()
}
fn joint(line: &str, id: u32) -> (f32, f32) {
    let s = field(line, &format!("关节{id} ("));
    let y = s.split(',').nth(1).unwrap().trim_end_matches(')');
    let r = line[line.find(&format!("关节{id} (")).unwrap()..]
        .split(' ')
        .nth(2)
        .unwrap()
        .trim_end_matches('°');
    (y.parse().unwrap(), r.parse().unwrap())
}
fn rows(lines: &[String]) -> Vec<Row> {
    lines
        .iter()
        .filter(|l| l.contains(" 待机 ") && l.contains("部件"))
        .map(|l| {
            let parts: Vec<(u32, u32)> = l[l.find("部件").unwrap() + "部件".len()..]
                .split_whitespace()
                .map(|p| {
                    let (s, a) = p.split_once(':').unwrap();
                    (s.parse().unwrap(), a.parse().unwrap())
                })
                .collect();
            let att = |slot| parts.iter().find(|p| p.0 == slot).unwrap().1;
            Row {
                t: field(l, "t=").parse().unwrap(),
                idle: field(l, "待机 10:")
                    .split('/')
                    .next()
                    .unwrap()
                    .parse()
                    .unwrap(),
                phase: field(l, "阶段=").to_owned(),
                torso: joint(l, 1).0,
                elbow: joint(l, 2).1,
                wrist: joint(l, 3).1,
                eyes: att(4),
                hand: att(3),
            }
        })
        .collect()
}
fn cues(lines: &[String]) -> Vec<&str> {
    lines
        .iter()
        .filter(|l| l.contains(" 提示 "))
        .map(String::as_str)
        .collect()
}

#[cfg(feature = "draw")]
fn check_minimal_drawing(pkg: Package) {
    use character_player::draw::Drawing;
    use trellia_animation::Player;
    use trellia_gfx::DrawKind;
    let mut player = Player::with_clip(pkg.character, 20).unwrap();
    let mut drawing = Drawing::new(pkg.pictures, &pkg.attachments);
    let (images, required) = drawing.resources();
    assert_eq!((images.len(), required.len()), (6, 6));
    assert!(required.iter().all(|&id| images.get(id).is_some()));
    for (dt, hand) in [(0, 4), (1800, 3), (3600, 4)] {
        player.advance_with_pose(dt, Affine2::IDENTITY).unwrap();
        let pose = player.pose();
        let (images, commands) = drawing.frame(pose);
        assert_eq!(commands.len(), 4);
        for ((cmd, part), attachment) in commands.iter().zip(pose.parts()).zip([1, 5, 2, hand]) {
            assert_eq!(part.attachment, attachment);
            let DrawKind::Affine { image, quad, .. } = &cmd.kind else {
                panic!("缺少仿射命令")
            };
            let image = images.get(*image).unwrap();
            let (w, h) = match attachment {
                1 => (400, 472),
                5 => (112, 44),
                2 => (44, 108),
                3 => (68, 68),
                4 => (52, 56),
                _ => unreachable!(),
            };
            assert_eq!((image.width, image.height), (w, h));
            assert_eq!((quad.origin, quad.u, quad.v), (part.origin, part.u, part.v));
        }
    }
}

#[test]
fn wave_table_from_the_published_directory() {
    #[cfg(feature = "draw")]
    check_minimal_drawing(fox());
    let lines = run(&fox(), vec![120], 7920, &[(0, Action::Click)]);
    let table = [
        (0, 0, 0., 0., 0., 5, 4, "播放"),
        (1680, 1680, -1.4, 18.666667, 28., 6, 4, "播放"),
        (1800, 1800, -1.5, 20., 30., 6, 3, "播放"),
        (1920, 1920, -1.6, 20., 28., 5, 3, "播放"),
        (4800, 0, 0., 20., -20., 5, 3, "播放"),
        (5400, 600, -0.5, 20., -30., 5, 4, "播放"),
        (6480, 1680, -1.4, 20., -12., 6, 4, "播放"),
        (7200, 2400, -2., 20., 0., 5, 4, "淡回"),
        (7560, 2760, -1.7, 10., 0., 5, 4, "淡回"),
        (7920, 3120, -1.4, 0., 0., 5, 4, "仅待机"),
    ];
    let got = rows(&lines);
    for (t, idle, torso, elbow, wrist, eyes, hand, phase) in table {
        let r = got.iter().find(|r| r.t == t).unwrap();
        assert_eq!(
            (r.idle, r.eyes, r.hand, r.phase.as_str()),
            (idle, eyes, hand, phase),
            "t={t}"
        );
        for (a, b) in [(r.torso, torso), (r.elbow, elbow), (r.wrist, wrist)] {
            assert!((a - b).abs() <= 1e-4, "t={t}: {a} 与 {b}");
        }
    }
    let c = cues(&lines);
    assert_eq!(c.len(), 2, "{c:?}");
    assert!(c[0].starts_with("t=1800 提示 回应 代次=1 动作=20") && c[0].ends_with("标记 1 铃声"));
    assert!(c[1].starts_with("t=7200 提示 回应 代次=1 动作=20") && c[1].ends_with("完成"));
    assert!(lines.last().unwrap().ends_with("标记 1 完成 1"));
}

#[test]
fn partitions_agree_on_common_samples_and_notices() {
    let pkg = fox();
    let ops = [(0, Action::Click)];
    let base = run(&pkg, vec![120], 7920, &ops);
    let samples = |lines: &[String]| -> Vec<String> {
        lines
            .iter()
            .filter(|l| l.contains("部件"))
            .cloned()
            .collect()
    };
    let reference = samples(&base);
    for steps in [
        Script::hz(30),
        Script::hz(60),
        Script::hz(144),
        vec![7, 113, 50, 1, 239, 0, 360, 0, 0],
        vec![0, 0, 120],
        vec![7920],
    ] {
        let lines = run(&pkg, steps.clone(), 7920, &ops);
        assert_eq!(cues(&lines), cues(&base), "{steps:?}");
        let got = samples(&lines);
        assert_eq!(got.last(), reference.last(), "{steps:?}");
        for line in &got {
            let t = field(line, "t=");
            if let Some(r) = reference.iter().find(|r| field(r, "t=") == t) {
                assert_eq!(line, r, "{steps:?}");
            }
        }
    }
}

#[test]
fn cancels_and_reentry_through_the_player() {
    let pkg = fox();
    let bells = |ops: &[(u64, Action)]| {
        let lines = run(&pkg, vec![120], 7920, ops);
        let n = |s: &str| cues(&lines).iter().filter(|l| l.contains(s)).count();
        (n("铃声"), n("完成"))
    };
    // A5：三次独立取消试验，铃声 0、0、1，原动作均不完成。
    for (at, bell) in [(1680, 0), (1800, 0), (1920, 1)] {
        assert_eq!(
            bells(&[(0, Action::Click), (at, Action::Cancel)]),
            (bell, 0),
            "{at}"
        );
    }
    // 同刻仅重复点击仍响一次，并正常完成。
    assert_eq!(bells(&[(0, Action::Click), (1800, Action::Click)]), (1, 1));
    // A7：淡回中点击被忽略，7920 恰好可再次触发；主动替换从当下 10° 开始。
    let lines = run(
        &pkg,
        vec![120],
        7920,
        &[
            (0, Action::Click),
            (7560, Action::Click),
            (7920, Action::Click),
        ],
    );
    let acks: Vec<_> = lines.iter().filter(|l| l.contains(" 操作 ")).collect();
    assert!(
        acks[1].ends_with("Busy") && acks[2].ends_with("Accepted"),
        "{acks:?}"
    );
    // 主动替换立即生效：挥手的进入时长为 0，新代次直接取首键；非零进入从当前值起步由纯求值测试覆盖。
    let lines = run(
        &pkg,
        vec![120],
        7680,
        &[(0, Action::Click), (7560, Action::Replace(None))],
    );
    let r = rows(&lines);
    let at = |t| r.iter().find(|r| r.t == t).unwrap();
    assert!((at(7440).elbow - 40. / 3.).abs() < 1e-4);
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("t=7560 待机") && l.contains("回应 20:0 代次=2"))
    );
    assert!(at(7560).elbow.abs() < 1e-4 && (at(7680).elbow - 4. / 3.).abs() < 1e-4);
    assert_eq!(at(7680).phase, "播放");
}

#[test]
fn a10_picks_topmost_visible_part_across_two_characters() {
    let pkg = fox();
    let mut a = Performer::new(pkg.character.clone(), 1).unwrap();
    let mut b = Performer::new(pkg.character.clone(), 2).unwrap();
    a.set_attachment(3, Some(3)).unwrap();
    b.set_order(Some(&[1, 4, 3, 2])).unwrap();
    let place = |x: f32, sx: f32| {
        Affine2::from_scale_angle_translation(Vec2::new(sx, 1.), 0., Vec2::new(x, 300.))
    };
    let pa = a.evaluate(place(200., 1.)).unwrap().clone();
    // 乙镜像，行列式为负，与甲的躯干重叠。
    let pb = b.evaluate(place(260., -1.)).unwrap().clone();
    let slots = |p: &trellia_animation::Pose| p.parts().iter().map(|p| p.slot).collect::<Vec<_>>();
    assert_eq!(
        (slots(&pa), slots(&pb)),
        (vec![1, 4, 2, 3], vec![1, 4, 3, 2])
    );
    // 两者都覆盖的点由后提交的乙接收，且只命中一个目标。
    let overlap = Vec2::new(230., 270.);
    assert!(pa.hit(overlap).is_some() && pb.hit(overlap).is_some());
    assert_eq!(pick(&[&pa, &pb], overlap).map(|h| h.0), Some(1));
    // 只有甲覆盖的点穿过乙的空白处落到甲。
    let left = Vec2::new(130., 280.);
    assert!(pb.hit(left).is_none());
    assert_eq!(pick(&[&pa, &pb], left).map(|h| h.0), Some(0));
    // 换手后命中张手而不是隐藏的握拳。
    let hand = pa.parts().iter().find(|p| p.slot == 3).unwrap();
    assert_eq!(hand.attachment, 3);
    let centre = hand.origin + (hand.u + hand.v) * 0.5;
    assert_eq!(pa.hit(centre).map(|h| pa.parts()[h.0].slot), Some(3));

    // 透明度为零的顶层部件被跳过，落到其下的前臂或躯干。
    let clear = variant(
        "clear-hand",
        "(id: 3, name: \"手型\", joint: 3, initial: Some(4),",
        "(id: 3, name: \"手型\", joint: 3, initial: Some(4), opacity: 0.0,",
    );
    let mut c = Performer::new(clear.character.clone(), 3).unwrap();
    let pc = c.evaluate(place(200., 1.)).unwrap().clone();
    let fist = pc.parts().iter().find(|p| p.slot == 3).unwrap();
    let centre = fist.origin + (fist.u + fist.v) * 0.5;
    assert_ne!(pc.hit(centre).map(|h| pc.parts()[h.0].slot), Some(3));
    // 退化的前臂不可拾取，不影响其余部件。
    let flat = variant(
        "flat-arm",
        "(id: 2, image: 2, anchor: (22, 86), mount: (scale: (0.5, 0.5)))",
        "(id: 2, image: 2, anchor: (22, 86), mount: (scale: (0.0, 0.5)))",
    );
    let mut d = Performer::new(flat.character.clone(), 4).unwrap();
    let pd = d.evaluate(place(200., 1.)).unwrap().clone();
    let arm = pd.parts().iter().find(|p| p.slot == 2).unwrap();
    assert_eq!(arm.pick(arm.origin + arm.v * 0.5), None);
    assert!(pd.hit(Vec2::new(200., 250.)).is_some());
}

/// 复核用例：待机躯干在 1,680 缩放为 1，1,800 为 peak。
fn swelling(name: &str, peak: &str) -> Package {
    variant(
        name,
        "            Translation(joint: 1, keys: [",
        &format!(
            "            Scale(joint: 1, keys: [(at: 1680, value: (1,1)),(at: 1800, value: ({peak},1))]),\n            Translation(joint: 1, keys: ["
        ),
    )
}
fn badpose(name: &str) -> Package {
    swelling(name, "1e38")
}

fn script(steps: Vec<u64>, ops: Vec<(u64, Action)>) -> Script {
    Script {
        steps,
        until: 120,
        ops,
        samples: Samples::At(vec![]),
    }
}

/// 复核 2：公开回放接口与命令行共用校验，空步长、全零与频率零立即报错。
#[test]
fn script_validation_is_shared_by_entry_and_cli() {
    let pkg = fox();
    let ok = replay(&pkg, &script(vec![0, 120], vec![])).unwrap();
    assert_eq!(
        ok,
        [
            "# 角色 1 小狐狸 实例 1 终点 120",
            "# 结束 t=120 帧 2 标记 0 完成 0"
        ]
    );
    assert!(Script::hz(0).is_empty());
    for (steps, want) in [
        (vec![], "为空"),
        (vec![0, 0], "至少要有一个为正"),
        (Script::hz(0), "为空"),
    ] {
        let s = script(steps.clone(), vec![]);
        assert!(s.validate().unwrap_err().contains(want), "{steps:?}");
        assert!(replay(&pkg, &s).unwrap_err().contains(want), "{steps:?}");
    }
    let unordered = script(vec![120], vec![(100, Action::Click), (0, Action::Pause)]);
    assert!(replay(&pkg, &unordered).unwrap_err().contains("按时刻排列"));
    let dir = fox_dir();
    for args in [&["--hz", "0"][..], &["--steps", "0,0"], &["--steps", ""]] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_character_player"))
            .arg("replay")
            .arg(&dir)
            .args(["--until", "120"])
            .args(args)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
}

/// 复核 1：回放每帧在候选状态上求姿态，溢出帧不交付铃声、不输出采样。
#[test]
fn replay_rejects_the_overflowing_frame_without_notices() {
    let pkg = badpose("badpose-replay");
    let lines = run(&pkg, vec![120], 1680, &[(0, Action::Click)]);
    assert!(lines.last().unwrap().ends_with("标记 0 完成 0"));
    let script = Script {
        steps: vec![120],
        until: 7920,
        ops: vec![(0, Action::Click)],
        samples: Samples::All,
    };
    let e = replay(&pkg, &script).unwrap_err();
    assert!(
        e.starts_with("t=1800 推进失败") && e.contains("溢出"),
        "{e}"
    );
    // 同一份角色在单位放置下有限，只在更大的放置下溢出（窗口放大两倍）。
    let edge = swelling("edge", "1.2e36");
    let lines = run(&edge, vec![120], 7920, &[(0, Action::Click)]);
    assert_eq!(cues(&lines).len(), 2);
}

#[cfg(feature = "window")]
mod window {
    use super::*;
    use character_player::window::{Options, Show, app};
    use trellia::egui::{self, Event, Modifiers, PointerButton, Pos2};
    use trellia::prelude::{HeadlessRunner, Key};
    use trellia_animation::Phase;

    fn show(r: &mut HeadlessRunner) -> &mut Show {
        r.app_mut().world_mut().resources.expect_mut::<Show>()
    }
    fn raw(events: Vec<Event>) -> egui::RawInput {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                Pos2::ZERO,
                egui::vec2(960., 640.),
            )),
            events,
            ..Default::default()
        };
        let vp = raw.viewports.get_mut(&raw.viewport_id).unwrap();
        vp.native_pixels_per_point = Some(1.);
        raw
    }
    fn click(p: Vec2) -> Vec<Event> {
        let pos = Pos2::new(p.x, p.y);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        vec![Event::PointerMoved(pos), button(true), button(false)]
    }
    fn body(r: &mut HeadlessRunner) -> Vec2 {
        let mut p = show(r).performer().clone();
        let pose = p.evaluate(Show::placement()).unwrap();
        let b = pose.parts()[0];
        b.origin + (b.u + b.v) * 0.5
    }

    /// P6：窗口路径无窗口运行时，与离线回放的提示和最终姿态相同。
    #[test]
    fn headless_window_matches_offline_replay() {
        let mut r = HeadlessRunner::new(app(fox(), &Options::default()).unwrap());
        let p = body(&mut r);
        r.click(p);
        r.frames(65);
        let s = show(&mut r);
        assert_eq!(s.performer().status().time, 7920);
        let log: Vec<_> = s
            .log()
            .iter()
            .filter(|l| !l.starts_with("op"))
            .cloned()
            .collect();
        assert_eq!(log, ["t=1800 marker 1", "t=7200 clip 20 complete"]);
        let mut a = s.performer().clone();
        let lines = run(&fox(), vec![120], 7920, &[(0, Action::Click)]);
        let want = rows(&lines).pop().unwrap();
        let pose = a.evaluate(Affine2::IDENTITY).unwrap();
        let deg = |j| pose.local(j).unwrap().rotation.to_degrees();
        assert!((deg(2) - want.elbow).abs() < 1e-4 && (deg(3) - want.wrist).abs() < 1e-4);
        assert!((pose.local(1).unwrap().translation.y - want.torso).abs() < 1e-4);
    }

    /// 首遍布局后的诊断面板区域，由与面板同一上下文的钩子测得。
    struct Panel(Option<egui::Rect>);

    /// A10：面板覆盖角色时点击只交给 UI；关闭面板后同一点只触发一次。
    #[test]
    fn ui_blocks_click_through_and_triggers_once() {
        let mut r = HeadlessRunner::new(app(fox(), &Options::default()).unwrap());
        r.app_mut().insert_resource(Panel(None));
        trellia::scene::add_ui_hook(r.app_mut(), |w, ctx| {
            // 角色画面在背景层，唯一的浮动窗口是诊断面板。
            let rect = ctx.memory(|m| {
                m.layer_ids()
                    .filter(|l| l.order == egui::Order::Middle)
                    .find_map(|l| m.area_rect(l.id))
            });
            w.resources.expect_mut::<Panel>().0 = rect;
        });
        r.press_key(Key::F1);
        assert!(show(&mut r).diagnostics());
        r.frame_ui(raw(vec![]), 0.);
        r.frame_ui(raw(vec![]), 0.);
        let panel = r
            .app()
            .world()
            .resources
            .expect::<Panel>()
            .0
            .expect("面板已布局");
        let target = (panel.min.x as i32..panel.max.x as i32)
            .step_by(4)
            .flat_map(|x| {
                (panel.min.y as i32 + 8..panel.max.y as i32 - 8)
                    .step_by(4)
                    .map(move |y| Vec2::new(x as f32, y as f32))
            })
            .find(|&p| show(&mut r).hit(p).is_some())
            .expect("面板下应有角色部件");
        let ops = |r: &mut HeadlessRunner| {
            show(r)
                .log()
                .iter()
                .filter(|l| l.starts_with("op"))
                .cloned()
                .collect::<Vec<_>>()
        };
        r.frame_ui(raw(click(target)), 1. / 60.);
        r.frame_ui(raw(vec![]), 1. / 60.);
        assert!(ops(&mut r).is_empty(), "{:?}", ops(&mut r));
        r.press_key(Key::F1);
        r.frame_ui(raw(vec![]), 0.);
        r.frame_ui(raw(click(target)), 1. / 60.);
        r.frame_ui(raw(vec![]), 1. / 60.);
        assert_eq!(ops(&mut r), ["op 1 Accepted"]);
    }

    fn affines(r: &HeadlessRunner) -> usize {
        format!("{:?}", r.last_draw_list())
            .matches("Affine")
            .count()
    }

    /// 复核 1：窗口在 1,800 合成溢出时保留最后正常画面与拾取，不推进、不提示、不记标记。
    #[test]
    fn window_keeps_the_last_picture_when_the_pose_overflows() {
        let mut r =
            HeadlessRunner::new(app(badpose("badpose-window"), &Options::default()).unwrap());
        let p = body(&mut r);
        r.click(p);
        r.frames(13);
        assert_eq!(show(&mut r).performer().status().time, 1680);
        let (parts, picture) = (affines(&r), show(&mut r).performer().pose().clone());
        assert!(parts > 0);
        r.frame();
        let s = show(&mut r);
        assert_eq!(s.performer().status().time, 1680);
        assert!(s.error().unwrap().contains("溢出"));
        assert_eq!((s.notice(), s.tally().markers), (None, 0));
        assert_eq!(s.performer().pose(), &picture);
        assert!(s.hit(p).is_some());
        assert_eq!(affines(&r), parts);
        assert!(!format!("{:?}", r.last_draw_list()).contains("cue 1"));
        // 失败期间的点击携原序号等待重试，数量有上限，失败原因只记一次。
        for _ in 0..40 {
            r.click(p);
        }
        let s = show(&mut r);
        assert_eq!(s.retrying(), character_player::window::RETRY_CAP);
        assert_eq!(
            s.tally().dropped,
            40 - character_player::window::RETRY_CAP as u64
        );
        assert_eq!(s.log().iter().filter(|l| l.contains("failed")).count(), 1);
        // 重置取代等待中的旧点击：回到待机，清除错误，不因旧点击重新挥手，不补发铃声。
        r.press_key(Key::Digit0);
        let s = show(&mut r);
        assert_eq!(s.performer().status().phase, Phase::Idle);
        assert_eq!((s.error(), s.retrying(), s.notice()), (None, 0, None));
        let t = s.tally();
        assert_eq!((t.markers, t.accepted, t.dropped), (0, 2, 40));
        assert!(s.log().iter().all(|l| !l.contains("marker")));
    }

    /// 复核 4：1,800 铃声提示后按 0，旧提示消失，回待机后不重复交付。
    #[test]
    fn reset_clears_the_old_notice_without_repeating_events() {
        let mut r = HeadlessRunner::new(app(fox(), &Options::default()).unwrap());
        let p = body(&mut r);
        r.click(p);
        r.frames(14);
        let s = show(&mut r);
        assert_eq!(s.performer().status().time, 1800);
        assert_eq!(s.notice(), Some("cue 1"));
        assert!(format!("{:?}", r.last_draw_list()).contains("cue 1"));
        r.press_key(Key::Digit0);
        let s = show(&mut r);
        assert_eq!(s.notice(), None);
        assert_eq!(s.performer().status().phase, Phase::Idle);
        assert!(!format!("{:?}", r.last_draw_list()).contains("cue 1"));
        r.frames(64);
        let s = show(&mut r);
        let t = s.tally();
        assert_eq!(
            (t.markers, t.completes, t.accepted, t.failures),
            (1, 0, 2, 0)
        );
        assert_eq!(s.log().iter().filter(|l| l.contains("marker")).count(), 1);
        assert_eq!(s.notice(), None);
        assert_eq!(s.performer().status().phase, Phase::Idle);
    }

    /// 复核 3：2,000 次挥手后常驻日志与容量不增长，完整记录逐行流式写出。
    #[test]
    fn resident_log_stays_bounded_over_2000_waves() {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join("g3-window-log.txt");
        // 测试自有的输出路径；播放器只独占新建，重跑前先移走上次的结果。
        let _ = std::fs::remove_file(&path);
        let options = Options {
            log: Some(path.clone()),
            ..Options::default()
        };
        let mut r = HeadlessRunner::new(app(fox(), &options).unwrap());
        let p = body(&mut r);
        let cap = show(&mut r).log_capacity();
        assert_eq!(cap, character_player::window::LOG_CAP);
        for i in 1..=2000u64 {
            r.click(p);
            r.frames(65);
            let s = show(&mut r);
            assert!(s.log().len() <= cap && s.log_capacity() == cap, "第 {i} 次");
            assert_eq!(s.tally().completes, i, "第 {i} 次");
        }
        let s = show(&mut r);
        let t = s.tally();
        assert_eq!(
            (
                t.acks,
                t.accepted,
                t.markers,
                t.completes,
                t.failures,
                t.dropped
            ),
            (2000, 2000, 2000, 2000, 0, 0)
        );
        assert!(s.log().last().unwrap().ends_with("clip 20 complete"));
        drop(r);
        let text = std::fs::read_to_string(&path).unwrap();
        let count = |s: &str| text.lines().filter(|l| l.contains(s)).count();
        assert_eq!(text.lines().count(), 6000);
        assert_eq!(
            (count("Accepted"), count("marker 1"), count("complete")),
            (2000, 2000, 2000)
        );
    }
}
