//! 按清单原始路径去重与绑定（UC-30～32、51、53、60）。
use super::*;

/// 场景首帧所需的可信本地相对路径。请求时复制，空字段可用 Default（UC-30、60）。
#[derive(Clone, Copy, Debug, Default)]
pub struct SceneAssets<'a> {
    /// 独立 PNG（UC-30）。
    pub images: &'a [&'a str],
    /// 图集 RON，自动包含关联 PNG（UC-30）。
    pub atlases: &'a [&'a str],
    /// 每项为 (片段 RON, 图集 RON)。图集无需重复声明。同一片段仅能绑定一张图集（UC-22、31）。
    pub clips: &'a [(&'a str, &'a str)],
    /// OGG 或 WAV 文件，不在准备期解码或播放（UC-51、53）。
    pub audio: &'a [&'a str],
}

/// 仅在成功提交时交给目标构造函数。按原始相对键查询，句柄仅适用于本次配套表（UC-31、60）。
pub struct ReadyAssets {
    pub(super) images: HashMap<String, Handle<Image>>,
    pub(super) atlases: HashMap<String, Handle<Atlas>>,
    pub(super) clips: HashMap<String, Handle<AnimationClip>>,
    pub(super) audio: HashMap<String, Handle<AudioClip>>,
}

impl ReadyAssets {
    pub(super) fn new() -> Self {
        Self {
            images: HashMap::new(),
            atlases: HashMap::new(),
            clips: HashMap::new(),
            audio: HashMap::new(),
        }
    }

    /// 查询图片，含图集依赖（UC-31）。
    #[must_use]
    pub fn image(&self, path: &str) -> Option<Handle<Image>> {
        self.images.get(path).copied()
    }

    /// 查询图集，含片段依赖（UC-31）。
    #[must_use]
    pub fn atlas(&self, path: &str) -> Option<Handle<Atlas>> {
        self.atlases.get(path).copied()
    }

    /// 查询已绑定的动画片段（UC-22、31）。
    #[must_use]
    pub fn clip(&self, path: &str) -> Option<Handle<AnimationClip>> {
        self.clips.get(path).copied()
    }

    /// 查询原始音频字节句柄（UC-31、51）。
    #[must_use]
    pub fn audio(&self, path: &str) -> Option<Handle<AudioClip>> {
        self.audio.get(path).copied()
    }
}

#[derive(Default)]
pub(super) struct Files {
    pub(super) images: Vec<String>,
    pub(super) atlases: Vec<String>,
    pub(super) explicit: usize,
    pub(super) clips: Vec<(String, usize)>,
    pub(super) audio: Vec<String>,
    conflict: Option<String>,
}

fn unique(paths: &[&str]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    paths
        .iter()
        .copied()
        .filter(|p| seen.insert(*p))
        .map(str::to_owned)
        .collect()
}

impl From<SceneAssets<'_>> for Files {
    fn from(group: SceneAssets<'_>) -> Self {
        let atlases = unique(group.atlases);
        let mut files = Self {
            images: unique(group.images),
            explicit: atlases.len(),
            atlases,
            audio: unique(group.audio),
            ..Default::default()
        };
        let mut bindings = HashMap::new();
        for &(path, atlas) in group.clips {
            if let Some(previous) = bindings.insert(path, atlas) {
                if atlas != previous {
                    files.conflict.get_or_insert_with(|| path.to_owned());
                }
                continue;
            }
            let index = files
                .atlases
                .iter()
                .position(|key| key == atlas)
                .unwrap_or_else(|| {
                    files.atlases.push(atlas.to_owned());
                    files.atlases.len() - 1
                });
            files.clips.push((path.to_owned(), index));
        }
        files
    }
}

impl SceneTransition {
    pub(super) fn validate_paths(&self) -> Result<(), AssetError> {
        if let Some(path) = &self.files.conflict {
            return Err(self.invalid(path, "同一动画片段不能绑定多个图集"));
        }
        for path in self
            .files
            .atlases
            .iter()
            .chain(self.files.clips.iter().map(|(path, _)| path))
            .chain(&self.files.audio)
        {
            if path.is_empty()
                || path.starts_with(['/', '\\'])
                || path.contains([':', '\0'])
                || path.split(['/', '\\']).any(|part| part == "..")
            {
                return Err(self.invalid(path, "须使用资产根下的相对路径"));
            }
        }
        Ok(())
    }

    pub(super) fn bind_clips(
        &mut self,
        w: &mut World,
        ready: &mut ReadyAssets,
        bind: bool,
    ) -> Result<(), AssetError> {
        if self.timings.is_empty() {
            return Ok(());
        }
        let clips = w
            .resources
            .get_mut::<Assets<AnimationClip>>()
            .ok_or_else(|| self.invalid("", "缺少动画片段表"))?;
        for timing in &self.timings {
            let path = timing.path();
            let atlas = ready
                .atlas(timing.layout().path())
                .ok_or_else(|| self.invalid(path, "片段依赖的图集未登记"))?;
            if bind && clips.handle_by_path(path).is_none() {
                clips.add_with_path(
                    path,
                    AnimationClip {
                        atlas: Some(atlas),
                        name: timing.name().to_owned(),
                        looping: timing.looping(),
                        frames: timing.frames().to_vec(),
                    },
                );
            }
            let missing = || self.invalid(path, "动画片段绑定丢失");
            let handle = clips.handle_by_path(path).ok_or_else(missing)?;
            let clip = clips.get(handle).ok_or_else(missing)?;
            if clip.atlas != Some(atlas)
                || clip.name != timing.name()
                || clip.looping != timing.looping()
                || clip.frames != timing.frames()
            {
                return Err(self.invalid(
                    path,
                    format!(
                        "已登记片段与图集 {} 的绑定或时序不符",
                        timing.layout().path()
                    ),
                ));
            }
            ready.clips.insert(path.to_owned(), handle);
            if bind {
                self.done += 1;
            }
        }
        Ok(())
    }

    pub(super) fn accept_audio(
        &mut self,
        w: &mut World,
        data: AudioClip,
    ) -> Result<(), AssetError> {
        let key = &self.files.audio[self.sounds.len()];
        let table = w
            .resources
            .get_mut::<Assets<AudioClip>>()
            .ok_or_else(|| self.invalid(key, "缺少音频表"))?;
        table.add_with_path(key, data.clone());
        self.check_sound(w, key, &data)?;
        self.sounds.push(data);
        self.done += 1;
        Ok(())
    }

    pub(super) fn check_sound(
        &self,
        w: &World,
        key: &str,
        expected: &AudioClip,
    ) -> Result<Handle<AudioClip>, AssetError> {
        let missing = || self.invalid(key, "音频登记丢失");
        let table = w.resources.get::<Assets<AudioClip>>().ok_or_else(missing)?;
        let handle = table.handle_by_path(key).ok_or_else(missing)?;
        let data = table.get(handle).ok_or_else(missing)?;
        if data.kind != expected.kind || !Arc::ptr_eq(&data.bytes, &expected.bytes) {
            return Err(self.invalid(key, "音频类型或字节已改变"));
        }
        Ok(handle)
    }
}
