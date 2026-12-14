//! 窗口纹理约束与提交诊断（UC-20、24、30～32，ADR-021）。
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use trellia_assets::{Assets, Handle, Image, ImageIssue, validate_image};
use trellia_core::World;

/// 根视口最近的真实报告与当前可提交的单边像素上限（UC-20、UC-32）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureLimits {
    /// None 表示尚未收到报告，不能把框架默认值当作硬件上限。
    pub reported_max_side: Option<usize>,
    /// 报告和 egui 当前有效值中的较小者。未知时沿用 egui 值。
    pub effective_max_side: usize,
}

/// 纹理问题发生的阶段（UC-32）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureStage {
    /// 进入字体布局前。
    Input,
    /// 首帧或重新选择整套素材时。
    Preflight,
    /// 每遍实际绘制命令准备时。
    Submission,
}

/// CPU 侧拒绝原因（UC-32）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureReason {
    /// 设备报告小于当前框架的字体图集最低要求。
    UnsupportedReport {
        /// 当前集成要求的最小值。
        minimum: usize,
    },
    /// World 没有图像表。
    MissingTable,
    /// 表中没有该句柄。
    MissingImage,
    /// 图像或尺寸不符合提交要求。
    Invalid(ImageIssue),
}

/// 带上下文的纹理问题。无文件路径的手工资源保留句柄（UC-30～32）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextureIssue {
    /// 产生问题的阶段。
    pub stage: TextureStage,
    /// 后端名称。
    pub backend: &'static str,
    /// 受影响的图片句柄。
    pub handle: Option<Handle<Image>>,
    /// 登记时的路径，或预检调用方补充的路径。
    pub path: Option<Box<str>>,
    /// 可获得的原图宽高。
    pub dimensions: Option<[u32; 2]>,
    /// 实际 RGBA 字节数。
    pub rgba_len: Option<usize>,
    /// 报告和提交限制。
    pub limits: TextureLimits,
    /// 具体拒绝原因。
    pub reason: TextureReason,
}

impl std::fmt::Display for TextureIssue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let stage = match self.stage {
            TextureStage::Input => "输入",
            TextureStage::Preflight => "预检",
            TextureStage::Submission => "提交",
        };
        write!(f, "{} 纹理{stage}失败，", self.backend)?;
        match self.reason {
            TextureReason::UnsupportedReport { minimum } => {
                write!(f, "字体图集要求单边至少 {minimum}")?
            }
            TextureReason::MissingTable => f.write_str("缺少图像表")?,
            TextureReason::MissingImage => f.write_str("无对应图像")?,
            TextureReason::Invalid(issue) => write!(f, "{issue}")?,
        }
        if let Some(path) = &self.path {
            write!(f, " {path}")?;
        }
        if let Some(h) = self.handle {
            write!(f, " {h:?}")?;
        }
        if let Some([w, h]) = self.dimensions {
            write!(f, " {w}×{h}")?;
        }
        if let Some(len) = self.rgba_len {
            write!(f, " RGBA={len} B")?;
        }
        match self.limits.reported_max_side {
            Some(n) => write!(f, " 设备报告={n}")?,
            None => write!(f, " 设备报告未知")?,
        }
        write!(f, " 当前上限={}", self.limits.effective_max_side)
    }
}
impl std::error::Error for TextureIssue {}

impl TextureLimits {
    /// 检查已登记图像，供必需项与候选组预检共用（UC-30～32）。
    ///
    /// # Errors
    /// 缺表、缺条目或图像无效时返回带句柄的预检错误。
    pub fn check(
        self,
        images: Option<&Assets<Image>>,
        handle: Handle<Image>,
    ) -> Result<&Image, TextureIssue> {
        let img = images.and_then(|table| table.get(handle));
        let reason = match img {
            Some(image) => match validate_image(image, Some(self.effective_max_side)) {
                Ok(()) => return Ok(image),
                Err(e) => TextureReason::Invalid(e),
            },
            None if images.is_none() => TextureReason::MissingTable,
            None => TextureReason::MissingImage,
        };
        Err(TextureIssue {
            stage: TextureStage::Preflight,
            backend: "Glow",
            handle: Some(handle),
            path: images
                .and_then(|t| t.path_by_handle(handle))
                .map(Into::into),
            dimensions: img.map(|i| [i.width, i.height]),
            rgba_len: img.map(|i| i.rgba.len()),
            limits: self,
            reason,
        })
    }
}

/// 可选呈现预检资源（UC-20、UC-32）。在插件构建时登记，早于 Startup。
/// 先在局部检查所有依赖，成功后一次发布。返回 Err 会终止本次窗口运行。
#[derive(Clone, Copy)]
pub struct TexturePreflight(pub fn(&mut World, TextureLimits) -> Result<(), TextureIssue>);

struct Reselect;

impl TexturePreflight {
    pub(super) fn pending(world: &World) -> bool {
        world.resources.contains::<Reselect>() && world.resources.contains::<Self>()
    }

    /// 请求在下一次游戏帧前重选呈现资源。重复请求会合并（UC-32）。
    pub fn request(world: &mut World) {
        world.resources.insert(Reselect);
    }
}

/// 最近一遍实际绘制仍然存在的问题（UC-24、UC-32）。不累积历史。
#[derive(Default)]
pub struct TextureDiagnostics {
    active: HashMap<Handle<Image>, TextureIssue>,
    draw: std::collections::HashSet<crate::paint::DrawError>,
}

impl TextureDiagnostics {
    /// 按图像查找当前问题（UC-32）。
    #[must_use]
    pub fn get(&self, handle: Handle<Image>) -> Option<&TextureIssue> {
        self.active.get(&handle)
    }

    /// 活跃诊断，只供呈现与调试（UC-32）。迭代顺序不保证稳定。
    pub fn iter(&self) -> impl Iterator<Item = &TextureIssue> {
        self.active.values()
    }

    pub(crate) fn update_draw(&mut self, errors: Vec<crate::paint::DrawError>) -> usize {
        if errors.is_empty() {
            self.draw.clear();
            return 0;
        }
        let errors: std::collections::HashSet<_> = errors.into_iter().collect();
        let mut count = 0;
        for (seq, image, reason) in errors.difference(&self.draw) {
            log::warn!("绘制命令 #{seq} {image:?} 无效，{reason}");
            count += 1;
        }
        self.draw = errors;
        count
    }

    pub(crate) fn update(&mut self, issues: HashMap<Handle<Image>, TextureIssue>) -> usize {
        let mut count = 0;
        for (handle, issue) in &issues {
            if self.active.get(handle) != Some(issue) {
                log::warn!("{issue}");
                count += 1;
            }
        }
        self.active = issues;
        count
    }
}

#[derive(Default)]
pub(crate) struct WindowTextures {
    reported: Option<usize>,
    previous: Option<TextureLimits>,
    pub fatal: Arc<OnceLock<TextureIssue>>,
}

impl WindowTextures {
    pub fn observe(&mut self, raw: &mut egui::RawInput) {
        if raw.viewport_id != egui::ViewportId::ROOT {
            return;
        }
        let Some(side) = raw.max_texture_side else {
            return;
        };
        // epaint 0.36.2 在进入 App::ui 前就会创建字体图集。
        const MIN: usize = 1024;
        if side < MIN {
            raw.max_texture_side = None;
            self.fatal.get_or_init(|| TextureIssue {
                backend: "Glow",
                stage: TextureStage::Input,
                handle: None,
                path: None,
                dimensions: None,
                rgba_len: None,
                limits: TextureLimits {
                    reported_max_side: Some(side),
                    effective_max_side: side,
                },
                reason: TextureReason::UnsupportedReport { minimum: MIN },
            });
        } else if self.fatal.get().is_none() {
            self.reported = Some(side);
        }
    }

    pub fn limits(&self, effective: usize) -> TextureLimits {
        TextureLimits {
            reported_max_side: self.reported,
            effective_max_side: self.reported.map_or(effective, |n| n.min(effective)),
        }
    }

    pub fn before_frame(&mut self, world: &mut World, limits: TextureLimits) {
        let requested = world.resources.remove::<Reselect>().is_some();
        if self.previous == Some(limits) && !requested {
            return;
        }
        if self.previous != Some(limits) {
            log::info!("Glow 纹理约束 {limits:?}");
            world.resources.insert(limits);
            self.previous = Some(limits);
        }
        if let Some(&TexturePreflight(check)) = world.resources.get::<TexturePreflight>()
            && let Err(mut issue) = check(world, limits)
        {
            issue.stage = TextureStage::Preflight;
            let _ = self.fatal.set(issue);
        }
    }
}
