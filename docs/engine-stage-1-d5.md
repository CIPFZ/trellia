# 图像生命周期

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控复核

只读 RON 可保留帧序、锚点和事件，图片有效性留给严格加载。实图样本两组解码量分别为 9 与 95.625 MiB，两者均用过后共 104.625 MiB。

[检查位置](../crates/trellia-egui/src/d6_tests/group.rs)。组切换先严格加载和预检。历史实图 20 轮热切换和空帧后维持八张图片、八个缓存项。CPU 字节和纹理请求量不可相加推算显存。没有像素释放、异步加载或设备重建。

[历史资源计数](baselines/d5-images/raw.txt)只含数值与阶段标记。重测同一批实图还需原资产与本机快照。
