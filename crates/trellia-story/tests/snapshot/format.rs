//! 格式 1 的兼容样本和损坏字节。固定样本不调用当前写入器生成。
use super::*;

#[test]
fn r1_format_one_known_bytes_decode_and_reencode_verbatim() {
    let source =
        r#"(format:1,work:"w",chapter:"c",version:"v",start:"e",vars:[],nodes:[("e",End)])"#;
    const ARCHIVE: &str = concat!(
        r#"(format:1,work:"w",chapter:"c",version:"v","#,
        r#"rules:"(start:\"e\",vars:[],nodes:[(\"e\",End)])","#,
        r#"anchor:(node:"e",wait:"end",line:"",vars:[],options:[]),actions:[],"#,
        r#"current:(node:"e",wait:"end",line:"",vars:[],options:[]),truncated:false)"#,
    );
    let book = chapter(source);
    let mut copy = resume(&book, ARCHIVE.as_bytes());
    assert!(copy.view().point().is_end());
    assert_eq!(step(&mut copy, "").stop, Stop::NoChange);
    assert_eq!(bytes(&copy), ARCHIVE.as_bytes());
    assert_eq!(bytes(&start(&book)), ARCHIVE.as_bytes());
}

fn rejects(book: &Chapter, data: &[u8]) {
    let err = Snapshot::decode(book, data).unwrap_err();
    assert!(!err.code().is_empty());
    assert!(err.field().is_some() || err.position().is_some(), "{err}");
}

#[test]
fn r2_identity_and_rules_are_checked_independently_of_the_wait() {
    let book = chapter(FOG);
    let original = String::from_utf8(bytes(&start(&book))).unwrap();
    for (a, b) in [
        ("format:1", "format:2"),
        ("format:1", "format:1,format:1"),
        ("format:1", "format:1,unknown:0"),
        (r#"work:"fog""#, r#"work:"mist""#),
        (r#"chapter:"river""#, r#"chapter:"road""#),
        (r#"version:"r1""#, r#"version:"r2""#),
        (r#"rules:""#, r#"rules:"changed"#),
        ("truncated:false", "truncated:false,unexpected:true"),
    ] {
        let broken = original.replacen(a, b, 1);
        assert_ne!(original, broken);
        rejects(&book, broken.as_bytes());
    }
    rejects(&book, format!("{original} junk").as_bytes());
    rejects(&book, &[0xff]);
    rejects(&book, &[b'('; 4096]);
    rejects(&book, &original.as_bytes()[..original.len() - 1]);
    for n in [1_048_575, 1_048_576, 1_048_577] {
        let mut padded = original.as_bytes().to_vec();
        padded.resize(n, b' ');
        if n > 1_048_576 {
            rejects(&book, &padded);
        } else {
            assert_eq!(bytes(&resume(&book, &padded)), original.as_bytes());
        }
    }
}

#[test]
fn r2_legal_fields_do_not_imply_a_reachable_state_or_path() {
    let book = chapter(FOG);
    let s = walk(&book, &["", "light", "", ""]);
    let original = String::from_utf8(bytes(&s)).unwrap();
    let (past, current) = original.rsplit_once(",current:").unwrap();
    // 只改当前位置，不碰规则串或历史锚点。
    for (a, b) in [
        (r#"node:"C2""#, r#"node:"C1""#),
        (r#"wait:"choice""#, r#"wait:"dialogue""#),
        (r#"line:"S4""#, r#"line:"S2""#),
        (r#"("lit",Bool(true))"#, r#"("lit",Bool(false))"#),
        (r#"("lit",Bool(true))"#, r#"("lit",Int(1))"#),
        (
            r#"("lit",Bool(true))"#,
            r#"("lit",Bool(false)),("lit",Bool(true))"#,
        ),
        (r#"["signal","bottle"]"#, r#"["bottle","signal"]"#),
        (r#"["signal","bottle"]"#, r#"["signal","signal"]"#),
        ("vars:[", "unknown:1,vars:["),
    ] {
        let bad = current.replace(a, b);
        assert_ne!(bad, current);
        rejects(&book, format!("{past},current:{bad}").as_bytes());
    }
    for (a, b) in [
        (r#"anchor:(node:"S1""#, r#"anchor:(node:"S3""#),
        (
            r#"actions:["","light","",""]"#,
            r#"actions:["","leave","",""]"#,
        ),
        (
            r#"actions:["","light","",""]"#,
            r#"actions:["","signal","",""]"#,
        ),
        (r#"actions:["","light","",""]"#, "actions:[]"),
    ] {
        let bad = past.replace(a, b);
        assert_ne!(bad, past);
        rejects(&book, format!("{bad},current:{current}").as_bytes());
    }
    // 无历史时必须把截断后的锚点移至当前位置。
    let (header, _) = past.rsplit_once(",anchor:").unwrap();
    let (key, _) = current.rsplit_once(",truncated:").unwrap();
    let empty = format!("{header},anchor:{key},actions:[],current:{key},truncated:true)");
    let mut loaded = resume(&book, empty.as_bytes());
    assert!(loaded.view().truncated());
    assert_eq!(loaded.view().history().count(), 0);
    assert_eq!(step(&mut loaded, "signal").stop, Stop::Advanced);
    rejects(
        &book,
        empty
            .replace("truncated:true", "truncated:false")
            .as_bytes(),
    );
    // 同时替换锚点和当前位置，首尾仍相等，但未点灯时不可能显示 signal。
    let unreachable = key.replace("Bool(true)", "Bool(false)");
    assert_ne!(key, unreachable);
    rejects(
        &book,
        format!("{header},anchor:{unreachable},actions:[],current:{unreachable},truncated:true)")
            .as_bytes(),
    );
    assert_eq!(bytes(&s), original.as_bytes());
}

#[test]
fn r2_too_many_legal_steps_are_not_silently_dropped() {
    let book = chapter(FERRY);
    let saved = bytes(&walk(&book, &["again"; 128]));
    let text = String::from_utf8(saved).unwrap();
    let over = text.replacen("actions:[", r#"actions:["again","#, 1);
    assert_ne!(text, over);
    rejects(&book, over.as_bytes());
}
