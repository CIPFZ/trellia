# 待验证事项

- [Rootguard 迁移](engine-stage-1-migration.md#rootguard)先隔离存档，再统一三个引擎依赖。重点检查手工动画片段的图集绑定和动画事件的注册方式。
- 桌面实测还需覆盖 Windows 集显、Linux 桌面和胜利后重开。
- [窗口恢复输入](decisions/ADR-049-window-input-cancellation.md)发布前须在目标平台原生窗口验证实体键盘自动重复与跨窗口松开、触屏及系统输入法。记录实际投递、游戏事件和首次写入，分别核对最小化与全遮挡通知。Windows 和 X11 另测失焦合成松开后继续按住。
- [音频设备](decisions/ADR-028-audio-output-device.md)已在 macOS 上用内置扬声器和蓝牙实测通过：两种设备启动、游戏中双向切换、蓝牙断开重连、休眠唤醒均正常出声，主观延迟无异常。仍需验证有线或 USB 设备、无设备启动及重试用尽后的焦点恢复（Mac mini 总有内置扬声器，无法复现），以及 Windows、Linux 的同类场景。
- [中文对话框](decisions/ADR-031-dialogue-reader.md)已在 macOS 原生窗口完成截图和两种键盘模式的人工验收。Windows、Linux 的原生窗口与系统中文字体探测尚未实测，可运行 `cargo run --release -p hello_window --example dialogue -- --capture 目录` 自动截图并核对，退出码非 0 即失败。
- [内置章节与本地试读](story/k3-gates.md)的真实键鼠、系统中文输入法及跨平台原生窗口仍须分别验证。固定短篇的截图和人工验收只覆盖原路径。
- [本地手动存档](story/local-slot.md)仍需在 Windows 和 Linux 原生窗口验证另存确认、失焦、取消与回执显示。macOS 的[窗口验证](storage.md#已验证范围)只用了系统合成输入，实体键鼠仍待验证。
- [本地游戏资料](story/game-profile.md)需在目标卷核对建档、写入、冷启和恢复，另测原生窗口下末页排版、确认与取消、书签和重新可交互延迟。

- [现有性能数据](engine-stage-1.md#窗口性能)只覆盖 CPU 提交和进程指标。GPU 耗时、显存、功耗和输入到显示的延迟需独立测量。
- [角色播放器](decisions/ADR-036-character-directory-and-player.md)已在 macOS 原生窗口用 `--capture` 自动截图核对眨眼、铃声提示、淡回与诊断面板，点击走同一命中路径但由程序发起。真人鼠标点击、暂停与重置手感，以及 Windows、Linux 的原生窗口尚未实测，可运行 `cargo run --release -p character_player -- play assets/demo/fox`。窗口模式仍会打开默认音频输出。
