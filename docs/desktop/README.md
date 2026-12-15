# M1 · 桌宠窗口与桌面交互

[整体路线](../roadmap/README.md) · [M2 行为与调度](behavior.md) · [验证方案](validation.md) · [J1～J4 桌面体验](companion.md) · [J5～J6 角色与性能](playback.md) · [J7～J8 分发与验收](delivery.md)

**建议从一只住在小窗口里的狐狸开始。** 点身体会挥手，抓住背包可以移动窗口。用户写作时，可从独立入口切到整窗穿透。拔掉副屏后，还能在主屏找回它。普通游戏、动画预览和视觉小说继续使用原有窗口。M 是设计评审，实机能力留给 [J 桌面应用验证](delivery.md)逐项确认。

## 先拆开三种容易混淆的效果

| 用户看到的效果 | 谁决定 | 验收方法 |
|---|---|---|
| 只看到狐狸，四角露出桌面 | 窗口合成、清屏和每层绘制的透明度 | 深浅背景上观察轮廓、尾巴和移动残影 |
| 点击耳朵与身体有不同反应 | 窗口收到输入后，应用用[局部区域与逆变换](../animation/spatial.md)拾取 | 同一姿态下，镜像和缩放后仍命中对应部位 |
| 点到狐狸旁的空隙可操作下方应用 | 系统在分发前选择接收窗口 | 另一个进程的测试按钮只收到一次完整点击，桌宠没有响应 |

[Godot 的原生窗口区域](https://docs.godotengine.org/en/stable/classes/class_window.html#class-window-property-mouse-passthrough-polygon)说明局部输入区域还可能影响可见轮廓。Trellia 要分别记录可见区域与输入区域。应用内部忽略一次点击无法把它交还给桌面。禁止补发模拟点击或依靠全局鼠标轮询切换穿透。

## 最小实现路径

以 [dc1858b](https://github.com/CIPFZ/trellia/tree/dc1858baa109cf359cf39a8fac200eecb270bfbc) 和 [Cargo.lock](../../Cargo.lock) 为准。当前使用 eframe、egui、egui-winit 0.36.2，winit 0.30.13 和 Glow。

1. **先用普通窗口验证角色。** 复用姿态、绘制与局部拾取。应用拥有角色、偏好、菜单和屏幕位置。窗口后端负责系统请求与结果。core 不接触平台句柄、屏幕坐标和桌宠行为。
2. **显式选择桌宠窗口。** [现有入口](../../crates/trellia-egui/src/lib.rs)只设置标题与大小，绘制前填满黑色。新模式在创建时请求透明、无边框，并让 [clear_color](https://docs.rs/eframe/0.36.2/eframe/trait.App.html#method.clear_color) 透明，去除不透明底板和黑边，保留内容裁剪。macOS 同时试验关闭系统阴影。普通窗口的黑边、默认配置与已有调用保持原样。
3. **优先复用公开接口。** 用 ViewportBuilder 和窗口命令验证层级、装饰、拖动与整窗穿透。egui-winit 对部分失败只写日志。需要知道调用是否被拒绝时，评估 eframe 的 winit_window() 与 [Window](https://docs.rs/winit/0.30.13/winit/window/struct.Window.html) 安全方法。窗口不存在就报告不可用。一个操作只走一条通道。
4. **按缺口评估平台适配。** 仅当公开路径无法满足局部穿透、工作区、菜单栏或生命周期需求时，再评估安全封装或独立宿主。遵守 [SPEC](../../SPEC.md) 和[依赖规则](../decisions/ADR-002-dependency-rules-clarification.md)。新增直接依赖、公开接口或默认行为变更先做 ADR。当前不新增 crate，不改 Glow，不引入项目内 unsafe。

每项能力分别记录“不可用、已请求、调用被拒绝、实际效果已验证”。系统接受命令仍可能忽略提示。按系统、显示协议和渲染配置记录验证结果。一次失败后停止重试，直到用户重试或环境变化。

## 三种模式与退出路径

| 模式 | 预期行为 | 条件与退路 |
|---|---|---|
| 交互小窗，默认 | 紧贴动作范围，身体响应点击，背包用于移动。透明角可能挡住下方窗口 | 允许显示边界与拖柄。若合成失败，恢复有标题栏、可关可移的普通窗口 |
| 整窗穿透，用户主动开启 | 狐狸仍显示，整个窗口放行鼠标。停止局部注视、点击和拖动 | 先确认独立控制入口可用，如菜单栏、托盘或单独控制窗。没有入口就禁用 |
| 局部穿透，增强项 | 保留身体与拖柄的交互区域，空隙交给下方窗口 | 平台能在分发前表达区域，且跨应用验证通过后才开放。失效时退回明确标示的交互小窗 |

- **可找回。** 独立入口提供恢复交互、移回可见屏幕、取消置顶、显示及退出。切换前取消应用手势，系统拖动期间延后切换。入口意外丢失时立即请求恢复，恢复失败则重建普通窗口。重启默认可交互。无可靠入口时禁止隐藏最后一个可操作窗口。
- **少打扰。** 置顶默认关闭，由用户切换。静置、眨眼和提醒不请求键盘焦点，不承诺覆盖全屏、其他桌面空间或系统界面。穿透时不依赖当前窗口的快捷键，也不保留文本焦点。隐藏与穿透分开控制。
- **控制范围。** 采用覆盖整段动作的紧凑边界，给尾巴和挥手留空间。首版不铺满桌面，不按每帧像素改窗。增强模式优先用少量稳定几何区域，先验证缩放、区域更新和画面同步。无同步保证时使用固定区域或关闭增强模式，不读回 GPU 纹理。

## 平台差异与首轮验证

下表列出可调查的路径。平台存在某种机制，仍需确认锁定版本能否使用。

| 环境 | 依据与限制 | 验证重点 |
|---|---|---|
| macOS，优先 | [ignoresMouseEvents](https://developer.apple.com/documentation/appkit/nswindow/ignoresmouseevents) 控制整窗鼠标事件。[visibleFrame](https://developer.apple.com/documentation/appkit/nsscreen/visibleframe) 提供可用区域 | 透明边缘、阴影、首次按下、拖动缺失释放、Dock 与多屏。局部穿透单独验证 |
| Windows | [分层窗口](https://learn.microsoft.com/en-us/windows/win32/winmsg/window-features)具备透明命中规则。不能假定当前 Glow 窗口采用该路径。[HTTRANSPARENT](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-nchittest) 的同线程限制使它无法单独保证跨应用穿透 | 其他进程接收点击、层级、透明合成、[DPI 切换](https://learn.microsoft.com/en-us/windows/win32/hidpi/wm-dpichanged)和[工作区](https://learn.microsoft.com/en-us/windows/win32/api/winuser/ns-winuser-monitorinfo) |
| Linux／X11 | [ShapeInput](https://xorg.freedesktop.org/archive/current/doc/xextproto/shape.html) 可表达输入区域。当前 winit 开关只切换全窗和空区域 | 合成器开关、窗口管理器置顶策略、缩放后区域、失焦与原生拖动 |
| Linux／Wayland | [输入区域](https://wayland.app/protocols/wayland#wl_surface:request:set_input_region)随表面提交生效。[交互移动](https://wayland.app/protocols/xdg-shell#xdg_toplevel:request:move)依赖有效用户操作。锁定版 winit 不支持设置绝对外窗位置与层级 | 由合成器放置。隐藏不可用的置顶、贴边和坐标恢复选项。验证移动被拒时仍能操作 |

## 多屏和缩放

1. **分清单位。** 角色拾取使用本地逻辑坐标，渲染使用窗口物理像素，桌面放置使用平台提供的屏幕工作区。平台适配统一轴向、原点与单位。不要把 egui 界面缩放再次乘进桌面位置，允许副屏坐标为负。
2. **保存位置意图。** 有可靠工作区时记录屏幕提示、靠边方向和窗口在可移动范围内的比例。只在移动稳定后写入。以窗口与屏幕交叠面积选屏，相同时优先原屏。屏幕编号可能改变，不能作为唯一凭据。
3. **恢复时重新计算。** 每轴可移动距离取工作区长度减外窗长度，下限为零。目标位置等于工作区起点加比例乘可移动距离。限制在范围内，过大时优先缩小到可操作尺寸。副屏消失时选可见主屏或可用屏幕。工作区未知时交给系统放置，提供普通窗口找回方式。
4. **跨屏时尊重系统移动。** 拖动期间按实际尺寸和比例更新画面与命中变换，暂缓吸附和回写位置。松手后再校正一次。显示器断开、窗口重建或比例改变时丢弃旧布局上的待确认点击，避免来回跳屏。
