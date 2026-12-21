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

## 精灵点选与悬停

配合 `SpritePickingPlugin` 和 `Pickable`，在 Update 通过 `hovered_sprite` 读取悬停，逐次把 `Input::presses` 落点传给 `pick_sprite`。结果包含实体和帧内坐标。[接入、示例与回放边界](../sprite-picking.md)

## 可选的 PNG 预加载

1. 在启动或菜单期读好图集布局。用同一个 `AssetServer` 创建 `preload::ImagePreloader`，选择与内容匹配的 `Limits`。用 `request(path, priority)` 排独立 PNG，或用 `request_atlas(&layout, priority)` 排图集图片。优先级数值越大越早派发。重复键取最高值，附加布局也占容量。
2. 每帧在主线程调用一次 `pump(&mut images)`，首次调用才派发。使用同一资产根配套的 `Assets<Image>`。遍历返回的 `Completion` 处理路径、句柄或错误。只要 `progress().pending > 0` 就继续驱动，按需绘制时主动请求下一帧。队列忙或还未解码完时可空返回。
3. `cancel(png_path)` 取消该路径的全部关联请求。失败或取消后可重排。单图像素超限直接失败，可用更大预算重新创建预加载器。取消或释放预加载器均不强制中断已开始的文件操作。
4. 验证所需图片全部成功后，再在准备期调用 `load_atlas_into` 等严格入口绑定可绘组。它会同步读取未缓存的定义。失败保留可用旧组。不要让后台完成时机影响固定步逻辑。

[无窗口示例](../../crates/trellia-gfx/examples/preload.rs) · [容量、缓存与取消语义](../decisions/ADR-053-image-preload.md)
