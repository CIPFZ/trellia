# 待验证事项

- [Rootguard 迁移](engine-stage-1-migration.md#rootguard)先隔离存档，再统一三个引擎依赖。重点检查手工动画片段的图集绑定和动画事件的注册方式。
- 桌面实测还需覆盖 Windows 集显、Linux 桌面和胜利后重开。
- [音频设备](decisions/ADR-028-audio-output-device.md)已在 macOS 蓝牙默认输出上确认建流和正常出声，运行期间无 Xrun 警告。仍需真机确认内置扬声器、有线或 USB 设备的实际出声，各设备的主观延迟，游戏中双向切换、断开重连、休眠唤醒、无设备启动和退避用尽后的焦点恢复，以及 Windows、Linux 的同类场景。
- [现有性能数据](engine-stage-1.md#窗口性能)只覆盖 CPU 提交和进程指标。GPU 耗时、显存、功耗和输入到显示的延迟需独立测量。
