# T5 专项复跑

在检出根目录使用 Python 3.9+ 和已缓存的锁定依赖。默认入口只运行无窗口检查，设备和同窗重载不计入通过范围。

```sh
python3 -B -m unittest discover -s scripts/t5
python3 -B scripts/t5/audio.py
python3 -B scripts/t5/memory.py
python3 -B scripts/verify.py full --base "$BASE" --probe audio=scripts/t5/audio.py --probe memory=scripts/t5/memory.py
```

每次输出到独立的 `target/t5/<id>/`。summary.json 含检出身份与范围，子命令同名 .json、.log、.err 保留进程、时间及输出。单独执行默认以当前 HEAD 作自身对照，验证器传入 VERIFY_BASE、VERIFY_RUN 与可选 VERIFY_RESOURCE。BLOCKED 必须看 JSON，断言失败另返回非零退出码。

校准沿用 E5 的原始列顺序（单调 ns、用户 tick、系统 tick、包空闲、中断、RSS、物理占用），时基只换算 CPU。分位数与三对复核规则见 [T5](../../docs/performance-t5.md)。自测数据只验证仪器。

## 音频

audio.py 在副本里用真实 Playback、离线混音器及可控时钟。events.json 中 burst 列为入队、异号标志、接受、拒绝、播完空播放器、维护后留存、入队 ns、交付 ns、拉取 2 秒样本 ns、下一次调音量 ns。phase 逐条记录清理、检查、建解码器、接入 ns。fade 为 tick、活动、淡出、空轨，expired 为播完、维护后、请求后空轨。混音器为双声道 48 kHz，计时含探针成本。上限负例可用 `PYTHONPATH=scripts/t5 python3 -B -c "import audio as a; a.offline(a.e.directory('bad-cap'),negative=True)"`，应在第九路失败。

单独运行 `python3 -B scripts/t5/audio.py --strict-recovery` 检验两项 ADR-028 边界。启动失败的同刻请求重试，initial_gap_starts 应为 0。1 秒开始、11 秒超时、13 秒再次启动，旧打开仍未返回。recovery 列为秒、累计启动、未返回、有效接收端。默认验证迟到结果隔离，严格复现另判启动间隔和未返回调用上限。模拟发送端留存只能证明调度允许重叠。

在干净 Mac 检出运行 `python3 -B scripts/t5/native.py build`，再用打印的目录执行 `python3 -B scripts/t5/native.py 目录`。约 11 分钟，保持前台不操作，首声和 C 有低增益演示声音。附加 `--only idle-0-B start-0-A` 可补指定轮。每组独立进程，A/B 五轮交替，另跑首帧音效、play、Animator 及三轮 ABC。首轮单列。采样外部读取进程，状态取最近窗口事件，就绪需要明确焦点、未最小化和 Glow 绘制回调。事件时间为父进程收到标记的时刻，输入为合成指针，提交点位于绘制中，均不证明实际显示或人耳听感。断连、无设备启动与真实路由另需相应硬件。

## 内存与两端对照

memory.py 的副本用 G3 实际加载器检查标准目录、隐藏坏图、换色、改尺寸及满额边界。加 4 字节的正对照只放宽解码上限。P2 的独立无窗口宿主按同一顺序建立图片表，读取纹理增量和手掌内部像素。每类先做 20 次循环，再记录 20 次。frames.log 按场景、窗口代次、轮次、提交序号与素材标识列出纹理 ID 和 free。reopen 每轮重建上下文，其余组复用上下文。life.json 在空遍后采进程计数，按同状态比较。同步路径没有后台任务。model-only.json 单独演练双组、取消和迟到事件，不能证明产品已实现调度。

- 满额峰值只加同一帧同时存活的 RGBA 和 egui ColorImage。g3.log 的文件大小是累计读入量。decode-stages.json 分列两次打开及释放的分配，包含解码临时开销，不能把分配峰值再加到像素峰值上。
- macOS 分配跟踪复用 G3 链接观察器。alloc_B 和 resize_B 计请求字节，free_B 和 old_B 分别计显式释放和扩容前的块大小。peak、net 按可用块在区间内的变化计算。系统库内部申请可能只在释放侧可见。heap-stages.json 分列实例与共享结构，paint-stages.json 的 peak 取单帧区段最大值，net 是各帧区段净变化之和。paint 的网格转交给输出，output_drop 含框架收尾，不能把画笔区段的净变化当成泄漏。
- 在干净候选根目录运行 `python3 -B scripts/t5/paired.py "$BASE_DIR"`，参数为独立干净基线目录。先构建两端再分别跟踪分配。计时使用无分配跟踪的独立进程，每个先预热至少 10 秒。负载为离散突发、100 实例双层求值 10,000 次和 P2 的 2,000 条仿射命令 10,000 帧。A 是基线，B 是候选。先三对 AA，再 AB、BA、AB。触发复核时反向再跑三对。各轮 .log 保留逐项数据，.json 保留时间和进程。draw 从写入至 Painter，未测原生提交。无产品代码差异时只用于检查自身波动。
- [H1.4](../../docs/animation/h1-integration.md) 需要真正的同窗换组、失败回退与设备证据。保留本轮 A/B/wide/broken 目录，具备能力后在同窗握拳准备、1,800 单位回读手掌内部 (34,34)、腕位、遮挡和同帧拾取，再返回握拳。失败须保留旧画面和命中。不得用本探针开放重导入。
