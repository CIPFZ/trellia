//! 类型化双缓冲和固定更新事件（SPEC.md 4.5、ADR-016）。

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;

/// 可通过 [`EventBus`] 发送的事件类型。事件应为纯数据。
/// 对应 UC-23、UC-53。
pub trait Event: Send + Sync + 'static {}
impl<T: Send + Sync + 'static> Event for T {}

/// 单一类型事件的双缓冲队列。事件在发送后的“本帧剩余部分 + 下一整帧”内可读。
/// 对应 UC-23、UC-53。
pub struct Events<T: Event> {
    previous: Vec<T>,
    current: Vec<T>,
}

impl<T: Event> Default for Events<T> {
    fn default() -> Self {
        Self {
            previous: Vec::new(),
            current: Vec::new(),
        }
    }
}

impl<T: Event> Events<T> {
    /// 发送一个事件。
    pub fn send(&mut self, e: T) {
        self.current.push(e);
    }

    /// 迭代上一帧与本帧的全部事件（先旧后新）。
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.previous.iter().chain(self.current.iter())
    }

    /// 取走上一帧与本帧的全部事件（先旧后新），常用于只应被一个消费者处理的事件。
    pub fn drain(&mut self) -> impl Iterator<Item = T> + '_ {
        self.previous.drain(..).chain(self.current.drain(..))
    }

    /// 两个缓冲是否都为空。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.previous.is_empty() && self.current.is_empty()
    }

    /// `Stage::First` 调用：丢弃上一帧事件，本帧事件变为上一帧。
    pub(crate) fn swap(&mut self) {
        self.previous.clear();
        std::mem::swap(&mut self.previous, &mut self.current);
    }
}

trait AnyEvents: Send + Sync {
    fn swap(&mut self);
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

impl<T: Event> AnyEvents for Events<T> {
    fn swap(&mut self) {
        Events::swap(self);
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// 一次固定更新中的单条事件。顺序只在同一类型内定义（UC-11、23）。
#[derive(Debug, PartialEq, Eq)]
pub struct TickRecord<T> {
    /// 产生事件时的引擎 fixed_tick。
    pub tick: u64,
    /// 同一 tick 同类型的写入序号，从 0 开始。
    pub ordinal: u32,
    /// 原始事件。重复值分别保留。
    pub value: T,
}

#[derive(Default)]
enum Window {
    #[default]
    Closed,
    Tick(u64),
    Frame,
}

struct Channel<T> {
    records: Vec<TickRecord<T>>,
    start: usize,
}

trait TickStorage: Any + Send + Sync {
    fn begin_tick(&mut self);
    fn clear(&mut self);
}

impl<T: Event> TickStorage for Channel<T> {
    fn begin_tick(&mut self) {
        self.start = self.records.len();
    }
    fn clear(&mut self) {
        self.records.clear();
        self.start = 0;
    }
}

/// 所有已注册事件类型的集合。对应 UC-23、UC-53。
#[derive(Default)]
pub struct EventBus {
    channels: HashMap<TypeId, Box<dyn TickStorage>>,
    window: Window,
    map: HashMap<TypeId, Box<dyn AnyEvents>>,
}

impl EventBus {
    /// 在插件构建时注册固定更新通道，幂等且独立于同类型双缓冲（UC-23）。
    pub fn register_tick<T: Event>(&mut self) {
        self.channels.entry(TypeId::of::<T>()).or_insert_with(|| {
            Box::new(Channel::<T> {
                records: Vec::new(),
                start: 0,
            })
        });
    }

    /// 按系统执行顺序追加一条本步事件（UC-11、23）。
    ///
    /// # Panics
    /// 类型未注册、在 FixedUpdate 之外写入或同类型序号溢出。
    #[track_caller]
    pub fn emit_tick<T: Event>(&mut self, value: T) {
        let Some(storage) = self.channels.get_mut(&TypeId::of::<T>()) else {
            panic!("固定更新事件未注册: {}", type_name::<T>());
        };
        let Window::Tick(tick) = self.window else {
            panic!("仅允许在 FixedUpdate 写入: {}", type_name::<T>());
        };
        let channel = (storage.as_mut() as &mut dyn Any)
            .downcast_mut::<Channel<T>>()
            .expect("通道类型一致");
        let ordinal = u32::try_from(channel.records.len() - channel.start)
            .unwrap_or_else(|_| panic!("事件序号溢出: {}", type_name::<T>()));
        channel.records.push(TickRecord {
            tick,
            ordinal,
            value,
        });
    }

    #[track_caller]
    fn channel<T: Event>(&self) -> &Channel<T> {
        let Some(storage) = self.channels.get(&TypeId::of::<T>()) else {
            panic!("固定更新事件未注册: {}", type_name::<T>());
        };
        (storage.as_ref() as &dyn Any)
            .downcast_ref::<Channel<T>>()
            .expect("通道类型一致")
    }

    /// 固定更新内读取本步已写入的前缀。纯模拟回调可读完整一步，其余时点为空（UC-11、23、74）。
    ///
    /// # Panics
    /// 固定更新事件类型未注册。
    #[must_use]
    #[track_caller]
    pub fn this_tick<T: Event>(&self) -> &[TickRecord<T>] {
        let channel = self.channel::<T>();
        if matches!(self.window, Window::Tick(_)) {
            &channel.records[channel.start..]
        } else {
            &[]
        }
    }

    /// 普通帧 Update 至 CollectStats 只读所有本帧记录，其余时点为空（UC-10、23）。
    ///
    /// # Panics
    /// 固定更新事件类型未注册。
    #[must_use]
    #[track_caller]
    pub fn frame_batch<T: Event>(&self) -> &[TickRecord<T>] {
        let channel = self.channel::<T>();
        if matches!(self.window, Window::Frame) {
            &channel.records
        } else {
            &[]
        }
    }

    pub(crate) fn begin_tick(&mut self, tick: u64) {
        self.window = Window::Tick(tick);
        for channel in self.channels.values_mut() {
            channel.begin_tick();
        }
    }

    pub(crate) fn publish_frame(&mut self) {
        self.window = Window::Frame;
    }

    pub(crate) fn clear_batch(&mut self) {
        self.window = Window::Closed;
        for channel in self.channels.values_mut() {
            channel.clear();
        }
    }

    /// 注册事件类型（通常在 `Plugin::build` 中调用）；重复注册被忽略。
    pub fn register<T: Event>(&mut self) {
        self.map
            .entry(TypeId::of::<T>())
            .or_insert_with(|| Box::new(Events::<T>::default()));
    }

    /// 发送事件。
    ///
    /// # Panics
    ///
    /// 事件类型未注册时 panic，信息包含类型名。
    pub fn send<T: Event>(&mut self, e: T) {
        self.get_mut::<T>().send(e);
    }

    /// 借用某类型的事件队列。
    ///
    /// # Panics
    ///
    /// 事件类型未注册时 panic，信息包含类型名。
    #[must_use]
    pub fn get<T: Event>(&self) -> &Events<T> {
        self.map
            .get(&TypeId::of::<T>())
            .and_then(|b| b.as_any().downcast_ref::<Events<T>>())
            .unwrap_or_else(|| panic!("事件类型未注册: {}", type_name::<T>()))
    }

    /// 可变借用某类型的事件队列。
    ///
    /// # Panics
    ///
    /// 事件类型未注册时 panic，信息包含类型名。
    pub fn get_mut<T: Event>(&mut self) -> &mut Events<T> {
        self.map
            .get_mut(&TypeId::of::<T>())
            .and_then(|b| b.as_any_mut().downcast_mut::<Events<T>>())
            .unwrap_or_else(|| panic!("事件类型未注册: {}", type_name::<T>()))
    }

    /// 对全部事件类型翻页（各类型相互独立，迭代顺序不影响结果）。
    pub(crate) fn swap_all(&mut self) {
        for events in self.map.values_mut() {
            events.swap();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Clone, PartialEq)]
    struct Ping(u32);

    #[test]
    fn iter_old_then_new_and_drain() {
        let mut bus = EventBus::default();
        bus.register::<Ping>();
        bus.register::<Ping>();
        bus.send(Ping(1));
        bus.swap_all();
        bus.send(Ping(2));
        let seen: Vec<_> = bus.get::<Ping>().iter().cloned().collect();
        assert_eq!(seen, vec![Ping(1), Ping(2)]);
        let drained: Vec<_> = bus.get_mut::<Ping>().drain().collect();
        assert_eq!(drained, vec![Ping(1), Ping(2)]);
        assert!(bus.get::<Ping>().is_empty());
    }

    #[test]
    #[should_panic(expected = "Ping")]
    fn send_unregistered_panics_with_type_name() {
        let mut bus = EventBus::default();
        bus.send(Ping(1));
    }
}

#[cfg(test)]
mod retention {
    use crate::{App, FrameInput, Stage, Time, World};
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::Relaxed},
    };

    const M: usize = 7;
    #[derive(Default)]
    struct Counts {
        live: AtomicUsize,
        peak: AtomicUsize,
        drops: AtomicUsize,
    }
    struct Probe(Arc<Counts>);
    impl Drop for Probe {
        fn drop(&mut self) {
            self.0.live.fetch_sub(1, Relaxed);
            self.0.drops.fetch_add(1, Relaxed);
        }
    }

    fn emit(w: &mut World) {
        let counts = w.resources.expect::<Arc<Counts>>();
        for _ in 0..M {
            let live = counts.live.fetch_add(1, Relaxed) + 1;
            counts.peak.fetch_max(live, Relaxed);
            w.events.emit_tick(Probe(counts.clone()));
        }
    }

    #[test]
    fn drops_each_batch_and_reuses_peak_capacity() {
        let mut app = App::new();
        let c = Arc::new(Counts::default());
        app.world_mut().events.register_tick::<Probe>();
        app.insert_resource(c.clone())
            .add_system(Stage::FixedUpdate, emit);
        let storage = |app: &App| {
            let records = &app.world().events.channel::<Probe>().records;
            assert_eq!(c.live.load(Relaxed), 0);
            assert!(records.is_empty());
            (records.capacity(), records.as_ptr())
        };
        app.step_ticks_with(10_000, |w| {
            assert_eq!(c.live.load(Relaxed), M);
            assert_eq!(w.events.this_tick::<Probe>().len(), M);
        });
        let pure = storage(&app);
        assert!(pure.0 >= M);
        app.step_ticks(10_000);
        assert_eq!(storage(&app), pure);
        assert_eq!(c.peak.load(Relaxed), M);
        assert_eq!(c.drops.load(Relaxed), 20_000 * M);
        let frame = |app: &mut App| {
            app.frame(FrameInput {
                real_dt: 5.0 * Time::FIXED_DT,
                ..Default::default()
            });
        };
        frame(&mut app);
        let full = storage(&app);
        assert!(full.0 >= 5 * M);
        for _ in 0..100 {
            frame(&mut app);
            assert_eq!(storage(&app), full);
        }
        app.step_ticks(1);
        assert_eq!(storage(&app), full);
        assert_eq!(c.peak.load(Relaxed), 5 * M);
        assert_eq!(c.drops.load(Relaxed), (20_000 + 101 * 5 + 1) * M);
        eprintln!(
            "peak live {M}/{} capacity {}/{} drops {}",
            5 * M,
            pure.0,
            full.0,
            c.drops.load(Relaxed)
        );
    }
}
