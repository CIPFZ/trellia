//! 只读检查与选区（UC-20～24、30～32）。无窗口和设备状态。
use character_player::{
    Package,
    format::{ClipEntry, Manifest},
};
use std::sync::Arc;
use trellia_animation::{Ack, Cue, Event, MAX_NOTICES, Op, Performer, Player, Status};
mod live;
use live::Live;
use trellia_animation::{Affine2, Character, Error, Pose, Vec2};

/// 当前角色的只读检查实例，替换时连同索引一起丢弃（UC-22）。
pub struct Preview {
    character: Arc<Character>,
    index: Manifest,
    clip: usize,
    position: u32,
    mirror: bool,
    pose: Pose,
    stage: Pose,
    player: Option<Player>,
    live: Option<Live>,
    playing: bool,
    restart: bool,
    last: Option<Event>,
}
impl Preview {
    /// 从同次读取的定义和索引进入默认片段（UC-22）。
    /// # Errors
    /// 首帧无法求值或缺少片段。
    pub fn new(package: &Package, index: Manifest) -> Result<Self, Error> {
        let character = package.character.clone();
        let clip = index
            .clips
            .iter()
            .position(|c| c.id == character.default_clip())
            .ok_or_else(|| Error::Invalid("缺少默认片段".into()))?;
        let mut this = Self {
            character,
            index,
            clip,
            position: 0,
            mirror: false,
            pose: Pose::inspected(),
            stage: Pose::inspected(),
            playing: false,
            live: None,
            player: None,
            restart: true,
            last: None,
        };
        this.sample(clip, 0, false)?;
        this.restart = true;
        Ok(this)
    }
    /// 只读作者数据（UC-30）。
    #[must_use]
    pub fn index(&self) -> &Manifest {
        &self.index
    }
    /// 选中的片段（UC-22）。
    #[must_use]
    pub fn clip(&self) -> &ClipEntry {
        &self.index.clips[self.clip]
    }
    /// 已显示的片段时刻（UC-22）。
    #[must_use]
    pub fn position(&self) -> u32 {
        self.position
    }
    /// 最后成功提交的姿态（UC-21）。
    #[must_use]
    pub fn pose(&self) -> &Pose {
        if let Some(l) = &self.live {
            return l.display().pose();
        }
        self.player.as_ref().map_or(&self.pose, Player::pose)
    }
    /// 是否水平镜像（UC-24）。
    #[must_use]
    pub fn mirrored(&self) -> bool {
        self.mirror
    }
    /// 静默选片、定位或镜像。允许循环末键（UC-22、24）。
    /// # Errors
    /// 失败保留原画面和位置。
    pub fn sample(&mut self, clip: usize, at: u32, mirror: bool) -> Result<(), Error> {
        let id = self
            .index
            .clips
            .get(clip)
            .ok_or_else(|| Error::Invalid("片段越界".into()))?
            .id;
        self.character
            .sample_clip(id, at, placement(mirror), &mut self.stage)?;
        std::mem::swap(&mut self.pose, &mut self.stage);
        self.live = None;
        self.playing = false;
        self.player = None;
        self.last = None;
        self.restart = clip != self.clip && at == 0;
        self.clip = clip;
        self.position = at;
        self.mirror = mirror;
        Ok(())
    }
}
fn placement(mirror: bool) -> Affine2 {
    Affine2::from_scale(Vec2::new(if mirror { -1. } else { 1. }, 1.))
}

#[cfg(test)]
mod tests;
