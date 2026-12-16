// Included inside audio::tests. Only the test drives the offline mixer.
#[test]
fn t5_first() {
    use crate::{AudioWake, EguiApp};
    use trellia_audio::{AudioPlugin, AudioQueue};
    use trellia_core::{App, Vec2};
    struct Offline(Playback, Mixer, usize);
    impl AudioBackend for Offline {
        fn handle(&mut self, req: AudioRequest, clips: &Assets<AudioClip>) {
            self.2 += 1;
            self.0.handle(req, clips, Some(&self.1));
        }
    }
    let c = clips();
    let mut app = App::new();
    app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280., 720.)))
        .add_plugin(AudioPlugin)
        .insert_resource(c.assets);
    app.world_mut()
        .resources
        .expect_mut::<AudioQueue>()
        .play_sfx(c.blip);
    let (m, mut src) = mixer();
    let mut win = EguiApp::with_audio(app, String::new(), Offline(Playback::default(), m, 0));
    let ctx = egui::Context::default();
    ctx.add_plugin(trellia_scene::EguiInput::default());
    ctx.options_mut(|o| o.max_passes = NonZero::new(4).unwrap());
    let out = ctx.run_ui(Default::default(), |ui| {
        win.run_pass(ui, 0.);
        if ctx.current_pass_index() < 3 {
            ctx.request_discard("t5");
        }
    });
    assert_eq!(out.platform_output.num_completed_passes, 4);
    assert_eq!(win.audio.2, 1);
    assert!(energy(&mut src) > 0.);
    let mut raw = egui::RawInput::default();
    let mut wake = AudioWake::default();
    for hidden in [true, false] {
        raw.viewports
            .get_mut(&egui::ViewportId::ROOT)
            .unwrap()
            .minimized = Some(hidden);
        wake.observe(&raw);
        assert_eq!(wake.resumed, !hidden);
    }
    let old = Waker::default();
    old.attach(ctx.clone());
    drop(win);
    let new_ctx = egui::Context::default();
    let new = Waker::default();
    new.attach(new_ctx.clone());
    for _ in 0..5 {
        let _ = new_ctx.run_ui(Default::default(), |_| {});
    }
    assert!(!new_ctx.has_requested_repaint());
    old.wake();
    assert!(!new_ctx.has_requested_repaint());
    new.wake();
    assert!(new_ctx.has_requested_repaint());
}

#[test]
fn t5_bursts() {
    for (count, distinct) in [(1, false), (8, false), (9, false), (8, true), (32, true)] {
        let mut c = clips();
        let ids: Vec<_> = (0..count)
            .map(|_| {
                if distinct {
                    c.assets.add(AudioBytes {
                        bytes: c.assets.get(c.blip).unwrap().bytes.clone(),
                        kind: AudioKind::Ogg,
                    })
                } else {
                    c.blip
                }
            })
            .collect();
        let (m, mut src) = mixer();
        let mut b = RodioBackend::silent();
        let mut q = trellia_audio::AudioQueue::default();
        let t = Instant::now();
        for h in ids {
            q.play_sfx(h);
        }
        let enqueue = t.elapsed().as_nanos();
        assert_eq!(q.peek().len(), count);
        let t = Instant::now();
        for req in q.drain() {
            b.playback.handle(req, &c.assets, Some(&m));
        }
        let deliver = t.elapsed().as_nanos();
        for [clean, check, decode, attach] in &b.playback.t5 {
            println!("T5 phase {clean} {check} {decode} {attach}");
        }
        let accepted = b.playback.sfx.len();
        assert_eq!(accepted, if distinct { count } else { count.min(8) });
        assert!(b.playback.sfx.iter().all(|x| !x.2.empty()));
        let t = Instant::now();
        let sum = src.by_ref().take(2 * 96000).map(f32::abs).sum::<f32>();
        let mix = t.elapsed().as_nanos();
        assert!(sum > 0.);
        let empty = b.playback.sfx.iter().filter(|x| x.2.empty()).count();
        assert_eq!(empty, accepted);
        let t = Instant::now();
        b.maintain(t, false);
        let after = b.playback.sfx.len();
        let t = Instant::now();
        b.playback.handle(
            AudioRequest::SetBusVolume {
                bus: AudioBus::Sfx,
                volume: 0.4,
            },
            &c.assets,
            Some(&m),
        );
        let clean = t.elapsed().as_nanos();
        assert!(b.playback.sfx.is_empty());
        b.playback.handle(
            AudioRequest::PlaySfx {
                clip: c.blip,
                volume: 1.,
            },
            &c.assets,
            Some(&m),
        );
        assert_eq!(b.playback.sfx.len(), 1);
        assert!(energy(&mut src) > 0.);
        println!(
            "T5 burst {count} {} {accepted} {} {empty} {after} {enqueue} {deliver} {mix} {clean}",
            usize::from(distinct),
            count - accepted
        );
    }
}

#[test]
fn t5_music() {
    let c = clips();
    let (m, mut src) = mixer();
    let mut b = RodioBackend::silent();
    let p = &mut b.playback;
    p.handle(
        AudioRequest::PlayMusic {
            clip: c.song,
            looped: true,
        },
        &c.assets,
        Some(&m),
    );
    for i in 1..=10 {
        assert!(src.by_ref().take(24000).map(f32::abs).sum::<f32>() > 0.);
        let h = if i % 2 == 1 { c.blip } else { c.song };
        p.handle(
            AudioRequest::CrossfadeMusic { clip: h, ticks: 60 },
            &c.assets,
            Some(&m),
        );
        assert_eq!(intent(p), Some(h));
        assert!(!p.music.as_ref().unwrap().player.empty());
        let empty = p.fading.iter().filter(|x| x.player.empty()).count();
        println!("T5 fade {} 1 {} {}", i * 15, p.fading.len() - empty, empty);
    }
    let id = p.music.as_ref().unwrap().fade_out_ms.clone();
    p.handle(
        AudioRequest::CrossfadeMusic {
            clip: c.broken,
            ticks: 60,
        },
        &c.assets,
        Some(&m),
    );
    assert!(Arc::ptr_eq(&id, &p.music.as_ref().unwrap().fade_out_ms));
    assert_eq!(intent(p), Some(c.song));
    p.handle(
        AudioRequest::SetBusVolume {
            bus: AudioBus::Music,
            volume: 0.25,
        },
        &c.assets,
        Some(&m),
    );
    assert!(
        p.music
            .iter()
            .chain(&p.fading)
            .all(|track| (track.player.volume() - 0.25).abs() < 0.001)
    );
    for _ in 0..20 {
        energy(&mut src);
    }
    assert!(p.fading.iter().all(|x| x.player.empty()));
    let n = p.fading.len();
    b.maintain(Instant::now(), false);
    let after = b.playback.fading.len();
    b.playback.handle(
        AudioRequest::CrossfadeMusic {
            clip: c.blip,
            ticks: 0,
        },
        &c.assets,
        Some(&m),
    );
    assert!(b.playback.fading.is_empty());
    assert_eq!(intent(&b.playback), Some(c.blip));
    println!("T5 expired {n} {after} {}", b.playback.fading.len());
    b.playback
        .handle(AudioRequest::StopMusic, &c.assets, Some(&m));
    assert!(b.playback.music.is_none() && intent(&b.playback).is_none());
}
