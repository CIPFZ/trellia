# trellia-assets

按资产根加载 RON、PNG 和音频字节，使用类型化句柄访问资源。

```rust
use trellia_assets::{AssetServer, Assets, Image};

fn load(server: &AssetServer, images: &mut Assets<Image>) -> Result<(), trellia_assets::AssetError> {
    let img = server.load_image("demo/placeholder_8x8.png")?;      // 错误信息含完整路径
    let h = images.add_with_path("demo/placeholder_8x8.png", img); // 同路径去重
    assert_eq!(images.expect(h).width, 8);
    Ok(())
}
```

[用法与边界](../../docs/crates/trellia-assets.md) · [迁移说明](../../docs/engine-stage-1-migration.md)
