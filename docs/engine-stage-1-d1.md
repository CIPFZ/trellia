# 资产身份与重试

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控复核

同一片段路径在帧序不同的图集中可能解析出不同索引，因此缓存命中仍需核对绑定。加载新图时先校验整个图集，只有成功才登记。

[检查位置](../crates/trellia-gfx/tests/d1_assets.rs)。核对错序、缺帧、共享图片、失败后替换或删除文件和重新加载。不同 World 独立取句柄，同名手工片段缺少绑定时拒绝文件复用。
