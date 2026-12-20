//! 新清单的 RON 与音频顺序读取。每次请求独占回复通道，取消只丢弃接收端。
use super::*;
use std::sync::{
    Mutex, Weak,
    mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError},
};

pub(super) enum Loaded {
    Definitions(Vec<AtlasLayout>, Vec<ClipTiming>),
    Audio(AudioClip),
}

type Reply = Result<Loaded, AssetError>;
type Inbox = Mutex<Receiver<Reply>>;

struct Job {
    files: Arc<Files>,
    cached: Vec<Option<AudioClip>>,
    reply: SyncSender<Reply>,
    listener: Weak<Inbox>,
}

impl Job {
    fn read(&self, server: &AssetServer) -> Result<(), AssetError> {
        // 取消不能中断正在执行的系统读取。在文件之间检查接收端，跳过过期工作。
        let mut layouts = Vec::new();
        for path in &self.files.atlases {
            if self.listener.strong_count() == 0 {
                return Ok(());
            }
            layouts.push(read_atlas_layout(server, path)?);
        }
        let mut timings = Vec::new();
        for (path, index) in &self.files.clips {
            if self.listener.strong_count() == 0 {
                return Ok(());
            }
            timings.push(read_clip_timing(server, &layouts[*index], path)?);
        }
        if self
            .reply
            .send(Ok(Loaded::Definitions(layouts, timings)))
            .is_err()
        {
            return Ok(());
        }
        for (path, cached) in self.files.audio.iter().zip(&self.cached) {
            if self.listener.strong_count() == 0 {
                return Ok(());
            }
            let data = server.load_audio(path)?;
            let invalid = |reason: &str| AssetError::Validation {
                path: server.root().join(path),
                reason: reason.into(),
            };
            if data.bytes.is_empty() {
                return Err(invalid("音频文件为空"));
            }
            // 大文件比较也在后台完成。命中时交回原 Arc，主线程只需复核身份。
            let accepted = if let Some(old) = cached {
                if old.kind != data.kind || old.bytes != data.bytes {
                    return Err(invalid("已登记音频与本次文件不符"));
                }
                old.clone()
            } else {
                data
            };
            if self.reply.send(Ok(Loaded::Audio(accepted))).is_err() {
                break;
            }
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Reader {
    jobs: Option<SyncSender<Job>>,
    // 只有主线程读取，此锁用于满足 World 资源的 Sync 约束。
    replies: Option<Arc<Inbox>>,
}
impl Reader {
    pub(super) fn cancel(&mut self) {
        self.replies = None;
    }

    pub(super) fn poll(
        &mut self,
        server: &AssetServer,
        files: &Arc<Files>,
        w: &World,
    ) -> Result<Option<Loaded>, AssetError> {
        let disconnected = || AssetError::Validation {
            path: server.root().to_owned(),
            reason: "场景资源读取线程已退出".into(),
        };
        if let Some(rx) = &self.replies {
            return match rx.try_lock().map_err(|_| disconnected())?.try_recv() {
                Ok(reply) => reply.map(Some),
                Err(TryRecvError::Empty) => Ok(None),
                Err(TryRecvError::Disconnected) => Err(disconnected()),
            };
        }
        let jobs = if let Some(sender) = &self.jobs {
            sender
        } else {
            let (sender, receiver) = mpsc::sync_channel::<Job>(1);
            let root = server.clone();
            std::thread::Builder::new()
                .name("trellia-scene".into())
                .spawn(move || {
                    while let Ok(job) = receiver.recv() {
                        if let Err(error) = job.read(&root) {
                            let _ = job.reply.send(Err(error));
                        }
                    }
                })
                .map_err(|source| AssetError::Io {
                    path: server.root().to_owned(),
                    source,
                })?;
            self.jobs.insert(sender)
        };
        let audio = w.resources.get::<Assets<AudioClip>>();
        let cached = files
            .audio
            .iter()
            .map(|path| {
                let table = audio?;
                table.get(table.handle_by_path(path)?).cloned()
            })
            .collect();
        // 零容量限制暂存音频至单文件。只有读取线程可以等待。
        let (reply, rx) = mpsc::sync_channel(0);
        let inbox = Arc::new(Mutex::new(rx));
        match jobs.try_send(Job {
            files: files.clone(),
            cached,
            reply,
            listener: Arc::downgrade(&inbox),
        }) {
            Ok(()) => self.replies = Some(inbox),
            Err(TrySendError::Full(_)) => {} // 上次取消的工作尚在退出，下帧重试派发。
            Err(TrySendError::Disconnected(_)) => return Err(disconnected()),
        }
        Ok(None)
    }
}
