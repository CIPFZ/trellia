# assets/demo 素材来源登记

所有素材均为本仓库原创占位，或明确标注 CC0 来源。禁止加入任何第三方游戏的角色、美术、音乐、音效。

| 文件 | 内容 | 来源 | 许可证 |
|---|---|---|---|
| `affine_demo` 内存图集 | 320 × 64，机器人头、躯干、臂、手、徽章 | 原创，由 `examples/sprites/src/affine_demo/art.rs` 运行时生成 | CC0 1.0 |
| `character_demo` 内存图集 | 320 × 64，机器人和两种手型 | 复用上行原创图集，`examples/sprites/src/character_demo/rig.rs` 用原创握拳图替换徽章 | CC0 1.0 |
| `fox/images/*.png` | 小狐狸六张分层透明图：躯干、前臂、张手、握拳、睁眼、闭眼，每逻辑像素 2 个图片像素 | 原创，由 `scripts/gen_fox.py` 生成，可逐字节复现 | CC0 1.0 |
| `fox/character.ron` | 小狐狸角色目录 1.0 清单：待机、挥手与点击预设（ADR-036） | 原创 | CC0 1.0 |
| `placeholder_8x8.png` | 8 × 8 品红 / 黑棋盘格 | 原创，由 `scripts/gen_demo_assets.py` 生成 | CC0 1.0 |
| `walker.png` | 128 × 192，4 帧 64 × 96 几何人形（方块 + 圆） | 原创，由 `scripts/gen_demo_assets.py` 生成 | CC0 1.0 |
| `walker.atlas.ron` | 行者图集元数据 | 原创 | CC0 1.0 |
| `walker_walk.anim.ron` | 行走动画片段 | 原创 | CC0 1.0 |
| `walker_bite.anim.ron` | 啃食动画片段（`bite_hit` 事件帧） | 原创 | CC0 1.0 |
| `blip.ogg` | 0.09 s 上扫正弦音效（发射） | 原创，由 `scripts/gen_demo_audio.py` 合成、oggenc 编码 | CC0 1.0 |
| `hit.ogg` | 0.15 s 噪声 + 低频冲击音效（命中） | 原创，由 `scripts/gen_demo_audio.py` 合成、oggenc 编码 | CC0 1.0 |
| `loop.ogg` | 10 s 可循环方波 / 三角波小曲（BGM） | 原创，由 `scripts/gen_demo_audio.py` 合成、oggenc 编码 | CC0 1.0 |
