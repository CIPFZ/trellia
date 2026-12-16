//! G3.5～G3.6 独立角色播放器（ADR-036）。检查、回放与窗口共享同一加载器和纯求值库。
#![forbid(unsafe_code)]

#[cfg(feature = "draw")]
pub mod draw;
pub mod format;
pub mod load;
pub mod output;
pub mod replay;
#[cfg(feature = "window")]
pub mod window;

pub use load::{Budget, LoadError, MANIFEST, Package, Picture, Stage, Usage, inspect, open};
pub use replay::{Action, INSTANCE, Samples, Script, replay};

/// 多个角色共用同一根深度、按提交顺序绘制时，从最上层的角色反向拾取（A10）。
/// 返回角色下标与该角色的部件下标。UI 归属由引擎在此之前过滤（ADR-012）。
#[must_use]
pub fn pick(
    poses: &[&trellia_animation::Pose],
    p: trellia_animation::Vec2,
) -> Option<(usize, usize)> {
    poses
        .iter()
        .enumerate()
        .rev()
        .find_map(|(i, pose)| pose.hit(p).map(|(k, _)| (i, k)))
}
