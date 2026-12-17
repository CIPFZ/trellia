use super::*;
use crate::history::History;

const INPUT: &str = r#"(format:1,work:"test",chapter:"pier",version:"r1",start:"a",
vars:[("z",Bool(false)),("n",Int(-4,4,-2)),("e",Enum(["red","blue"],"red"))],
nodes:[("a",Choice(options:[(id:"stay",label:"wait",next:"a"),(id:"exit",label:"go",next:"end")])),("end",End)])"#;

fn chapter() -> Chapter {
    Chapter::from_ron(INPUT.as_bytes()).unwrap()
}

fn saved(c: &Chapter, n: u64) -> Snapshot {
    let mut h = History::new(c, 1);
    for i in 0..n {
        h.step(c, 0, Some(0), 0, 2 + i);
    }
    Snapshot::capture(c, 0, &h)
}

#[test]
fn roundtrip_preserves_the_actual_suffix_and_stable_key() {
    let c = chapter();
    let bytes = saved(&c, 129).encode().unwrap();
    let wire = std::str::from_utf8(&bytes).unwrap();
    assert!(wire.contains(r#"anchor:(node:"a",wait:"choice",line:"",vars:[("e",Tag("red")),("n",Int(-2)),("z",Bool(false))],options:["stay","exit"])"#));
    let s = Snapshot::decode(&c, &bytes).unwrap();
    assert_eq!(s.encode().unwrap(), bytes);
    let b = s.bind(&c).unwrap();
    assert!(b.truncated);
    assert_eq!(b.current, 0);
    assert_eq!(b.steps, vec![(0, Some(0), 0); 128]);
}

#[test]
fn rejects_replacement_duplicate_keys_bad_actions_and_wrong_destination() {
    let c = chapter();
    let s = saved(&c, 1);
    let changed =
        Chapter::from_ron(INPUT.replace(r#"next:"end""#, r#"next:"a""#).as_bytes()).unwrap();
    assert_eq!(s.bind(&changed).err().unwrap().code(), "snapshot_rules");
    let text = String::from_utf8(s.encode().unwrap()).unwrap();
    for (from, to) in [
        ("format:1", "format:2"),
        ("format:1", "format:1,format:1"),
        ("format:1", "format:1,unknown:0"),
        (
            r#"("z",Bool(false))"#,
            r#"("z",Bool(true)),("z",Bool(false))"#,
        ),
        (r#"actions:["stay"]"#, r#"actions:[""]"#),
        (r#"actions:["stay"]"#, r#"actions:["exit"]"#),
        (r#"actions:["stay"]"#, r#"actions:["missing"]"#),
    ] {
        let bad = text.replacen(from, to, 1);
        assert_ne!(bad, text);
        assert!(Snapshot::decode(&c, bad.as_bytes()).is_err(), "{to}");
    }
}

#[test]
fn validates_escaped_header_and_exact_file_limit() {
    let c = Chapter::from_ron(INPUT.replace("r1", r#"版\"次\\一"#).as_bytes()).unwrap();
    let mut bytes = saved(&c, 0).encode().unwrap();
    let n = bytes.len();
    for limit in [n - 1, n, n + 1] {
        assert_eq!(preflight(&c, limit).is_ok(), limit >= n);
    }
    for size in [LIMIT - 1, LIMIT, LIMIT + 1] {
        bytes.resize(size, b' ');
        assert_eq!(Snapshot::decode(&c, &bytes).is_ok(), size <= LIMIT);
    }
}

#[test]
fn migration_replays_the_original_before_repricing_long_ids() {
    let vars = (0..12)
        .map(|i| format!(r#"("v{i}",Bool(false))"#))
        .collect::<Vec<_>>()
        .join(",");
    let src = INPUT.replace("vars:[", &format!("vars:[{vars},"));
    let old = Chapter::from_ron(src.as_bytes()).unwrap();
    let long = |s: &str| format!("{s}{}", "x".repeat(48 - s.len()));
    let next = src
        .replace("r1", "r2")
        .replace(r#""a""#, &format!("\"{}\"", long("a")))
        .replace("stay", &long("stay"))
        .replace("exit", &long("exit"));
    let new = Chapter::from_ron(next.as_bytes()).unwrap();
    let ids = format!(
        r#"(format:1,work:"test",chapter:"pier",from:"r1",to:"r2",ids:[("a","{}"),("end","end"),("stay","{}"),("exit","{}")])"#,
        long("a"),
        long("stay"),
        long("exit")
    );
    let original = saved(&old, 128);
    let after = original.migrate(&old, &new, ids.as_bytes()).unwrap();
    let b = after.bind(&new).unwrap();
    let count = 65536 / history::step_bytes(&new, 0, Some(0), 0);
    assert!(count < 128);
    assert!(b.truncated);
    assert_eq!(b.steps.len(), count);
    assert_eq!(original.bind(&old).unwrap().steps.len(), 128);
    assert!(original.migrate(&new, &old, b"").is_err());
}

#[test]
fn rejects_oversized_suffix_instead_of_silently_repairing_it() {
    // 七个 46 字节变量名让选择 yy 的单步成本恰好达到 512 字节。
    let vars = (0..7)
        .map(|i| format!(r#"("v{i}{}",Bool(false))"#, "a".repeat(44)))
        .collect::<Vec<_>>()
        .join(",");
    let src = format!(
        r#"(format:1,work:"test",chapter:"pier",version:"r1",start:"a",vars:[{vars}],
    nodes:[("a",Choice(options:[(id:"x",label:"1",next:"a"),(id:"yy",label:"2",next:"a"),(id:"zzz",label:"3",next:"a")]))])"#
    );
    let c = Chapter::from_ron(src.as_bytes()).unwrap();
    let mut d = Data::new(&c, 0);
    d.actions = vec!["yy".into(); 127];
    for (last, debt) in [("x", 65535), ("yy", 65536), ("zzz", 65537)] {
        d.actions.push(last.into());
        let path = d.replay(&c).unwrap();
        assert_eq!(
            path.steps
                .iter()
                .map(|&(from, choice, to)| history::step_bytes(&c, from, choice, to))
                .sum::<usize>(),
            debt
        );
        let bytes = ron::to_string(&d).unwrap();
        let decoded = Snapshot::decode(&c, bytes.as_bytes());
        if debt > 65536 {
            assert_eq!(decoded.unwrap_err().code(), "snapshot_limit");
        } else {
            assert_eq!(decoded.unwrap().bind(&c).unwrap().steps.len(), 128);
        }
        d.actions.pop();
    }
    let small = chapter();
    for n in [127, 128, 129] {
        let mut d = Data::new(&small, 0);
        d.actions = vec!["stay".into(); n];
        let bytes = ron::to_string(&d).unwrap();
        let r = Snapshot::decode(&small, bytes.as_bytes());
        if n > 128 {
            assert_eq!(r.unwrap_err().code(), "snapshot_limit");
        } else {
            assert_eq!(r.unwrap().bind(&small).unwrap().steps.len(), n);
        }
    }
}

#[test]
fn prices_every_anchor_even_if_the_shorter_suffix_is_larger() {
    let long = "b".repeat(48);
    let src = format!(
        r#"(format:1,work:"test",chapter:"pier",version:"r1",start:"a",vars:[],
    nodes:[("a",Line(text:"A",next:"{long}")),("{long}",Line(text:"B",next:"a"))])"#
    );
    let c = Chapter::from_ron(src.as_bytes()).unwrap();
    let mut h = History::new(&c, 1);
    for i in 0..101 {
        h.step(&c, i % 2, None, (i + 1) % 2, 2 + i as u64);
    }
    let saved = Snapshot::capture(&c, 1, &h);
    let path = saved.bind(&c).unwrap();
    // 以逐项真实编码为对照，检查恰好够、少一字节及全裁剪。
    let mut sizes = Vec::new();
    for n in 0..=101 {
        let mut d = saved.0.clone();
        d.anchor = Key::at(&c, n % 2);
        d.actions.drain(..n);
        d.truncated = n > 0;
        sizes.push(ron::to_string(&d).unwrap().len());
    }
    assert!(sizes[1] > sizes[0]);
    for limit in sizes[101]..=sizes[1] {
        let expected = sizes.iter().position(|&n| n <= limit).unwrap();
        assert_eq!(saved.0.cut(&c, &path, limit), expected);
    }
    let mut end = Data::new(&c, 1);
    assert_eq!(end.replay(&c).unwrap_err().code(), "snapshot_history");
    end.truncated = true;
    assert_eq!(end.replay(&c).unwrap().current, 1);
}

#[test]
fn verifies_real_mebibyte_boundary_with_a_synthetic_escaped_header() {
    let mut c = chapter();
    // 隔离章节输入上限与档案上限，仅在内测放大不参与执行的规则字符串。
    c.rules.push_str(&"\"".repeat(400_000));
    let n = saved(&c, 0).encode().unwrap().len();
    c.rules.push_str(&"x".repeat(LIMIT - n - 1));
    for size in LIMIT - 1..=LIMIT + 1 {
        let admitted = preflight(&c, LIMIT);
        if size <= LIMIT {
            c.snapshot_base = admitted.unwrap();
            let s = saved(&c, 1);
            let bytes = s.encode().unwrap();
            assert_eq!(bytes.len(), size - 1);
            let replay = Snapshot::decode(&c, &bytes).unwrap().bind(&c).unwrap();
            assert!(replay.truncated);
            assert!(replay.steps.is_empty());
            assert_eq!(saved(&c, 0).encode().unwrap().len(), size);
        } else {
            assert_eq!(admitted.unwrap_err().code(), "snapshot_limit");
            assert_eq!(saved(&c, 0).encode().unwrap_err(), Fault::InvalidSnapshot);
        }
        c.rules.push('x');
    }
}

#[test]
fn rejects_excessive_depth_and_reports_first_trailing_character() {
    let c = chapter();
    let mut text = String::from_utf8(saved(&c, 0).encode().unwrap()).unwrap();
    text.push_str("\n/* 汉字 */\n  ?");
    let err = Snapshot::decode(&c, text.as_bytes()).unwrap_err();
    assert_eq!(err.code(), "snapshot_parse");
    assert_eq!(err.position(), Some((3, 3)));
    assert_eq!(
        Snapshot::decode(&c, &[0xff]).unwrap_err().position(),
        Some((1, 1))
    );
    let deep = "[".repeat(100_000);
    let err = Snapshot::decode(&c, deep.as_bytes()).unwrap_err();
    assert_eq!(err.code(), "snapshot_limit");
    assert_eq!(err.position(), Some((1, 49)));
}
