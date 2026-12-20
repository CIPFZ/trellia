//! 单目标场景准备和显式替换（UC-30～32、51、53、60、62，ADR-055、ADR-057）。
//!
//! 在固定更新之外调用。准备失败或取消保留原场景及已成功的缓存。
//! 只核对 CPU 资源和调用方提供的呈现边界，无设备上传保证。

mod group;
mod read;

use group::Files;
pub use group::{ReadyAssets, SceneAssets};
use read::{Loaded, Reader};
use std::{collections::HashMap, sync::Arc};

use crate::{
    assets::{ImageVersion, TableId, validate_image},
    gfx::{
        AtlasLayout, ClipTiming,
        preload::{ImagePreloader, Limits},
        read_atlas_layout, read_clip_timing,
    },
    prelude::*,
};

/// 当前请求的状态（UC-60）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// 没有候选，含已取消或已提交（UC-60）。
    Idle,
    /// 等待主线程继续接收（UC-30）。
    Loading,
    /// 整组准备完成，等待明确提交或取消（UC-60）。
    Ready,
    /// 已停止准备，保留失败原因与目标供重试（UC-32）。
    Failed,
}

// 保留具体类型至提交，使用原来的 SceneCommands::replace。
type Replace = Box<dyn FnOnce(&mut SceneCommands, ReadyAssets) + Send + Sync>;

/// 持有一个专用预加载器，同时只准备一个目标。可放入 World（UC-30、60、62）。
pub struct SceneTransition {
    server: AssetServer,
    loader: ImagePreloader,
    replace: Option<Replace>,
    files: Arc<Files>,
    reader: Reader,
    definitions_pending: bool,
    legacy: bool,
    timings: Vec<ClipTiming>,
    sounds: Vec<AudioClip>,
    layouts: Vec<AtlasLayout>,
    context: Option<Context>,
    done: usize,
    status: Status,
    error: Option<AssetError>,
}

#[derive(PartialEq, Eq)]
struct Context {
    images: ImageVersion,
    atlases: Option<TableId>,
    clips: Option<TableId>,
    audio: Option<TableId>,
}

impl SceneTransition {
    /// 绑定资产根和预加载预算，跨请求复用工作线程（UC-30）。
    ///
    /// # Errors
    /// 容量为零或线程启动失败。详见 [ImagePreloader::new]。
    pub fn new(server: &AssetServer, limits: Limits) -> std::io::Result<Self> {
        Ok(Self {
            server: server.clone(),
            loader: ImagePreloader::new(server, limits)?,
            replace: None,
            files: Arc::default(),
            reader: Reader::default(),
            definitions_pending: false,
            legacy: false,
            timings: Vec::new(),
            sounds: Vec::new(),
            layouts: Vec::new(),
            context: None,
            done: 0,
            status: Status::Idle,
            error: None,
        })
    }

    /// 取消旧候选，接受可信的相对 PNG 和图集 RON 路径（UC-30、60）。
    /// 同步读取图集定义，自动请求关联 PNG。入队错误直接进入 [Status::Failed]。
    pub fn request(&mut self, target: impl Scene, images: &[&str], atlases: &[&str]) {
        self.cancel();
        self.legacy = true;
        self.replace = Some(Box::new(move |queue, _| queue.replace(target)));
        self.files = Arc::new(
            SceneAssets {
                images,
                atlases,
                ..Default::default()
            }
            .into(),
        );
        self.start();
    }

    /// 取消旧候选，后台读取清单定义与音频，按原预算预加载图片（UC-30～32、51、60、62）。
    /// 每帧在固定步之外调用 [Self::pump]。仅在 [Self::commit] 复查通过后调用一次
    /// 构造函数，播放请求由目标的 [Scene::on_enter] 发出。准备期间不触发播放。
    pub fn request_assets<S: Scene>(
        &mut self,
        assets: SceneAssets<'_>,
        build: impl FnOnce(ReadyAssets) -> S + Send + Sync + 'static,
    ) {
        self.cancel();
        self.legacy = false;
        self.replace = Some(Box::new(move |queue, ready| queue.replace(build(ready))));
        self.files = Arc::new(assets.into());
        self.start();
    }

    /// 仅在失败后重读清单并重试原目标，成功缓存沿用原路径（UC-31、32）。
    pub fn retry(&mut self) {
        if self.status == Status::Failed {
            self.start();
        }
    }

    fn start(&mut self) {
        self.error = None;
        self.context = None;
        self.done = 0;
        self.layouts.clear();
        self.status = Status::Loading;
        if let Err(error) = self.enqueue() {
            self.fail(error);
        }
    }

    fn enqueue(&mut self) -> Result<(), AssetError> {
        for key in &self.files.images {
            self.loader.request(key, 0)?;
        }
        self.validate_paths()?;
        self.definitions_pending =
            !self.legacy && (!self.files.atlases.is_empty() || !self.files.audio.is_empty());
        if self.legacy {
            for key in &self.files.atlases {
                let layout = read_atlas_layout(&self.server, key)?;
                self.loader.request_atlas(&layout, 0)?;
                self.layouts.push(layout);
            }
        }
        Ok(())
    }

    fn stop(&mut self) {
        self.reader.cancel();
        self.timings.clear();
        self.sounds.clear();
        for path in &self.files.images {
            self.loader.cancel(path);
        }
        for layout in self.layouts.drain(..) {
            self.loader.cancel(layout.image_path());
        }
        self.context = None;
    }

    fn fail(&mut self, error: AssetError) {
        self.stop();
        self.status = Status::Failed;
        self.error = Some(error);
    }

    /// 丢弃当前候选，已入场景命令队列的替换不可撤回（UC-60、62）。
    pub fn cancel(&mut self) {
        self.stop();
        self.files = Arc::default();
        self.replace = None;
        self.error = None;
        self.done = 0;
        self.status = Status::Idle;
    }

    /// 查询当前请求状态（UC-60）。
    #[must_use]
    pub fn status(&self) -> Status {
        self.status
    }

    /// 已通过项数与总项数。四类显式路径分别按原始键去重，隐式依赖不另计（UC-30、31）。
    #[must_use]
    pub fn progress(&self) -> (usize, usize) {
        (
            self.done,
            self.files.images.len()
                + self.files.explicit
                + self.files.clips.len()
                + self.files.audio.len(),
        )
    }

    /// 首个失败原因，重试、取消或新请求时清除（UC-32）。
    #[must_use]
    pub fn error(&self) -> Option<&AssetError> {
        self.error.as_ref()
    }

    /// 在准备期每帧调用一次，按预算接收并核对整组，不触发场景切换（UC-30、60）。
    /// 传当前有效最大边长，未知时传 None。按需渲染时应继续请求重绘至准备结束。
    pub fn pump(&mut self, world: &mut World, max_side: Option<usize>) {
        if self.status != Status::Loading {
            return;
        }
        if let Err(error) = self.advance(world, max_side) {
            self.fail(error);
        }
    }

    fn advance(&mut self, world: &mut World, max_side: Option<usize>) -> Result<(), AssetError> {
        self.context.get_or_insert(self.check_context(world)?);
        if self.definitions_pending || self.sounds.len() < self.files.audio.len() {
            match self.reader.poll(&self.server, &self.files, world)? {
                Some(Loaded::Definitions(layouts, timings)) => {
                    for layout in layouts {
                        self.loader.request_atlas(&layout, 0)?;
                        self.layouts.push(layout);
                    }
                    self.timings = timings;
                    self.definitions_pending = false;
                }
                Some(Loaded::Audio(data)) => self.accept_audio(world, data)?,
                None if self.definitions_pending => return Ok(()),
                None => {}
            }
        }
        let images = self.table(world)?;
        for item in self.loader.pump(images) {
            item.result?;
            self.image(images, &item.path, max_side)?;
            if self.files.images.contains(&item.path) {
                self.done += 1;
            }
        }
        if self.loader.progress().pending == 0 && self.sounds.len() == self.files.audio.len() {
            self.check(world, max_side, true)?;
            self.status = Status::Ready;
        }
        Ok(())
    }

    /// 在已启动的场景回调之外（建议最后一个 PostUpdate 系统）显式确认（UC-60、62）。
    /// 重新核对当前组和边长上限，成功时只入队一次并返回 true。队列冲突或复查失败
    /// 进入 [Status::Failed]。未就绪时返回 false。宿主须独占该边界至场景命令执行。
    #[must_use]
    pub fn commit(&mut self, world: &mut World, max_side: Option<usize>) -> bool {
        if self.status != Status::Ready {
            return false;
        }
        let ready = match self.check(world, max_side, false) {
            Ok(ready) => ready,
            Err(error) => {
                self.fail(error);
                return false;
            }
        };
        if !world
            .resources
            .get::<SceneStack>()
            .is_some_and(|stack| stack.depth() > 0)
            || SceneCommands::pending_in(world)
        {
            self.fail(self.invalid("", "场景栈未就绪或已有其他场景命令"));
            return false;
        }
        let Some(queue) = world.resources.get_mut::<SceneCommands>() else {
            self.fail(self.invalid("", "缺少场景命令队列"));
            return false;
        };
        let Some(replace) = self.replace.take() else {
            return false;
        };
        replace(queue, ready);
        self.cancel();
        true
    }

    fn invalid(&self, path: &str, reason: impl Into<String>) -> AssetError {
        AssetError::Validation {
            path: self.server.root().join(path),
            reason: reason.into(),
        }
    }

    fn check_context(&self, w: &World) -> Result<Context, AssetError> {
        if w.resources.get::<AssetServer>().map(AssetServer::root) != Some(self.server.root()) {
            return Err(self.invalid("", "资产根不符"));
        }
        let tables = &w.resources;
        let required = |key: Option<&String>, id: Option<&TableId>, label: &str| {
            key.map(|path| {
                id.cloned()
                    .ok_or_else(|| self.invalid(path, format!("缺少{label}表")))
            })
            .transpose()
        };
        let current = Context {
            images: tables
                .get::<Assets<Image>>()
                .ok_or_else(|| self.invalid("", "缺少图片表"))?
                .image_epoch()
                .clone(),
            atlases: required(
                self.files.atlases.first(),
                tables.get::<Assets<Atlas>>().map(Assets::table_id),
                "图集",
            )?,
            clips: required(
                self.files.clips.first().map(|x| &x.0),
                tables.get::<Assets<AnimationClip>>().map(Assets::table_id),
                "动画片段",
            )?,
            audio: required(
                self.files.audio.first(),
                tables.get::<Assets<AudioClip>>().map(Assets::table_id),
                "音频",
            )?,
        };
        if self
            .context
            .as_ref()
            .is_some_and(|previous| previous != &current)
        {
            return Err(self.invalid("", "资产表或已发布图片版本发生变化"));
        }
        Ok(current)
    }

    fn table<'a>(&self, world: &'a mut World) -> Result<&'a mut Assets<Image>, AssetError> {
        world
            .resources
            .get_mut::<Assets<Image>>()
            .ok_or_else(|| self.invalid("", "缺少图片表"))
    }

    fn image(
        &self,
        images: &Assets<Image>,
        key: &str,
        max_side: Option<usize>,
    ) -> Result<Handle<Image>, AssetError> {
        let missing = || self.invalid(key, "缺少必需图片");
        let handle = images.handle_by_path(key).ok_or_else(missing)?;
        let image = images.get(handle).ok_or_else(missing)?;
        validate_image(image, max_side).map_err(|e| self.invalid(key, e.to_string()))?;
        Ok(handle)
    }

    fn check(
        &mut self,
        world: &mut World,
        max_side: Option<usize>,
        bind: bool,
    ) -> Result<ReadyAssets, AssetError> {
        self.check_context(world)?;
        let mut ready = ReadyAssets::new();
        for (key, sound) in self.files.audio.iter().zip(&self.sounds) {
            ready
                .audio
                .insert(key.clone(), self.check_sound(world, key, sound)?);
        }
        let images = self.table(world)?;
        for key in &self.files.images {
            ready
                .images
                .insert(key.clone(), self.image(images, key, max_side)?);
        }
        let mut bindings = Vec::new();
        for layout in &self.layouts {
            let handle = self.image(images, layout.image_path(), max_side)?;
            let image = images
                .get(handle)
                .ok_or_else(|| self.invalid(layout.path(), "图集图片失效"))?;
            layout.validate_bounds(image.width, image.height)?;
            if image.width.max(image.height) > 1 << 24 {
                return Err(self.invalid(layout.path(), "图集坐标超出逐像素精确范围"));
            }
            ready.images.insert(layout.image_path().to_owned(), handle);
            bindings.push((layout, handle));
        }
        if bindings.is_empty() {
            return Ok(ready);
        }
        let atlases = world
            .resources
            .get_mut::<Assets<Atlas>>()
            .ok_or_else(|| self.invalid("", "缺少图集表"))?;
        for (index, (layout, image)) in bindings.into_iter().enumerate() {
            let key = layout.path();
            // 只从已接受的不可变布局绑定。避免重读时引用漂移，进而同步解码另一张 PNG。
            if bind && atlases.handle_by_path(key).is_none() {
                atlases.add_with_path(
                    key,
                    Atlas {
                        image,
                        frames: layout.frames().to_vec(),
                        by_name: layout
                            .frames()
                            .iter()
                            .enumerate()
                            .map(|(i, f)| (f.name.clone(), i))
                            .collect(),
                    },
                );
            }
            let missing = || self.invalid(key, "图集绑定丢失");
            let handle = atlases.handle_by_path(key).ok_or_else(missing)?;
            let atlas = atlases.get(handle).ok_or_else(missing)?;
            if atlas.image != image
                || atlas.frames != layout.frames()
                || atlas.by_name.len() != layout.frames().len()
                || layout
                    .frames()
                    .iter()
                    .enumerate()
                    .any(|(i, f)| atlas.frame(&f.name) != Some(i))
            {
                return Err(self.invalid(key, "图集图片、帧序、锚点或索引与定义不符"));
            }
            ready.atlases.insert(key.to_owned(), handle);
            if bind && index < self.files.explicit {
                self.done += 1;
            }
        }
        self.bind_clips(world, &mut ready, bind)?;
        Ok(ready)
    }
}
