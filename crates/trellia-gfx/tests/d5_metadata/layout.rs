//! 只供 D5 对照。读取相同 RON，无图像句柄，不发布可绘资产。
use serde::Deserialize;
use std::{collections::HashMap, io::Read, path::Path};
use trellia_core::Vec2;
use trellia_gfx::{AnimationFrame, AtlasFrame, Rect};

#[derive(Deserialize)]
#[serde(rename = "Atlas")]
pub struct Sheet {
    pub image: String,
    frames: Vec<Frame>,
}
#[derive(Deserialize)]
struct Frame {
    name: String,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    #[serde(default = "bottom")]
    anchor: (f32, f32),
}
fn bottom() -> (f32, f32) {
    (0.5, 1.)
}

#[derive(Deserialize)]
#[serde(rename = "AnimationClip")]
pub struct Sequence {
    pub name: String,
    pub looping: bool,
    frames: Vec<Step>,
}
#[derive(Deserialize)]
struct Step {
    frame: String,
    ticks: u32,
    #[serde(default)]
    event: Option<String>,
}

pub struct Layout {
    pub image: String,
    pub frames: Vec<AtlasFrame>,
    pub names: HashMap<String, usize>,
    extent: [u64; 2],
}

impl Sheet {
    pub fn layout(self) -> Result<Layout, &'static str> {
        if self.frames.is_empty() {
            return Err("empty atlas");
        }
        let mut frames = Vec::with_capacity(self.frames.len());
        let mut names = HashMap::new();
        let mut extent = [0; 2];
        for f in self.frames {
            if f.w == 0 || f.h == 0 {
                return Err("zero frame");
            }
            if names.insert(f.name.clone(), frames.len()).is_some() {
                return Err("duplicate");
            }
            extent[0] = extent[0].max(u64::from(f.x) + u64::from(f.w));
            extent[1] = extent[1].max(u64::from(f.y) + u64::from(f.h));
            frames.push(AtlasFrame {
                name: f.name,
                src_px: Rect::from_min_size(
                    Vec2::new(f.x as f32, f.y as f32),
                    Vec2::new(f.w as f32, f.h as f32),
                ),
                anchor: Vec2::from(f.anchor),
            });
        }
        Ok(Layout {
            image: self.image,
            frames,
            names,
            extent,
        })
    }
}

impl Layout {
    pub fn fits(&self, [w, h]: [u32; 2]) -> bool {
        self.extent[0] <= u64::from(w) && self.extent[1] <= u64::from(h)
    }
    pub fn resolve(&self, clip: Sequence) -> Result<Vec<AnimationFrame>, &'static str> {
        if clip.frames.is_empty() {
            return Err("empty clip");
        }
        clip.frames
            .into_iter()
            .map(|s| {
                if s.ticks == 0 {
                    return Err("zero ticks");
                }
                Ok(AnimationFrame {
                    atlas_frame: *self.names.get(&s.frame).ok_or("missing frame")?,
                    duration_ticks: s.ticks,
                    event: s.event,
                })
            })
            .collect()
    }
}

// 只测最小前缀读取。既不检查 CRC，也不声称 IDAT 可解码。
pub fn prefix(path: &Path) -> std::io::Result<[u32; 2]> {
    let mut bytes = [0; 24];
    std::fs::File::open(path)?.read_exact(&mut bytes)?;
    if &bytes[..16] != b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR" {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let dims = [
        u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
        u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
    ];
    trellia_assets::checked_rgba8_len(dims[0], dims[1], None).map_err(std::io::Error::other)?;
    Ok(dims)
}
