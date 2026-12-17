//! rodio 音频后端（SPEC.md 11.2，ADR-006；音乐交叉淡化 ADR-011；输出设备 ADR-028、ADR-039）。

mod attempt;
mod link;
mod output;

use std::io::Cursor;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use link::{Change, Launch, Link, LiveStream};
use output::{OpenFailure, Opened, StreamReport, Waker};
use rodio::mixer::Mixer;

use rodio::Source;
use trellia_assets::{Assets, Handle};
use trellia_audio::{AudioBackend, AudioBus, AudioClip, AudioRequest};
use trellia_core::Time;

/// 同一音效同时播放的最大路数。
const MAX_SAME_CLIP: usize = 8;

/// 音乐增益的更新周期（在音频线程中按样本数计时）。
const GAIN_PERIOD: Duration = Duration::from_millis(10);

/// 音量包络推进一个周期：向 `target` 线性移动 `period / fade` 个满量程，`fade` 为 0 时直接到达。
fn ramp(current: f32, target: f32, period: Duration, fade: Duration) -> f32 {
    if fade.is_zero() {
        return target;
    }
    let step = period.as_secs_f32() / fade.as_secs_f32();
    if current < target {
        (current + step).min(target)
    } else {
        (current - step).max(target)
    }
}

/// `ticks` 个固定步长 tick 的时长。
fn ticks_to_duration(ticks: u32) -> Duration {
    Duration::from_secs_f32(ticks as f32 * Time::FIXED_DT)
}

/// 一条正在播放的背景音乐。`fade_out_ms > 0` 时音频线程把它淡出并在静音后自行停止。
struct MusicTrack {
    player: rodio::Player,
    fade_out_ms: Arc<AtomicU32>,
}

impl MusicTrack {
    fn fade_out(&self, fade: Duration) {
        let ms = u32::try_from(fade.as_millis()).unwrap_or(u32::MAX).max(1);
        self.fade_out_ms.store(ms, Ordering::Relaxed);
    }
}

/// 给音乐源加上可淡入 / 淡出的增益：从 0（`fade_in` 非零时）升到 1；收到淡出信号后降到 0 并停止。
fn with_fades<S>(source: S, fade_in: Duration, fade_out_ms: Arc<AtomicU32>) -> impl Source + Send
where
    S: Source + Send + 'static,
{
    let mut gain = if fade_in.is_zero() { 1.0 } else { 0.0 };
    source
        .amplify(gain)
        .stoppable()
        .periodic_access(GAIN_PERIOD, move |src| {
            let out = fade_out_ms.load(Ordering::Relaxed);
            if out > 0 {
                gain = ramp(
                    gain,
                    0.0,
                    GAIN_PERIOD,
                    Duration::from_millis(u64::from(out)),
                );
                if gain <= 0.0 {
                    src.stop();
                }
            } else {
                gain = ramp(gain, 1.0, GAIN_PERIOD, fade_in);
            }
            src.inner_mut().set_factor(gain);
        })
}

impl LiveStream for Opened {
    fn signal(&self) -> &output::StreamSignal {
        &self.signal
    }

    fn describe(&self) -> String {
        self.format().to_string()
    }
}

/// 基于 rodio 的音频后端。只打开系统默认输出，缓冲区由系统决定。打开失败时记录 `log::error!`
/// 并降级为静默，之后按有限退避在后台重建，恢复后只续播仍有效的循环音乐（ADR-028）。
/// 对应 UC-50、UC-51、UC-52。
pub struct RodioBackend {
    link: Link<Opened>,
    report: StreamReport,
    waker: Arc<Waker>,
    playback: Playback,
}

impl Drop for RodioBackend {
    fn drop(&mut self) {
        self.waker.close();
    }
}

impl Default for RodioBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RodioBackend {
    /// 同步打开系统默认音频输出；失败时返回静默后端，并由 [`AudioBackend::maintain`] 在后台重试。
    #[must_use]
    pub fn new() -> Self {
        let waker = Arc::new(Waker::default());
        let target = Arc::downgrade(&waker);
        let start = Instant::now();
        let initial = output::open_default_output(&target);
        let returned = Instant::now();
        let launch = Self::launcher(target);
        Self {
            link: Link::new(initial, launch, start, returned),
            report: StreamReport::default(),
            waker,
            playback: Playback::default(),
        }
    }

    /// 每次在独立线程中打开，结果先入通道再唤醒窗口（ADR-025）。
    fn launcher(waker: Weak<Waker>) -> Launch<Opened> {
        Box::new(move |now| {
            let (pending, mut worker) = attempt::Pending::new(now);
            let waker = waker.clone();
            std::thread::Builder::new()
                .name("trellia-audio-open".into())
                .spawn(move || {
                    worker.wake = waker.clone();
                    worker.run(Instant::now, || output::open_default_output(&waker));
                })
                .map_err(|e| OpenFailure::new("无法启动音频打开线程", None, &e))?;
            Ok(pending)
        })
    }

    pub(super) fn needs_maintenance(&self) -> bool {
        self.link.needs_maintenance()
    }

    pub(super) fn close(&mut self) {
        self.waker.close();
        self.link.close();
        self.playback.drop_players();
    }

    /// 窗口创建后接入唤醒，供流回调与打开线程在等待中的窗口上请求重绘（ADR-025）。
    pub(super) fn attach_window(&self, ctx: &egui::Context) {
        self.waker.attach(ctx.clone());
    }

    #[cfg(test)]
    pub(super) fn silent() -> Self {
        Self {
            link: Link::disabled(),
            report: StreamReport::default(),
            waker: Arc::default(),
            playback: Playback::default(),
        }
    }

    /// 是否为静默后端（当前没有可用的输出流）。
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.link.live().is_none()
    }
}

impl AudioBackend for RodioBackend {
    fn handle(&mut self, req: AudioRequest, clips: &Assets<AudioClip>) {
        if matches!(req, AudioRequest::RetryOutput) {
            self.link.request_retry();
            return;
        }
        // 失效但尚未维护的流上的新播放器会在本帧维护时随旧流一起丢弃。
        let mixer = self.link.live().map(|o| o.sink.mixer());
        self.playback.handle(req, clips, mixer);
    }

    fn maintain(&mut self, now: Instant, resumed: bool) -> Option<Instant> {
        if let Some(opened) = self.link.live() {
            self.report.flush(&opened.signal, now);
        }
        let (change, due) = self.link.maintain(now, resumed);
        match (change, self.link.live()) {
            (Change::Lost, _) => {
                self.playback.drop_players();
                self.report = StreamReport::default();
            }
            (Change::Restored, Some(opened)) => self.playback.restore(opened.sink.mixer()),
            _ => {}
        }
        due
    }
}

/// 设备恢复时应从头播放的循环音乐：最新的 `PlayMusic { looped: true }` 或 `CrossfadeMusic`。
struct MusicIntent {
    clip: Handle<AudioClip>,
    bytes: Arc<[u8]>,
}

/// 播放器与音频状态。无输出流时照常更新音量和最新音乐意图，但不保留音效。
struct Playback {
    music: Option<MusicTrack>,
    /// 交叉淡化中正在淡出的旧音乐（静音后自行停止，下次处理请求时清理）。
    fading: Vec<MusicTrack>,
    sfx: Vec<(Handle<AudioClip>, f32, rodio::Player)>,
    sfx_volume: f32,
    music_volume: f32,
    looped: Option<MusicIntent>,
}

impl Default for Playback {
    fn default() -> Self {
        Self {
            music: None,
            fading: Vec::new(),
            sfx: Vec::new(),
            sfx_volume: 1.0,
            music_volume: 1.0,
            looped: None,
        }
    }
}

fn source(bytes: &Arc<[u8]>) -> Cursor<Arc<[u8]>> {
    Cursor::new(Arc::clone(bytes))
}

/// 无设备时也按有设备时的规则判断新音乐是否可用。
fn decodable(bytes: &Arc<[u8]>) -> bool {
    rodio::Decoder::new(source(bytes)).is_ok()
}

impl Playback {
    /// 开始播放一条背景音乐（`fade_in` 为 0 时立即满音量）。解码失败返回 `None` 并警告。
    fn start_music(
        &self,
        mixer: &Mixer,
        clip: Handle<AudioClip>,
        bytes: &Arc<[u8]>,
        looped: bool,
        fade_in: Duration,
    ) -> Option<MusicTrack> {
        let fade_out_ms = Arc::new(AtomicU32::new(0));
        let player = rodio::Player::connect_new(mixer);
        player.set_volume(self.music_volume);
        let appended = if looped {
            rodio::Decoder::new_looped(source(bytes))
                .map(|d| player.append(with_fades(d, fade_in, Arc::clone(&fade_out_ms))))
        } else {
            rodio::Decoder::new(source(bytes))
                .map(|d| player.append(with_fades(d, fade_in, Arc::clone(&fade_out_ms))))
        };
        match appended {
            Ok(()) => Some(MusicTrack {
                player,
                fade_out_ms,
            }),
            Err(e) => {
                log::warn!("音乐解码失败 {clip:?}: {e}");
                None
            }
        }
    }

    /// 立即停止全部背景音乐（含淡出中的）。
    fn stop_all_music(&mut self) {
        for track in self.music.take().into_iter().chain(self.fading.drain(..)) {
            track.player.stop();
        }
    }

    /// 停止并释放旧流上的全部播放器，不改变音量与音乐意图。
    fn drop_players(&mut self) {
        self.stop_all_music();
        for (_, _, player) in self.sfx.drain(..) {
            player.stop();
        }
    }

    /// 新流就绪后从头播放仍有效的循环音乐。音效与非循环音乐不补播。
    fn restore(&mut self, mixer: &Mixer) {
        self.drop_players();
        if let Some(intent) = &self.looped {
            self.music = self.start_music(mixer, intent.clip, &intent.bytes, true, Duration::ZERO);
            if self.music.is_none() {
                self.looped = None;
            }
        }
    }

    fn handle(&mut self, req: AudioRequest, clips: &Assets<AudioClip>, mixer: Option<&Mixer>) {
        self.sfx.retain(|(_, _, player)| !player.empty());
        self.fading.retain(|track| !track.player.empty());
        match req {
            AudioRequest::PlaySfx { clip, volume } => {
                let Some(mixer) = mixer else {
                    return;
                };
                if self.sfx.iter().filter(|(c, _, _)| *c == clip).count() >= MAX_SAME_CLIP {
                    return;
                }
                let Some(audio) = clips.get(clip) else {
                    log::warn!("音效句柄无效: {clip:?}");
                    return;
                };
                match rodio::Decoder::new(source(&audio.bytes)) {
                    Ok(decoded) => {
                        let player = rodio::Player::connect_new(mixer);
                        player.set_volume(volume * self.sfx_volume);
                        player.append(decoded);
                        self.sfx.push((clip, volume, player));
                    }
                    Err(e) => log::warn!("音效解码失败 {clip:?}: {e}"),
                }
            }
            AudioRequest::PlayMusic { clip, looped } => {
                let bytes = clips.get(clip).map(|a| Arc::clone(&a.bytes));
                if bytes.is_none() {
                    log::warn!("音乐句柄无效: {clip:?}");
                }
                let next = match (mixer, &bytes) {
                    (Some(m), Some(b)) => self.start_music(m, clip, b, looped, Duration::ZERO),
                    _ => None,
                };
                let playable =
                    next.is_some() || (mixer.is_none() && bytes.as_ref().is_some_and(decodable));
                self.stop_all_music();
                self.music = next;
                self.looped = bytes
                    .filter(|_| looped && playable)
                    .map(|bytes| MusicIntent { clip, bytes });
            }
            AudioRequest::CrossfadeMusic { clip, ticks } => {
                let Some(bytes) = clips.get(clip).map(|a| Arc::clone(&a.bytes)) else {
                    log::warn!("音乐句柄无效: {clip:?}");
                    return;
                };
                let Some(mixer) = mixer else {
                    // 无设备时只更新意图；新音乐不可用则与有设备时一样保留当前意图
                    if decodable(&bytes) {
                        self.looped = Some(MusicIntent { clip, bytes });
                    }
                    return;
                };
                let fade = ticks_to_duration(ticks);
                let Some(next) = self.start_music(mixer, clip, &bytes, true, fade) else {
                    // 新音乐不可用：保留当前音乐，不做淡化
                    return;
                };
                if let Some(old) = self.music.take() {
                    if fade.is_zero() {
                        old.player.stop();
                    } else {
                        old.fade_out(fade);
                        self.fading.push(old);
                    }
                }
                self.music = Some(next);
                self.looped = Some(MusicIntent { clip, bytes });
            }
            AudioRequest::StopMusic => {
                self.stop_all_music();
                self.looped = None;
            }
            AudioRequest::SetBusVolume { bus, volume } => match bus {
                AudioBus::Sfx => {
                    self.sfx_volume = volume;
                    for (_, base, player) in &self.sfx {
                        player.set_volume(base * volume);
                    }
                }
                AudioBus::Music => {
                    self.music_volume = volume;
                    for track in self.music.iter().chain(&self.fading) {
                        track.player.set_volume(volume);
                    }
                }
            },
            AudioRequest::RetryOutput => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_is_linear_and_clamped() {
        let period = Duration::from_millis(10);
        let fade = Duration::from_millis(40);
        let mut g = 0.0;
        let mut ups = Vec::new();
        for _ in 0..5 {
            g = ramp(g, 1.0, period, fade);
            ups.push(g);
        }
        assert_eq!(ups, vec![0.25, 0.5, 0.75, 1.0, 1.0]);
        assert!((ramp(1.0, 0.0, period, fade) - 0.75).abs() < 1e-6);
        assert!((ramp(0.1, 0.0, period, fade)).abs() < 1e-6);
        assert!((ramp(0.3, 1.0, period, Duration::ZERO) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn ticks_convert_with_fixed_step() {
        assert_eq!(ticks_to_duration(60), Duration::from_secs(1));
        assert_eq!(ticks_to_duration(0), Duration::ZERO);
    }

    #[test]
    fn silent_backend_accepts_crossfade() {
        // 无设备时（CI）只验证请求被接受且不 panic；真实播放见 ADR-011 的人工核对
        let mut backend = RodioBackend::silent();
        let mut clips = Assets::default();
        let h = clips.add(trellia_assets::AudioBytes {
            bytes: Vec::new().into(),
            kind: trellia_assets::AudioKind::Ogg,
        });
        backend.handle(AudioRequest::CrossfadeMusic { clip: h, ticks: 90 }, &clips);
        assert!(backend.playback.music.is_none());
    }

    use std::num::NonZero;
    use trellia_assets::{AudioBytes, AudioKind};

    struct Clips {
        assets: Assets<AudioClip>,
        blip: Handle<AudioClip>,
        song: Handle<AudioClip>,
        broken: Handle<AudioClip>,
        missing: Handle<AudioClip>,
    }

    fn clips() -> Clips {
        let demo = |name: &str| AudioBytes {
            bytes: std::fs::read(format!(
                "{}/../../assets/demo/{name}",
                env!("CARGO_MANIFEST_DIR")
            ))
            .expect("演示音频")
            .into(),
            kind: AudioKind::Ogg,
        };
        let mut assets = Assets::default();
        let blip = assets.add(demo("blip.ogg"));
        let song = assets.add(demo("loop.ogg"));
        let broken = assets.add(AudioBytes {
            bytes: vec![1, 2, 3].into(),
            kind: AudioKind::Ogg,
        });
        // 句柄只是序号：取另一库中超出本库范围的序号作为无效句柄
        let mut other = Assets::<AudioClip>::default();
        let missing = (0..8).map(|_| other.add(demo("hit.ogg"))).last().unwrap();
        Clips {
            assets,
            blip,
            song,
            broken,
            missing,
        }
    }

    /// 无设备混音器：测试直接拉取样本，代替音频线程。
    fn mixer() -> (Mixer, rodio::mixer::MixerSource) {
        rodio::mixer::mixer(NonZero::new(2).unwrap(), NonZero::new(48_000).unwrap())
    }

    /// 拉取约 0.1 秒样本的绝对值之和。
    fn energy(source: &mut rodio::mixer::MixerSource) -> f32 {
        source.by_ref().take(9_600).map(f32::abs).sum()
    }

    fn intent(p: &Playback) -> Option<Handle<AudioClip>> {
        p.looped.as_ref().map(|i| i.clip)
    }

    #[test]
    fn silent_requests_keep_volume_and_only_the_latest_loop() {
        let c = clips();
        let mut p = Playback::default();
        let send = |p: &mut Playback, req| p.handle(req, &c.assets, None);
        send(
            &mut p,
            AudioRequest::SetBusVolume {
                bus: AudioBus::Music,
                volume: 0.3,
            },
        );
        send(
            &mut p,
            AudioRequest::SetBusVolume {
                bus: AudioBus::Sfx,
                volume: 0.0,
            },
        );
        send(
            &mut p,
            AudioRequest::PlaySfx {
                clip: c.blip,
                volume: 1.0,
            },
        );
        assert!(p.sfx.is_empty(), "静默期间的音效不保留");
        assert_eq!((p.music_volume, p.sfx_volume), (0.3, 0.0));

        send(
            &mut p,
            AudioRequest::PlayMusic {
                clip: c.song,
                looped: true,
            },
        );
        assert_eq!(intent(&p), Some(c.song));
        send(
            &mut p,
            AudioRequest::PlayMusic {
                clip: c.blip,
                looped: false,
            },
        );
        assert_eq!(intent(&p), None, "非循环曲目替换后旧曲不再恢复");
        send(
            &mut p,
            AudioRequest::CrossfadeMusic {
                clip: c.song,
                ticks: 30,
            },
        );
        assert_eq!(intent(&p), Some(c.song));
        for clip in [c.broken, c.missing] {
            send(&mut p, AudioRequest::CrossfadeMusic { clip, ticks: 30 });
            assert_eq!(intent(&p), Some(c.song), "不可用的新曲保留当前意图");
        }
        send(&mut p, AudioRequest::StopMusic);
        assert_eq!(intent(&p), None);
        send(
            &mut p,
            AudioRequest::CrossfadeMusic {
                clip: c.song,
                ticks: 0,
            },
        );
        for clip in [c.broken, c.missing] {
            send(&mut p, AudioRequest::PlayMusic { clip, looped: true });
            assert_eq!(intent(&p), None, "无效曲目与有设备时一样停止音乐");
            send(
                &mut p,
                AudioRequest::PlayMusic {
                    clip: c.song,
                    looped: true,
                },
            );
        }
        assert!(p.music.is_none() && p.fading.is_empty() && p.sfx.is_empty());
    }

    #[test]
    fn restore_plays_only_the_latest_loop_from_the_start() {
        let c = clips();
        let mut p = Playback::default();
        p.handle(
            AudioRequest::PlayMusic {
                clip: c.song,
                looped: true,
            },
            &c.assets,
            None,
        );
        p.handle(
            AudioRequest::SetBusVolume {
                bus: AudioBus::Music,
                volume: 0.5,
            },
            &c.assets,
            None,
        );
        for _ in 0..3 {
            p.handle(
                AudioRequest::PlaySfx {
                    clip: c.blip,
                    volume: 1.0,
                },
                &c.assets,
                None,
            );
        }
        let (m, mut out) = mixer();
        p.restore(&m);
        let track = p.music.as_ref().expect("循环音乐恢复");
        assert!((track.player.volume() - 0.5).abs() < 1e-6);
        assert_eq!(track.player.get_pos(), Duration::ZERO);
        assert!(p.sfx.is_empty(), "不补播静默期间的音效");
        assert!(energy(&mut out) > 0.0);

        // 停止或切到非循环曲目后，恢复时保持安静
        for req in [
            AudioRequest::StopMusic,
            AudioRequest::PlayMusic {
                clip: c.blip,
                looped: false,
            },
        ] {
            p.drop_players();
            p.handle(
                AudioRequest::PlayMusic {
                    clip: c.song,
                    looped: true,
                },
                &c.assets,
                None,
            );
            p.handle(req, &c.assets, None);
            let (m, mut out) = mixer();
            p.restore(&m);
            assert!(p.music.is_none());
            assert_eq!(energy(&mut out), 0.0);
        }
    }

    #[test]
    fn lost_stream_stops_every_player_but_keeps_state() {
        let c = clips();
        let mut p = Playback::default();
        let (old, mut old_out) = mixer();
        p.handle(
            AudioRequest::PlayMusic {
                clip: c.blip,
                looped: true,
            },
            &c.assets,
            Some(&old),
        );
        p.handle(
            AudioRequest::CrossfadeMusic {
                clip: c.song,
                ticks: 60,
            },
            &c.assets,
            Some(&old),
        );
        p.handle(
            AudioRequest::PlaySfx {
                clip: c.blip,
                volume: 0.7,
            },
            &c.assets,
            Some(&old),
        );
        p.handle(
            AudioRequest::SetBusVolume {
                bus: AudioBus::Sfx,
                volume: 0.5,
            },
            &c.assets,
            Some(&old),
        );
        assert_eq!((p.fading.len(), p.sfx.len()), (1, 1));
        assert!(energy(&mut old_out) > 0.0);
        p.drop_players();
        assert!(p.music.is_none() && p.fading.is_empty() && p.sfx.is_empty());
        assert_eq!(intent(&p), Some(c.song), "交叉淡化目标是恢复对象");
        assert_eq!(p.sfx_volume, 0.5);
        energy(&mut old_out);
        assert_eq!(energy(&mut old_out), 0.0, "旧流上的播放器已停止");

        let (new, mut new_out) = mixer();
        p.restore(&new);
        assert!(p.fading.is_empty(), "不恢复淡出中的旧曲");
        assert!(energy(&mut new_out) > 0.0);
    }
    #[test]
    fn first_frame_sfx_reaches_offline_mixer_once_after_ui() {
        use trellia_audio::{AudioPlugin, AudioQueue};
        use trellia_core::{App, Vec2};
        struct Offline(Playback, Mixer, usize);
        impl AudioBackend for Offline {
            fn handle(&mut self, req: AudioRequest, clips: &Assets<AudioClip>) {
                self.0.handle(req, clips, Some(&self.1));
            }
            fn maintain(&mut self, _: Instant, _: bool) -> Option<Instant> {
                assert_eq!(self.0.sfx.len(), 1);
                self.2 += 1;
                None
            }
        }
        let c = clips();
        let mut app = App::new();
        app.add_plugin(trellia_gfx::GfxPlugin::new(Vec2::new(1280., 720.)))
            .add_plugin(AudioPlugin)
            .insert_resource(c.assets)
            .insert_resource(c.blip);
        trellia_scene::add_ui_hook(&mut app, |world, ctx| {
            if ctx.current_pass_index() == 0 {
                let clip = *world.resources.expect::<Handle<AudioClip>>();
                world.resources.expect_mut::<AudioQueue>().play_sfx(clip);
            }
        });
        let (m, mut source) = mixer();
        let mut win =
            crate::EguiApp::with_audio(app, String::new(), Offline(Playback::default(), m, 0));
        let ctx = egui::Context::default();
        ctx.add_plugin(trellia_scene::EguiInput::default());
        ctx.options_mut(|o| o.max_passes = 3.try_into().unwrap());
        let mut out = ctx.run_ui(Default::default(), |ui| {
            win.run_pass(ui, 0.);
            if ctx.current_pass_index() < 2 {
                ctx.request_discard("首帧音效");
            }
        });
        out.textures_delta.clear();
        assert_eq!(out.platform_output.num_completed_passes, 3);
        assert_eq!((win.audio.0.sfx.len(), win.audio.2), (1, 1));
        assert!(energy(&mut source) > 0.);
    }

    #[test]
    fn silent_restart_samples_match_only_new_loop_at_current_gain() {
        let c = clips();
        let mut p = Playback::default();
        let (old, mut out) = mixer();
        p.handle(
            AudioRequest::PlayMusic {
                clip: c.blip,
                looped: true,
            },
            &c.assets,
            Some(&old),
        );
        p.handle(
            AudioRequest::PlaySfx {
                clip: c.blip,
                volume: 1.,
            },
            &c.assets,
            Some(&old),
        );
        assert!(energy(&mut out) > 0.);
        p.drop_players();
        for req in [
            AudioRequest::StopMusic,
            AudioRequest::PlaySfx {
                clip: c.blip,
                volume: 1.,
            },
            AudioRequest::PlayMusic {
                clip: c.blip,
                looped: true,
            },
            AudioRequest::SetBusVolume {
                bus: AudioBus::Sfx,
                volume: 0.25,
            },
            AudioRequest::SetBusVolume {
                bus: AudioBus::Music,
                volume: 0.5,
            },
            AudioRequest::CrossfadeMusic {
                clip: c.song,
                ticks: 60,
            },
            AudioRequest::CrossfadeMusic {
                clip: c.broken,
                ticks: 60,
            },
        ] {
            p.handle(req, &c.assets, None);
        }
        let (new, mut actual) = mixer();
        p.restore(&new);
        let (reference, mut expected) = mixer();
        let mut full = Playback::default();
        full.handle(
            AudioRequest::PlayMusic {
                clip: c.song,
                looped: true,
            },
            &c.assets,
            Some(&reference),
        );
        let samples: Vec<_> = actual.by_ref().take(9600).collect();
        assert_eq!(samples.len(), 9600);
        assert!(samples.iter().any(|s| s.abs() > 1e-6));
        assert_eq!(
            samples,
            expected
                .by_ref()
                .take(9600)
                .map(|x| x * 0.5)
                .collect::<Vec<_>>()
        );
        assert!(p.sfx.is_empty() && p.fading.is_empty());
        p.handle(
            AudioRequest::PlaySfx {
                clip: c.blip,
                volume: 0.5,
            },
            &c.assets,
            Some(&new),
        );
        assert!((p.sfx[0].2.volume() - 0.125).abs() < 1e-6);
    }
}
