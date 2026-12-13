# 待验证事项

- [Rootguard 迁移](engine-stage-1-migration.md#rootguard)先隔离存档，再统一三个引擎依赖。重点检查手工动画片段的图集绑定和动画事件的注册方式。
- 桌面实测还需覆盖 Windows 集显、Linux 桌面、无音频输出设备时的降级、实际听感和胜利后重开。
- [现有性能数据](engine-stage-1.md#窗口性能)只覆盖 CPU 提交和进程指标。GPU 耗时、显存、功耗和输入到显示的延迟需独立测量。
