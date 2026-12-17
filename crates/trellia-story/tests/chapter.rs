//! UC-80 通过公开接口验证整章的可达路线与只读视图。
#![forbid(unsafe_code)]

use trellia_story::{Chapter, Point, Value};

fn options<'a>(point: Point<'a>) -> Vec<(&'a str, &'a str)> {
    point.options().collect()
}

#[test]
fn g1_fog_three_routes() {
    let chapter = Chapter::from_ron(include_bytes!("../examples/fog.ron")).unwrap();
    assert_eq!((chapter.state_count(), chapter.edge_count()), (14, 13));
    let first = chapter.entry();
    assert_eq!(first.node(), "S1");
    assert_eq!(first.speaker(), Some("小狐狸"));
    assert_eq!(
        first.text(),
        Some("小狐狸问：“是先留下点盏灯，还是趁雾还浅，赶到渡口？”")
    );
    assert_eq!(first.revision(), Some("r1"));
    assert_eq!(first.value("lit"), Some(Value::Bool(false)));
    assert!(first.choose("light").is_none());
    assert!(first.value("unknown").is_none());
    assert!(options(first).is_empty());

    let c1 = first.advance().unwrap();
    assert_eq!(c1.node(), "C1");
    assert_eq!(c1.line_id(), Some("S1"));
    assert_eq!(c1.text(), first.text());
    assert_eq!(c1.speaker(), first.speaker());
    assert_eq!(options(c1), [("light", "留下点灯"), ("leave", "先去渡口")]);
    assert!(c1.advance().is_none());
    for (route, reply, lit) in [
        ("light", "signal", true),
        ("light", "bottle", true),
        ("leave", "bottle", false),
    ] {
        let fork = c1.choose(route).unwrap();
        assert_eq!(fork.node(), if lit { "S2" } else { "S3" });
        assert_eq!(
            fork.text(),
            Some(if lit {
                "你擦亮了灯罩。雾里多了一颗很低的星星。"
            } else {
                "你把信藏进衣襟，踩着湿漉漉的木板跑到渡口。"
            })
        );
        let bell = fork.advance().unwrap();
        assert_eq!(bell.node(), "S4");
        assert_eq!(bell.cue(), Some("bell"));
        assert_eq!(bell.text(), Some("河对岸，有人轻轻摇了一下铃。"));
        let c2 = bell.advance().unwrap();
        assert_eq!(c2.node(), "C2");
        assert_eq!(c2.text(), bell.text());
        assert_eq!(c2.line_id(), Some("S4"));
        assert_eq!(c2.revision(), Some("r1"));
        assert_eq!(c2.speaker(), None);
        assert_eq!(c2.cue(), None);
        if lit {
            assert_eq!(
                options(c2),
                [("signal", "举灯回信"), ("bottle", "放出漂流瓶")]
            );
        } else {
            assert!(c2.choose("signal").is_none());
            assert_eq!(options(c2), [("bottle", "放出漂流瓶")]);
        }
        let last = c2.choose(reply).unwrap();
        let signal = reply == "signal";
        assert_eq!(last.node(), if signal { "S5" } else { "S6" });
        assert_eq!(
            last.text(),
            Some(if signal {
                "你举起灯。对岸也亮了一盏，信纸上慢慢浮出两个字——“收到”。"
            } else {
                "你把信装进瓶子。小狐狸沿着岸边跑，一直送到它变成水面上的一个小点。"
            })
        );
        let end = last.advance().unwrap();
        assert_eq!(end.node(), if signal { "E1" } else { "E2" });
        assert!(end.is_end());
        assert_eq!(end.text(), last.text());
        assert!(end.advance().is_none());
        assert!(end.choose(reply).is_none());
        for p in [fork, bell, c2, last, end] {
            assert_eq!(p.value("lit"), Some(Value::Bool(lit)));
        }
    }
    assert_eq!(chapter.entry().value("lit"), Some(Value::Bool(false)));
}

#[test]
fn g4_ferry_keeps_an_exit_after_ten_thousand_laps() {
    let chapter = Chapter::from_ron(include_bytes!("fixtures/loop.ron")).unwrap();
    for n in [254, 255, 256, 10_000] {
        let mut p = chapter.entry();
        for _ in 0..n {
            p = p.choose("again").unwrap();
        }
        assert_eq!(p.node(), "desk");
        assert_eq!(options(p), [("again", "等一班"), ("leave", "上船")]);
        assert_eq!(
            (p.line_id(), p.text(), p.speaker(), p.cue(), p.revision()),
            (None, None, None, None, None)
        );
        let end = p.choose("leave").unwrap();
        assert!(end.is_end());
        assert_eq!(end.node(), "harbor");
        assert_eq!((chapter.state_count(), chapter.edge_count()), (2, 2));
    }
}

fn kite_route<'a>(chapter: &'a Chapter, color: &str, turns: i32) -> &'a str {
    let patch = chapter.entry().advance().unwrap();
    let wind = patch.choose(color).unwrap().advance().unwrap();
    assert_eq!(wind.node(), "wind");
    assert_eq!(wind.cue(), Some("rustle"));
    let mut spool = wind.advance().unwrap();
    for _ in 0..turns {
        spool = spool.choose("windup").unwrap().advance().unwrap();
    }
    let cloth = if color == "sun" { "red" } else { "blue" };
    assert_eq!(spool.value("cloth"), Some(Value::Tag(cloth)));
    assert_eq!(spool.value("turns"), Some(Value::Int(turns)));
    assert!(spool.advance().is_none());
    if turns == 2 {
        assert_eq!(options(spool), [("fly", "松开手")]);
        assert!(spool.choose("windup").is_none());
    } else {
        assert_eq!(options(spool), [("windup", "再绕一圈"), ("fly", "松开手")]);
    }
    let result = spool.choose("fly").unwrap();
    let end = result.advance().unwrap();
    assert!(end.is_end());
    assert_eq!(
        end.node(),
        if color == "sun" && turns == 0 {
            "low"
        } else {
            "high"
        }
    );
    result.node()
}

#[test]
fn g2_kite_prioritizes_cases_but_ignores_declaration_order() {
    let kite = include_str!("fixtures/kite.ron");
    let mut reordered: Vec<_> = kite.lines().collect();
    let shed = reordered
        .iter()
        .position(|s| s.contains(r#"("shed",Line"#))
        .unwrap();
    let tail = reordered
        .iter()
        .position(|s| s.contains(r#"("tail",Line"#))
        .unwrap();
    reordered.swap(shed, tail);
    let mut rules: Vec<_> = kite.lines().collect();
    let both = rules.iter().position(|s| s.contains("(All(")).unwrap();
    rules.swap(both, both + 1);
    for (source, reversed) in [
        (kite.to_string(), false),
        (reordered.join("\n"), false),
        (rules.join("\n"), true),
    ] {
        let chapter = Chapter::from_ron(source.as_bytes()).unwrap();
        for color in ["sun", "sea"] {
            for turns in 0..=2 {
                let expected = match (color, turns, reversed) {
                    ("sun", 0, _) => "grass",
                    ("sun", 2, false) => "sunset",
                    _ => "wave",
                };
                assert_eq!(kite_route(&chapter, color, turns), expected);
            }
        }
    }
}

#[test]
fn g3_tram_validates_every_available_action_before_entry() {
    let draft = include_str!("fixtures/platform.ron");
    let error = Chapter::from_ron(draft.as_bytes()).unwrap_err();
    assert_eq!(error.code(), "type_or_bounds");
    assert_eq!(error.chapter(), Some("lasttram"));
    assert_eq!(error.node(), Some("counter"));
    assert_eq!(error.field(), Some("returncoin"));
    assert!(error.to_string().contains("coins"), "{error}");
    let fixed = draft.replace(
        r#"id:"returncoin""#,
        r#"id:"returncoin",when:Lt("coins",Int(2))"#,
    );
    let chapter = Chapter::from_ron(fixed.as_bytes()).unwrap();
    assert_eq!((chapter.state_count(), chapter.edge_count()), (20, 23));
    let counter = chapter.entry().advance().unwrap();
    assert_eq!(counter.value("coins"), Some(Value::Int(2)));
    assert!(counter.choose("returncoin").is_none());
    let missed = counter.choose("walk").unwrap();
    assert_eq!(missed.node(), "missed");
    assert_eq!(missed.advance().unwrap().node(), "empty");
    let paid = counter.choose("pay").unwrap().advance().unwrap();
    assert_eq!(paid.value("coins"), Some(Value::Int(1)));
    let gate = paid.choose("walk").unwrap();
    assert_eq!(gate.node(), "turnstile");
    assert_eq!(options(gate), [("board", "上车")]);
    assert!(gate.advance().is_none());
    assert_eq!(
        gate.choose("board").unwrap().advance().unwrap().node(),
        "arrived"
    );
    let refunded = paid.choose("returncoin").unwrap().advance().unwrap();
    assert_eq!(refunded.value("punched"), Some(Value::Bool(false)));
    assert_eq!(refunded.choose("walk").unwrap().node(), "missed");
}

#[test]
fn g5_merges_equal_waits_but_distinguishes_retained_line_ids() {
    let common = r#"(format:1,work:"w",chapter:"fork",version:"v1",vars:[],start:"desk",nodes:[
        ("desk",Choice(options:[(id:"ink",label:"墨",next:"a"),(id:"chalk",label:"粉笔",next:"a")])),
        ("a",Line(text:"相同正文",revision:Some("r2"),next:"gate")),
        ("b",Line(text:"相同正文",revision:Some("r2"),next:"gate")),
        ("gate",Choice(options:[(id:"go",label:"走",next:"exit")])), ("exit",End)])"#;
    let split = common.replace(r#"label:"粉笔",next:"a""#, r#"label:"粉笔",next:"b""#);
    for (source, distinct) in [(common, false), (split.as_str(), true)] {
        let chapter = Chapter::from_ron(source.as_bytes()).unwrap();
        assert_eq!(
            (chapter.state_count(), chapter.edge_count()),
            if distinct { (7, 6) } else { (4, 4) }
        );
        for opt in ["ink", "chalk"] {
            let line = chapter.entry().choose(opt).unwrap();
            let gate = line.advance().unwrap();
            assert_eq!(
                gate.line_id(),
                Some(if distinct && opt == "chalk" { "b" } else { "a" })
            );
            assert_eq!(gate.text(), Some("相同正文"));
            assert_eq!(gate.revision(), Some("r2"));
            assert_eq!(options(gate), [("go", "走")]);
            assert!(gate.choose("go").unwrap().is_end());
        }
    }
}
