# character_player

独立角色播放器（[ADR-036](../../docs/decisions/ADR-036-character-directory-and-player.md)）。输入一份角色目录：`character.ron` 加同级图片，可整体改名或搬移。样例见 `assets/demo/fox`。

```sh
cargo build --locked --release -p character_player
P=target/release/character_player
$P check  assets/demo/fox
$P replay assets/demo/fox --until 7920 --step 120 --op 0:click --sample 0,1800,7200,7920
$P play   assets/demo/fox
```

| 模式 | 说明 |
|---|---|
| `check` | 校验清单和全部图片，打印版本、动作、触发、图片与预算用量。失败时打印阶段、相对路径与原因，退出码 1 |
| `replay` | 无窗口回放。`--step N`、`--steps a,b,..` 或 `--hz H` 给帧增量；`--op 时刻:控制` 可重复；`--sample all` 或时刻列表 |
| `play` | 窗口播放。点击角色触发回应，空格暂停或恢复，`0` 重置，F1 诊断面板。`--font 字体` 显示中文名称；`--log 文件` 逐行写完整记录；`--capture 目录` 自动截图后关闭 |

控制：`click`、`trigger=N`、`cancel`、`replace[=N]`、`restart`、`pause`、`resume`、`reset`。预算用 `--budget manifest=..,images=..,side=..,file=..,decoded=..` 调整。

`--log` 与 `--capture` 只新建文件：目标已存在时拒绝启动，不覆盖任何已有文件；重复截图请换一个目录。帧增量为空、全为零或控制未按时刻排列时回放立即报错。姿态合成溢出时回放在该帧报错；窗口保留最后正常画面并显示原因。

只需检查与回放时可用 `--no-default-features` 构建，不链接窗口与音频后端。窗口模式一次打开一份目录，换目录请重新启动。
