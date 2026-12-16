//! 打开系统默认输出、脱敏诊断与流回调信号（ADR-028）。

use std::error::Error;
use std::fmt::{self, Write as _};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use rodio::cpal::traits::{DeviceTrait, HostTrait};
use rodio::cpal::{self, BufferSize};
use rodio::{CpalError, CpalErrorKind};

/// Xrun 与其他非致命流错误的最短汇报间隔。
const REPORT_PERIOD: Duration = Duration::from_secs(10);

/// 从音频线程或打开线程唤醒根窗口。窗口创建前为空操作。
#[derive(Default)]
pub(crate) struct Waker {
    context: OnceLock<egui::Context>,
    closed: AtomicBool,
}

impl Waker {
    pub fn attach(&self, ctx: egui::Context) {
        let _ = self.context.set(ctx);
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }

    pub fn wake(&self) {
        if !self.closed.load(Ordering::Acquire)
            && let Some(ctx) = self.context.get()
        {
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
    }
}

/// 一条输出流的回调信号。回调只更新原子量或用 `try_lock` 记录类型，日志由主线程输出。
#[derive(Default)]
pub(crate) struct StreamSignal {
    broken: AtomicBool,
    active: AtomicBool,
    broken_kind: Mutex<Option<CpalErrorKind>>,
    reroutes: AtomicU32,
    xruns: AtomicU32,
    others: AtomicU32,
    other_kind: Mutex<Option<CpalErrorKind>>,
    waker: Weak<Waker>,
}

impl StreamSignal {
    pub fn new(waker: Weak<Waker>) -> Self {
        Self {
            waker,
            ..Self::default()
        }
    }

    pub fn activate(&self) -> bool {
        // 两个线程各写一位再读另一位，顺序一致性防止双方都漏读。
        self.active.store(true, Ordering::SeqCst);
        !self.broken.load(Ordering::SeqCst)
    }

    pub fn deactivate(&self) {
        self.active.store(false, Ordering::SeqCst);
    }

    /// cpal 错误回调。只有设备不可用和流失效需要重建；健康流随系统路由切换时只计数。
    pub fn report(&self, err: &CpalError) {
        match err.kind() {
            CpalErrorKind::DeviceNotAvailable | CpalErrorKind::StreamInvalidated => {
                if let Ok(mut kind) = self.broken_kind.try_lock() {
                    kind.get_or_insert(err.kind());
                }
                if !self.broken.swap(true, Ordering::SeqCst)
                    && self.active.load(Ordering::SeqCst)
                    && let Some(waker) = self.waker.upgrade()
                {
                    waker.wake();
                }
            }
            CpalErrorKind::DeviceChanged => {
                self.reroutes.fetch_add(1, Ordering::Relaxed);
            }
            CpalErrorKind::Xrun => {
                self.xruns.fetch_add(1, Ordering::Relaxed);
            }
            kind => {
                if let Ok(mut last) = self.other_kind.try_lock() {
                    *last = Some(kind);
                }
                self.others.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// 流是否已失效，返回首个失效原因。
    pub fn broken(&self) -> Option<Option<CpalErrorKind>> {
        self.broken
            .load(Ordering::Acquire)
            .then(|| self.broken_kind.lock().ok().and_then(|k| *k))
    }
}

/// 主线程的回调汇报：路由切换逐次合并，Xrun 与其他错误限频聚合。
#[derive(Default)]
pub(crate) struct StreamReport {
    xruns: u32,
    others: u32,
    other_kind: Option<CpalErrorKind>,
    last: Option<Instant>,
}

impl StreamReport {
    pub fn flush(&mut self, signal: &StreamSignal, now: Instant) {
        let reroutes = signal.reroutes.swap(0, Ordering::Relaxed);
        if reroutes > 0 {
            log::info!("系统默认输出已切换（{reroutes} 次），音频流随系统路由继续播放");
        }
        self.xruns = self
            .xruns
            .saturating_add(signal.xruns.swap(0, Ordering::Relaxed));
        let others = signal.others.swap(0, Ordering::Relaxed);
        if others > 0 {
            self.others = self.others.saturating_add(others);
            self.other_kind = signal.other_kind.lock().ok().and_then(|k| *k);
        }
        if self.xruns == 0 && self.others == 0 {
            return;
        }
        if self
            .last
            .is_some_and(|t| now.saturating_duration_since(t) < REPORT_PERIOD)
        {
            return;
        }
        if self.xruns > 0 {
            log::warn!("音频输出发生 {} 次欠载或过载（Xrun）", self.xruns);
        }
        if self.others > 0 {
            log::warn!(
                "音频流报告 {} 次非致命错误，最近一次: {:?}",
                self.others,
                self.other_kind
            );
        }
        *self = Self {
            last: Some(now),
            ..Self::default()
        };
    }
}

/// 打开时请求或实际使用的流配置。只含格式，不含设备名等可识别信息。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StreamFormat {
    pub channels: u16,
    pub sample_rate: u32,
    pub sample_format: cpal::SampleFormat,
    pub buffer: BufferSize,
}

impl fmt::Display for StreamFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} 声道、{} Hz、{:?}、",
            self.channels, self.sample_rate, self.sample_format
        )?;
        match self.buffer {
            BufferSize::Default => f.write_str("缓冲区由系统决定"),
            BufferSize::Fixed(n) => write!(f, "缓冲区 {n} 帧"),
        }
    }
}

/// 打开失败的脱敏描述：阶段、请求配置和逐层原因（含 cpal 错误类型）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct OpenFailure(String);

impl OpenFailure {
    pub fn new(stage: &str, requested: Option<StreamFormat>, err: &(dyn Error + 'static)) -> Self {
        let mut text = String::from(stage);
        if let Some(format) = requested {
            let _ = write!(text, "（请求 {format}）");
        }
        let mut layer = Some(err);
        let mut sep = ": ";
        while let Some(e) = layer {
            text.push_str(sep);
            match e.downcast_ref::<CpalError>() {
                Some(c) => {
                    let _ = write!(text, "{:?}: {c}", c.kind());
                }
                None => {
                    let _ = write!(text, "{e}");
                }
            }
            sep = "；原因: ";
            layer = e.source();
        }
        Self(text)
    }

    pub fn plain(text: &str) -> Self {
        Self(text.into())
    }
}

impl fmt::Display for OpenFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// 已打开的输出流及其回调信号。
pub(crate) struct Opened {
    pub sink: rodio::MixerDeviceSink,
    pub signal: Arc<StreamSignal>,
}

impl Opened {
    pub fn format(&self) -> StreamFormat {
        let c = self.sink.config();
        StreamFormat {
            channels: c.channel_count().get(),
            sample_rate: c.sample_rate().get(),
            sample_format: c.sample_format(),
            buffer: *c.buffer_size(),
        }
    }
}

/// 只打开当前系统默认输出。缓冲区交给系统决定，失败时只在同一设备上尝试其他受支持配置，
/// 所有尝试都沿用同一缓冲策略和错误回调，不枚举其他设备。
pub(crate) fn open_default_output(waker: &Weak<Waker>) -> Result<Opened, OpenFailure> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| OpenFailure::plain("找不到系统默认输出设备"))?;
    let supported = device
        .default_output_config()
        .map_err(|e| OpenFailure::new("读取默认输出配置失败", None, &e))?;
    let requested = StreamFormat {
        channels: supported.channels(),
        sample_rate: supported.sample_rate(),
        sample_format: supported.sample_format(),
        buffer: BufferSize::Default,
    };
    let signal = Arc::new(StreamSignal::new(waker.clone()));
    let callback = Arc::clone(&signal);
    let mut sink = rodio::DeviceSinkBuilder::default()
        .with_device(device)
        .with_supported_config(&supported)
        .with_buffer_size(BufferSize::Default)
        .with_error_callback(move |e| callback.report(&e))
        .open_sink_or_fallback()
        .map_err(|e| OpenFailure::new("打开默认输出流失败", Some(requested), &e))?;
    sink.log_on_drop(false);
    Ok(Opened { sink, signal })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn open_failure_keeps_kind_message_and_request() {
        let err = rodio::DeviceSinkError::BuildError(CpalError::with_message(
            CpalErrorKind::UnsupportedConfig,
            "Buffer size 2048 is not in the supported range 15..=1024",
        ));
        let requested = StreamFormat {
            channels: 2,
            sample_rate: 48_000,
            sample_format: cpal::SampleFormat::F32,
            buffer: BufferSize::Default,
        };
        let text = OpenFailure::new("打开默认输出流失败", Some(requested), &err).to_string();
        assert_eq!(
            text,
            "打开默认输出流失败（请求 2 声道、48000 Hz、F32、缓冲区由系统决定）: \
             Error opening the stream with the OS；原因: UnsupportedConfig: \
             Buffer size 2048 is not in the supported range 15..=1024"
        );
        let bare = OpenFailure::new(
            "读取默认输出配置失败",
            None,
            &CpalError::new(CpalErrorKind::DeviceNotAvailable),
        );
        assert!(
            bare.to_string()
                .starts_with("读取默认输出配置失败: DeviceNotAvailable: ")
        );
    }

    #[test]
    fn callback_only_breaks_on_lost_or_invalid_streams() {
        let signal = StreamSignal::default();
        for kind in [
            CpalErrorKind::DeviceChanged,
            CpalErrorKind::Xrun,
            CpalErrorKind::Xrun,
            CpalErrorKind::DeviceBusy,
        ] {
            signal.report(&CpalError::new(kind));
        }
        assert_eq!(signal.broken(), None);
        assert_eq!(signal.reroutes.load(Ordering::Relaxed), 1);
        assert_eq!(signal.xruns.load(Ordering::Relaxed), 2);
        assert_eq!(signal.others.load(Ordering::Relaxed), 1);
        signal.report(&CpalError::new(CpalErrorKind::StreamInvalidated));
        signal.report(&CpalError::new(CpalErrorKind::DeviceNotAvailable));
        assert_eq!(
            signal.broken(),
            Some(Some(CpalErrorKind::StreamInvalidated))
        );
    }

    #[test]
    fn stream_report_aggregates_and_rate_limits() {
        let signal = StreamSignal::default();
        let mut report = StreamReport::default();
        let t0 = Instant::now();
        signal.report(&CpalError::new(CpalErrorKind::Xrun));
        report.flush(&signal, t0);
        assert_eq!((report.xruns, report.last), (0, Some(t0)));
        for _ in 0..3 {
            signal.report(&CpalError::new(CpalErrorKind::Xrun));
        }
        report.flush(&signal, t0 + Duration::from_secs(1));
        assert_eq!(report.xruns, 3, "限频期内只累计");
        report.flush(&signal, t0 + REPORT_PERIOD);
        assert_eq!(report.xruns, 0);
        assert_eq!(signal.xruns.load(Ordering::Relaxed), 0);
    }
}
