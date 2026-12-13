//! ADR-023 定义读取与完整资产校验各自的边界（UC-22、23、30～32）。
#![forbid(unsafe_code)]
#[path = "d1_assets/support.rs"]
#[expect(dead_code, reason = "复用 D1 临时目录")]
mod support;
use support::{ATLAS, BITE, FRAME, PNG, Root};
use trellia_assets::{AssetError, Assets, Image};
use trellia_core::Vec2;
use trellia_gfx::{load_atlas, load_clip, read_atlas_layout, read_clip_timing};

#[test]
fn definitions_survive_missing_and_broken_png_and_match_strict() {
    let r = Root::new();
    let s = r.server();
    std::fs::remove_file(r.path(PNG)).unwrap();
    let layout = read_atlas_layout(&s, ATLAS).unwrap();
    let timing = read_clip_timing(&s, &layout, BITE).unwrap();
    assert_eq!(
        (layout.path(), layout.image_path(), layout.root()),
        (ATLAS, PNG, s.root())
    );
    assert_eq!(layout.frame("bite_1"), Some(3));
    assert_eq!(layout.frame("missing"), None);
    assert_eq!(layout.frame_rect(3), Some([64, 96, 64, 96]));
    assert_eq!(layout.frame_rect(4), None);
    assert_eq!(timing.path(), BITE);
    assert_eq!(timing.layout(), &layout);
    assert!(std::ptr::eq(timing.layout().frames(), layout.frames()));
    assert_eq!(timing.duration_ticks(), 50);
    let mut images = Assets::<Image>::default();
    let mut atlases = Assets::default();
    assert!(matches!(
        load_atlas(&s, &mut images, &mut atlases, ATLAS),
        Err(AssetError::Io { .. })
    ));
    r.write(PNG, "broken");
    assert_eq!(read_atlas_layout(&s, ATLAS).unwrap(), layout);
    assert_eq!(read_clip_timing(&s, &layout, BITE).unwrap(), timing);
    assert!(matches!(
        load_atlas(&s, &mut images, &mut atlases, ATLAS),
        Err(AssetError::Image { .. })
    ));
    assert!(images.is_empty() && atlases.is_empty());
    r.copy(PNG, PNG);
    let a = load_atlas(&s, &mut images, &mut atlases, ATLAS).unwrap();
    let mut clips = Assets::default();
    let c = load_clip(&s, &atlases, &mut clips, a, BITE).unwrap();
    assert_eq!(layout.frames(), atlases.expect(a).frames);
    let clip = clips.expect(c);
    assert_eq!(timing.name(), clip.name);
    assert_eq!(timing.looping(), clip.looping);
    assert_eq!(timing.frames(), clip.frames);
}

#[test]
fn raw_integer_bounds_and_duration_do_not_round_or_wrap() {
    let r = Root::new();
    let s = r.server();
    for (x, w, ok) in [
        (4294967294u32, 1, true),
        (u32::MAX, 1, false),
        (u32::MAX, 2, false),
    ] {
        r.atlas(
            ATLAS,
            PNG,
            &format!(r#"(name:"a",x:{x},y:{x},w:{w},h:{w})"#),
        );
        let layout = read_atlas_layout(&s, ATLAS).unwrap();
        assert_eq!(layout.frame_rect(0), Some([x, x, w, w]));
        assert_eq!(layout.frames()[0].anchor, Vec2::new(0.5, 1.));
        assert_eq!(layout.validate_bounds(u32::MAX, u32::MAX).is_ok(), ok);
        for (width, height) in [
            (0, 0),
            (0, 1),
            (1, 0),
            (u32::MAX, u32::MAX - 1),
            (u32::MAX - 1, u32::MAX),
        ] {
            let err = layout.validate_bounds(width, height).unwrap_err();
            assert!(
                matches!(err,AssetError::Validation{path,reason} if path==s.root().join(ATLAS)&&reason.contains("帧 a"))
            );
        }
        r.write(BITE,r#"AnimationClip(name:"test",looping:true,frames:[(frame:"a",ticks:4294967295),(frame:"a",ticks:2,event:"end")])"#);
        let clip = read_clip_timing(&s, &layout, BITE).unwrap();
        let period = clip.duration_ticks();
        assert_eq!(period, 4294967297);
        assert_eq!(
            2 * period + u64::from(clip.frames()[0].duration_ticks),
            12884901889
        );
    }
}

#[test]
fn validation_keeps_error_paths_and_strict_priority() {
    let r = Root::new();
    let s = r.server();
    std::fs::remove_file(r.path(PNG)).unwrap();
    for frames in [
        "".to_owned(),
        format!("{FRAME},{FRAME}"),
        FRAME.replace("h:8", "h:0"),
        FRAME.replace("w:8", "w:0"),
    ] {
        r.atlas(ATLAS, PNG, &frames);
        assert!(
            matches!(read_atlas_layout(&s,ATLAS),Err(AssetError::Validation{path,..})if path==r.path(ATLAS))
        );
        assert!(
            matches!(load_atlas(&s,&mut Assets::default(),&mut Assets::default(),ATLAS),Err(AssetError::Io{path,..}) if path==r.path(PNG))
        );
    }
    r.atlas(ATLAS, PNG, FRAME);
    let l = read_atlas_layout(&s, ATLAS).unwrap();
    for steps in [
        "",
        r#"(frame:"missing",ticks:1)"#,
        r#"(frame:"bite_0",ticks:0)"#,
    ] {
        r.write(
            BITE,
            &format!(r#"AnimationClip(name:"test",looping:false,frames:[{steps}])"#),
        );
        assert!(
            matches!(read_clip_timing(&s,&l,BITE),Err(AssetError::Validation{path,..})if path==r.path(BITE))
        );
    }
    r.write(BITE, "broken");
    assert!(matches!(
        read_clip_timing(&s, &l, BITE),
        Err(AssetError::Ron { .. })
    ));
}

#[test]
fn layout_identity_includes_root_key_order_anchor_and_exact_integer_rect() {
    let r = Root::new();
    let s = r.server();
    let other = Root::new();
    let original = read_atlas_layout(&s, ATLAS).unwrap();
    assert_ne!(original, read_atlas_layout(&other.server(), ATLAS).unwrap());
    assert_ne!(
        original,
        read_atlas_layout(&s, "demo/./walker.atlas.ron").unwrap()
    );
    assert!(matches!(
        read_clip_timing(&other.server(), &original, BITE),
        Err(AssetError::Validation { .. })
    ));
    let frame = FRAME.replace("x:0", "x:16777216");
    let alt = frame.replace("bite_0", "bite_1");
    let frames = format!("{frame},{alt}");
    r.atlas(ATLAS, PNG, &frames);
    let first = read_atlas_layout(&s, ATLAS).unwrap();
    let clip = read_clip_timing(&s, &first, BITE).unwrap();
    for (key, body) in [
        (PNG, frames.replace("16777216", "16777217")),
        (PNG, format!("{alt},{frame}")),
        (PNG, frames.replace("h:8", "h:8,anchor:(0.1,0.9)")),
        ("other", frames.clone()),
    ] {
        r.atlas(ATLAS, key, &body);
        let changed = read_atlas_layout(&s, ATLAS).unwrap();
        assert_ne!(first, changed);
        assert_ne!(clip, read_clip_timing(&s, &changed, BITE).unwrap());
    }
    assert_eq!(clip.layout(), &first);
}
