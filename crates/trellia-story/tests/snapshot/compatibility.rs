//! 明确区分展示变更、规则变更和可证明的单步改名。
use super::*;

#[test]
fn r2_presentation_changes_use_the_current_text_and_revision() {
    let old = chapter(FOG);
    let translated = FOG
        .replace("小狐狸", "Fox")
        .replace("留下点灯", "Light")
        .replace(r#"cue:"bell""#, r#"cue:"sound""#)
        .replace(r#"Line(speaker:"#, r#"Line(revision:Some("v2"),speaker:"#);
    let new = chapter(&translated);
    let original = bytes(&walk(&old, &[""]));
    let mut s = resume(&new, &original);
    let p = s.view().point();
    assert_eq!(p.speaker(), Some("Fox"));
    assert_eq!(p.revision(), Some("v2"));
    assert!(p.text().unwrap().starts_with("Fox"));
    assert_eq!(p.options().next(), Some(("light", "Light")));
    assert_eq!(bytes(&s), original);
    step(&mut s, "light");
    assert_eq!(step(&mut s, "").events, [Event::Cue("sound".into())]);
}

#[test]
fn r3_a_future_condition_constant_is_part_of_the_rules_even_if_never_observable() {
    let a = FOG
        .replace("vars:[", r#"vars:[("level",Int(0,10,0)),"#)
        .replace(r#"id:"light""#, r#"id:"light",when:Lt("level",Int(4))"#);
    let b = a.replace("Int(4)", "Int(5)");
    assert_ne!(a, b);
    let old = chapter(&a);
    let other = chapter(&b);
    assert_eq!(old.state_count(), other.state_count());
    assert_eq!(old.edge_count(), other.edge_count());
    let saved = start(&old).snapshot();
    let data = saved.encode().unwrap();
    assert!(Snapshot::decode(&other, &data).is_err());
    let new = chapter(&renamed(&b));
    assert!(saved.migrate(&old, &new, RENAME.as_bytes()).is_err());
    assert!(saved.migrate(&other, &new, RENAME.as_bytes()).is_err());
    assert!(matches!(
        Session::resume(other.clone(), &saved),
        Err(Fault::InvalidSnapshot)
    ));
    let mut live = walk(&other, &[""]);
    let ticket = live.view().ticket();
    assert_eq!(live.restore(&ticket, &saved), Err(Fault::InvalidSnapshot));
    assert_eq!(ticket, live.view().ticket());
    assert_eq!(live.view().point().node(), "C1");
    assert_eq!(saved.encode().unwrap(), data);
}

#[test]
fn r3_reject_incomplete_or_incompatible_maps_instead_of_guessing() {
    let old = chapter(FOG);
    let new = chapter(&renamed(FOG));
    let saved = start(&old).snapshot();
    let original = saved.encode().unwrap();
    for (a, b) in [
        ("format:1", "format:2"),
        ("format:1", "format:1,format:1"),
        ("format:1", "format:1,other:1"),
        (r#"from:"r1""#, r#"from:"r0""#),
        (r#"to:"r2""#, r#"to:"r3""#),
        (r#"("S1","S1"),"#, ""),
        (r#"("S1","S1")"#, r#"("S1","S2")"#),
        (r#"("S1","S1")"#, r#"("S1","S1"),("S1","S1")"#),
        (r#"("S1","S1"),("S2","S2")"#, r#"("S1","S2"),("S2","S1")"#),
    ] {
        let map = RENAME.replace(a, b);
        assert_ne!(map, RENAME);
        let err = saved.migrate(&old, &new, map.as_bytes()).unwrap_err();
        assert!(err.field().is_some(), "{err}");
    }
    for change in [
        FOG.replace(r#"work:"fog""#, r#"work:"rain""#),
        FOG.replace(r#"chapter:"river""#, r#"chapter:"brook""#),
        FOG.replace("Bool(false)", "Int(0)")
            .replace("Bool(true)", "Int(1)")
            .replace(r#"vars:[("lit",Int(0))"#, r#"vars:[("lit",Int(0,1,0))"#),
        FOG.replace(r#"id:"light""#, r#"id:"temporary""#)
            .replace(r#"id:"bottle""#, r#"id:"light""#)
            .replace(r#"id:"temporary""#, r#"id:"bottle""#),
    ] {
        assert_ne!(change, FOG);
        let incompatible = chapter(&renamed(&change));
        assert!(
            saved
                .migrate(&old, &incompatible, RENAME.as_bytes())
                .is_err()
        );
    }
    let same = RENAME.replace(r#"to:"r2""#, r#"to:"r1""#);
    let same_version = chapter(&renamed(FOG).replace(r#"version:"r2""#, r#"version:"r1""#));
    assert!(saved.migrate(&old, &same_version, same.as_bytes()).is_err());
    for n in [1_048_575, 1_048_576, 1_048_577] {
        let mut map = RENAME.as_bytes().to_vec();
        map.resize(n, b' ');
        let result = saved.migrate(&old, &new, &map);
        assert_eq!(result.is_ok(), n <= 1_048_576);
    }
    for bad in [&[0xff][..], &[b'('; 4096]] {
        let err = saved.migrate(&old, &new, bad).unwrap_err();
        assert!(err.field().is_some(), "{err}");
    }
    assert_eq!(original, saved.encode().unwrap());
}

fn wide(version: &str, ids: &[String]) -> Arc<Chapter> {
    let opts = ids
        .iter()
        .enumerate()
        .map(|(i, id)| {
            let next = if i == ids.len() - 1 { "end" } else { "desk" };
            format!(r#"(id:"{id}",label:"OK",next:"{next}")"#)
        })
        .collect::<Vec<_>>()
        .join(",");
    chapter(&format!(
        r#"(format:1,work:"w",chapter:"c",version:"{version}",start:"intro",vars:[],nodes:[
      ("intro",Line(text:"Look",next:"desk")),("desk",Choice(options:[{opts}])),("end",End)])"#
    ))
}

#[test]
fn r3_longer_ids_trim_whole_steps_and_move_the_history_anchor() {
    let short: Vec<_> = (0..16).map(|i| format!("a{i}")).collect();
    let long: Vec<_> = (0..16)
        .map(|i| format!("z{i:02}{}", "x".repeat(45)))
        .collect();
    let old = wide("one", &short);
    let new = wide("two", &long);
    let names = short
        .iter()
        .zip(&long)
        .map(|(a, b)| format!(r#"("{a}","{b}")"#))
        .collect::<Vec<_>>()
        .join(",");
    let map = format!(
        r#"(format:1,work:"w",chapter:"c",from:"one",to:"two",ids:[
      ("intro","intro"),("desk","desk"),("end","end"),{names}])"#
    );
    let mut s = walk(&old, &[""]);
    let mut direct = walk(&new, &[""]);
    for _ in 0..127 {
        step(&mut s, &short[0]);
        step(&mut direct, &long[0]);
    }
    assert!(!s.view().truncated());
    let converted = s
        .snapshot()
        .migrate(&old, &new, map.as_bytes())
        .unwrap()
        .encode()
        .unwrap();
    assert_eq!(converted, bytes(&direct));
    let mut loaded = resume(&new, &converted);
    let key = format!(
        r#"(node:"desk",wait:"choice",line:"intro",vars:[],options:{})"#,
        ron::to_string(&long).unwrap()
    );
    let cost = format!(r#"("{}",{key})"#, long[0]).len();
    assert!(loaded.view().truncated());
    assert_eq!(loaded.view().history().count(), 65_536 / cost);
    assert_eq!(loaded.view().history().next().unwrap().from.node(), "desk");
    let text = String::from_utf8(converted).unwrap();
    let extra = text.replacen("actions:[", &format!(r#"actions:["{}","#, long[0]), 1);
    assert!(Snapshot::decode(&new, extra.as_bytes()).is_err());
    assert_eq!(
        step(&mut loaded, &long[15]).events,
        [Event::Ending("end".into())]
    );
}
