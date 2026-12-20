//! 场景清单的完整交接与修复（UC-30～32、51、53、60、62）。
#![forbid(unsafe_code)]

use std::{fs, path::PathBuf};
use trellia::{
    assets::AudioKind,
    prelude::*,
    transition::{ReadyAssets, SceneAssets, SceneTransition, Status},
};

const PNG: &str = "demo/walker.png";
const IMAGE: &str = "demo/placeholder_8x8.png";
const ATLAS: &str = "demo/walker.atlas.ron";
const WALK: &str = "demo/walker_walk.anim.ron";
const BITE: &str = "demo/walker_bite.anim.ron";
const MUSIC: &str = "demo/loop.ogg";
const GROUP: SceneAssets<'static> = SceneAssets {
    images: &[IMAGE, IMAGE],
    atlases: &[ATLAS, ATLAS],
    clips: &[(WALK, ATLAS), (WALK, ATLAS), (BITE, ATLAS)],
    audio: &[MUSIC, MUSIC],
};

#[derive(Default)]
struct Log(Vec<&'static str>);
struct A;
impl Scene for A {
    fn name(&self) -> &'static str {
        "A"
    }
    fn update(&mut self, w: &mut World) {
        w.resources.expect_mut::<Log>().0.push("update");
    }
    fn on_exit(&mut self, w: &mut World) {
        w.resources.expect_mut::<Log>().0.push("exit");
    }
}

struct B(ReadyAssets);
impl Scene for B {
    fn name(&self) -> &'static str {
        "B"
    }
    fn on_enter(&mut self, w: &mut World) {
        w.resources.expect_mut::<Log>().0.push("enter");
        let key = self.0.audio(MUSIC).unwrap();
        assert!(
            !w.resources
                .expect::<Assets<AudioClip>>()
                .expect(key)
                .bytes
                .is_empty()
        );
        w.resources.expect_mut::<AudioQueue>().play_music(key, true);
    }
    fn draw(&mut self, w: &mut World) {
        let atlas = self.0.atlas(ATLAS).unwrap();
        let bound = w.resources.expect::<Assets<Atlas>>().expect(atlas);
        assert_eq!(self.0.image(PNG), Some(bound.image));
        let images = w.resources.expect::<Assets<Image>>();
        assert_eq!(images.expect(self.0.image(IMAGE).unwrap()).width, 8);
        for (path, frame) in [(WALK, "walk_0"), (BITE, "bite_0")] {
            let clip = w
                .resources
                .expect::<Assets<AnimationClip>>()
                .expect(self.0.clip(path).unwrap());
            assert_eq!(clip.atlas, Some(atlas));
            assert_eq!(Some(clip.frames[0].atlas_frame), bound.frame(frame));
        }
        assert!(self.0.audio("unrelated").is_none());
        w.resources.expect_mut::<Log>().0.push("draw");
    }
}

fn assets() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets")
}
fn setup(root: PathBuf) -> (HeadlessRunner, SceneTransition) {
    let mut app = App::new();
    app.add_plugin(AssetsPlugin { root: Some(root) })
        .add_plugin(GfxPlugin::new(Vec2::new(640., 480.)))
        .add_plugin(AudioPlugin)
        .insert_resource(Log::default())
        .add_plugin(ScenePlugin::new(A));
    let t = SceneTransition::new(
        app.world().resources.expect::<AssetServer>(),
        Default::default(),
    )
    .unwrap();
    let mut runner = trellia::run_headless(app);
    runner.frame();
    (runner, t)
}
fn finish(t: &mut SceneTransition, w: &mut World, status: Status) {
    while t.status() == Status::Loading {
        t.pump(w, None);
        assert!(t.progress().0 <= t.progress().1);
        std::thread::yield_now();
    }
    assert_eq!(t.status(), status, "{:?}", t.error());
}
fn stale(_: ReadyAssets) -> A {
    panic!("未确认的目标不应构造")
}

#[test]
fn cancel_supersede_and_reuse_whole_group_at_explicit_boundary() {
    let (mut r, mut t) = setup(assets());
    for _ in 0..3 {
        for _ in 0..8 {
            t.request_assets(
                SceneAssets {
                    audio: &["missing.wav"],
                    ..GROUP
                },
                stale,
            );
            t.pump(r.app_mut().world_mut(), None);
        }
        t.request_assets(GROUP, stale);
        finish(&mut t, r.app_mut().world_mut(), Status::Ready);
        t.cancel();
        t.request_assets(GROUP, B);
        assert_eq!(t.progress(), (0, 5));
        assert!(!t.commit(r.app_mut().world_mut(), None));
        r.frame();
        finish(&mut t, r.app_mut().world_mut(), Status::Ready);
        assert_eq!(t.progress(), (5, 5));
        r.frame();
        assert!(r.take_audio_log().is_empty());
        let w = r.app_mut().world_mut();
        assert_eq!(w.resources.expect::<SceneStack>().top_name(), Some("A"));
        assert!(t.commit(w, None));
        assert!(!t.commit(w, None));
        assert!(w.resources.expect::<AudioQueue>().peek().is_empty());
        r.frame();
        assert!(
            r.app()
                .world()
                .resources
                .expect::<Log>()
                .0
                .ends_with(&["update", "exit", "enter", "draw"])
        );
        r.frame();
        assert!(matches!(
            r.take_audio_log().as_slice(),
            [AudioRequest::PlayMusic { looped: true, .. }]
        ));
        let w = r.app_mut().world_mut();
        assert_eq!(w.resources.expect::<Assets<Image>>().len(), 2);
        assert_eq!(w.resources.expect::<Assets<Atlas>>().len(), 1);
        assert_eq!(w.resources.expect::<Assets<AnimationClip>>().len(), 2);
        assert_eq!(w.resources.expect::<Assets<AudioClip>>().len(), 1);
        t.request(A, &[], &[]);
        finish(&mut t, w, Status::Ready);
        assert!(t.commit(w, None));
        r.frame();
    }
}

fn replace_table<T: trellia::assets::Asset + Clone>(w: &mut World) {
    let old = w.resources.expect::<Assets<T>>();
    let mut new = Assets::default();
    for (h, value) in old.iter() {
        assert_eq!(
            new.add_with_path(old.path_by_handle(h).unwrap(), value.clone()),
            h
        );
    }
    w.resources.insert(new);
}
#[test]
fn reject_same_slot_in_new_tables_and_mutated_entries_at_commit() {
    for damage in 0..8 {
        let (mut r, mut t) = setup(assets());
        let w = r.app_mut().world_mut();
        t.request_assets(GROUP, stale);
        finish(&mut t, w, Status::Ready);
        match damage {
            0 => replace_table::<Atlas>(w),
            1 => replace_table::<AnimationClip>(w),
            2 => replace_table::<AudioClip>(w),
            3 | 4 => {
                let clips = w.resources.expect_mut::<Assets<AnimationClip>>();
                let clip = clips.get_mut(clips.handle_by_path(WALK).unwrap()).unwrap();
                if damage == 3 {
                    clip.atlas = None;
                } else {
                    clip.frames[0].duration_ticks += 1;
                }
            }
            _ => {
                let audio = w.resources.expect_mut::<Assets<AudioClip>>();
                let sound = audio.get_mut(audio.handle_by_path(MUSIC).unwrap()).unwrap();
                match damage {
                    5 => sound.kind = AudioKind::Wav,
                    6 => sound.bytes = vec![1].into(),
                    _ => sound.bytes = Vec::new().into(),
                }
            }
        }
        assert!(!t.commit(w, None));
        assert!(!SceneCommands::pending_in(w));
        assert_eq!(t.status(), Status::Failed);
        if damage >= 3 {
            t.retry();
            finish(&mut t, w, Status::Failed);
        }
        r.frame();
        assert!(r.take_audio_log().is_empty());
        assert!(
            !r.app()
                .world()
                .resources
                .expect::<Log>()
                .0
                .contains(&"exit")
        );
    }
}

#[test]
fn reject_unsafe_keys_unsupported_audio_and_conflicting_clip_bindings() {
    let (mut r, mut t) = setup(assets());
    let w = r.app_mut().world_mut();
    for group in [
        SceneAssets {
            clips: &[(WALK, ATLAS), (WALK, "other.ron")],
            ..GROUP
        },
        SceneAssets {
            clips: &[("../clip.ron", ATLAS)],
            ..GROUP
        },
        SceneAssets {
            clips: &[(WALK, "demo\\..\\atlas.ron")],
            ..GROUP
        },
        SceneAssets {
            audio: &["/music.ogg"],
            ..GROUP
        },
        SceneAssets {
            audio: &["test.mp3"],
            ..GROUP
        },
    ] {
        t.request_assets(group, stale);
        finish(&mut t, w, Status::Failed);
        assert!(matches!(
            t.error(),
            Some(AssetError::Validation { .. } | AssetError::UnsupportedAudio { .. })
        ));
    }
    assert!(w.resources.expect::<Assets<AudioClip>>().is_empty());
}

#[test]
fn repair_missing_bad_timing_unknown_frame_and_empty_audio_in_place() {
    let root = std::env::temp_dir().join(format!("trellia-repair-{}", std::process::id()));
    fs::create_dir_all(root.join("demo")).unwrap();
    for path in [PNG, ATLAS] {
        fs::copy(assets().join(path), root.join(path)).unwrap();
    }
    let (mut r, mut t) = setup(root.clone());
    let w = r.app_mut().world_mut();
    let group = SceneAssets {
        clips: &[(WALK, ATLAS)],
        audio: &["x.WAV"],
        ..Default::default()
    };
    t.request_assets(group, |ready| {
        assert!(ready.atlas(ATLAS).is_some());
        assert!(ready.image(PNG).is_some());
        assert!(ready.clip(WALK).is_some());
        assert!(ready.audio("x.WAV").is_some());
        A
    });
    let clip = fs::read_to_string(assets().join(WALK)).unwrap();
    for replacement in [
        clip.replace("ticks: 20", "ticks: 0"),
        clip.replace("walk_0", "nonexistent"),
        clip,
    ] {
        finish(&mut t, w, Status::Failed);
        assert!(t.error().unwrap().to_string().contains(WALK));
        assert!(w.resources.expect::<Assets<AnimationClip>>().is_empty());
        fs::write(root.join(WALK), replacement).unwrap();
        t.retry();
    }
    for data in [b"".as_slice(), b"bytes"] {
        finish(&mut t, w, Status::Failed);
        assert!(t.error().unwrap().to_string().contains("x.WAV"));
        assert!(w.resources.expect::<Assets<AudioClip>>().is_empty());
        fs::write(root.join("x.WAV"), data).unwrap();
        t.retry();
    }
    finish(&mut t, w, Status::Ready);
    assert_eq!(t.progress(), (2, 2));
    fs::write(root.join("x.WAV"), b"other").unwrap();
    assert!(t.commit(w, None));
    r.frame();
    t.request_assets(group, stale);
    finish(&mut t, r.app_mut().world_mut(), Status::Failed);
    assert!(t.error().unwrap().to_string().contains("x.WAV"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn matching_frame_names_cannot_rebind_a_cached_clip() {
    let (mut r, mut t) = setup(assets());
    let w = r.app_mut().world_mut();
    let atlas = load_atlas_into(w, ATLAS).unwrap();
    let clip = load_clip_into(w, atlas, WALK).unwrap();
    // 同一份 RON 的另一个原始键会登记为独立的图集。
    t.request_assets(
        SceneAssets {
            clips: &[(WALK, "demo/./walker.atlas.ron")],
            ..Default::default()
        },
        stale,
    );
    finish(&mut t, w, Status::Failed);
    assert!(t.error().unwrap().to_string().contains(WALK));
    assert_eq!(
        w.resources
            .expect::<Assets<AnimationClip>>()
            .expect(clip)
            .atlas,
        Some(atlas)
    );
    assert!(!SceneCommands::pending_in(w));
}

#[test]
fn audio_only_group_preserves_old_requests_and_retries_competing_registration() {
    const HIT: &str = "demo/hit.ogg";
    let (mut r, mut t) = setup(assets());
    let w = r.app_mut().world_mut();
    w.resources.expect_mut::<AudioQueue>().stop_music();
    t.request_assets(
        SceneAssets {
            audio: &[MUSIC, HIT, HIT],
            ..Default::default()
        },
        |ready| {
            assert_ne!(ready.audio(MUSIC).unwrap(), ready.audio(HIT).unwrap());
            A
        },
    );
    t.pump(w, None);
    // 同一键在派发后被宿主登记。不能擅自覆盖或使用未复核的 Arc。
    let old = load_audio_into(w, MUSIC).unwrap();
    finish(&mut t, w, Status::Failed);
    assert!(t.error().unwrap().to_string().contains(MUSIC));
    t.retry();
    finish(&mut t, w, Status::Ready);
    assert_eq!(t.progress(), (2, 2));
    assert!(t.commit(w, None));
    let table = w.resources.expect::<Assets<AudioClip>>();
    assert_eq!(table.len(), 2);
    assert_eq!(table.handle_by_path(MUSIC), Some(old));
    assert!(matches!(
        w.resources.expect::<AudioQueue>().peek(),
        [AudioRequest::StopMusic]
    ));
}
