# 窗口空闲与恢复

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控复核

默认持续刷新。冻结等待需显式开启，未消费命令、音频、延后输入、纹理重选和面板仍需后续帧。应用在每遍 UI 重申动画或单调期限。

[检查位置](../crates/trellia-egui/src/e2_tests.rs)。验证最后一遍仍有有效回调。明确隐藏且仅运行 logic 后跳过一次普通累加。单独失焦或任意长间隔不推断休眠。
