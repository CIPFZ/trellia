//! 段落排版：分段、断行、分页与逐字显示单元（ADR-031 第 3、4 条）。
//!
//! 只依赖 [`Measure`]。逻辑测试用固定度量，窗口用 egui 字体实测（`shaping` 模块）。

use std::ops::Range;

use super::segment::{can_break, grapheme_ends};

/// 一次不折行排版的实测结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Metrics {
    /// 行宽（UI 点）。
    pub width: f32,
    /// 行距（UI 点），含行间留白。
    pub pitch: f32,
}

/// 行内一个可安全显示到此为止的位置。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SafeEnd {
    /// 行内字节偏移（不含）。
    pub byte: usize,
    /// 整行排版结果中，显示到这里需要的前导字形数。
    pub glyphs: usize,
    /// 到这里为止的字素数（行内累计）。
    pub graphemes: u32,
}

/// 测量接口：同一字体、字号、缩放下的单行排版。
pub(crate) trait Measure {
    /// 不折行排版一行。
    fn line(&mut self, text: &str) -> Metrics;
    /// 从行内字素结束位置中选出可安全截断显示的位置。末项必须保留。
    fn safe_ends(&mut self, text: &str, grapheme_ends: &[usize]) -> Vec<SafeEnd>;
}

/// 断行后的一行。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Line {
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

/// 一页。
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Page {
    /// 本页的行下标范围。
    pub lines: Range<usize>,
    /// 本页可见字素总数。
    pub graphemes: u32,
    /// 本页覆盖的源字节范围（首行起点至末行终点）。
    pub source: Range<usize>,
}

/// 整段排版结果，与阅读进度无关。
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Layout {
    /// 全部行。
    pub lines: Vec<Line>,
    /// 全部页。
    pub pages: Vec<Page>,
    /// 测量调用次数（统计用）。
    pub measures: u32,
}

impl Layout {
    /// 估算占用的堆内存字节数（缓存上限用）。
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
    /// 返回 `(行下标, 字形数, 是否整行)` 序列，止于第一个未完整显示的行。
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

    /// 页内显示 `shown` 个字素时，最后一个完整显示单元的源字节终点。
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

    /// 以已显示的源字节终点重新定位：返回 `(页, 已显示字素数)`。
    /// 跨越锚点的合并单元整体显示，已显示的字素不会消失（K3）。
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
pub(crate) fn wrap(text: &str, max_width: f32, m: &mut impl Measure, out: &mut Layout) {
    let mut offset = 0;
    for par in text.split('\n') {
        wrap_paragraph(par, offset, max_width, m, out);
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
        let cands: Vec<usize> = breaks.iter().copied().filter(|&b| b >= start_g).collect();
        let (end_g, overflow) = match last_fitting(&cands, &mut fits) {
            Some(b) => (b, false),
            None => {
                // 没有合规断点：退回最远的字素边界；连一个字素都放不下时独占一行。
                let all: Vec<usize> = (start_g..gs.len()).collect();
                match last_fitting(&all, &mut fits) {
                    Some(b) => (b, false),
                    None => (start_g, true),
                }
            }
        };
        let end_b = trimmed(end_g);
        push_line(par, offset, start_b..end_b, overflow, m, out);
        start_g = end_g + 1;
        start_b = ends[end_g];
    }
}

/// 在升序候选中二分查找最后一个满足 `fits` 的项。宽度近似单调，结果总是实测合规的。
fn last_fitting(cands: &[usize], fits: &mut impl FnMut(usize) -> bool) -> Option<usize> {
    let (mut lo, mut hi) = (0usize, cands.len());
    let mut best = None;
    while lo < hi {
        let mid = (lo + hi) / 2;
        if fits(cands[mid]) {
            best = Some(cands[mid]);
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    best
}

/// 按可用高度分页，每页至少一行。
pub(crate) fn paginate(out: &mut Layout, max_height: f32) {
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

/// 排版整段：断行、逐行求安全边界、分页。
pub(crate) fn layout(text: &str, max_width: f32, max_height: f32, m: &mut impl Measure) -> Layout {
    let mut out = Layout::default();
    wrap(text, max_width, m, &mut out);
    paginate(&mut out, max_height);
    // UC-84 对活动布局按容量计费。只保留实际行和页，避免小标签各自
    // 持有 Vec 增长策略预留的多行、多页容量。
    #[cfg(feature = "story")]
    if text.len() <= 512 && out.lines.len() <= 128 {
        out.lines = out.lines.into_boxed_slice().into_vec();
        out.pages = out.pages.into_boxed_slice().into_vec();
    }
    out
}

/// UC-86。仅资料入口修整短尾。保持字节范围，所有改行都按实际字体重新测量。
#[cfg(feature = "story")]
pub(super) fn profile_layout(text: &str, width: f32, height: f32, m: &mut impl Measure) -> Layout {
    let mut out = layout(text, width, height, m);
    let [.., prev, last] = out.pages.as_mut_slice() else {
        return out;
    };
    if last.lines.len() != 1 || last.graphemes > 4 {
        return out;
    }
    let i = last.lines.start;
    let a = &out.lines[i - 1];
    let b = &out.lines[i];
    if a.range.end != b.range.start {
        return out;
    }
    if prev.lines.len() > 1 && a.pitch + b.pitch <= height {
        let n = a.safe.last().map_or(0, |s| s.graphemes);
        prev.graphemes -= n;
        last.graphemes += n;
        prev.lines.end -= 1;
        last.lines.start -= 1;
        prev.source.end = out.lines[i - 2].range.end;
        last.source.start = a.range.start;
    } else if prev.lines.len() == 1 {
        let start = a.range.start;
        let end = b.range.end;
        let gs = graphemes_of(&text[start..end]);
        // 优先在中间合法断开，两个片段都比原短尾长才值得改。
        let mut cuts: Vec<_> = (1..gs.len())
            .filter(|&n| {
                n.min(gs.len() - n) > last.graphemes as usize && can_break(gs[n - 1], gs[n])
            })
            .collect();
        cuts.sort_by_key(|&n| n.abs_diff(gs.len() - n));
        for n in cuts {
            let mid = start + gs[..n].iter().map(|g| g.len()).sum::<usize>();
            let mut pair = Layout::default();
            push_line(text, 0, start..mid, false, m, &mut pair);
            push_line(text, 0, mid..end, false, m, &mut pair);
            out.measures += pair.measures;
            if pair
                .lines
                .iter()
                .all(|l| l.width <= width && l.pitch <= height)
            {
                out.lines.splice(i - 1..=i, pair.lines);
                prev.source.end = mid;
                last.source.start = mid;
                prev.graphemes = n as u32;
                last.graphemes = (gs.len() - n) as u32;
                break;
            }
        }
    }
    out
}

/// 固定度量：每个字素一格宽，行距 1，所有字素边界都安全。用于隔离断行规则（K2 表）。
#[cfg(test)]
pub(crate) struct Cells;

#[cfg(test)]
impl Measure for Cells {
    fn line(&mut self, text: &str) -> Metrics {
        Metrics {
            width: grapheme_ends(text).len() as f32,
            pitch: 1.0,
        }
    }
    fn safe_ends(&mut self, _: &str, ends: &[usize]) -> Vec<SafeEnd> {
        ends.iter()
            .enumerate()
            .map(|(i, &byte)| SafeEnd {
                byte,
                glyphs: i + 1,
                graphemes: i as u32 + 1,
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str, width: f32) -> Vec<String> {
        let l = layout(text, width, f32::INFINITY, &mut Cells);
        l.lines
            .iter()
            .map(|l| text[l.range.clone()].to_owned())
            .collect()
    }

    #[test]
    fn k2_fixed_width_samples() {
        assert_eq!(rows("小狐说：“快跑！”", 5.0), ["小狐说：", "“快跑！”"]);
        assert_eq!(rows("甲乙（丙丁）", 3.0), ["甲乙", "（丙", "丁）"]);
        assert_eq!(rows("雨停了，走吧。", 3.0), ["雨停", "了，走", "吧。"]);
    }

    #[test]
    fn keeps_blank_lines_words_numbers_and_pairs() {
        assert_eq!(rows("甲\n\n乙", 5.0), ["甲", "", "乙"]);
        assert_eq!(rows("go home now", 7.0), ["go home", "now"]);
        assert_eq!(rows("约3.14米", 4.0), ["约", "3.14", "米"]);
        assert_eq!(rows("涨了50%啊", 4.0), ["涨了", "50%啊"]);
        assert_eq!(rows("他说……好", 3.0), ["他说", "……好"]);
        assert_eq!(rows("重20\u{A0}kg呢", 5.0), ["重", "20\u{A0}kg", "呢"]);
    }

    #[test]
    fn overlong_runs_split_at_graphemes_and_never_loop() {
        assert_eq!(rows("abcdefgh", 3.0), ["abc", "def", "gh"]);
        assert_eq!(rows("（（（", 1.0), ["（", "（", "（"]);
        let l = layout("字", 0.5, f32::INFINITY, &mut Cells);
        assert_eq!(l.lines.len(), 1);
        assert!(l.lines[0].overflow);
        assert_eq!(rows("e\u{301}e\u{301}e\u{301}", 1.0).len(), 3);
    }

    #[test]
    fn complex_graphemes_survive_wrapping_paging_and_reveal() {
        // 组合重音、ZWJ 家庭、彩虹旗、区域与标签旗帜、键帽、印度系连字和泰文混排（ADR-034）。
        let text = "开e\u{301}\u{302}👨\u{200D}👩\u{200D}👧🏳️\u{200D}🌈🇨🇳🇯🇵\
                    🏴\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}\
                    1\u{FE0F}\u{20E3}क्षत्रिय กำลัง，“再见”！";
        let ends = grapheme_ends(text);
        for width in 1..=12 {
            for height in [1.0, 2.0, 3.0, f32::INFINITY] {
                let l = layout(text, width as f32, height, &mut Cells);
                for line in &l.lines {
                    assert!(
                        ends.contains(&line.range.end),
                        "宽 {width} 行尾 {} 切开了字素",
                        line.range.end
                    );
                }
                for page in &l.pages {
                    assert!(page.source.start == 0 || ends.contains(&page.source.start));
                }
                // 逐字显示：每个可见终点都在字素边界上，且单调。
                let mut last = 0;
                for (p, page) in l.pages.iter().enumerate() {
                    for shown in 0..=page.graphemes {
                        let end = l.shown_end(p, shown);
                        assert!(end >= last && (end == 0 || ends.contains(&end)));
                        last = end;
                        // 以该终点重新定位后，已显示的字素不会消失。
                        let (lp, ls) = l.locate(end);
                        assert!(l.shown_end(lp, ls) >= end);
                    }
                }
                assert_eq!(last, text.len());
            }
        }
    }

    #[test]
    fn pages_and_anchor_relocation() {
        let text = "一二三四五六七八九十";
        let l = layout(text, 3.0, 2.0, &mut Cells);
        assert_eq!(l.pages.len(), 2);
        assert_eq!(l.pages[0].graphemes, 6);
        assert_eq!(l.pages[1].graphemes, 4);
        assert_eq!(l.shown_end(0, 4), 12);
        // 窄 → 宽：已显示 4 字仍可见；恰在页尾保持本页。
        let wide = layout(text, 5.0, 1.0, &mut Cells);
        assert_eq!(wide.locate(12), (0, 4));
        assert_eq!(wide.locate(15), (0, 5));
        assert_eq!(wide.locate(18), (1, 1));
        assert_eq!(wide.locate(0), (0, 0));
        let vis = l.visible_lines(0, 4);
        assert_eq!(vis, [(0, usize::MAX, true), (1, 1, false)]);
    }
}

#[cfg(test)]
mod preview_tests {
    use super::*;

    #[test]
    fn f3_trim_whole_graphemes_only() {
        let text = "x\u{0600}   ";
        for width in [0., 1., 100.] {
            let result = layout(text, width, 1., &mut Cells);
            let mut shown = String::new();
            for line in result.lines {
                shown.push_str(&text[line.range]);
            }
            assert_eq!(shown, "x\u{0600} ");
        }
    }

    #[cfg(feature = "story")]
    #[test]
    fn f3_active_body_and_label_layouts_fit_64_kib() {
        use crate::dialogue::shaping::Key;
        let fixed = size_of::<Layout>() + size_of::<Key>() + 32;
        // 正文与同组选项各 128 个单位、512 字节。每单位至多一行，
        // 选项不分页，每个 SafeEnd 至少消耗一个源字节。
        let bound = 256 * size_of::<Line>()
            + 160 * size_of::<Page>()
            + 1024 * size_of::<SafeEnd>()
            + 33 * fixed
            + 1024;
        assert!(bound <= 64 * 1024);
        let charge = |text: &str, height| {
            let l = layout(text, 0., height, &mut Cells);
            let units: usize = text
                .split('\n')
                .map(|p| grapheme_ends(p).len().max(1))
                .sum();
            assert_eq!(l.lines.len(), units);
            assert!(l.lines.capacity() <= units);
            assert!(l.pages.capacity() <= if height.is_infinite() { 1 } else { units });
            assert!(l.lines.iter().map(|r| r.safe.capacity()).sum::<usize>() <= text.len());
            l.heap_bytes() + fixed + text.len()
        };
        let cluster = "e\u{fe0f}";
        let total =
            charge(&cluster.repeat(128), 1.) + 32 * charge(&cluster.repeat(4), f32::INFINITY);
        assert!(total <= bound);
        charge(&("x".repeat(120) + &"\n".repeat(8)), 1.);
        charge("x\n\nA\n", 1.);
    }
}
