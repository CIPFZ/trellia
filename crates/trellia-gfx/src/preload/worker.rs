//! 唯一读盘和解码者。锁只保护队列，绝不跨文件读取、解码或等待持有。
use super::{Limits, Phase, Request, Reverse};
use std::{
    fs::File,
    io::Read,
    path::Path,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
};
use trellia_assets::{AssetError, Image, checked_rgba8_len, decode_png};

#[derive(Default)]
pub(super) struct Shared {
    pub queue: Mutex<Queue>,
    pub changed: Condvar,
}

#[derive(Default)]
pub(super) struct Queue {
    pub jobs: Vec<Request>,
    pub closed: bool,
}

impl Queue {
    pub(super) fn fits(&self, bytes: usize, limit: usize) -> bool {
        let used: usize = self
            .jobs
            .iter()
            .map(|job| match &job.phase {
                Phase::Ready(Ok(image)) => image.rgba.len(),
                _ => 0,
            })
            .sum();
        bytes <= limit - used
    }

    fn active(&self, path: &Arc<str>) -> bool {
        !self.closed && self.jobs.iter().any(|job| Arc::ptr_eq(&job.path, path))
    }
}

impl Shared {
    pub(super) fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn run(&self, root: &Path, limits: Limits) {
        while let Some(key) = self.take() {
            let path = root.join(&*key);
            let result = read(&path, limits.max_file_bytes)
                .and_then(|bytes| decode_png(&path, &bytes, |w, h| self.admit(&key, w, h, limits)));
            self.finish(&key, result);
        }
    }

    pub(super) fn take(&self) -> Option<Arc<str>> {
        let mut queue = self.lock();
        while !queue.closed {
            if let Some(job) = queue
                .jobs
                .iter_mut()
                .filter(|job| matches!(job.phase, Phase::Queued))
                .min_by_key(|job| Reverse(job.priority))
            {
                job.phase = Phase::Loading;
                return Some(job.path.clone());
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        None
    }

    pub(super) fn admit(
        &self,
        key: &Arc<str>,
        w: u32,
        h: u32,
        limits: Limits,
    ) -> Result<(), String> {
        let bytes = checked_rgba8_len(w, h, limits.max_side).map_err(|e| e.to_string())?;
        if bytes > limits.max_rgba_bytes {
            return Err(format!(
                "RGBA8 需要 {bytes} 字节，超过预加载上限 {}",
                limits.max_rgba_bytes
            ));
        }
        // 只有这个线程能增加暂存量。通过后直到 finish，其他操作只可能减少占用。
        let mut queue = self.lock();
        while queue.active(key) {
            if queue.fits(bytes, limits.max_rgba_bytes) {
                return Ok(());
            }
            queue = self
                .changed
                .wait(queue)
                .unwrap_or_else(PoisonError::into_inner);
        }
        Err("已取消".into())
    }

    pub(super) fn finish(&self, key: &Arc<str>, result: Result<Image, AssetError>) {
        let mut queue = self.lock();
        if let Some(job) = queue
            .jobs
            .iter_mut()
            .find(|job| Arc::ptr_eq(&job.path, key))
        {
            job.phase = Phase::Ready(result);
        }
    }
}

fn read(path: &Path, limit: usize) -> Result<Vec<u8>, AssetError> {
    let io_error = |source| AssetError::Io {
        path: path.to_owned(),
        source,
    };
    let mut file = File::open(path).map_err(io_error)?;
    let mut bytes = Vec::new();
    file.by_ref()
        .take(limit as u64)
        .read_to_end(&mut bytes)
        .map_err(io_error)?;
    if bytes.len() == limit && file.read(&mut [0]).map_err(io_error)? != 0 {
        return Err(AssetError::Validation {
            path: path.to_owned(),
            reason: format!("PNG 超过 {limit} 字节"),
        });
    }
    Ok(bytes)
}
