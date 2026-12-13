# 战斗事实与交付

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控复核

旧两页队列跨帧保留。多个消费者中有一个 drain 即影响其他读者。固定步命中只在发生时处理，不能在遮挡解除后补扣。

[检查位置](../crates/trellia-headless/tests/c3_audio.rs)。验证纯模拟不产战斗音效、切局不带入旧音效、同局末击与重复声音保留。首遍 UI 后消费一次，重排新增的请求留到下帧。
