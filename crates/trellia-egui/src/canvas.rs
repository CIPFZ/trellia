//! 局部逻辑点画布。复用游戏窗口的检查、提交和网格生成（UC-20、21、24、32）。
use crate::{
    TextureIssue, TextureLimits,
    paint::{self, Mapper, TextureCache},
    texture::WindowTextures,
};
use trellia_assets::{Assets, Handle, Image};
use trellia_core::Vec2;
use trellia_gfx::{DrawCmd, Viewport};

/// 宿主窗口独占的纹理约束（UC-20、32）。
#[derive(Default)]
pub struct CanvasDevice(WindowTextures);
impl CanvasDevice {
    /// 在 egui 消费原始输入之前调用（UC-20）。
    pub fn observe(&mut self, raw: &mut egui::RawInput) {
        self.0.observe(raw);
    }
    /// 当前约束，未报告时保留未知状态（UC-32）。
    /// # Errors
    /// 设备不能容纳字体时拒绝绘制。
    pub fn limits(&self, ctx: &egui::Context) -> Result<TextureLimits, CanvasError> {
        if let Some(e) = self.0.fatal.get() {
            return Err(CanvasError::Texture(Box::new(e.clone())));
        }
        Ok(self.0.limits(ctx.input(|i| i.max_texture_side)))
    }
}
/// 本遍未能完整提交的原因（UC-32）。
#[derive(Debug)]
pub enum CanvasError {
    /// 非法视图。
    View,
    /// 预检或提交失败。
    Texture(Box<TextureIssue>),
    /// 失败命令的序号和原因。
    Command(u32, &'static str),
}
/// 单个资源组的缓存。输出须顺序交付，最后一遍后释放（UC-21、31）。
#[derive(Default)]
pub struct Canvas(TextureCache);
impl Canvas {
    /// 当前项目纹理数及累计请求字节，设备实际驻留量须另测（UC-31）。
    #[must_use]
    pub fn resident(&self) -> (usize, u64) {
        (self.0.requested.len(), self.0.uploaded)
    }
    /// 全部通过预检后才请求纹理（UC-31、32）。
    /// # Errors
    /// 缺图、越限或图片结构损坏。
    pub fn prepare(
        &mut self,
        ctx: &egui::Context,
        limits: TextureLimits,
        (images, keys): (&Assets<Image>, &[Handle<Image>]),
    ) -> Result<(), CanvasError> {
        for &k in keys {
            limits
                .check(Some(images), k)
                .map_err(|e| CanvasError::Texture(Box::new(e)))?;
        }
        if let Some(err) = self
            .0
            .prepare_keys(ctx, keys.iter().copied(), Some(images), limits)
            .into_values()
            .next()
        {
            return Err(CanvasError::Texture(Box::new(err)));
        }
        Ok(())
    }
    /// 在调用方已裁剪的 Painter 中以 UI 点绘制，无二次居中（UC-20、21、24）。
    /// # Errors
    /// 视图、图片或绘制命令无效。
    pub fn paint(
        &mut self,
        p: &egui::Painter,
        limits: TextureLimits,
        origin: egui::Pos2,
        zoom: f32,
        (images, cmds): (&Assets<Image>, &[DrawCmd]),
    ) -> Result<(), CanvasError> {
        if !origin.is_finite() || !zoom.is_finite() || zoom <= 0. {
            return Err(CanvasError::View);
        }
        if let Some(err) = self
            .0
            .prepare(p.ctx(), cmds, Some(images), limits)
            .into_values()
            .next()
        {
            return Err(CanvasError::Texture(Box::new(err)));
        }
        let viewport = Viewport {
            scale: zoom,
            offset_px: Vec2::new(origin.x, origin.y),
            ..Viewport::new(Vec2::ONE)
        };
        if let Some((seq, _, why)) = paint::paint(
            p,
            cmds,
            Mapper {
                viewport,
                pixels_per_point: 1.,
            },
            &self.0,
        )
        .first()
        {
            return Err(CanvasError::Command(*seq, why));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_sheet_limit_shrinks_after_preparation() {
        let ctx = egui::Context::default();
        let mut group = Canvas::default();
        let mut images = Assets::default();
        let keys = [1_u32, 64].map(|width| {
            images.add(Image {
                width,
                height: 1,
                rgba: vec![255; width as usize * 4],
            })
        });
        let limits = |side| TextureLimits {
            reported_max_side: Some(side),
            effective_max_side: side,
        };
        assert!(group.prepare(&ctx, limits(32), (&images, &keys)).is_err());
        assert_eq!(group.resident(), (0, 0));
        group.prepare(&ctx, limits(64), (&images, &keys)).unwrap();
        assert_eq!(group.resident(), (2, 260));
        assert!(group.prepare(&ctx, limits(32), (&images, &keys)).is_err());
        group.prepare(&ctx, limits(64), (&images, &keys)).unwrap();
        assert_eq!(group.resident(), (2, 260));
        drop(group);
        let mut out = ctx.run_ui(Default::default(), |_| {});
        out.textures_delta.clear();
    }
}
