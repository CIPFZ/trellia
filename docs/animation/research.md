# 2D 动画能力审查与工具调研

[设计路线](README.md) · [产品与工作流程](animator.md)

## F1 第一阶段能力边界

以下缺口以[第一阶段代码](https://github.com/CIPFZ/trellia/tree/dc1858baa109cf359cf39a8fac200eecb270bfbc)为对照。仿射绘制与角色求值的实施结果见 [ADR-029](../decisions/ADR-029-affine-quads.md) 和 [ADR-030](../decisions/ADR-030-character-runtime.md)。

**原始精灵路径只传递目标矩形。** 图集锚点能用于定位，却无法表达绕关节旋转后的四角。分层角色因此需要独立的仿射绘制路径。

| 环节 | 可以复用 | 仍需解决 |
|---|---|---|
| [图集与时序](../../crates/trellia-gfx/src/definition.rs) | 只读布局、按名找帧、归一化锚点、帧时长和事件。可在解码图片前检查定义 | 工程中的稳定部件标识、裁剪后原点、换图和重导入 |
| [动画播放](../../crates/trellia-gfx/src/anim.rs) | 逐帧片段、整数 tick、分数速度、循环和进入帧事件 | 多属性轨道、任意时刻取姿态、混合与独立预览 |
| [视觉补间](../../crates/trellia-core/src/tween.rs) | 标量与二维向量插值，线性与二次缓出 | 曲线、旋转方向、阶跃值和多轨道时间语义。现有补间使用真实帧时间，不可用于决定固定步规则 |
| [空间组件](../../crates/trellia-core/src/world.rs)与[精灵](../../crates/trellia-gfx/src/sprite.rs) | 当前位置和上一步位置、位置插值、统一缩放、水平翻转、着色和可见性 | 局部与世界变换、旋转中心、非等比缩放、父子传递。角色层级是否需要进入 core 仍待评估 |
| [绘制命令](../../crates/trellia-gfx/src/draw.rs) | 按 layer、sort_y、seq 排序，独立于窗口后端 | 变换后的几何表达。若每个部件独立按自己的纵坐标排序，两个交错角色可能互相穿插 |
| [窗口绘制](../../crates/trellia-egui/src/paint.rs) | 连续同纹理精灵合批、像素到 UV 的转换、纹理检查和错误占位 | 新命令需要同时覆盖纹理准备、提交、合批边界和失效处理。仅修改最终绘制分支会漏掉纹理准备 |
| [无窗口后端](../../crates/trellia-headless/src/lib.rs) | 可注入 UI 输入并读取有序绘制命令 | 可检验姿态、事件、顶点与命令顺序。真实像素、透明边缘、采样和 GPU 开销仍需窗口验证 |

### 约束与兼容

- 保留原有 RON 图集、逐帧动画和调用路径。新工程与播放清单见 [F7](resources.md)。现有绑定和缓存约束见 [ADR-019](../decisions/ADR-019-clip-atlas-binding-and-registration.md) 与 [ADR-023](../decisions/ADR-023-readonly-layout-and-timing.md)。
- [固定步事件](../decisions/ADR-016-tick-event-lifetime.md)供模拟和呈现层按各自窗口读取。编辑器拖动时间轴应能只取姿态。正向跨帧、循环、倒放和显式试听的事件行为需要分别定义。
- 扩展绘制命令会影响公开枚举的穷举匹配，包括[调试绘制](../../crates/trellia-devtools/src/lib.rs)。保留[纹理预检和回退](../decisions/ADR-021-texture-preflight-and-fallback.md)，检查镜像、越界、缺图、透明混合和批次边界。
- [窗口入口](../../crates/trellia-egui/src/lib.rs)使用 Glow。[锁定版本](../../Cargo.lock)中的 [epaint 0.36.2 Mesh](https://docs.rs/epaint/0.36.2/epaint/struct.Mesh.html) 提供顶点和索引。可优先评估在现有后端提交四边形。是否增加通用网格、采用 GPU 蒙皮或更换后端尚无测量依据。
- 运行时保持[依赖边界与确定性约束](../../SPEC.md)。如新增可选模块，先核对[依赖检查](../../scripts/check_deps.sh)和无窗口组合。未使用高级动画的项目应保留现有轻量路径。

## F2 参考工具

将官方文档中的做法对应到创作者的操作。借鉴工作流程不代表采用其 SDK、文件格式或授权条款。

| 参考资料 | 值得借鉴的设计 | Trellia 需要判断的取舍 |
|---|---|---|
| [Godot 部件动画](https://docs.godotengine.org/en/stable/tutorials/animation/cutout_animation.html) | 直接调整精灵的旋转中心，用父子层级组装角色 | 先让少量图片能联动。绘制层级独立维护，避免为了遮挡改变亲子关系 |
| [Spine 插槽](https://en.esotericsoftware.com/spine-slots)与[运行时架构](https://en.esotericsoftware.com/spine-runtime-architecture) | 骨骼控制运动，插槽安排绘制，附件承载图片。静止姿态定义可供多个实例共享 | 先分清变换、附件和顺序各自负责什么，再决定简单角色是否需要显式建骨 |
| [Spine 关键帧](https://en.esotericsoftware.com/spine-keys)与[分层导入](https://en.esotericsoftware.com/spine-import-psd) | 骨骼变换关键帧相对静止姿态保存，分层素材可导入为附件 | 改基础姿态可能影响所有动作。编辑器必须让用户知道操作范围。先评估透明 PNG，再衡量 PSD 收益 |
| [Live2D 变形器](https://docs.live2d.com/en/cubism-editor-manual/deformer/)与[参数关键形态](https://docs.live2d.com/en/cubism-editor-manual/edit-parameters/) | 参数控制多个形态，旋转与局部扭曲分开处理 | 刚性转动优先插值角度。直接在旋转前后的顶点之间插值，可能在中途把部件压扁 |
| [Rive 时间轴](https://rive.app/docs/editor/animate-mode/timeline)与[状态机](https://rive.app/docs/editor/state-machine/state-machine) | 时间轴描述动作，状态机决定何时播放和过渡。不同层可同时播放 | 先验证独立轨道与属性冲突，再决定可视化状态机的范围。游戏业务状态仍由应用维护 |
| [Aseprite 关联帧](https://www.aseprite.org/docs/linked-cels/) | 多帧共享图像，编辑一次即可同步变化 | 区分替换共享素材与只改当前帧。保留直接制作逐帧动画的入口 |
| [Godot AnimationPlayer](https://docs.godotengine.org/en/stable/classes/class_animationplayer.html) | 定位播放头时可跳过中间事件 | 分别规定拖动预览、正常播放、循环跨界和事件试听的行为 |

### 需要保留的反例

1. **父级水平放大两倍，子级局部旋转 45°。** 合成后四角可能形成平行四边形。只保存世界位置、单一旋转角和两个缩放值会丢失剪切。[F3](rendering.md)建议保留两条完整边向量。
2. **左右两次挥手共用同一张手掌图。** 调整一只手的握持点，不应改变另一只手或图集中的原始定义。需要区分素材默认锚点和实例的绑定位置。
3. **眨眼与挥手同时发生。** 修改眼睛的轨道不应重置前臂。两条轨道都改同一属性时，结果必须由明确规则决定。
4. **播放头在同一声响前后往返。** 预览不应累计音效，正常播放仍要按约定触发。按不同帧率播放时，固定步规则事件序列应一致。

### 按议题继续调研

只有进入对应方向时再补资料。骨骼与蒙皮可比较 DragonBones、Unity 2D Animation 和 Godot Skeleton2D，曲线与编辑交互可比较 Blender 和 After Effects，图集裁剪与打包可比较 TexturePacker。引入第三方库前单独审查许可、维护成本、平台支持和导出限制。
