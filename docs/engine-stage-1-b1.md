# 有序输入

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控评审结论

事件位置和帧末悬停可能不同。同帧两次按下也不能折叠。两后端共用 EguiInput，游戏只消费取得归属的边沿，黑边保留释放语义。

[检查位置](../crates/trellia-headless/tests/b1_input.rs)。验证同帧按移松、多次点击、UI 与游戏混合输入、失焦恢复和正常跨帧捕获。
