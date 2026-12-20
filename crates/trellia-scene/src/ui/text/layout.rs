//! 段落排版：分段、断行、分页与逐字显示单元（ADR-031 第 3、4 条）。
//!
//! 只依赖 [`Measure`]。逻辑测试用固定度量，窗口用 egui 字体实测（`shaping` 模块）。

use std::ops::Range;

use super::segment::{can_break, grapheme_ends};

/// 一次不折行排版的实测结果。 对应 UC-25、UC-83。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    /// 行宽（UI 点）。
    pub width: f32,
    /// 行距（UI 点），含行间留白。
    pub pitch: f32,
}

/// 行内一个可安全显示到此为止的位置。 对应 UC-25、UC-83。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SafeEnd {
    /// 行内字节偏移（不含）。
    pub byte: usize,
    /// 整行排版结果中，显示到这里需要的前导字形数。
    pub glyphs: usize,
    /// 到这里为止的字素数（行内累计）。
    pub graphemes: u32,
}

/// 测量接口：同一字体、字号、缩放下的单行排版。 对应 UC-25、UC-83。
pub trait Measure {
    /// 不折行排版一行。 对应 UC-25、UC-83。
    fn line(&mut self, text: &str) -> Metrics;
    /// 从行内字素结束位置中选出可安全截断显示的位置。末项必须保留。 对应 UC-25、UC-83。
    fn safe_ends(&mut self, text: &str, grapheme_ends: &[usize]) -> Vec<SafeEnd>;
}

/// 断行后的一行。 对应 UC-25、UC-83。
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// 源文本字节范围，不含行尾空白与换行符。
    pub range: Range<usize>,
    /// 实测行宽。
    pub width: f32,
    /// 实测行距。
    pub pitch: f32,
    /// 单个字素已超出可用宽度。
    pub overflow: bool,
    /// 可安全显示的位置，按字节升序，末项等于整行。
    pub safe: Vec<SafeEnd>,
}

/// 一页。 对应 UC-25、UC-83。
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// 本页的行下标范围。
    pub lines: Range<usize>,
    /// 本页可见字素总数。
    pub graphemes: u32,
    /// 本页覆盖的源字节范围（首行起点至末行终点）。
    pub source: Range<usize>,
}

/// 整段排版结果，与阅读进度无关。 对应 UC-25、UC-83。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    /// 全部行。
    pub lines: Vec<Line>,
    /// 全部页。
    pub pages: Vec<Page>,
    /// 测量调用次数（统计用）。
    pub measures: u32,
}

impl Layout {
    /// 估算占用的堆内存字节数（缓存上限用）。 对应 UC-25、UC-83。
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.lines.capacity() * size_of::<Line>()
            + self
                .lines
                .iter()
                .map(|l| l.safe.capacity() * size_of::<SafeEnd>())
                .sum::<usize>()
            + self.pages.capacity() * size_of::<Page>()
    }

    /// 页内第 `shown` 个字素之后，每行应显示到的位置。
    /// 返回 `(行下标, 字形数, 是否整行)` 序列，止于第一个未完整显示的行。 对应 UC-25、UC-83。
    #[must_use]
    pub fn visible_lines(&self, page: usize, shown: u32) -> Vec<(usize, usize, bool)> {
        let mut out = Vec::new();
        let Some(page) = self.pages.get(page) else {
            return out;
        };
        let mut before = 0u32;
        for idx in page.lines.clone() {
            let line = &self.lines[idx];
            let total = line.safe.last().map_or(0, |s| s.graphemes);
            if before + total <= shown {
                out.push((idx, usize::MAX, true));
                before += total;
                continue;
            }
            let glyphs = line
                .safe
                .iter()
                .take_while(|s| before + s.graphemes <= shown)
                .last()
                .map_or(0, |s| s.glyphs);
            out.push((idx, glyphs, false));
            break;
        }
        out
    }

    /// 页内显示 `shown` 个字素时，最后一个完整显示单元的源字节终点。 对应 UC-25、UC-83。
    #[must_use]
    pub fn shown_end(&self, page: usize, shown: u32) -> usize {
        let Some(p) = self.pages.get(page) else {
            return 0;
        };
        let mut end = p.source.start;
        let mut before = 0u32;
        for idx in p.lines.clone() {
            let line = &self.lines[idx];
            for s in &line.safe {
                if before + s.graphemes <= shown {
                    end = line.range.start + s.byte;
                } else {
                    return end;
                }
            }
            before += line.safe.last().map_or(0, |s| s.graphemes);
        }
        end
    }

    /// 刚翻页、尚未显示第一字时，页首与前一页末尾可能是同一字节位置。
    /// 此时传 `after_turn = true`，优先保留新页。对应 UC-25、UC-83。
    #[must_use]
    pub fn locate_position(&self, anchor: usize, after_turn: bool) -> (usize, u32) {
        let (page, shown) = self.locate(anchor);
        if after_turn
            && self
                .pages
                .get(page + 1)
                .is_some_and(|p| p.source.start == anchor)
        {
            (page + 1, 0)
        } else {
            (page, shown)
        }
    }

    /// 以已显示的源字节终点重新定位：返回 `(页, 已显示字素数)`。
    /// 跨越锚点的合并单元整体显示，已显示的字素不会消失（K3）。 对应 UC-25、UC-83。
    #[must_use]
    pub fn locate(&self, anchor: usize) -> (usize, u32) {
        let Some(page) = self
            .pages
            .iter()
            .position(|p| anchor <= p.source.end)
            .or(self.pages.len().checked_sub(1))
        else {
            return (0, 0);
        };
        let p = &self.pages[page];
        if anchor <= p.source.start {
            return (page, 0);
        }
        let mut before = 0u32;
        for idx in p.lines.clone() {
            let line = &self.lines[idx];
            if anchor <= line.range.start {
                return (page, before);
            }
            for s in &line.safe {
                if line.range.start + s.byte >= anchor {
                    return (page, before + s.graphemes);
                }
            }
            before += line.safe.last().map_or(0, |s| s.graphemes);
        }
        (page, p.graphemes)
    }
}

fn graphemes_of(text: &str) -> Vec<&str> {
    let mut start = 0;
    grapheme_ends(text)
        .into_iter()
        .map(|end| {
            let g = &text[start..end];
            start = end;
            g
        })
        .collect()
}

/// 断行：每段以实测宽度选择最远的合法断点。返回各段的行（源字节范围与实测值）。
fn wrap(text: &str, max_width: f32, m: &mut impl Measure, out: &mut Layout) {
    let mut offset = 0;
    for par in text.split('\n') {
        wrap_paragraph(
            par.strip_suffix('\r').unwrap_or(par),
            offset,
            max_width,
            m,
            out,
        );
        offset += par.len() + 1;
    }
}

fn push_line(
    par: &str,
    offset: usize,
    range: Range<usize>,
    overflow: bool,
    m: &mut impl Measure,
    out: &mut Layout,
) {
    let text = &par[range.clone()];
    out.measures += 1;
    let metrics = m.line(text);
    let ends = grapheme_ends(text);
    let safe = if ends.is_empty() {
        Vec::new()
    } else {
        m.safe_ends(text, &ends)
    };
    out.lines.push(Line {
        range: offset + range.start..offset + range.end,
        width: metrics.width,
        pitch: metrics.pitch,
        overflow,
        safe,
    });
}

fn wrap_paragraph(
    par: &str,
    offset: usize,
    max_width: f32,
    m: &mut impl Measure,
    out: &mut Layout,
) {
    if par.is_empty() {
        push_line(par, offset, 0..0, false, m, out);
        return;
    }
    let gs = graphemes_of(par);
    // ends[i] 为第 i 个字素的结束字节；breaks 为可断位置（字素下标，断在其后）。
    let mut ends = Vec::with_capacity(gs.len());
    let mut acc = 0;
    for g in &gs {
        acc += g.len();
        ends.push(acc);
    }
    let breaks: Vec<usize> = (0..gs.len() - 1)
        .filter(|&i| can_break(gs[i], gs[i + 1]))
        .chain(std::iter::once(gs.len() - 1))
        .collect();
    // 字素的末尾可能恰好是空白标量，如 U+0600 + 空格。
    // 只移除整簇空白，不能按标量 trim_end 切断字素。
    let mut visible = 0;
    let trimmed_ends: Vec<_> = gs
        .iter()
        .zip(&ends)
        .map(|(g, &end)| {
            if !g.chars().all(char::is_whitespace) {
                visible = end;
            }
            visible
        })
        .collect();
    let mut start_g = 0usize;
    let mut start_b = 0usize;
    while start_g < gs.len() {
        let trimmed = |end_g: usize| start_b.max(trimmed_ends[end_g]);
        let mut fits = |end_g: usize| {
            out.measures += 1;
            m.line(&par[start_b..trimmed(end_g)]).width <= max_width
        };
        // 先限制搜索距离，避免窄窗下每一行都实测剩余长段甚至整条 URL。
        // 最远合规断点放不下时退回完整字素。一个字素也放不下则标记溢出。
        let (end_g, overflow) = match last_fitting(start_g, gs.len(), &mut fits) {
            Some(limit) => {
                let legal = breaks[..breaks.partition_point(|&b| b <= limit)]
                    .last()
                    .copied()
                    .filter(|&b| b >= start_g && (b == limit || fits(b)));
                (legal.unwrap_or(limit), false)
            }
            None => (start_g, true),
        };
        let end_b = trimmed(end_g);
        push_line(par, offset, start_b..end_b, overflow, m, out);
        start_g = end_g + 1;
        start_b = ends[end_g];
    }
}

/// 倍增测量字素数，首次超宽后只在上次合规长度与当前长度之间二分。
fn last_fitting(start: usize, len: usize, fits: &mut impl FnMut(usize) -> bool) -> Option<usize> {
    let mut lo = 0;
    let mut hi = 1;
    while fits(start + hi - 1) {
        lo = hi;
        if hi == len - start {
            return Some(len - 1);
        }
        hi = (2 * hi).min(len - start);
    }
    while lo + 1 < hi {
        let mid = (lo + hi) / 2;
        if fits(start + mid - 1) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    lo.checked_sub(1).map(|i| start + i)
}

/// 按可用高度分页，每页至少一行。
fn paginate(out: &mut Layout, max_height: f32) {
    out.pages.clear();
    let mut start = 0;
    while start < out.lines.len() {
        let mut end = start;
        let mut height = 0.0;
        while end < out.lines.len() && (end == start || height + out.lines[end].pitch <= max_height)
        {
            height += out.lines[end].pitch;
            end += 1;
        }
        let graphemes = out.lines[start..end]
            .iter()
            .map(|l| l.safe.last().map_or(0, |s| s.graphemes))
            .sum();
        out.pages.push(Page {
            lines: start..end,
            graphemes,
            source: out.lines[start].range.start..out.lines[end - 1].range.end,
        });
        start = end;
    }
}

/// 排版整段：断行、逐行求安全边界、分页。 对应 UC-25、UC-83。
#[must_use]
pub fn layout(text: &str, max_width: f32, max_height: f32, m: &mut impl Measure) -> Layout {
    let mut out = Layout::default();
    wrap(text, max_width, m, &mut out);
    paginate(&mut out, max_height);
    // UC-84 对活动布局按容量计费。只保留实际行和页，避免小标签各自
    // 持有 Vec 增长策略预留的多行、多页容量。
    if text.len() <= 512 && out.lines.len() <= 128 {
        out.lines = out.lines.into_boxed_slice().into_vec();
        out.pages = out.pages.into_boxed_slice().into_vec();
    }
    out
}
