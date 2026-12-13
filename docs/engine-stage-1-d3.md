# 纹理失败边界

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控复核

按 CPU 数据校验、egui 接受提交、实际设备结果分层验证。超限和错误长度必须在提交前拦截。能力收紧时缓存命中仍要服从上限。

[检查位置](../crates/trellia-egui/src/d4_tests.rs)。验证未知值、2048 和 4096 边界、缺失句柄、RGBA 错误、必需和可选组。错误纹理绘制占位并限制重复诊断。
