use super::{Chapter, Value};

#[test]
fn borrowed_lines_and_choices_keep_their_owner() {
    let src = r#"(format:1,work:"a",chapter:"s",version:"v",start:"A",
      vars:[("v",Enum(["red","blue"],"red"))],
      nodes:[("A",Line(speaker:"Fox",text:"Hello",revision:Some("r2"),cue:"bell",next:"M")),
      ("M",Choice(options:[(id:"yes",label:"Y",next:"E")])),("E",End)])"#;
    let book = Chapter::from_ron(src.as_bytes()).unwrap();
    let a = book.entry();
    let m = a.advance().unwrap();
    assert_eq!(m.revision(), Some("r2"));
    assert_eq!(m.value("v"), Some(Value::Tag("red")));
    assert_eq!(m.speaker(), Some("Fox"));
    assert_eq!(a.cue(), Some("bell"));
    assert_eq!(m.cue(), None);
    assert!(std::ptr::eq(a.text().unwrap(), m.text().unwrap()));
    assert!(m.advance().is_none());
    assert!(m.choose("no").is_none());
    assert_eq!(m.options().collect::<Vec<_>>(), [("yes", "Y")]);
    assert!(m.choose("yes").unwrap().is_end());
}

#[test]
fn a_reachable_overflow_identifies_the_action() {
    let src = r#"(format:1,work:"a",chapter:"ch",version:"v",start:"M",
      vars:[("n",Int(0,2147483647,2147483647))],
      nodes:[("M",Choice(options:[(id:"inc",label:"+",next:"M",updates:[Add("n",1)])]))])"#;
    let error = Chapter::from_ron(src.as_bytes()).unwrap_err();
    assert_eq!(error.chapter(), Some("ch"));
    assert_eq!(error.node(), Some("M"));
    assert_eq!(error.field(), Some("inc"));
    assert_eq!(error.code(), "overflow");
    assert!(error.to_string().contains("n"));
}

#[test]
fn equal_text_does_not_merge_different_retained_lines() {
    let src = r#"(format:1,work:"a",chapter:"s",version:"v",start:"M",vars:[],
      nodes:[("M",Choice(options:[(id:"u",label:"A",next:"A"),(id:"v",label:"B",next:"B")])),
      ("A",Line(text:"X",next:"E")),("B",Line(text:"X",next:"E")),("E",End)])"#;
    let b = Chapter::from_ron(src.as_bytes()).unwrap();
    assert_eq!((b.state_count(), b.edge_count()), (5, 4));
    for (option, id) in [("u", "A"), ("v", "B")] {
        let end = b.entry().choose(option).unwrap().advance().unwrap();
        assert_eq!(end.line_id(), Some(id));
        assert_eq!(end.revision(), Some("v"));
    }
}

#[test]
fn automatic_cycle_can_terminate_after_variable_change() {
    let src = r#"(format:1,work:"a",chapter:"s",version:"1",start:"B",
    vars:[("i",Int(0,2,0))],nodes:[
    ("B",Branch(cases:[(Lt("i",Int(2)),"A")],otherwise:"E")),
    ("A",Assign(updates:[Add("i",1)],next:"B")),("E",End)])"#;
    let book = Chapter::from_ron(src.as_bytes()).unwrap();
    assert_eq!(book.entry().value("i"), Some(Value::Int(2)));
    let cycle = src.replace(r#"Add("i",1)"#, r#"Add("i",0)"#);
    assert_eq!(
        Chapter::from_ron(cycle.as_bytes()).unwrap_err().code(),
        "automatic_cycle"
    );
}

#[test]
fn second_failure_discards_candidate_updates_and_target() {
    let src = r#"(format:1,work:"a",chapter:"ch",version:"v",start:"M",
      vars:[("coins",Int(0,2,2)),("paid",Bool(true))],
      nodes:[("M",Choice(options:[(id:"refund",label:"R",next:"sound",
         updates:[Set("paid",Bool(false)),Add("coins",1)])])),
         ("sound",Line(text:"X",cue:"bell",next:"M"))])"#;
    let source = super::source::parse(src.as_bytes()).unwrap();
    let mut builder = super::graph::Builder::new(&source);
    assert_eq!(builder.expand().unwrap_err().code(), "type_or_bounds");
    assert_eq!(builder.states.len(), 1);
    assert_eq!(builder.states[0].key.vars.as_ref(), [2, 1]);
    assert!(builder.states[0].next.is_empty());
}
#[test]
fn empty_optional_identifier_is_not_an_omission() {
    for (node, field) in [
        (r#"Line(text:"X",next:"A",cue:"")"#, "cue"),
        (
            r#"Choice(options:[(id:"x",label:"x",next:"A")],fallback:"")"#,
            "fallback",
        ),
    ] {
        let src = format!(
            r#"(format:1,work:"x",chapter:"c",version:"1",vars:[],start:"A",nodes:[("A",{node})])"#
        );
        let err = Chapter::from_ron(src.as_bytes()).unwrap_err();
        assert_eq!(err.code(), "invalid_id");
        assert_eq!(err.field(), Some(field));
    }
}
#[test]
fn closed_unreachable_component_is_an_error() {
    let src = br#"(format:1,work:"x",chapter:"c",version:"1",vars:[],start:"A",
    nodes:[("A",End),("B",Jump("C")),("C",Jump("B"))])"#;
    let err = Chapter::from_ron(src).unwrap_err();
    assert_eq!(err.code(), "automatic_cycle");
    assert_eq!(err.node(), Some("B"));
}

#[test]
fn trailing_input_points_at_first_non_comment_character() {
    let src = "(format:1,work:\"a\",chapter:\"ch\",version:\"1\",\n vars:[],start:\"A\",nodes:[(\"A\",End)])";
    for (suffix, line, col) in [
        ("\n  ?", 3, 3),
        (
            " /*中文*/ ?",
            2,
            src.lines().last().unwrap().chars().count() + 9,
        ),
        (" // 注释\r\n\t ?!", 3, 3),
        ("\n/* 中文\n */ 多余", 4, 5),
        ("\n  尾", 3, 3),
    ] {
        let input = format!("{src}{suffix}");
        let e = Chapter::from_ron(input.as_bytes()).unwrap_err();
        assert_eq!(e.code(), "parse");
        assert_eq!(e.position(), Some((line, col)), "{suffix:?}");
    }
}
