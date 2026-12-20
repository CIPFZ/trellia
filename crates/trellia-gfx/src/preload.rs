//! 准备期显式预加载 PNG，支持独立图片和已读布局（UC-30～32，ADR-053）。
//!
//! 在启动或菜单期用 [crate::read_atlas_layout] 取得布局，提交所需图片后在主线程
//! 每帧 [ImagePreloader::pump] 一次。首次调用才派发未命中项。成功只表示 CPU
//! 图片可用，图集仍由 [crate::load_atlas_into] 在准备期绑定。勿在固定更新中
//! 调度或依赖完成顺序。没有文件监听、整组发布、纹理上传或设备就绪保证。

use crate::AtlasLayout;
use std::{cmp::Reverse, io, sync::Arc, thread};
use trellia_assets::{AssetError, AssetServer, Assets, Handle, Image, validate_image};

mod worker;
use worker::Shared;
#[cfg(test)]
mod tests;

/// 单个预加载器的容量及每次主线程接收上限（UC-30、UC-32）。
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// 在途请求上限。每条图片路径至少占一份，每个不同布局占一份（UC-31）。
    pub max_requests: usize,
    /// 单份 PNG 文件字节上限（UC-30）。
    pub max_file_bytes: usize,
    /// 所有暂存 RGBA8 的逻辑字节上限，亦限制单次新增登记总量（UC-30）。
    /// 不计已入表的图片、编码文件和解码器内部开销。
    pub max_rgba_bytes: usize,
    /// 单次最多返回的结果数，含失败和缓存命中（UC-30）。
    pub max_images: usize,
    /// 可选的最大像素边长，缓存命中同样适用（UC-32）。
    pub max_side: Option<usize>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_requests: 64,
            max_file_bytes: 32 * 1024 * 1024,
            max_rgba_bytes: 64 * 1024 * 1024,
            max_images: 4,
            max_side: None,
        }
    }
}

/// 从创建起按图片路径统计，重复请求合并，入队拒绝不计入（UC-30、UC-31）。
#[derive(Default, Clone, Copy, Debug)]
pub struct Progress {
    /// 等待派发、正在准备或尚未接收（UC-30）。
    pub pending: usize,
    /// 已成功接收，含复用（UC-31）。
    pub succeeded: usize,
    /// 已收到失败结果（UC-32）。
    pub failed: usize,
    /// 已取消且不会再返回（UC-30）。
    pub cancelled: usize,
}

/// 每个未取消的路径只返回一次，失败后可以重新提交（UC-30～32）。
#[derive(Debug)]
pub struct Completion {
    /// PNG 原始相对路径（UC-31）。
    pub path: String,
    /// 当前表内图片句柄或读取、解码、校验错误（UC-32）。
    pub result: Result<Handle<Image>, AssetError>,
}

/// 单后台线程的图片预加载器。由调用方持有或插入 World，释放即停止接单，
/// 不等待当前读取或解码结束（UC-30～32）。
pub struct ImagePreloader {
    server: AssetServer,
    limits: Limits,
    shared: Arc<Shared>,
    progress: Progress,
}

enum Phase {
    New,
    Queued,
    Loading,
    Ready(Result<Image, AssetError>),
}

struct Request {
    // 每次重新入队都分配新的 Arc，迟到结果只认同一对象。
    path: Arc<str>,
    priority: u8,
    layouts: Vec<AtlasLayout>,
    phase: Phase,
}

impl ImagePreloader {
    /// 为同一资产根、同一图片表创建预加载器（UC-30）。
    ///
    /// # Errors
    /// 任何容量或边长为零，或无法启动线程。
    pub fn new(server: &AssetServer, limits: Limits) -> io::Result<Self> {
        if [
            limits.max_requests,
            limits.max_file_bytes,
            limits.max_rgba_bytes,
            limits.max_images,
        ]
        .contains(&0)
            || limits.max_side == Some(0)
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "预加载上限必须非零",
            ));
        }
        let shared = Arc::<Shared>::default();
        let worker = shared.clone();
        let root = server.root().to_owned();
        thread::Builder::new()
            .name("trellia-png".into())
            .spawn(move || worker.run(&root, limits))?;
        Ok(Self {
            server: server.clone(),
            limits,
            shared,
            progress: Progress::default(),
        })
    }

    /// 排入独立 PNG。优先级数值越大越早派发，同级按入队顺序，不抢占（UC-30）。
    /// 同一原始键合并并取最高优先级。
    ///
    /// # Errors
    /// 图片键为空、含根前缀、盘符、上级目录或请求容量已满。
    pub fn request(&mut self, path: &str, priority: u8) -> Result<(), AssetError> {
        self.enqueue(path, None, priority)
    }

    /// 排入图集引用的 PNG。合并的全部布局都必须通过实际图片边界检查（UC-32）。
    ///
    /// # Errors
    /// 布局资产根不符，或图片键和容量未通过 [Self::request] 的检查。
    pub fn request_atlas(&mut self, layout: &AtlasLayout, priority: u8) -> Result<(), AssetError> {
        if layout.root() != self.server.root() {
            return Err(AssetError::Validation {
                path: layout.root().join(layout.path()),
                reason: "图集资产根不符".into(),
            });
        }
        self.enqueue(layout.image_path(), Some(layout), priority)
    }

    fn enqueue(
        &mut self,
        path: &str,
        layout: Option<&AtlasLayout>,
        priority: u8,
    ) -> Result<(), AssetError> {
        // 只接受资产根下的相对键，保留原始拼写。可信本地资源，不解析符号链接。
        if path.is_empty()
            || path.starts_with(['/', '\\'])
            || path.contains([':', '\0'])
            || path.split(['/', '\\']).any(|part| part == "..")
        {
            return Err(AssetError::Validation {
                path: path.into(),
                reason: "图片须使用资产根下的相对路径".into(),
            });
        }
        let mut queue = self.shared.lock();
        let full = queue
            .jobs
            .iter()
            .map(|job| job.layouts.len().max(1))
            .sum::<usize>()
            >= self.limits.max_requests;
        let capacity = || AssetError::Validation {
            path: self.server.root().join(path),
            reason: "预加载请求已满".into(),
        };
        if let Some(job) = queue.jobs.iter_mut().find(|job| &*job.path == path) {
            if let Some(layout) = layout
                && !job.layouts.contains(layout)
            {
                if full && !job.layouts.is_empty() {
                    return Err(capacity());
                }
                job.layouts.push(layout.clone());
            }
            job.priority = job.priority.max(priority);
        } else {
            if full {
                return Err(capacity());
            }
            queue.jobs.push(Request {
                path: path.into(),
                priority,
                layouts: layout.cloned().into_iter().collect(),
                phase: Phase::New,
            });
            self.progress.pending += 1;
        }
        Ok(())
    }

    /// 取消该图片路径的全部合并请求，返回是否找到。迟到的像素会丢弃（UC-30）。
    pub fn cancel(&mut self, path: &str) -> bool {
        let mut queue = self.shared.lock();
        let Some(i) = queue.jobs.iter().position(|job| &*job.path == path) else {
            return false;
        };
        queue.jobs.remove(i);
        self.progress.pending -= 1;
        self.progress.cancelled += 1;
        self.shared.changed.notify_one();
        true
    }

    /// 最近一次主线程操作后的累计进度（UC-30）。
    #[must_use]
    pub fn progress(&self) -> Progress {
        self.progress
    }

    /// 主线程非阻塞接收就绪项并派发未命中项。调用期间不读文件或解码（UC-30～32）。
    /// 传入与资产根配套的同一图片表。登记前按当前表复查，原有图片优先。
    /// 队列忙或暂无就绪项时返回空。只要 [Progress::pending] 非零就继续驱动，
    /// 按需渲染的宿主需主动请求下一帧。
    #[must_use]
    pub fn pump(&mut self, images: &mut Assets<Image>) -> Vec<Completion> {
        let mut done = Vec::new();
        let Ok(mut queue) = self.shared.queue.try_lock() else {
            return done;
        };
        let mut dispatched = false;
        for job in &mut queue.jobs {
            if matches!(job.phase, Phase::New) && images.handle_by_path(&job.path).is_none() {
                job.phase = Phase::Queued;
                dispatched = true;
            }
        }
        // 后台仅有一个解码者，且提交结果也需此锁。此刻全部 Ready 的字节总量
        // 已受限，单次取任意子集都不会超额。
        while done.len() < self.limits.max_images {
            let Some((i, _)) = queue
                .jobs
                .iter()
                .enumerate()
                .filter(|(_, job)| matches!(job.phase, Phase::Ready(_) | Phase::New))
                .min_by_key(|(_, job)| Reverse(job.priority))
            else {
                break;
            };
            let job = queue.jobs.remove(i);
            let result = self.publish(&job.path, job.phase, &job.layouts, images);
            self.progress.pending -= 1;
            if result.is_ok() {
                self.progress.succeeded += 1;
            } else {
                self.progress.failed += 1;
            }
            done.push(Completion {
                path: job.path.to_string(),
                result,
            });
        }
        if dispatched || !done.is_empty() {
            self.shared.changed.notify_one();
        }
        done
    }

    fn publish(
        &self,
        path: &str,
        phase: Phase,
        layouts: &[AtlasLayout],
        images: &mut Assets<Image>,
    ) -> Result<Handle<Image>, AssetError> {
        let check = |image: &Image| {
            validate_image(image, self.limits.max_side).map_err(|e| AssetError::Validation {
                path: self.server.root().join(path),
                reason: e.to_string(),
            })?;
            layouts
                .iter()
                .try_for_each(|layout| layout.validate_bounds(image.width, image.height))
        };
        if let Some(handle) = images.handle_by_path(path) {
            let image = images.get(handle).ok_or_else(|| AssetError::Validation {
                path: self.server.root().join(path),
                reason: "已登记的图片句柄失效".into(),
            })?;
            check(image)?;
            return Ok(handle);
        }
        let Phase::Ready(result) = phase else {
            unreachable!("未加载的路径必须已命中");
        };
        let image = result?;
        check(&image)?;
        Ok(images.add_with_path(path, image))
    }
}

impl Drop for ImagePreloader {
    fn drop(&mut self) {
        let mut queue = self.shared.lock();
        queue.closed = true;
        queue.jobs.clear();
        self.shared.changed.notify_one();
    }
}
