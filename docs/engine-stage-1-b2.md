# 后端适配

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 接口迁移

后端传入当次 PointerButton 的物理坐标，画面位置由 PrepareInput 转换。按下和松开归属配对。首次或缩放变化时先空帧建立布局。

[检查位置](../crates/trellia-scene/src/input_map.rs)。验证按钮被 UI 捕获后失焦、离窗、重新进入和迟到的释放。使用 frame_ui 覆盖真实控件，frame_with 适合直达游戏。
