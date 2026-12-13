# 逐步读取与回收

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控复核

当前固定步和本帧全部固定步是两个只读窗口。纯模拟在每步 ECS 提交后观察，离开后释放记录。多读者之间不共享消费游标。

[检查位置](../crates/trellia-core/tests/tick_events.rs)。验证零步、连续多步、暂停、调试单步、离开读取窗口、释放与容量复用。模拟规则通过 this_tick 读动画，呈现层通过 frame_batch 读取。
