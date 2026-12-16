# trellia-animator

[启动和快捷键](../../tools/animator/README.md) · [ADR-037](../decisions/ADR-037-animator-host.md) · [验收矩阵](../animation/h-acceptance.md)

工具不在默认成员中。`desktop` 功能构建独立的 eframe / Glow 单窗口程序。关闭默认功能后，库复用 trellia-animation 与关闭默认功能的 character_player。桌面只增加播放器的 draw 功能。窗口后端传递依赖音频库，浏览目录不初始化音频设备。

`list` 同步枚举一层，按目录在前、平台路径排序。目录内的符号链接和特殊文件不列出。输入普通文件时浏览其所在目录并选中该文件。界面只在明确导航时刷新，筛选使用已读取的条目，列表只构造可见行。

```rust
use trellia_animator::list;
use std::path::Path;
fn first_file(dir: &Path) -> std::io::Result<Option<std::path::PathBuf>> {
    Ok(list(dir)?.into_iter().find(|item| !item.directory).map(|item| item.path))
}
assert!(first_file(Path::new("")).is_err());
```

枚举或元数据读取失败、单层超过 8192 项时保留上次目录、选项和视图。该上限只约束浏览器，独立于角色格式。浏览不读取文件正文，角色打开操作另行校验播放目录。

`View` 使用相对面板中心的 UI 点，缩放范围为 12.5%～800%。平移与指针锚定使用同一变换，DPI 交给绘制边界。棋盘共用一张 2 × 2 重复纹理。工作台不设周期刷新定时器。输入法、光标闪烁及悬停提示可以请求重绘。

启动前在独立线程检查中文字面并排版，比例族使用统一的中英文基线。自定义字体失败时返回路径、字面和原因。任意文件名的字形覆盖取决于本机字体。仓库不附带字体。

`preview::Preview` 接收同次 `character_player::inspect` 的包与清单。`sample` 只检查指定片段，`begin` 新建现场，`request` 与 `pump` 用独立实例分段回看。每次试演固定放置，最多 16,384 批、16,384 条操作、65,536 条通知。提交前按一次最多 4,096 条通知预留，空间不足提前暂停，历史保持可读。单片段使用 `Player::advance_with_pose` 原子提交，纯推进仍可用。

每次打开只保留一个解码任务和最新请求。窗口代次、版本或请求不符时丢弃结果。调用 `CanvasDevice::observe` 保留真实设备约束，`Canvas::prepare` 检查整组并请求纹理，`Canvas::paint` 复用 G1。前一输出交付后才能释放旧组。纹理请求不代表驱动上传成功。R6 尚缺原生证据，当前版本须先关闭角色才能重开。

宿主先在原始输入钩子处理明确最小化或遮挡，即使框架跳过 UI 也撤销按压、清空未交付的输入并丢弃墙钟基点。隐藏时不推进或分段回看，也不申请播放重绘。恢复首帧增量为零，单纯失焦只取消手势。可见时在外帧首遍按上一张画面逐次拾取，所有有效释放按顺序进入本帧推进，保留各自的序号、目标代次和回执。Esc 取消未完成的按压，输入法和模态框优先。
