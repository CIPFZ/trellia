//! UC-80 直接在章节的真实预算下构造临界输入。每组只跨越一条上限。
#![forbid(unsafe_code)]

use trellia_story::{Chapter, Diagnostic, Value};

fn chapter(start: &str, vars: &str, nodes: &str) -> String {
    format!(
        r#"(format:1,work:"test",version:"v1",chapter:"caps",start:"{start}",vars:[{vars}],nodes:[{nodes}])"#
    )
}

fn join(n: usize, f: impl Fn(usize) -> String) -> String {
    (0..n).map(f).collect::<Vec<_>>().join(",")
}

fn compiled(src: &str) -> Chapter {
    Chapter::from_ron(src.as_bytes()).unwrap()
}

fn reject(src: &str, code: &str) -> Diagnostic {
    let err = Chapter::from_ron(src.as_bytes()).unwrap_err();
    assert_eq!(err.code(), code, "{err}");
    err
}

fn source_error(src: &str, code: &str, node: &str, field: &str) {
    let err = reject(src, code);
    assert_eq!(err.chapter(), Some("caps"), "{err}");
    assert_eq!(err.node(), Some(node), "{err}");
    assert_eq!(err.field(), Some(field), "{err}");
}

#[test]
fn byte_id_and_structural_depth_limits() {
    for n in [262143, 262144, 262145] {
        let empty = chapter("X", "", r#"("X",Line(text:"",next:"X"))"#);
        let text = "Q".repeat(n - empty.len());
        let src = empty.replace(r#"text:"""#, &format!(r#"text:"{text}""#));
        assert_eq!(src.len(), n);
        if n > 262144 {
            reject(&src, "byte_limit");
        } else {
            assert_eq!(compiled(&src).entry().text(), Some(text.as_str()));
        }
    }
    for n in [47, 48, 49] {
        let id = "x".repeat(n);
        let named = chapter(&id, "", &format!(r#"("{id}",End)"#));
        // 外层结构、节点列表、节点对、Choice、选项列表与选项共六层。
        let pred = format!("{}Always{}", "Not(".repeat(n - 6), ")".repeat(n - 6));
        let deep = chapter(
            "X",
            "",
            &format!(
                r#"("X",Choice(options:[
            (id:"a",label:"A",when:{pred},next:"X"),(id:"b",label:"B",next:"X")]))"#
            ),
        );
        if n == 49 {
            reject(&named, "invalid_id");
            assert!(reject(&deep, "nesting_limit").position().is_some());
        } else {
            assert_eq!(compiled(&named).entry().node(), id);
            assert_eq!(compiled(&deep).edge_count(), if n == 48 { 2 } else { 1 });
        }
    }
    let literal = "([(".repeat(70);
    let quoted = chapter(
        "X",
        "",
        &format!(r##"("X",Line(text:r#"{literal}"#,next:"X"))"##),
    );
    let commented = format!("{quoted} /* {literal} */");
    assert_eq!(compiled(&commented).entry().text(), Some(literal.as_str()));
}

#[test]
fn bounded_definition_lists() {
    for n in [255, 256, 257] {
        let src = chapter("n0", "", &join(n, |i| format!(r#"("n{i}",End)"#)));
        if n > 256 {
            assert!(reject(&src, "list_limit").position().is_some());
        } else {
            assert!(compiled(&src).entry().is_end());
        }
    }
    for n in [31, 32, 33] {
        let vars = chapter(
            "X",
            &join(n, |i| format!(r#"("v{i}",Bool(true))"#)),
            r#"("X",End)"#,
        );
        let options = join(n, |i| format!(r#"(id:"o{i}",label:"O",next:"X")"#));
        let fan = chapter("X", "", &format!(r#"("X",Choice(options:[{options}]))"#));
        let ops = join(n, |_| r#"Add("i",1)"#.into());
        let updates = chapter(
            "X",
            r#"("i",Int(0,40,0))"#,
            &format!(r#"("X",Assign(updates:[{ops}],next:"E")),("E",End)"#),
        );
        if n > 32 {
            for src in [vars, fan, updates] {
                assert!(reject(&src, "list_limit").position().is_some());
            }
        } else {
            assert_eq!(
                compiled(&vars).entry().value(&format!("v{}", n - 1)),
                Some(Value::Bool(true))
            );
            assert_eq!(compiled(&fan).edge_count(), n);
            assert_eq!(
                compiled(&updates).entry().value("i"),
                Some(Value::Int(n as i32))
            );
        }
    }
}

#[test]
fn entry_and_advance_have_separate_automatic_budgets() {
    for n in [7, 8, 9] {
        let chain = join(n, |i| format!(r#"("J{i}",Jump("J{}"))"#, i + 1));
        let nodes = format!(r#"{chain},("J{n}",End)"#);
        let start = chapter("J0", "", &nodes);
        let after = chapter(
            "X",
            "",
            &format!(r#"("X",Line(text:"X",next:"J0")),{nodes}"#),
        );
        if n > 8 {
            source_error(&start, "auto_limit", "J0", "start");
            source_error(&after, "auto_limit", "X", "advance");
        } else {
            assert!(compiled(&start).entry().is_end());
            assert!(compiled(&after).entry().advance().unwrap().is_end());
        }
    }
    // 从入口到对白和从对白到结束都恰好八步。
    let pair = join(8, |i| {
        format!(r#"("a{i}",Jump("a{}")),("b{i}",Jump("b{}"))"#, i + 1, i + 1)
    });
    let src = chapter(
        "a0",
        "",
        &format!(r#"{pair},("a8",Line(text:"X",next:"b0")),("b8",End)"#),
    );
    assert!(compiled(&src).entry().advance().unwrap().is_end());
}

fn counter(n: usize, holds: usize, extra: &str, entry: &str) -> String {
    let last = n - 1;
    let stay = join(holds, |i| format!(r#"(id:"hold{i}",label:"等",next:"X")"#));
    let nodes = format!(
        r#"("X",Choice(options:[
        (id:"inc",label:"+",when:Lt("i",Int({last})),updates:[Add("i",1)],next:"X"),
        {stay}{extra}])){entry}"#
    );
    let start = if entry.is_empty() { "X" } else { "S" };
    chapter(start, &format!(r#"("i",Int(0,{last},0))"#), &nodes)
}

#[test]
fn distinct_states_and_edges_to_repeated_targets() {
    for n in [4095, 4096, 4097] {
        let src = counter(n, 1, "", "");
        if n > 4096 {
            source_error(&src, "key_limit", "X", "inc");
        } else {
            let book = compiled(&src);
            assert_eq!((book.state_count(), book.edge_count()), (n, 2 * n - 1));
        }
    }
    // 2,047 次加一、每个状态七条自环，再加零至两条有条件的自环。
    for extra in 0..=2 {
        let option = format!(r#",(id:"more",label:"再等",when:Lt("i",Int({extra})),next:"X")"#);
        let src = counter(2048, 7, &option, "");
        if extra == 2 {
            source_error(&src, "edge_limit", "X", "hold6");
        } else {
            let book = compiled(&src);
            assert_eq!(
                (book.state_count(), book.edge_count()),
                (2048, 16383 + extra)
            );
        }
    }
}

#[test]
fn work_limit_counts_individual_short_circuited_conditions() {
    // 2,000 次抵达 X，各计一次访问、三项选择和 495 个条件。
    // 另有 999 次更新及入口的 Branch、All 和 n 个子项。合计 999,001 + n。
    let hidden = format!(
        r#",(id:"never",label:"隐藏",next:"X",when:All([{}Lt("i",Int(0)),Always]))"#,
        "Always,".repeat(491)
    );
    for n in [998, 999, 1000] {
        let entry = format!(
            r#",("S",Branch(cases:[(All([{}]),"X")],otherwise:"X"))"#,
            "Always,".repeat(n)
        );
        let src = counter(1000, 1, &hidden, &entry);
        if n == 1000 {
            source_error(&src, "work_limit", "X", "hold0");
        } else {
            let book = compiled(&src);
            assert_eq!((book.state_count(), book.edge_count()), (1000, 1999));
        }
    }
}

#[test]
fn many_states_share_the_same_large_line() {
    let text = "Q".repeat(250000);
    let nodes = format!(
        r#"("X",Line(text:"{text}",next:"C")),
        ("C",Choice(options:[
          (id:"inc",label:"+",when:Lt("i",Int(2047)),updates:[Add("i",1)],next:"X"),
          (id:"hold",label:"等",next:"X")]))"#
    );
    let book = compiled(&chapter("X", r#"("i",Int(0,2047,0))"#, &nodes));
    assert_eq!(book.state_count(), 4096);
    let first = book.entry().text().unwrap();
    let mut line = book.entry();
    for _ in 0..2047 {
        let choice = line.advance().unwrap();
        line = choice.choose("inc").unwrap();
        assert!(std::ptr::eq(first, line.text().unwrap()));
        assert!(std::ptr::eq(first, choice.text().unwrap()));
    }
    assert_eq!(line.value("i"), Some(Value::Int(2047)));
}

#[test]
fn large_enum_keeps_member_names_after_sorting() {
    let names = join(19_000, |i| format!(r#""color{:05}""#, 18_999 - i));
    let vars = format!(r#"("i",Int(0,999,0)),("c",Enum([{names}],"color00000"))"#);
    let set = join(20, |_| r#"Set("c",Tag("color18999"))"#.to_owned());
    let nodes = format!(
        r#"("X",Choice(options:[
         (id:"inc",label:"+",next:"X",when:Lt("i",Int(999)),updates:[Add("i",1),{set}]),
         (id:"hold",label:"等",next:"X",updates:[{set}])]))"#
    );
    let book = compiled(&chapter("X", &vars, &nodes));
    let p = book.entry();
    assert_eq!(p.value("c"), Some(Value::Tag("color00000")));
    assert_eq!(
        p.choose("inc").unwrap().value("c"),
        Some(Value::Tag("color18999"))
    );
    assert_eq!((book.state_count(), book.edge_count()), (1001, 2001));
}
