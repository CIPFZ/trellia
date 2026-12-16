//! 工作台的只读目录和视图变换（UC-20、UC-30、UC-32、UC-40）。复用纯动画库与无窗口播放器，不启动窗口、设备或模拟。
#![forbid(unsafe_code)]
pub mod preview;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// 以画布中心为原点的逻辑点变换。DPI 只在绘制边界生效。对应 UC-20、UC-40。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    offset: [f32; 2],
    zoom: f32,
}

impl Default for View {
    fn default() -> Self {
        Self {
            offset: [0.; 2],
            zoom: 1.,
        }
    }
}

impl View {
    /// 每个本地单位占用的 UI 点数。对应 UC-20、UC-40。
    #[must_use]
    pub fn zoom(&self) -> f32 {
        self.zoom
    }
    /// 画布原点相对面板中心的偏移，单位为 UI 点。对应 UC-20、UC-40。
    #[must_use]
    pub fn offset(&self) -> [f32; 2] {
        self.offset
    }
    /// 从相对面板中心的 UI 点坐标反算本地位置。对应 UC-20、UC-40。
    #[must_use]
    pub fn local(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [
            (x - self.offset[0]) / self.zoom,
            (y - self.offset[1]) / self.zoom,
        ]
    }
    /// 按指针增量平移，忽略非法输入。对应 UC-20、UC-40。
    pub fn pan(&mut self, [dx, dy]: [f32; 2]) {
        self.set([self.offset[0] + dx, self.offset[1] + dy], self.zoom);
    }
    /// 缩放时固定指针下的本地位置。对应 UC-20、UC-40。
    pub fn zoom_at(&mut self, point: [f32; 2], factor: f32) {
        if factor.is_finite() && factor > 0. {
            let zoom = (self.zoom * factor).clamp(0.125, 8.);
            if zoom != self.zoom {
                let [x, y] = self.local(point);
                self.set([point[0] - x * zoom, point[1] - y * zoom], zoom);
            }
        }
    }
    fn set(&mut self, offset: [f32; 2], zoom: f32) {
        // 单精度超出 2^24 后无法分辨相邻整数点。
        if offset.iter().all(|v| v.abs() <= 16_777_216.) {
            *self = Self { offset, zoom };
        }
    }
}

/// 只读目录项，保留原始平台路径。对应 UC-30、UC-32。
#[derive(Debug)]
pub struct Entry {
    /// 以传入目录为前缀的路径。对应 UC-30、UC-32。
    pub path: PathBuf,
    /// 是否可继续浏览。对应 UC-30、UC-32。
    pub directory: bool,
    /// 普通文件的字节数，目录为零。对应 UC-30、UC-32。
    pub bytes: u64,
}

/// 单层枚举，目录排在文件之前，跳过符号链接和特殊文件。对应 UC-30、UC-32。
///
/// # Errors
/// 目录读取失败、元数据不可用或超过 8192 项时整体失败。
pub fn list(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    for (index, entry) in std::fs::read_dir(dir)?.enumerate() {
        if index >= 8192 {
            return Err(std::io::Error::other(
                "目录超过 8192 项，请选择较小的子目录",
            ));
        }
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() || kind.is_file() {
            entries.push(Entry {
                path: entry.path(),
                directory: kind.is_dir(),
                bytes: if kind.is_dir() {
                    0
                } else {
                    entry.metadata()?.len()
                },
            });
        }
    }
    entries.sort_unstable_by(|a, b| (!a.directory, &a.path).cmp(&(!b.directory, &b.path)));
    Ok(entries)
}
