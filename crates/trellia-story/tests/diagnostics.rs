//! UC-80 校验作者能依赖的错误分类和定位信息。
#![forbid(unsafe_code)]

use trellia_story::{Chapter, Diagnostic};

const BASIC: &str = r#"(format:1,work:"sample",version:"v1",chapter:"story",
start:"x",vars:[],nodes:[("x",End)])"#;

fn error(src: &[u8], code: &str) -> Diagnostic {
    let err = Chapter::from_ron(src).unwrap_err();
    let display: &dyn std::error::Error = &err;
    assert_eq!(err.code(), code, "{display}");
    assert!(display.to_string().contains(code));
    err
}

#[test]
fn parse_errors_locate_bad_fields_trailing_data_and_invalid_utf8() {
    for head in ["start:0", "start:\"x\",start:\"x\"", "typo:0,start:\"x\""] {
        let src = BASIC.replace(r#"start:"x""#, head);
        let err = error(src.as_bytes(), "parse");
        let (line, col) = err.position().unwrap();
        assert_eq!(line, 2);
        assert!(col > 0);
    }
    let trailing = format!("{BASIC}\n  ?");
    assert_eq!(error(trailing.as_bytes(), "parse").position(), Some((3, 3)));
    let mut invalid = "(\n雾中".as_bytes().to_vec();
    invalid.push(0xff);
    assert_eq!(error(&invalid, "utf8").position(), Some((2, 3)));
    let nested = BASIC.replace("End", r#"Line(text:"A",extra:0,next:"x")"#);
    assert_eq!(error(nested.as_bytes(), "parse").position().unwrap().0, 2);
}

#[test]
fn duplicate_declarations_and_invalid_defaults_name_their_fields() {
    for (old, new, code, field) in [
        ("format:1", "format:2", "chapter_format", "format"),
        (r#"version:"v1""#, r#"version:"""#, "bad_version", "version"),
        (r#"start:"x""#, r#"start:"gone""#, "unknown_target", "start"),
        (
            r#"work:"sample""#,
            r#"work:"0sample""#,
            "invalid_id",
            "work",
        ),
        (
            "vars:[]",
            r#"vars:[("v",Bool(false)),("v",Bool(true))]"#,
            "duplicate_id",
            "vars",
        ),
        (
            "vars:[]",
            r#"vars:[("v",Enum(["a","b","a"],"a"))]"#,
            "duplicate_id",
            "vars",
        ),
        (
            "vars:[]",
            r#"vars:[("v",Enum(["a","b"],"c"))]"#,
            "bad_initial",
            "vars",
        ),
        (
            "vars:[]",
            r#"vars:[("v",Int(0,2,3))]"#,
            "bad_initial",
            "vars",
        ),
    ] {
        let err = error(BASIC.replace(old, new).as_bytes(), code);
        assert_eq!(err.chapter(), Some("story"));
        assert_eq!(err.field(), Some(field));
    }
}

#[test]
fn unreachable_nodes_are_checked_even_after_an_immediate_end() {
    for (bad, code) in [
        (r#"Jump("missing")"#, "unknown_target"),
        (r#"Jump("dead")"#, "automatic_cycle"),
        (r#"Line(text:"",next:"x")"#, "empty_text"),
        (
            r#"Assign(updates:[Set("v",Int(1))],next:"x")"#,
            "undeclared",
        ),
        (
            r#"Choice(options:[(id:"a",label:"",next:"x")])"#,
            "empty_label",
        ),
        (
            r#"Choice(options:[(id:"a",label:"A",next:"x",when:Not(Always))])"#,
            "missing_fallback",
        ),
        (
            r#"Choice(options:[(id:"x",label:"A",next:"x")])"#,
            "duplicate_id",
        ),
        (
            r#"Choice(options:[(id:"a",label:"A",next:"x"),(id:"a",label:"B",next:"x")])"#,
            "duplicate_id",
        ),
        (
            r#"Branch(cases:[(Any([]),"x")],otherwise:"x")"#,
            "empty_condition",
        ),
        (
            r#"Branch(cases:[(Any([Always,Eq("gone",Int(0))]),"x")],otherwise:"x")"#,
            "undeclared",
        ),
    ] {
        let src = BASIC.replace("End", &format!(r#"End),("dead",{bad}"#));
        let err = error(src.as_bytes(), code);
        assert_eq!(err.node(), Some("dead"), "{err}");
        assert_eq!(err.chapter(), Some("story"));
        if code == "unknown_target" {
            assert!(err.to_string().contains("missing"));
        }
    }
    let duplicate = BASIC.replace("End", r#"End),("x",End"#);
    let err = error(duplicate.as_bytes(), "duplicate_id");
    assert_eq!(err.node(), Some("x"));
}

#[test]
fn wrong_condition_types_and_undeclared_enum_members_are_rejected() {
    let src = include_str!("fixtures/kite.ron");
    for (old, new, node) in [
        (
            r#"Eq("cloth",Tag("red"))"#,
            r#"Eq("cloth",Tag("silver"))"#,
            "gust",
        ),
        (
            r#"Lt("turns",Int(2))"#,
            r#"Lt("cloth",Tag("red"))"#,
            "spool",
        ),
        (r#"Add("turns",1)"#, r#"Add("cloth",1)"#, "tighten"),
    ] {
        let err = error(src.replace(old, new).as_bytes(), "type_or_bounds");
        assert_eq!(err.chapter(), Some("hill"));
        assert_eq!(err.node(), Some(node));
    }
}

#[test]
fn overflow_and_reachable_automatic_loops_identify_the_trigger() {
    let src = r#"(format:1,work:"test",version:"v1",chapter:"case",start:"choice",
    vars:[("i",Int(-2147483648,2147483647,2147483647))],
    nodes:[("choice",Choice(options:[(id:"go",label:"走",next:"a")])),
           ("a",Assign(updates:[Add("i",1)],next:"e")),("e",End)])"#;
    for (replacement, code) in [
        (r#"Assign(updates:[Add("i",1)],next:"e")"#, "overflow"),
        (
            r#"Branch(cases:[(Eq("i",Int(2147483647)),"a")],otherwise:"e")"#,
            "automatic_cycle",
        ),
        (
            r#"Choice(options:[(id:"no",label:"X",next:"e",when:Not(Always))],fallback:"a")"#,
            "automatic_cycle",
        ),
    ] {
        let bad = src.replace(r#"Assign(updates:[Add("i",1)],next:"e")"#, replacement);
        let err = error(bad.as_bytes(), code);
        assert_eq!(err.node(), Some("choice"), "{err}");
        assert_eq!(err.field(), Some("go"));
        assert_eq!(err.chapter(), Some("case"));
    }
}
