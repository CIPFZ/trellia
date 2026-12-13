# 逐帧分配与回落

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## E4 预查

绘制文字快照会复制字符串。高负载退场后实体归零，部分缓冲保留峰值容量。分析时区分仍可复用的容量、持续增长的日志和进程 RSS。

[检查位置](../crates/trellia-egui/src/e4_tests.rs)。精确预留使长批的 20 次重分配降至零，混合负载额外驻留未通过保留条件。候选已撤下。保留批次、顶点、索引、纹理和错误占位对照。

[内存测量入口](baselines/e3-memory/README.md)
