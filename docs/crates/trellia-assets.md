# trellia-assets 使用指南

[最小示例](../../crates/trellia-assets/README.md) · [全部模块](../../README.md#模块)

`AssetsPlugin` 可显式指定根目录。自动查找优先 `TRELLIA_ASSETS`，然后可执行文件旁的 assets，再检查 Cargo 清单目录及祖先。发布时请随程序提供资源目录。

具名登记按相对路径复用。`path_by_handle` 返回登记键，不能保证源文件仍存在。匿名图片可能没有路径。句柄限所属表，另一个 World 中要重新取得。跨帧持有句柄时可克隆 `table.table_id()` 并在使用前比较，检测同号句柄换表。表内修改不改变这个标记，内容另行核对。见[场景清单的复核规则](../decisions/ADR-057-scene-assets.md)。

预检先查尺寸、溢出和实际字节，再由窗口按有效上限筛选。加载必需资产失败时交给 `app.record_startup_error`。图集请走 gfx 严格入口，避免先登记未校验图像。

调用方自行限定读取范围时，可把已读入的字节交给 `decode_png`。它先把头部宽高交给回调核对，例如清单尺寸与解码预算，通过后才解码，并复核输出与头部一致（ADR-036）。

```rust
use trellia_assets::{checked_rgba8_len, validate_image, AssetServer};

assert_eq!(checked_rgba8_len(8, 8, Some(2048)).unwrap(), 256);
fn precheck(server: &AssetServer) -> Result<(), Box<dyn std::error::Error>> {
    let image = server.load_image_with_limit("demo/walker.png", Some(2048))?;
    validate_image(&image, Some(2048))?;
    Ok(())
}
```
