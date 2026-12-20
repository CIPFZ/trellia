# 场景资源清单

需要首帧就能访问图片、图集、序列帧片段和音频时，给 [SceneTransition](crates/trellia.md#可取消的场景切换) 提交一份清单。安装 `AssetsPlugin` 提供资产根、图片和音频表，`GfxPlugin` 提供图集和片段表，`AudioPlugin` 负责播放队列，`ScenePlugin` 负责帧末替换。清单本身不发播放请求。

## 声明与交接

```rust
use trellia::{prelude::*, transition::{ReadyAssets, SceneAssets, SceneTransition}};

const ATLAS: &str = "demo/walker.atlas.ron";
const WALK: &str = "demo/walker_walk.anim.ron";
const MUSIC: &str = "demo/loop.ogg";

struct Next(ReadyAssets);
impl Scene for Next {
    fn name(&self) -> &'static str { "B" }
    fn on_enter(&mut self, w: &mut World) {
        if let Some(music) = self.0.audio(MUSIC) {
            w.resources.expect_mut::<AudioQueue>().play_music(music, true);
        }
    }
}

fn prepare(t: &mut SceneTransition) {
    t.request_assets(SceneAssets {
        images: &["demo/placeholder_8x8.png"],
        atlases: &[ATLAS],
        clips: &[(WALK, ATLAS)],
        audio: &[MUSIC],
    }, Next);
}
```

- 清单使用可信本地相对路径，按原始拼写分别去重。可用 `..Default::default()` 省略空字段。片段的第二项指定图集，即使没有单列也会连同图集引用的 PNG 一起准备。示例共四项，隐式依赖不另计。
- 构造函数接收 `ReadyAssets`，可以像上面直接存入场景，或仅取需要的句柄。用 `image`、`atlas`、`clip`、`audio` 按键取对应的 `Option<Handle<T>>`，含隐式依赖，未请求的键返回 `None`。句柄只属于本次资源表。示例在 [on_enter](../examples/hello_window/examples/scene_transition.rs) 设定首帧并创建 `Animator` 与 `Sprite`，随后由固定步推进。

## 每帧推进与确认

1. 复用同一个 `SceneTransition`。在固定步之外每帧调用 `t.pump(world, side)`，窗口传当前 `Some(TextureLimits.effective_max_side)`，未知时传 `None`。将 `progress()` 显示为已通过项数和总数，加载期间按需渲染的窗口应持续请求重绘。后台不访问 World。
2. 等 `status() == Status::Ready` 且用户确认，再在最后一个 PostUpdate 系统调用 `t.commit(world, side)`。只有返回 `true` 才表示已构造目标并排入一次替换，随后原场景退出，新场景进入。至替换完成前保持资源、限制和命令队列稳定。固定步回放应提前准备并显式记录确认边界。
3. 准备中、已就绪或失败时都能 `cancel()` 或发起新请求。已排入队列的命令不能撤回。取消不等待读盘，正在执行的单次读取仍可能延迟下一请求。成功登记的缓存会保留。

## 故障与回退

- `Failed` 时用 `error()` 查看首错。缺文件、片段帧名或时长错误、空音频等未成功登记的问题，修好后调用 `retry()`。上下文或命令冲突需先恢复原条件。清单指定错误时，传修正后的清单重新调用 `request_assets`。
- 每次准备重新读取 RON 和音频。PNG 命中时复用。音频验证扩展名、可读、非空及已登记内容一致，提交时核对格式和共享字节身份。准备期间其他代码先行登记同键音频，哪怕内容相同也可能需要重试。成功缓存与新文件不一致时请恢复原文件、重建配套表与全部句柄或重启。没有原位热替换。
- 只需图像时仍可用 `request(next, images, atlases)`。启动时一次备齐也可沿用同步加载与 `SceneCommands::replace`。两种方式均无需迁移磁盘格式。设备上传、完整音频解码与实际出声另行验证。

[原生演练](../examples/hello_window/README.md#场景切换) · [设计与限制](decisions/ADR-057-scene-assets.md)
