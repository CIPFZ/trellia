# trellia-assets

按资产根加载 RON、PNG 和音频字节，使用类型化句柄访问资源。

```rust
use trellia_assets::{AssetServer, Assets, Image};

fn load(server: &AssetServer, images: &mut Assets<Image>) -> Result<(), trellia_assets::AssetError> {
    let path = "demo/placeholder_8x8.png";
    let h = match images.handle_by_path(path) {
        Some(h) => h,
        None => images.add_with_path(path, server.load_image(path)?),
    };
    assert_eq!(images.expect(h).width, 8);
    Ok(())
}
```

[用法与边界](../../docs/crates/trellia-assets.md) · [迁移说明](../../docs/engine-stage-1-migration.md)

同尺寸显式换图时先加载候选，再用 `images.replace_images(vec![(h, image)], max_side)?` 一次发布。每批都要传入有效单边上限。旧路径登记与普通可变借用均不触发换图，详见 [ADR-032](../../docs/decisions/ADR-032-draw-and-image-lifetime.md)。
