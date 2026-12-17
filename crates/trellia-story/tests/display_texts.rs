//! UC-83 H4。字体预检覆盖完整声明，不依赖当前访问或已选择的路线。
#![forbid(unsafe_code)]

use trellia_story::Chapter;

#[test]
fn display_texts_include_hidden_and_unreachable_declarations_in_id_order() {
    let bytes = r#"(
        format:1, work:"test", version:"r1", chapter:"preflight", start:"A",
        vars:[("lit",Bool(false))],
        nodes:[
            ("Z",Line(speaker:"鸟",text:"夜\u{706f}",next:"end",cue:"bell")),
            ("end",End),
            ("C",Line(speaker:"",text:"repeat",next:"end")),
            ("A",Choice(options:[
                (id:"zzz",label:"\u{96fe}",when:Eq("lit",Bool(true)),next:"Z"),
                (id:"aaa",label:"repeat",next:"C"),
            ])),
            ("B",Line(text:"e\u{301}",next:"end")),
        ],
    )"#;
    let chapter = Chapter::from_ron(bytes.as_bytes()).unwrap();
    assert_eq!(
        chapter.entry().options().collect::<Vec<_>>(),
        [("aaa", "repeat")]
    );
    assert_eq!(
        chapter.display_texts().collect::<Vec<_>>(),
        ["雾", "repeat", "e\u{301}", "repeat", "鸟", "夜灯"]
    );
}

#[test]
fn fog_preflight_has_every_label_speaker_and_line_once() {
    let chapter = Chapter::from_ron(include_bytes!("../examples/fog.ron")).unwrap();
    assert_eq!(
        chapter.display_texts().collect::<Vec<_>>(),
        [
            "留下点灯",
            "先去渡口",
            "举灯回信",
            "放出漂流瓶",
            "小狐狸",
            "小狐狸问：“是先留下点盏灯，还是趁雾还浅，赶到渡口？”",
            "你擦亮了灯罩。雾里多了一颗很低的星星。",
            "你把信藏进衣襟，踩着湿漉漉的木板跑到渡口。",
            "河对岸，有人轻轻摇了一下铃。",
            "你举起灯。对岸也亮了一盏，信纸上慢慢浮出两个字——“收到”。",
            "你把信装进瓶子。小狐狸沿着岸边跑，一直送到它变成水面上的一个小点。",
        ]
    );
}

#[test]
fn display_fields_preserve_ownership_and_match_flat_order() {
    use trellia_story::{
        DisplayField,
        FieldKind::{Body, Label, Speaker},
    };
    let input = r#"(format:1, work:"w", version:"r1", chapter:"c", start:"C",
        vars:[("open",Bool(false))], nodes:[
          ("Z",Line(speaker:"甲",text:"\u{96fe}",next:"E")),
          ("C",Choice(options:[
            (id:"z",label:"同",when:Eq("open",Bool(true)),next:"Z"),
            (id:"a",label:"同",next:"D")])),
          ("D",Line(speaker:"",text:"乙",next:"E")), ("E",End)])"#;
    let c = Chapter::from_ron(input.as_bytes()).unwrap();
    let fields: Vec<_> = c
        .display_fields()
        .map(
            |DisplayField {
                 node,
                 kind,
                 option,
                 text,
             }| (node, kind, option, text),
        )
        .collect();
    assert_eq!(
        fields,
        [
            ("C", Label, Some("z"), "同"),
            ("C", Label, Some("a"), "同"),
            ("D", Body, None, "乙"),
            ("Z", Speaker, None, "甲"),
            ("Z", Body, None, "雾")
        ]
    );
    assert!(c.display_texts().eq(fields.iter().map(|f| f.3)));
}
