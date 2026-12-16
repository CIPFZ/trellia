//! 播放器与工具共用的绑定与 G1 命令（UC-20、21、24、31）。不初始化窗口或设备。
use crate::Picture;
use std::collections::BTreeMap;
use trellia_animation::{Pose, Vec2};
use trellia_assets::{Assets, Handle, Image};
use trellia_gfx::{AffineQuad, Color, DrawCmd, DrawList, Layer, Rect};
type Bindings = BTreeMap<u32, (Handle<Image>, Rect)>;

pub(crate) fn bind(
    pictures: Vec<Picture>,
    attachments: &BTreeMap<u32, usize>,
) -> (Assets<Image>, Bindings) {
    let mut images = Assets::default();
    let handles: Vec<_> = pictures
        .into_iter()
        .map(|p| {
            let src = Rect::from_min_size(
                Vec2::ZERO,
                Vec2::new(p.image.width as f32, p.image.height as f32),
            );
            (images.add(p.image), src)
        })
        .collect();
    let sprites = attachments.iter().map(|(&a, &i)| (a, handles[i])).collect();

    (images, sprites)
}

pub(crate) fn append(list: &mut DrawList, sprites: &Bindings, pose: &Pose, depth: f32) {
    for p in pose.parts() {
        let Some(&(image, src)) = sprites.get(&p.attachment) else {
            continue;
        };
        let quad = AffineQuad {
            origin: p.origin,
            u: p.u,
            v: p.v,
        };
        list.affine(
            Layer::WORLD,
            depth,
            image,
            src,
            quad,
            Color::WHITE.with_alpha(p.opacity),
        );
    }
}

/// 单角色绘制组，独占像素与命令缓冲（UC-21、31）。
pub struct Drawing {
    images: Assets<Image>,
    sprites: Bindings,
    required: Vec<Handle<Image>>,
    list: DrawList,
}
impl Drawing {
    /// 消费已校验的图片，含初始隐藏附件（UC-30、31）。
    #[must_use]
    pub fn new(pictures: Vec<Picture>, attachments: &BTreeMap<u32, usize>) -> Self {
        let (images, sprites) = bind(pictures, attachments);
        let required = sprites.values().map(|v| v.0).collect();
        Self {
            images,
            sprites,
            required,
            list: DrawList::default(),
        }
    }
    /// 返回只读图片和必需句柄，供整组预检（UC-31、32）。
    #[must_use]
    pub fn resources(&self) -> (&Assets<Image>, &[Handle<Image>]) {
        (&self.images, &self.required)
    }
    /// 根深度一致，按最终层序绘制（UC-21、24）。
    pub fn frame(&mut self, pose: &Pose) -> (&Assets<Image>, &[DrawCmd]) {
        self.list.clear();
        append(&mut self.list, &self.sprites, pose, 0.);
        (&self.images, self.list.sorted())
    }
}
