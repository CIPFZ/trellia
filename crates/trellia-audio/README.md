# trellia-audio

管理音量、音效和音乐请求，由窗口后端播放或无窗口后端记录。

```rust
use trellia_assets::{Assets, AudioBytes, AudioKind};
use trellia_audio::{AudioBus, AudioQueue, AudioRequest};

let mut clips = Assets::<AudioBytes>::default();
let blip = clips.add(AudioBytes { bytes: Vec::new().into(), kind: AudioKind::Ogg });

let mut queue = AudioQueue::default();
queue.play_sfx(blip);                       // 同一音效可重叠播放
queue.set_bus_volume(AudioBus::Music, 0.5);
assert!(matches!(queue.peek()[0], AudioRequest::PlaySfx { .. }));
```

[用法与边界](../../docs/crates/trellia-audio.md) · [迁移说明](../../docs/engine-stage-1-migration.md)
