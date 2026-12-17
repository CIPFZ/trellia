use super::{canonical, mapping};
use crate::Chapter;

const FIRST: &str = r#"(format:1,work:"w",chapter:"c",version:"1",start:"A",
    vars:[("A",Enum(["B","A"],"B")),("i",Int(0,2,0))],
    nodes:[("A",Line(text:"old",speaker:"Fox",cue:"bell",next:"B")),
    ("B",Choice(options:[(id:"go",label:"button",next:"C",when:Lt("i",Int(2)),
    updates:[Set("A",Tag("A")),Add("i",1)])],fallback:"D")),
    ("C",Jump("D")),("D",End),("X",End)])"#;

const SECOND: &str = r#"(format:1,work:"w",chapter:"c",version:"2",start:"Z",
    vars:[("i",Int(0,2,0)),("A",Enum(["A","B"],"B"))],
    nodes:[("X",End),("C",Jump("D")),("D",End),
    ("B",Choice(options:[(id:"yes",label:"choice",next:"C",when:Lt("i",Int(2)),
    updates:[Set("A",Tag("A")),Add("i",1)])],fallback:"D")),
    ("Z",Line(text:"new",revision:Some("r2"),next:"B"))])"#;

const MAP: &str = r#"(format:1,work:"w",chapter:"c",from:"1",to:"2",
    ids:[("go","yes"),("A","Z"),("B","B"),("C","C"),("D","D"),("X","X")])"#;

fn chapter(s: &str) -> Chapter {
    Chapter::from_ron(s.as_bytes()).unwrap()
}

#[test]
fn presentation_is_excluded_and_renamed_nodes_are_sorted_again() {
    let old = chapter(FIRST);
    let new = chapter(SECOND);
    let rules = canonical(&old.source).unwrap();
    assert_eq!(
        rules,
        canonical(
            &chapter(
                &SECOND
                    .replace("\"Z\"", "\"A\"")
                    .replace("\"yes\"", "\"go\"")
            )
            .source
        )
        .unwrap()
    );
    let ids = mapping(&old, &new, MAP.as_bytes()).unwrap();
    assert_eq!(ids["A"], "Z");
    assert_eq!(ids["go"], "yes");
    assert_eq!(ids.len(), 6);
}

#[test]
fn compares_future_and_unreachable_rules() {
    let old = chapter(FIRST);
    let new = chapter(SECOND);
    for (before, after) in [
        ("start:\"Z\"", "start:\"B\""),
        ("Int(0,2,0)", "Int(0,2,1)"),
        ("Int(2)", "Int(1)"),
        ("next:\"C\"", "next:\"D\""),
        ("fallback:\"D\"", "fallback:\"X\""),
        ("Jump(\"D\")", "Jump(\"X\")"),
        ("(\"X\",End)", "(\"X\",Jump(\"C\"))"),
        (
            "Set(\"A\",Tag(\"A\")),Add(\"i\",1)",
            "Add(\"i\",1),Set(\"A\",Tag(\"A\"))",
        ),
    ] {
        let changed = chapter(&SECOND.replace(before, after));
        assert_ne!(
            canonical(&new.source).unwrap(),
            canonical(&changed.source).unwrap(),
            "{before}"
        );
        assert!(mapping(&old, &changed, MAP.as_bytes()).is_err(), "{before}");
    }
}

#[test]
fn mapping_requires_every_explicit_pair_and_matching_identity() {
    let old = chapter(FIRST);
    let new = chapter(SECOND);
    for (before, after) in [
        ("format:1", "format:2"),
        ("from:\"1\"", "from:\"0\""),
        ("to:\"2\"", "to:\"3\""),
        ("work:\"w\"", "work:\"q\""),
        ("chapter:\"c\"", "chapter:\"z\""),
        ("format:1", "format:1,format:1"),
        ("format:1", "format:1,unknown:1"),
        ("(\"B\",\"B\"),", ""),
        ("(\"B\",\"B\"),", "(\"B\",\"B\"),(\"B\",\"B\"),"),
        ("(\"X\",\"X\")", "(\"X\",\"B\")"),
        ("(\"X\",\"X\")", "(\"X\",\"unknown\")"),
        (
            "(\"go\",\"yes\"),(\"A\",\"Z\")",
            "(\"go\",\"Z\"),(\"A\",\"yes\")",
        ),
    ] {
        assert!(
            mapping(&old, &new, MAP.replace(before, after).as_bytes()).is_err(),
            "{after}"
        );
    }
}

#[test]
fn format_one_preserves_the_rule_shape() {
    let rules = canonical(&chapter(FIRST).source).unwrap();
    assert_eq!(
        rules,
        concat!(
            r#"(start:"A",vars:[("A",Enum(["A","B"],"B")),("i",Int(0,2,0))],nodes:[("A",Line("B")),"#,
            r#"("B",Choice([(id:"go",when:Lt("i",Int(2)),updates:[Set("A",Tag("A")),Add("i",1)],next:"C")],Some("D"))),"#,
            r#"("C",Jump("D")),("D",End),("X",End)])"#
        )
    );
}

#[test]
fn mapping_input_has_independent_size_depth_and_pair_limits() {
    let old = chapter(FIRST);
    let new = chapter(SECOND);
    let mut padded = MAP.as_bytes().to_vec();
    for size in [1048575, 1048576, 1048577] {
        padded.resize(size, b' ');
        let result = mapping(&old, &new, &padded);
        if size > 1048576 {
            assert_eq!(result.unwrap_err().code(), "mapping_limit");
        } else {
            assert!(result.is_ok());
        }
    }
    for count in [8447, 8448, 8449] {
        let pairs = r#"("x","x"),"#.repeat(count);
        let input = format!(r#"(format:1,work:"w",chapter:"c",from:"1",to:"2",ids:[{pairs}])"#);
        if count > 8448 {
            assert_eq!(
                mapping(&old, &new, input.as_bytes()).unwrap_err().code(),
                "mapping_limit"
            );
        } else {
            assert_eq!(super::parse(input.as_bytes()).unwrap().ids.len(), count);
        }
    }
    let deep = format!("{}{}", "(".repeat(50_000), ")".repeat(50_000));
    let err = mapping(&old, &new, deep.as_bytes()).unwrap_err();
    assert_eq!(
        (err.code(), err.position()),
        ("mapping_limit", Some((1, 49)))
    );
    for input in [&b"\n\xff"[..], &[MAP.as_bytes(), b"\n?"].concat()] {
        let err = mapping(&old, &new, input).unwrap_err();
        assert_eq!(err.code(), "mapping_parse");
        assert!(err.position().is_some());
        assert_eq!(err.field(), Some("mapping"));
    }
}

#[test]
fn branch_priority_targets_and_update_order_survive_renaming() {
    let src = r#"(format:1,work:"w",chapter:"c",version:"1",start:"A",vars:[("n",Int(0,3,0))],
        nodes:[("A",Assign(updates:[Set("n",Int(0)),Add("n",1)],next:"B")),
        ("B",Branch(cases:[(Lt("n",Int(2)),"C"),(Always,"D")],otherwise:"X")),
        ("C",End),("D",End),("X",End)])"#;
    let ids = r#"(format:1,work:"w",chapter:"c",from:"1",to:"2",
        ids:[("A","A"),("B","M"),("C","D"),("D","C"),("X","E")])"#;
    let revised = src
        .replace("version:\"1\"", "version:\"2\"")
        .replace("\"B\"", "\"M\"")
        .replace("\"X\"", "\"E\"")
        .replace("\"C\"", "\"temp\"")
        .replace("\"D\"", "\"C\"")
        .replace("\"temp\"", "\"D\"");
    let old = chapter(src);
    assert!(mapping(&old, &chapter(&revised), ids.as_bytes()).is_ok());
    for (before, after, node) in [
        (r#"next:"M""#, r#"next:"E""#, "A"),
        (
            r#"Set("n",Int(0)),Add("n",1)"#,
            r#"Add("n",1),Set("n",Int(0))"#,
            "A",
        ),
        (
            r#"(Lt("n",Int(2)),"D"),(Always,"C")"#,
            r#"(Always,"C"),(Lt("n",Int(2)),"D")"#,
            "M",
        ),
        (r#"otherwise:"E""#, r#"otherwise:"C""#, "M"),
    ] {
        let changed = chapter(&revised.replace(before, after));
        let err = mapping(&old, &changed, ids.as_bytes()).unwrap_err();
        assert_eq!((err.code(), err.node()), ("mapping_rules", Some(node)));
    }
}

#[test]
fn equivalent_targets_do_not_allow_option_reordering_or_reparenting() {
    let old = chapter(
        r#"(format:1,work:"w",chapter:"c",version:"1",vars:[],start:"A",
        nodes:[("A",Choice(options:[(id:"x",label:"X",next:"E"),(id:"y",label:"Y",next:"E")])),
        ("B",Choice(options:[(id:"z",label:"Z",next:"E")])),("E",End)])"#,
    );
    let ids = r#"(format:1,work:"w",chapter:"c",from:"1",to:"2",
        ids:[("A","A"),("B","B"),("E","E"),("x","x"),("y","y"),("z","z")])"#;
    for (x, y, z) in [("y", "x", "z"), ("z", "y", "x")] {
        let new = chapter(&format!(
            r#"(format:1,work:"w",chapter:"c",version:"2",vars:[],start:"A",
            nodes:[("A",Choice(options:[(id:"{x}",label:"X",next:"E"),(id:"{y}",label:"Y",next:"E")])),
            ("B",Choice(options:[(id:"{z}",label:"Z",next:"E")])),("E",End)])"#
        ));
        let err = mapping(&old, &new, ids.as_bytes()).unwrap_err();
        assert_eq!((err.code(), err.node()), ("mapping_rules", Some("A")));
    }
    let same = ids.replace("to:\"2\"", "to:\"1\"");
    let err = mapping(&old, &old, same.as_bytes()).unwrap_err();
    assert_eq!((err.code(), err.field()), ("mapping_identity", Some("to")));
}
