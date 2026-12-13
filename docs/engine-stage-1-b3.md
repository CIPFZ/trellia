# 暂停状态与执行顺序

[第一阶段](engine-stage-1.md) · [接口迁移](engine-stage-1-migration.md) · [验证指南](verification.md)

## 总控复核

原单一暂停位会被不同所有者互相覆盖。菜单冻结、调试暂停和失焦策略分别记录，普通 Update 仍可处理菜单。单步只消费本次请求，不能穿透遮挡。

[检查位置](../crates/trellia-devtools/tests/b3_schedule.rs)。验证插件换序、绘制清空、调试追加和最终统计。纯模拟步数增加累计 tick，不能混入当前外帧步数。
