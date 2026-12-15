# 待验证事项

- [Rootguard 迁移](engine-stage-1-migration.md#rootguard)先隔离存档，再统一三个引擎依赖。重点检查手工动画片段的图集绑定和动画事件的注册方式。
- 桌面实测还需覆盖 Windows 集显、Linux 桌面和胜利后重开。
- [音频设备](decisions/ADR-028-audio-output-device.md)已在 macOS 上用内置扬声器和蓝牙实测通过：两种设备启动、游戏中双向切换、蓝牙断开重连、休眠唤醒均正常出声，主观延迟无异常。仍需验证有线或 USB 设备、无设备启动及重试用尽后的焦点恢复（Mac mini 总有内置扬声器，无法复现），以及 Windows、Linux 的同类场景。
- [中文对话框](decisions/ADR-031-dialogue-reader.md)的逻辑回放与真实字体测试已通过，macOS 原生窗口可启动，静止时 CPU 约 0.2%。截图和人工体验尚未完成，需在 Mac 终端运行 `cargo run --release -p hello_window --example dialogue`，确认中文显示、逐字与翻页手感、键盘焦点、1.5×/2× 显示器、窄窗和黑边。字体可用 `--font 路径[#索引]` 或 `TRELLIA_DIALOGUE_FONT` 指定。
- [现有性能数据](engine-stage-1.md#窗口性能)只覆盖 CPU 提交和进程指标。GPU 耗时、显存、功耗和输入到显示的延迟需独立测量。
