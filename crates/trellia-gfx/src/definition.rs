//! 只读定义与严格加载共用解析。定义不持有可绘资源（ADR-023）。
use crate::{AnimationClip, AnimationFrame, AtlasFrame, Rect};
use serde::Deserialize;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use trellia_assets::{AssetError, AssetServer};
use trellia_core::Vec2;

fn default_anchor() -> (f32, f32) {
    (0.5, 1.0)
}

#[derive(Deserialize)]
#[serde(rename = "Atlas")]
pub(crate) struct AtlasDef {
    pub image: String,
    frames: Vec<AtlasFrameDef>,
}

#[derive(Deserialize)]
struct AtlasFrameDef {
    name: String,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    #[serde(default = "default_anchor")]
    anchor: (f32, f32),
}

#[derive(Deserialize)]
#[serde(rename = "AnimationClip")]
pub(crate) struct AnimationClipDef {
    name: String,
    looping: bool,
    frames: Vec<AnimationFrameDef>,
}

#[derive(Deserialize)]
struct AnimationFrameDef {
    frame: String,
    ticks: u32,
    #[serde(default)]
    event: Option<String>,
}

#[derive(Debug, PartialEq)]
pub(crate) struct ParsedAtlas {
    pub image: String,
    pub frames: Vec<AtlasFrame>,
    pub by_name: HashMap<String, usize>,
    // 严格入口已逐帧检查真实尺寸，只有只读布局需要保留整数副本。
    rects: Vec<[u32; 4]>,
}

fn bounds(
    name: &str,
    [x, y, w, h]: [u32; 4],
    image: &str,
    (width, height): (u32, u32),
) -> Result<(), String> {
    if u64::from(x) + u64::from(w) > u64::from(width)
        || u64::from(y) + u64::from(h) > u64::from(height)
    {
        return Err(format!(
            "帧 {name} 的矩形 ({x}, {y}, {w}, {h}) 超出图像 {image} 范围 {width} × {height}"
        ));
    }
    Ok(())
}

impl AtlasDef {
    pub(crate) fn resolve(
        self,
        server: &AssetServer,
        rel: &str,
        size: Option<(u32, u32)>,
    ) -> Result<ParsedAtlas, AssetError> {
        let invalid = |reason| AssetError::Validation {
            path: server.root().join(rel),
            reason,
        };
        if self.frames.is_empty() {
            return Err(invalid("帧列表为空".into()));
        }
        let mut frames = Vec::with_capacity(self.frames.len());
        let mut by_name = HashMap::new();
        let mut rects = Vec::with_capacity(if size.is_none() { self.frames.len() } else { 0 });
        for f in self.frames {
            if f.w == 0 || f.h == 0 {
                return Err(invalid(format!("帧 {} 尺寸为 0", f.name)));
            }
            let rect = [f.x, f.y, f.w, f.h];
            if let Some(size) = size {
                bounds(&f.name, rect, &self.image, size).map_err(invalid)?;
            } else {
                rects.push(rect);
            }
            if by_name.insert(f.name.clone(), frames.len()).is_some() {
                return Err(invalid(format!("帧名重复: {}", f.name)));
            }
            frames.push(AtlasFrame {
                name: f.name,
                src_px: Rect::from_min_size(
                    Vec2::new(f.x as f32, f.y as f32),
                    Vec2::new(f.w as f32, f.h as f32),
                ),
                anchor: Vec2::from(f.anchor),
            });
        }
        Ok(ParsedAtlas {
            image: self.image,
            frames,
            by_name,
            rects,
        })
    }
}

#[derive(Debug, PartialEq)]
struct LayoutData {
    root: PathBuf,
    path: String,
    atlas: ParsedAtlas,
}

/// 调用方持有的不可变图集定义（UC-22、30～32）。
/// 克隆共享同一份布局。相等比较包括资产根、原始键、图像引用和有序布局。
#[derive(Clone, Debug)]
pub struct AtlasLayout(Arc<LayoutData>);

impl PartialEq for AtlasLayout {
    fn eq(&self, other: &Self) -> bool {
        // 同一清单内的每个片段都共享布局，无需逐个重扫整表。
        Arc::ptr_eq(&self.0, &other.0) || self.0 == other.0
    }
}

impl AtlasLayout {
    /// 读取时的资产根（UC-30）。
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.0.root
    }
    /// 图集原始相对路径（UC-31）。
    #[must_use]
    pub fn path(&self) -> &str {
        &self.0.path
    }
    /// 定义引用的图像路径，尚未验证文件（UC-30）。
    #[must_use]
    pub fn image_path(&self) -> &str {
        &self.0.atlas.image
    }
    /// 按声明顺序借用帧和锚点（UC-22）。
    #[must_use]
    pub fn frames(&self) -> &[AtlasFrame] {
        &self.0.atlas.frames
    }
    /// 帧名在本布局内的下标（UC-22）。
    #[must_use]
    pub fn frame(&self, name: &str) -> Option<usize> {
        self.0.atlas.by_name.get(name).copied()
    }
    /// 原始像素矩形 [x, y, 宽, 高]，无浮点转换（UC-22、32）。
    #[must_use]
    pub fn frame_rect(&self, index: usize) -> Option<[u32; 4]> {
        self.0.atlas.rects.get(index).copied()
    }

    /// 用已知图像尺寸逐帧检查，包括共享图像（UC-32）。不验证像素或设备上限。
    ///
    /// # Errors
    /// 尺寸为零或矩形越界时返回带图集路径和首个越界帧的校验错误。
    pub fn validate_bounds(&self, width: u32, height: u32) -> Result<(), AssetError> {
        // 布局非空且每帧宽高非零，因此任一零边一定会在第一帧被拒绝。
        for (frame, &rect) in self.frames().iter().zip(&self.0.atlas.rects) {
            bounds(&frame.name, rect, self.image_path(), (width, height)).map_err(|reason| {
                AssetError::Validation {
                    path: self.root().join(self.path()),
                    reason,
                }
            })?;
        }
        Ok(())
    }
}

/// 只读图集 RON，不访问引用的 PNG，也不登记资产（UC-22、30～32）。
///
/// # Errors
/// 返回读取、解析或定义错误。尺寸检查由 [AtlasLayout::validate_bounds] 单独完成。
pub fn read_atlas_layout(server: &AssetServer, rel: &str) -> Result<AtlasLayout, AssetError> {
    let def: AtlasDef = server.load_ron(rel)?;
    let atlas = def.resolve(server, rel, None)?;
    Ok(AtlasLayout(Arc::new(LayoutData {
        root: server.root().to_owned(),
        path: rel.into(),
        atlas,
    })))
}

impl AnimationClipDef {
    pub(crate) fn resolve(
        self,
        server: &AssetServer,
        rel: &str,
        index: impl Fn(&str) -> Option<usize>,
    ) -> Result<AnimationClip, AssetError> {
        let invalid = |reason| AssetError::Validation {
            path: server.root().join(rel),
            reason,
        };
        if self.frames.is_empty() {
            return Err(invalid("帧列表为空".into()));
        }
        let mut frames = Vec::with_capacity(self.frames.len());
        for f in self.frames {
            if f.ticks == 0 {
                return Err(invalid(format!("帧 {} 的 ticks 必须 ≥ 1", f.frame)));
            }
            let atlas_frame =
                index(&f.frame).ok_or_else(|| invalid(format!("图集中不存在帧 {}", f.frame)))?;
            frames.push(AnimationFrame {
                atlas_frame,
                duration_ticks: f.ticks,
                event: f.event,
            });
        }
        Ok(AnimationClip {
            atlas: None,
            name: self.name,
            frames,
            looping: self.looping,
        })
    }
}

/// 与指定布局共享所有权的只读时序（UC-22、23、31）。不登记句柄或驱动播放。
#[derive(Clone, Debug, PartialEq)]
pub struct ClipTiming {
    path: String,
    layout: AtlasLayout,
    clip: AnimationClip,
}

impl ClipTiming {
    /// 片段原始相对路径（UC-31）。
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }
    /// 解析帧名时使用的不可变布局（UC-22、31）。
    #[must_use]
    pub fn layout(&self) -> &AtlasLayout {
        &self.layout
    }
    /// 片段名（UC-22）。
    #[must_use]
    pub fn name(&self) -> &str {
        &self.clip.name
    }
    /// 是否循环（UC-22）。
    #[must_use]
    pub fn looping(&self) -> bool {
        self.clip.looping
    }
    /// 按片段位置借用帧、时长和进入事件（UC-22、23）。
    #[must_use]
    pub fn frames(&self) -> &[AnimationFrame] {
        &self.clip.frames
    }
    /// 一个周期的总时长，逐帧按 u64 累加（UC-22、23）。
    #[must_use]
    pub fn duration_ticks(&self) -> u64 {
        self.frames()
            .iter()
            .map(|f| u64::from(f.duration_ticks))
            .sum()
    }
}

/// 只读动画 RON 并绑定给定布局（UC-22、23、30～32）。清单复用时由调用方核对布局身份。
///
/// # Errors
/// 资产根不符、读取或解析失败、片段为空、时长为零或缺少帧名时返回错误。
pub fn read_clip_timing(
    server: &AssetServer,
    layout: &AtlasLayout,
    rel: &str,
) -> Result<ClipTiming, AssetError> {
    if server.root() != layout.root() {
        return Err(AssetError::Validation {
            path: server.root().join(rel),
            reason: format!(
                "图集 {} 的资产根 {} 与片段不一致",
                layout.path(),
                layout.root().display()
            ),
        });
    }
    let def: AnimationClipDef = server.load_ron(rel)?;
    let clip = def.resolve(server, rel, |name| layout.frame(name))?;
    Ok(ClipTiming {
        path: rel.into(),
        layout: layout.clone(),
        clip,
    })
}
