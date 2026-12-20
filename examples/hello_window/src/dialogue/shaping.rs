//! 以当前 egui 字体实测排版，求安全显示边界，并截断整行网格（ADR-031 第 4、5 条）。

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(test)]
use super::layout;
use trellia::ui::text::Layout;
pub(super) use trellia::ui::{
    ParagraphStyle as Style,
    text::{EguiMeasure, line_job, measure as build, truncated},
};
#[cfg(test)]
use trellia::{
    egui::{self, Color32, FontFamily},
    ui::text::Measure,
};

/// 缓存键：文本版本与全部影响排版的参数。不含进度、悬停和焦点。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    text: u64,
    len: usize,
    size: u32,
    spacing: u32,
    width: u32,
    height: u32,
    ppp: u32,
    fonts: u32,
    family: u64,
}

impl Key {
    pub(crate) fn new(
        text: &str,
        style: &Style,
        width: f32,
        height: f32,
        ppp: f32,
        fonts: u32,
    ) -> Self {
        let hash = |v: &dyn Fn(&mut DefaultHasher)| {
            let mut h = DefaultHasher::new();
            v(&mut h);
            h.finish()
        };
        Self {
            text: hash(&|h| text.hash(h)),
            len: text.len(),
            size: style.size.to_bits(),
            spacing: style.spacing.to_bits(),
            width: width.to_bits(),
            height: height.to_bits(),
            ppp: ppp.to_bits(),
            fonts,
            family: hash(&|h| style.family.hash(h)),
        }
    }
}

/// 排版统计。
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct CacheStats {
    /// 重建次数（未命中）。
    pub builds: u32,
    /// 命中次数。
    pub hits: u32,
    /// 回收条目数。
    pub evictions: u32,
    /// 当前估算字节数。
    pub bytes: usize,
    /// 历史最大字节数。
    pub peak_bytes: usize,
    /// 重建累计耗时。
    pub build_time: Duration,
}

struct Cached {
    layout: Arc<Layout>,
    bytes: usize,
    used: u64,
    source: Option<Arc<str>>,
}

/// 有字节上限的排版缓存，最久未用者先回收。
pub(crate) struct LayoutCache {
    map: HashMap<Key, Cached>,
    clock: u64,
    cap: usize,
    /// 统计。
    pub stats: CacheStats,
}

impl LayoutCache {
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            map: HashMap::new(),
            clock: 0,
            cap,
            stats: CacheStats::default(),
        }
    }

    /// 取得或重建排版。
    pub(crate) fn get(&mut self, key: Key, build: impl FnOnce() -> Layout) -> Arc<Layout> {
        self.lookup(key, None, build)
    }

    // 章节文案按原文核对命中，超限项只由当前页面持有。
    pub(crate) fn for_text(
        &mut self,
        key: Key,
        text: &str,
        strict: bool,
        build: impl FnOnce() -> Layout,
    ) -> Arc<Layout> {
        if strict {
            self.lookup(key, Some(text), build)
        } else {
            self.get(key, build)
        }
    }

    fn lookup(
        &mut self,
        key: Key,
        source: Option<&str>,
        build: impl FnOnce() -> Layout,
    ) -> Arc<Layout> {
        self.clock += 1;
        if let Some(c) = self.map.get_mut(&key)
            && c.source.as_deref() == source
        {
            c.used = self.clock;
            self.stats.hits += 1;
            return c.layout.clone();
        }
        let started = Instant::now();
        let layout = Arc::new(build());
        self.stats.build_time += started.elapsed();
        self.stats.builds += 1;
        let bytes = layout.heap_bytes() + size_of::<Layout>() + size_of::<Key>() + 32;
        let bytes = bytes + source.map_or(0, str::len);
        if source.is_some() && bytes > self.cap {
            return layout;
        }
        let entry = Cached {
            layout: layout.clone(),
            bytes,
            used: self.clock,
            source: source.map(Arc::from),
        };
        if let Some(prev) = self.map.insert(key, entry) {
            self.stats.bytes -= prev.bytes;
        }
        self.stats.bytes += bytes;
        while self.stats.bytes > self.cap && self.map.len() > 1 {
            let Some((&oldest, _)) = self
                .map
                .iter()
                .filter(|(k, _)| **k != key)
                .min_by_key(|(_, c)| c.used)
            else {
                break;
            };
            if let Some(old) = self.map.remove(&oldest) {
                self.stats.bytes -= old.bytes;
                self.stats.evictions += 1;
            }
        }
        self.stats.peak_bytes = self.stats.peak_bytes.max(self.stats.bytes);
        layout
    }

    /// 条目数。
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.map.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_ctx(f: impl FnOnce(&egui::Context)) {
        let ctx = egui::Context::default();
        let mut f = Some(f);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            if let Some(f) = f.take() {
                f(ui.ctx());
            }
        });
        out.textures_delta.clear();
    }

    fn style() -> Style {
        Style {
            family: FontFamily::Proportional,
            size: 20.0,
            spacing: 1.4,
            color: Color32::WHITE,
        }
    }

    #[test]
    fn complex_graphemes_get_safe_ends_only_at_cluster_boundaries() {
        // 默认字体缺多数字形时由回退或替代字符绘制；安全边界仍须落在扩展字素边界上（ADR-034）。
        with_ctx(|ctx| {
            let s = style();
            let mut m = EguiMeasure::new(ctx, &s);
            for text in [
                "e\u{301}\u{302}👍🏽x",
                "👨\u{200D}👩\u{200D}👧🇨🇳🇯🇵a",
                "1\u{FE0F}\u{20E3}🏳️\u{200D}🌈b",
                "क्षत्रिय กำลัง",
            ] {
                let ends = super::super::segment::grapheme_ends(text);
                let safe = m.safe_ends(text, &ends);
                assert_eq!(safe.last().map(|s| s.byte), Some(text.len()), "{text:?}");
                let mut prev = (0, 0, 0);
                for s in &safe {
                    assert!(ends.contains(&s.byte), "{text:?} 边界 {}", s.byte);
                    assert!(s.byte > prev.0 && s.glyphs >= prev.1 && s.graphemes > prev.2);
                    prev = (s.byte, s.glyphs, s.graphemes);
                }
                assert_eq!(prev.2 as usize, ends.len());
            }
        });
    }

    #[test]
    fn safe_ends_follow_shaping_and_truncation_keeps_whole_glyphs() {
        with_ctx(|ctx| {
            let s = style();
            let mut m = EguiMeasure::new(ctx, &s);
            let text = "Ae\u{301}x";
            let ends = super::super::segment::grapheme_ends(text);
            assert_eq!(ends, [1, 4, 5]);
            let safe = m.safe_ends(text, &ends);
            assert_eq!(safe.last().map(|s| s.byte), Some(5));
            assert!(safe.iter().all(|s| ends.contains(&s.byte)));
            // 组合重音不会与 e 分开：不存在字节 2 或 3 的边界。
            assert!(safe.iter().all(|s| s.byte != 2 && s.byte != 3));
            let full = m.galley(text);
            for s in &safe {
                let cut = truncated(&full, s.glyphs);
                let prefix = m.galley(&text[..s.byte]);
                assert_eq!(
                    cut.rows[0].row.visuals.mesh.vertices.len(),
                    prefix.rows[0].row.visuals.mesh.vertices.len(),
                    "截断网格与前缀排版的字形数一致"
                );
            }
        });
    }

    #[test]
    fn cache_hits_ignore_progress_and_evict_by_bytes() {
        let mut cache = LayoutCache::new(4096);
        let s = style();
        let a = Key::new("甲", &s, 100.0, 50.0, 1.0, 1);
        let b = Key::new("甲", &s, 120.0, 50.0, 1.0, 1);
        let one = || layout::layout("甲乙", 10.0, 10.0, &mut layout::Cells);
        cache.get(a, one);
        cache.get(a, || unreachable!("命中"));
        cache.get(b, one);
        assert_eq!((cache.stats.builds, cache.stats.hits), (2, 1));
        let mut small = LayoutCache::new(1);
        small.get(a, one);
        small.get(b, one);
        assert_eq!((small.len(), small.stats.evictions), (1, 1));
        assert_ne!(Key::new("甲", &s, 100.0, 50.0, 1.5, 1), a);
        assert_ne!(Key::new("甲", &s, 100.0, 50.0, 1.0, 2), a);
    }
}

#[cfg(test)]
mod admission {
    use super::*;
    #[test]
    fn oversized_single_entry_remains_readable_without_residency() {
        let text = "行\n".repeat(768) + "出口";
        let mut cache = LayoutCache::new(65536);
        let style = Style {
            family: FontFamily::Proportional,
            size: 24.,
            spacing: 1.45,
            color: Color32::WHITE,
        };
        let key = Key::new(&text, &style, 212., 128., 1., 1);
        let active = cache.for_text(key, &text, true, || {
            layout::layout(&text, 212., 128., &mut layout::Cells)
        });
        assert_eq!(&text[active.lines.last().unwrap().range.clone()], "出口");
        assert_eq!((cache.len(), cache.stats.bytes), (0, 0));
    }
}
