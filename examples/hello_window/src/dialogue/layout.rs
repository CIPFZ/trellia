//! 资料入口保留其单独的短尾修整。通用排版与 K2 回归共用引擎实现。
pub(super) use trellia::ui::text::Layout;
#[cfg(any(feature = "story", test))]
pub(super) use trellia::ui::text::layout;
#[cfg(feature = "story")]
use trellia::ui::text::{Line, can_break};
#[cfg(any(feature = "story", test))]
use trellia::ui::text::{Measure, grapheme_ends};
#[cfg(test)]
use trellia::ui::text::{Metrics, SafeEnd};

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
        let mut from = start;
        let gs: Vec<_> = grapheme_ends(&text[start..end])
            .into_iter()
            .map(|to| {
                let cluster = &text[from..start + to];
                from = start + to;
                cluster
            })
            .collect();
        // 优先在中间合法断开，两个片段都比原短尾长才值得改。
        let mut cuts: Vec<_> = (1..gs.len())
            .filter(|&n| {
                n.min(gs.len() - n) > last.graphemes as usize && can_break(gs[n - 1], gs[n])
            })
            .collect();
        cuts.sort_by_key(|&n| n.abs_diff(gs.len() - n));
        for n in cuts {
            let mid = start + gs[..n].iter().map(|g| g.len()).sum::<usize>();
            let pair = [start..mid, mid..end].map(|range| {
                let value = &text[range.clone()];
                let metrics = m.line(value);
                Line {
                    range,
                    width: metrics.width,
                    pitch: metrics.pitch,
                    overflow: false,
                    safe: m.safe_ends(value, &grapheme_ends(value)),
                }
            });
            out.measures += 2;
            if pair.iter().all(|l| l.width <= width && l.pitch <= height) {
                out.lines.splice(i - 1..=i, pair);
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
        use trellia::ui::text::Page;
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
