# trellia-gfx 使用指南

[最小示例](../../crates/trellia-gfx/README.md) · [全部模块](../../README.md#模块)

只读定义不会打开 PNG 或登记资源。准备期用 `load_atlas_into` 和 `load_clip_into` 完整校验。片段路径绑定一张图集，换图须用不同键。手写片段填 `atlas: Some(handle)`，只按句柄使用且自行保证下标时可填 None。

`GfxPlugin` 在普通 First 前转换视口和逻辑坐标。黑边按下无有效落点。动画系统应先于同一步的读者注册。进入事件帧时写固定步 `AnimationEvent`，不向旧两页队列复制。

BeginRender 清空一次 DrawList，普通 Render 提交后按 layer、sort_y、seq 排序。`*_sorted` 可给形状和文字指定纵向排序键。

```rust
use trellia_assets::{AssetError, AssetServer};
use trellia_gfx::{read_atlas_layout, read_clip_timing};

fn duration(server: &AssetServer) -> Result<u64, AssetError> {
    let layout = read_atlas_layout(server, "demo/walker.atlas.ron")?;
    layout.validate_bounds(128, 192)?;
    let timing = read_clip_timing(server, &layout, "demo/walker_walk.anim.ron")?;
    Ok(timing.duration_ticks())
}
```
