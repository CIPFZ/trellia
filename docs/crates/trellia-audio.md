# trellia-audio 使用指南

[最小示例](../../crates/trellia-audio/README.md) · [全部模块](../../README.md#模块)

用 `load_audio_into` 加载 Ogg 或 WAV。`play_music` 控制循环，`crossfade_music` 以 tick 指定过渡时长。相同音效请求可重复，后端并发声道有上限。

设备不可用时降级静默，请求照常消费。音量与最新的循环音乐保留，设备恢复后从头续播，音效不补播。设置界面可用 `retry_output()` 让后端重新探测系统默认输出。自建后端可覆盖 `AudioBackend::maintain` 返回下次维护期限，规则见 [ADR-028](../decisions/ADR-028-audio-output-device.md)。

FixedUpdate 记录战斗事实。场景提交后在 Render 按对局标识筛选并生成音效，保留同局最后一次命中。避免在纯模拟期间累积播放请求。

SealAudio 封存前缀，下一帧 PrepareAudio 仅丢弃尚未取走的旧前缀。后端首遍 UI 后取一次。多遍重排新增的请求下帧交付，应用仍须防止重复发起操作。

```rust
use trellia_audio::{AudioBus, AudioQueue};

let mut audio = AudioQueue::default();
audio.set_bus_volume(AudioBus::Music, 0.5);
audio.stop_music();
assert_eq!(audio.drain().count(), 2);
assert!(audio.peek().is_empty());
```
