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
