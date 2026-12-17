use super::History;
use crate::Chapter;

fn ferry() -> Chapter {
    Chapter::from_ron(
        br#"(format:1,work:"turn",chapter:"pier",version:"r1",start:"desk",
        vars:[],nodes:[("desk",Choice(options:[(id:"again",label:"wait",next:"desk"),
        (id:"leave",label:"go",next:"harbor")])),("harbor",End)])"#,
    )
    .unwrap()
}

#[test]
fn back_distinguishes_visits_and_discards_the_old_branch() {
    let chapter = ferry();
    let mut h = History::new(&chapter, 1);
    for visit in 2..=4 {
        h.step(&chapter, 0, Some(0), 0, visit);
    }
    h.step(&chapter, 0, Some(1), 1, 5);
    assert_eq!(h.back(&chapter, 3, 6), Some(0));
    assert_eq!(h.steps().collect::<Vec<_>>(), [(0, Some(0), 0); 2]);
    assert_eq!(h.marks().collect::<Vec<_>>(), [(1, 0), (2, 0), (6, 0)]);
    let saved = h.clone();
    for old in [3, 4, 5] {
        assert_eq!(h.back(&chapter, old, 7), None);
        assert_eq!(h, saved);
    }
    assert_eq!(h.back(&chapter, 2, 7), Some(0));
    h.step(&chapter, 0, Some(1), 1, 8);
    assert_eq!(
        h.steps().collect::<Vec<_>>(),
        [(0, Some(0), 0), (0, Some(1), 1)]
    );
    assert_eq!(h.marks().collect::<Vec<_>>(), [(1, 0), (7, 0), (8, 1)]);
    assert!(!h.truncated());
}

#[test]
fn count_limits_keep_the_latest_visits_and_allow_leaving() {
    let chapter = ferry();
    let mut h = History::new(&chapter, 1);
    assert_eq!(h.marks().collect::<Vec<_>>(), [(1, 0)]);
    for n in 1u64..=10_000 {
        h.step(&chapter, 0, Some(0), 0, n + 1);
        if matches!(n, 6..=8 | 127..=129 | 254..=256 | 10_000) {
            assert_eq!(h.steps().count(), n.min(128) as usize);
            assert_eq!(h.truncated(), n > 128);
            assert_eq!(
                h.marks().map(|(id, _)| id).collect::<Vec<_>>(),
                ((n + 1).saturating_sub(7).max(1)..=n + 1).collect::<Vec<_>>()
            );
        }
    }
    let saved = h.clone();
    assert_eq!(h.back(&chapter, 9993, 10_002), None);
    assert_eq!(h, saved);
    assert_eq!(h.back(&chapter, 9994, 10_002), Some(0));
    assert_eq!(h.steps().count(), 121);
    assert!(h.truncated());
    h.step(&chapter, 0, Some(1), 1, 10_003);
    assert_eq!(h.steps().last(), Some((0, Some(1), 1)));
    assert_eq!(h.marks().collect::<Vec<_>>(), [(10_002, 0), (10_003, 1)]);
}

// 单个等待点的变量名合计可调，其余部分固定共 3507 字节。
// 每个选项只有到达 desk 或结局两种去向，访问多次不增加状态。
fn wide(names: usize, start: &str) -> Chapter {
    let tag = "T".repeat(48);
    let mut vars = String::new();
    for i in 0..32 {
        let width = names / 32 + usize::from(i < names % 32);
        let id = format!("v{i:02}{}", "x".repeat(width - 3));
        vars.push_str(&format!(r#"("{id}",Enum(["{tag}"],"{tag}")),"#));
    }
    let mut nodes = String::new();
    for (node, prefix) in [(start, "a"), ("desk", "b")] {
        nodes.push_str(&format!(r#"("{node}",Choice(options:["#));
        for i in 0..32 {
            let len = if i < 3 { 4 + i } else { 48 };
            let id = format!("{prefix}{i:02}{}", "y".repeat(len - 3));
            let next = if i == 31 { "end" } else { "desk" };
            nodes.push_str(&format!(r#"(id:"{id}",label:"等船",next:"{next}"),"#));
        }
        nodes.push_str("])),");
    }
    let src = format!(
        r#"(format:1,work:"turn",chapter:"pier",version:"r1",start:"{start}",
            vars:[{vars}],nodes:[{nodes}("end",End)])"#
    );
    Chapter::from_ron(src.as_bytes()).unwrap()
}

#[test]
fn history_byte_limit_drops_only_whole_edges() {
    let chapter = wide(579, "gate");
    assert_eq!(super::key_bytes(&chapter, 1), 4086);
    // 15 条 4096 字节的边，再加 4095、4096 或 4097 字节。
    for (choice, retained, bytes) in [(0, 16, 65535), (1, 16, 65536), (2, 15, 61441)] {
        let mut h = History::new(&chapter, 1);
        h.step(&chapter, 0, Some(1), 1, 2);
        for visit in 3..=16 {
            h.step(&chapter, 1, Some(1), 1, visit);
        }
        h.step(&chapter, 1, Some(choice), 1, 17);
        assert_eq!(h.steps().count(), retained);
        assert_eq!(h.bytes, bytes);
        assert_eq!(h.truncated(), choice == 2);
        assert_eq!(h.steps().next().unwrap().0, usize::from(choice == 2));
        assert_eq!(h.marks().next(), Some((10, 1)));
        assert_eq!(h.back(&chapter, 10, 18), Some(1));
        assert_eq!(h.bytes, (retained - 7) * 4096);
        assert_eq!(h.steps().count(), retained - 7);
        h.step(&chapter, 1, Some(31), 2, 19);
        assert_eq!(h.steps().last(), Some((1, Some(31), 2)));
        assert_eq!(h.marks().last(), Some((19, 2)));
    }
}

#[test]
fn checkpoint_byte_limit_changes_only_the_oldest_available_visit() {
    // 7 个检查点，按首节点 ID 长度分别占 32767、32768、32769 字节。
    for (id, first, bytes) in [
        ("gate", 1, 32767),
        ("gate1", 1, 32768),
        ("gate12", 2, 28086),
    ] {
        let chapter = wide(1166, id);
        let mut h = History::new(&chapter, 1);
        h.step(&chapter, 0, Some(0), 1, 2);
        for visit in 3..=7 {
            h.step(&chapter, 1, Some(0), 1, visit);
        }
        assert_eq!(h.marks.iter().map(|m| m.bytes).sum::<usize>(), bytes);
        assert_eq!(h.marks().next().unwrap().0, first);
        assert_eq!(h.marks().last(), Some((7, 1)));
        assert_eq!(h.steps().count(), 6);
        assert!(!h.truncated());
        if first == 2 {
            let old = h.clone();
            assert_eq!(h.back(&chapter, 1, 8), None);
            assert_eq!(old, h);
        }
        assert_eq!(h.back(&chapter, first, 8), Some(usize::from(first == 2)));
        assert_eq!(h.steps().count(), usize::from(first == 2));
        assert_eq!(h.marks().count(), 1);
    }
}

#[test]
fn charges_use_stable_values_and_visible_ids_not_text_or_slots() {
    let src = br#"(format:1,work:"turn",chapter:"pier",version:"r1",start:"A",
      vars:[("x",Int(-2147483648,0,-2147483648)),("y",Int(0,1,0)),("z",Enum(["b","a"],"b")),
            ("u",Bool(true)),("v",Bool(false))],
      nodes:[("A",Line(text:"A long line",next:"B")),
             ("B",Choice(options:[(id:"hidden",label:"X",when:Eq("v",Bool(true)),next:"E"),
                                  (id:"ok",label:"a long label",next:"E")])),("E",End)])"#;
    let chapter = Chapter::from_ron(src).unwrap();
    let vars = r#"[("u",Bool(true)),("v",Bool(false)),("x",Int(-2147483648)),("y",Int(0)),("z",Tag("b"))]"#;
    let line = format!(r#"(node:"A",wait:"dialogue",line:"A",vars:{vars},options:[])"#);
    let menu = format!(r#"(node:"B",wait:"choice",line:"A",vars:{vars},options:["ok"])"#);
    let end = format!(r#"(node:"E",wait:"end",line:"A",vars:{vars},options:[])"#);
    let mut h = History::new(&chapter, 1);
    assert_eq!(h.marks[0].bytes, line.len() + 8);
    h.step(&chapter, 0, None, 1, 2);
    h.step(&chapter, 1, Some(0), 2, 3);
    assert_eq!(h.steps[0].bytes, format!(r#"("",{menu})"#).len());
    assert_eq!(h.steps[1].bytes, format!(r#"("ok",{end})"#).len());
}
