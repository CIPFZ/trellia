//! 后端无关的绘制命令列表（SPEC.md 6.3）。

use glam::Vec2;
use trellia_assets::{Handle, Image};
use trellia_core::{Entity, World};

use crate::{Color, Layer, Rect, TextAlign, picking::Entry};

/// 一条绘制命令。对应 UC-21、UC-24、UC-25。
#[derive(Clone, Debug)]
pub struct DrawCmd {
    /// 层，小者先绘制。
    pub layer: Layer,
    /// 同层内按此排序，小者先绘制（UC-21）；未指定的形状为 0（ADR-009）。
    pub sort_y: f32,
    /// 提交顺序，前两者相同时的排序键。
    pub seq: u32,
    /// 绘制内容。
    pub kind: DrawKind,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DrawOrder {
    layer: Layer,
    sort_y: f32,
    seq: u32,
}

impl DrawOrder {
    #[inline]
    fn compare(self, other: Self) -> std::cmp::Ordering {
        self.layer
            .cmp(&other.layer)
            .then(self.sort_y.total_cmp(&other.sort_y))
            .then(self.seq.cmp(&other.seq))
    }
}

impl DrawCmd {
    #[inline]
    pub(crate) fn order(&self) -> DrawOrder {
        DrawOrder {
            layer: self.layer,
            sort_y: self.sort_y,
            seq: self.seq,
        }
    }
}

/// 仿射图片在逻辑空间的完整两边和原点（UC-20、24，ADR-029）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AffineQuad {
    /// 源图左上角的目标位置。归一化锚点 (x,y) 对准 P 时取 P − xU − yV。
    pub origin: Vec2,
    /// 从左上到右上，含完整宽度。
    pub u: Vec2,
    /// 从左上到左下，含完整高度。可与 u 不垂直。
    pub v: Vec2,
}

impl AffineQuad {
    /// 按源图的左上、右上、左下、右下顺序返回逻辑顶点（UC-24）。
    #[must_use]
    pub fn corners(self) -> [Vec2; 4] {
        let Self { origin, u, v } = self;
        [origin, origin + u, origin + v, origin + u + v]
    }
}

/// 仿射命令内联的线性乘色，每分量 16 位，避免扩大普通精灵命令（UC-24）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AffineTint([u16; 4]);

impl From<Color> for AffineTint {
    fn from(c: Color) -> Self {
        // 保留一个非有限标记，不能让 NaN 静默变成黑色。
        Self([c.r, c.g, c.b, c.a].map(|x| {
            if x.is_finite() {
                (x.clamp(0., 1.) * 65534. + 0.5) as u16
            } else {
                u16::MAX
            }
        }))
    }
}

impl AffineTint {
    /// 还原线性乘色。原输入含非有限分量时返回 None（UC-24）。
    #[must_use]
    pub fn color(self) -> Option<Color> {
        if self.0.contains(&u16::MAX) {
            return None;
        }
        let [r, g, b, a] = self.0.map(|v| f32::from(v) / 65534.);
        Some(Color::rgba(r, g, b, a))
    }
}

/// 绘制内容。坐标均为逻辑坐标。对应 UC-24、UC-25、UC-27。
#[derive(Clone, Debug)]
pub enum DrawKind {
    /// 图像子矩形。
    Sprite {
        /// 图像。
        image: Handle<Image>,
        /// 图像中的像素矩形。
        src_px: Rect,
        /// 目标矩形。
        dst: Rect,
        /// 着色（乘法）。
        tint: Color,
        /// 水平翻转。
        flip_x: bool,
    },
    /// 仿射纹理四边形（UC-24）。镜像由边向量表达。
    Affine {
        /// 图像。
        image: Handle<Image>,
        /// 以图像像素为单位的源矩形。
        src_px: Rect,
        /// 逻辑目标四边形。
        quad: AffineQuad,
        /// 线性乘色。
        tint: AffineTint,
    },
    /// 矩形。
    Rect {
        /// 矩形。
        rect: Rect,
        /// 颜色。
        color: Color,
        /// 描边宽度；`None` 为实心。
        stroke: Option<f32>,
    },
    /// 圆。
    Circle {
        /// 圆心。
        center: Vec2,
        /// 半径。
        radius: f32,
        /// 颜色。
        color: Color,
        /// 描边宽度；`None` 为实心。
        stroke: Option<f32>,
    },
    /// 文字。
    Text {
        /// 锚点（含义由 `align` 决定，竖直方向为文字顶端）。
        pos: Vec2,
        /// 文本。
        text: String,
        /// 字号（逻辑像素）。
        size: f32,
        /// 颜色。
        color: Color,
        /// 水平对齐。
        align: TextAlign,
    },
}

/// 本帧绘制命令列表，作为资源存在 World 中（UC-21、UC-25、UC-27）。
///
/// `BeginRender` 时由 `GfxPlugin` 清空；后端读取 `sorted()`。
#[derive(Clone, Debug, Default)]
pub struct DrawList {
    cmds: Vec<DrawCmd>,
    pub(crate) picks: Vec<Entry>,
    next_seq: u32,
    small_frames: u8,
    small_pick_frames: u8,
}

/// [`DrawList::sprite`] 返回的链式修饰器（ADR-004）。对应 UC-24。
pub struct DrawCmdBuilder<'a> {
    cmd: &'a mut DrawCmd,
}

impl DrawCmdBuilder<'_> {
    /// 设置着色。
    #[inline]
    pub fn tint(&mut self, color: Color) -> &mut Self {
        if let DrawKind::Sprite { tint, .. } = &mut self.cmd.kind {
            *tint = color;
        }
        self
    }

    /// 设置水平翻转。
    #[inline]
    pub fn flip_x(&mut self, flip: bool) -> &mut Self {
        if let DrawKind::Sprite { flip_x, .. } = &mut self.cmd.kind {
            *flip_x = flip;
        }
        self
    }
}

fn clear_buffer<T>(items: &mut Vec<T>, small_frames: &mut u8) {
    let len = items.len();
    items.clear();
    // ADR-032：只在持续低占用后归还峰值，避免大小帧交替时反复扩容。
    const FLOOR: usize = 2048;
    let capacity = items.capacity();
    if capacity > FLOOR && len <= capacity / 4 {
        *small_frames += 1;
        if *small_frames == 64 {
            items.shrink_to(FLOOR.max(2 * len));
            *small_frames = 0;
        }
    } else {
        *small_frames = 0;
    }
}

impl DrawList {
    /// 清空全部命令并重置提交序号。
    pub fn clear(&mut self) {
        clear_buffer(&mut self.cmds, &mut self.small_frames);
        clear_buffer(&mut self.picks, &mut self.small_pick_frames);
        self.next_seq = 0;
    }

    #[inline]
    fn push(&mut self, layer: Layer, sort_y: f32, kind: DrawKind) -> &mut DrawCmd {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.cmds.push(DrawCmd {
            layer,
            sort_y,
            seq,
            kind,
        });
        let last = self.cmds.len() - 1;
        &mut self.cmds[last]
    }

    /// 提交精灵（默认白色着色、不翻转），返回修饰器。
    #[inline]
    pub fn sprite(
        &mut self,
        layer: Layer,
        sort_y: f32,
        image: Handle<Image>,
        src_px: Rect,
        dst: Rect,
    ) -> DrawCmdBuilder<'_> {
        let kind = DrawKind::Sprite {
            image,
            src_px,
            dst,
            tint: Color::WHITE,
            flip_x: false,
        };
        DrawCmdBuilder {
            cmd: self.push(layer, sort_y, kind),
        }
    }

    /// 提交仿射图片（UC-21、24）。按局部遮挡顺序连续提交同层同 sort_y 的部件。
    #[inline]
    pub fn affine(
        &mut self,
        layer: Layer,
        sort_y: f32,
        image: Handle<Image>,
        src_px: Rect,
        quad: AffineQuad,
        tint: Color,
    ) {
        self.push(
            layer,
            sort_y,
            DrawKind::Affine {
                image,
                src_px,
                quad,
                tint: tint.into(),
            },
        );
    }

    /// 提交实心矩形。
    pub fn rect(&mut self, layer: Layer, rect: Rect, color: Color) {
        self.push(
            layer,
            0.0,
            DrawKind::Rect {
                rect,
                color,
                stroke: None,
            },
        );
    }

    /// 提交矩形描边。
    pub fn rect_stroke(&mut self, layer: Layer, rect: Rect, color: Color, width: f32) {
        self.push(
            layer,
            0.0,
            DrawKind::Rect {
                rect,
                color,
                stroke: Some(width),
            },
        );
    }

    /// 提交实心圆。
    pub fn circle(&mut self, layer: Layer, center: Vec2, radius: f32, color: Color) {
        self.push(
            layer,
            0.0,
            DrawKind::Circle {
                center,
                radius,
                color,
                stroke: None,
            },
        );
    }

    /// 提交左对齐文字。
    pub fn text(
        &mut self,
        layer: Layer,
        pos: Vec2,
        text: impl Into<String>,
        size: f32,
        color: Color,
    ) {
        self.text_aligned(layer, pos, text, size, color, TextAlign::Left);
    }

    /// 提交指定对齐方式的文字。
    pub fn text_aligned(
        &mut self,
        layer: Layer,
        pos: Vec2,
        text: impl Into<String>,
        size: f32,
        color: Color,
        align: TextAlign,
    ) {
        self.push(
            layer,
            0.0,
            DrawKind::Text {
                pos,
                text: text.into(),
                size,
                color,
                align,
            },
        );
    }

    /// 提交带 `sort_y` 的实心矩形，与同层精灵按 y 交错遮挡（ADR-009）。
    pub fn rect_sorted(&mut self, layer: Layer, sort_y: f32, rect: Rect, color: Color) {
        self.push(
            layer,
            sort_y,
            DrawKind::Rect {
                rect,
                color,
                stroke: None,
            },
        );
    }

    /// 提交带 `sort_y` 的矩形描边（ADR-009）。
    pub fn rect_stroke_sorted(
        &mut self,
        layer: Layer,
        sort_y: f32,
        rect: Rect,
        color: Color,
        width: f32,
    ) {
        self.push(
            layer,
            sort_y,
            DrawKind::Rect {
                rect,
                color,
                stroke: Some(width),
            },
        );
    }

    /// 提交带 `sort_y` 的实心圆（ADR-009）。
    pub fn circle_sorted(
        &mut self,
        layer: Layer,
        sort_y: f32,
        center: Vec2,
        radius: f32,
        color: Color,
    ) {
        self.push(
            layer,
            sort_y,
            DrawKind::Circle {
                center,
                radius,
                color,
                stroke: None,
            },
        );
    }

    /// 提交带 `sort_y` 的居中文字（占位标签用，ADR-009）。
    pub fn text_sorted(
        &mut self,
        layer: Layer,
        sort_y: f32,
        pos: Vec2,
        text: impl Into<String>,
        size: f32,
        color: Color,
    ) {
        self.push(
            layer,
            sort_y,
            DrawKind::Text {
                pos,
                text: text.into(),
                size,
                color,
                align: TextAlign::Center,
            },
        );
    }

    pub(crate) fn record_pick(&mut self, entity: Entity) {
        if let Some(entry) = self.cmds.last().and_then(|cmd| Entry::new(entity, cmd)) {
            self.picks.push(entry);
        }
    }

    pub(crate) fn sort_picks(&mut self) {
        let compare = |a: &Entry, b: &Entry| a.order.compare(b.order);
        if self.cmds.len() <= u32::MAX as usize {
            self.picks.sort_unstable_by(compare);
        } else {
            self.picks.sort_by(compare);
        }
    }

    /// 按 `(layer, sort_y, seq)` 排序后返回，供后端消费。
    pub fn sorted(&mut self) -> &[DrawCmd] {
        let compare = |a: &DrawCmd, b: &DrawCmd| a.order().compare(b.order());
        // push 是唯一入口，序号不重复时完整键唯一，等深度仍严格按提交顺序。
        if self.cmds.len() <= u32::MAX as usize {
            self.cmds.sort_unstable_by(compare);
        } else {
            self.cmds.sort_by(compare);
        }
        &self.cmds
    }

    /// 命令数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.cmds.len()
    }

    /// 是否没有命令（ADR-004）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }
}

/// `BeginRender`：清空上一帧命令。
pub(crate) fn clear_draw_list(world: &mut World) {
    if let Some(list) = world.resources.get_mut::<DrawList>() {
        list.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trellia_assets::Assets;

    #[test]
    fn drawlist_sort_order() {
        let mut images = Assets::<Image>::default();
        let img = images.add(Image {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        });
        let r = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
        let mut list = DrawList::default();
        list.rect(Layer::OVERLAY, r, Color::BLACK); // seq 0
        list.sprite(Layer::WORLD, 300.0, img, r, r); // seq 1
        list.sprite(Layer::WORLD, 100.0, img, r, r) // seq 2
            .tint(Color::from_hex(0x00_00FF))
            .flip_x(true);
        list.rect(Layer::BACKGROUND, r, Color::WHITE); // seq 3
        list.sprite(Layer::WORLD, 100.0, img, r, r); // seq 4
        list.text(Layer::DEBUG, Vec2::ZERO, "t", 12.0, Color::WHITE); // seq 5
        assert_eq!(list.len(), 6);

        let order: Vec<u32> = list.sorted().iter().map(|c| c.seq).collect();
        assert_eq!(order, vec![3, 2, 4, 1, 0, 5]);
        let DrawKind::Sprite { flip_x, tint, .. } = &list.sorted()[1].kind else {
            panic!("应为精灵");
        };
        assert!(*flip_x && tint.b > 0.99);

        list.clear();
        assert!(list.is_empty());
        list.circle(Layer::FX, Vec2::ZERO, 1.0, Color::WHITE);
        assert_eq!(list.sorted()[0].seq, 0);
    }

    #[test]
    fn sorted_shapes_interleave_by_y() {
        let r = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
        let mut list = DrawList::default();
        list.rect_sorted(Layer::WORLD, 300.0, r, Color::WHITE); // seq 0：下方一行
        list.text_sorted(Layer::WORLD, 300.0, Vec2::ZERO, "a", 12.0, Color::WHITE); // seq 1
        list.rect_sorted(Layer::WORLD, 100.0, r, Color::WHITE); // seq 2：上方一行
        list.circle_sorted(Layer::WORLD, 100.0, Vec2::ZERO, 1.0, Color::WHITE); // seq 3
        list.rect_stroke_sorted(Layer::WORLD, 200.0, r, Color::WHITE, 1.0); // seq 4
        list.rect(Layer::WORLD, r, Color::WHITE); // seq 5：sort_y = 0
        let order: Vec<u32> = list.sorted().iter().map(|c| c.seq).collect();
        assert_eq!(order, vec![5, 2, 3, 4, 0, 1]);
        assert!((list.sorted()[5].sort_y - 300.0).abs() < 1e-6);
    }
}

#[cfg(test)]
mod affine_tests {
    use super::*;
    #[test]
    fn tint_preserves_endpoints_and_bounds_linear_error() {
        for c in [Color::BLACK, Color::WHITE, Color::TRANSPARENT] {
            assert_eq!(AffineTint::from(c).color(), Some(c));
        }
        for i in 0..=1000 {
            let a = i as f32 / 1000.;
            let c = AffineTint::from(Color::rgba(a, a, a, a)).color().unwrap();
            assert!((c.a - a).abs() < 7.8e-6);
        }
        assert!(
            AffineTint::from(Color::WHITE.with_alpha(f32::NAN))
                .color()
                .is_none()
        );
    }
}

#[cfg(test)]
mod p2_tests {
    use super::*;
    use trellia_assets::Assets;

    #[test]
    fn full_commands_match_stable_reference_before_and_after_append() {
        let mut images = Assets::default();
        let keys = [0, 1].map(|c| {
            images.add(Image {
                width: 1,
                height: 1,
                rgba: vec![c; 4],
            })
        });
        let r = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
        let mut list = DrawList::default();
        for n in [0, 1, 65, 1000, 2000] {
            for case in 0..6 {
                list.clear();
                let mut seed = 42u32;
                for i in 0..n {
                    seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                    let y = match case {
                        0 => i as f32,
                        1 => (n - i) as f32,
                        2 => seed as f32,
                        3 => 0.,
                        4 => [
                            -0.,
                            0.,
                            f32::NEG_INFINITY,
                            f32::INFINITY,
                            f32::NAN,
                            -f32::NAN,
                        ][i % 6],
                        _ => ((i / 20 * 17) % 31) as f32,
                    };
                    let layer = if case == 2 {
                        Layer((seed % 4) as i16)
                    } else {
                        Layer::WORLD
                    };
                    let k = keys[i % 2];
                    let p = Vec2::splat(i as f32);
                    match i % 20 {
                        0 => list.text_sorted(layer, y, p, i.to_string(), 14., Color::WHITE),
                        1 => list.circle_sorted(layer, y, p, 3., Color::BLACK),
                        2 => list.rect_sorted(layer, y, r, Color::WHITE),
                        3..=10 => list.affine(
                            layer,
                            y,
                            k,
                            r,
                            AffineQuad {
                                origin: p,
                                u: Vec2::X,
                                v: Vec2::Y,
                            },
                            Color::WHITE,
                        ),
                        _ => {
                            list.sprite(layer, y, k, r, r)
                                .flip_x(true)
                                .tint(Color::BLACK);
                        }
                    }
                }
                let mut expected = list.cmds.clone();
                for append in [false, true] {
                    if append {
                        list.rect_sorted(Layer::BACKGROUND, -0., r, Color::BLACK);
                        assert_eq!(list.cmds[n].seq, n as u32);
                        expected.push(list.cmds[n].clone());
                    }
                    expected.sort_by(|a, b| {
                        a.layer
                            .cmp(&b.layer)
                            .then_with(|| a.sort_y.total_cmp(&b.sort_y))
                            .then_with(|| a.seq.cmp(&b.seq))
                    });
                    for actual in [
                        list.sorted().to_vec(),
                        list.clone().sorted().to_vec(),
                        list.sorted().to_vec(),
                    ] {
                        assert_eq!(actual.len(), expected.len());
                        for (a, b) in actual.iter().zip(&expected) {
                            assert_eq!(
                                (a.layer, a.sort_y.to_bits(), a.seq),
                                (b.layer, b.sort_y.to_bits(), b.seq)
                            );
                            assert_eq!(format!("{:?}", a.kind), format!("{:?}", b.kind));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn pick_capacity_tracks_its_own_usage_while_draws_stay_busy() {
        let mut list = DrawList::default();
        let mut world = World::default();
        let entity = world.spawn(());
        let image = Assets::default().add(Image {
            width: 1,
            height: 1,
            rgba: vec![0; 4],
        });
        let rect = Rect::from_min_size(Vec2::ZERO, Vec2::ONE);
        for _ in 0..4096 {
            list.sprite(Layer::WORLD, 0., image, rect, rect);
            list.record_pick(entity);
        }
        list.clear();
        for _ in 0..64 {
            assert!(list.picks.capacity() >= 4096);
            for _ in 0..4096 {
                list.circle(Layer::WORLD, Vec2::ZERO, 1., Color::WHITE);
            }
            list.clear();
        }
        assert_eq!(list.picks.capacity(), 2048);
        assert!(list.cmds.capacity() >= 4096);
    }

    #[test]
    fn brief_dips_keep_capacity_but_sustained_small_frames_return_it() {
        let mut list = DrawList::default();
        for n in [32768, 65, 32768] {
            for _ in 0..n {
                list.circle(Layer::WORLD, Vec2::ZERO, 2., Color::WHITE);
            }
            list.clear();
            assert!(list.cmds.capacity() >= 32768);
        }
        for _ in 0..128 {
            for _ in 0..65 {
                list.circle(Layer::WORLD, Vec2::ZERO, 2., Color::WHITE);
            }
            list.clear();
        }
        assert_eq!(list.cmds.capacity(), 2048);
    }
}
