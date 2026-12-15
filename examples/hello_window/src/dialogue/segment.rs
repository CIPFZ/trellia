//! 受限的扩展字素切分与断行类别（ADR-031 第 2、3 条）。
//!
//! 只覆盖横排中文、常见繁体、中英数字混排、组合重音、表情序列和区域旗帜。
//! 未声明完整实现 UAX #29 与 UAX #14。

/// 字素簇的切分属性（UAX #29 的子集）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gcb {
    Cr,
    Lf,
    Control,
    Extend,
    Zwj,
    RegionalIndicator,
    Pictographic,
    HangulL,
    HangulV,
    HangulT,
    HangulLv,
    HangulLvt,
    Other,
}

fn in_ranges(c: u32, ranges: &[(u32, u32)]) -> bool {
    ranges.iter().any(|&(a, b)| (a..=b).contains(&c))
}

const EXTEND: &[(u32, u32)] = &[
    (0x0300, 0x036F),
    (0x0483, 0x0489),
    (0x0591, 0x05BD),
    (0x0610, 0x061A),
    (0x064B, 0x065F),
    (0x1AB0, 0x1AFF),
    (0x1DC0, 0x1DFF),
    (0x200C, 0x200C),
    (0x20D0, 0x20FF),
    (0x302A, 0x302F),
    (0x3099, 0x309A),
    (0xFE00, 0xFE0F),
    (0xFE20, 0xFE2F),
    (0x1F3FB, 0x1F3FF),
    (0xE0020, 0xE007F),
    (0xE0100, 0xE01EF),
];

const PICTOGRAPHIC: &[(u32, u32)] = &[
    (0x00A9, 0x00A9),
    (0x00AE, 0x00AE),
    (0x203C, 0x203C),
    (0x2049, 0x2049),
    (0x2122, 0x2122),
    (0x2139, 0x2139),
    (0x2194, 0x2199),
    (0x21A9, 0x21AA),
    (0x231A, 0x231B),
    (0x2328, 0x2328),
    (0x23CF, 0x23CF),
    (0x23E9, 0x23F3),
    (0x23F8, 0x23FA),
    (0x24C2, 0x24C2),
    (0x25AA, 0x25AB),
    (0x25B6, 0x25B6),
    (0x25C0, 0x25C0),
    (0x25FB, 0x25FE),
    (0x2600, 0x27BF),
    (0x2934, 0x2935),
    (0x2B05, 0x2B07),
    (0x2B1B, 0x2B1C),
    (0x2B50, 0x2B50),
    (0x2B55, 0x2B55),
    (0x3030, 0x3030),
    (0x303D, 0x303D),
    (0x3297, 0x3297),
    (0x3299, 0x3299),
    (0x1F000, 0x1F1E5),
    (0x1F200, 0x1F3FA),
    (0x1F400, 0x1FAFF),
    (0x1FC00, 0x1FFFD),
];

fn gcb(ch: char) -> Gcb {
    let c = ch as u32;
    match c {
        0x0D => Gcb::Cr,
        0x0A => Gcb::Lf,
        0x200D => Gcb::Zwj,
        0x1F1E6..=0x1F1FF => Gcb::RegionalIndicator,
        0x1100..=0x115F | 0xA960..=0xA97C => Gcb::HangulL,
        0x1160..=0x11A7 | 0xD7B0..=0xD7C6 => Gcb::HangulV,
        0x11A8..=0x11FF | 0xD7CB..=0xD7FB => Gcb::HangulT,
        0xAC00..=0xD7A3 if (c - 0xAC00).is_multiple_of(28) => Gcb::HangulLv,
        0xAC00..=0xD7A3 => Gcb::HangulLvt,
        0x00..=0x1F | 0x7F..=0x9F | 0x00AD | 0x200B | 0x200E | 0x200F | 0x2028..=0x202E => {
            Gcb::Control
        }
        0x2060..=0x2064 | 0xFEFF => Gcb::Control,
        _ if in_ranges(c, EXTEND) => Gcb::Extend,
        _ if in_ranges(c, PICTOGRAPHIC) => Gcb::Pictographic,
        _ => Gcb::Other,
    }
}

/// 返回每个扩展字素簇的结束字节偏移，按升序排列，最后一项等于 `text.len()`。
///
/// 空串返回空表。规则顺序对应 UAX #29 GB3～GB13 的子集。
pub(crate) fn grapheme_ends(text: &str) -> Vec<usize> {
    let mut ends = Vec::new();
    let mut prev: Option<Gcb> = None;
    // GB11：当前簇以象形符号开头，之后只有 Extend，再接 ZWJ。
    let mut pict_seq = false;
    let mut ri_run = 0usize;
    for (i, ch) in text.char_indices() {
        let cur = gcb(ch);
        if let Some(p) = prev {
            let joined = match (p, cur) {
                (Gcb::Cr, Gcb::Lf) => true,
                (Gcb::Cr | Gcb::Lf | Gcb::Control, _) | (_, Gcb::Cr | Gcb::Lf | Gcb::Control) => {
                    false
                }
                (Gcb::HangulL, Gcb::HangulL | Gcb::HangulV | Gcb::HangulLv | Gcb::HangulLvt)
                | (Gcb::HangulLv | Gcb::HangulV, Gcb::HangulV | Gcb::HangulT)
                | (Gcb::HangulLvt | Gcb::HangulT, Gcb::HangulT) => true,
                (_, Gcb::Extend | Gcb::Zwj) => true,
                (Gcb::Zwj, Gcb::Pictographic) => pict_seq,
                (Gcb::RegionalIndicator, Gcb::RegionalIndicator) => ri_run % 2 == 1,
                _ => false,
            };
            if !joined {
                ends.push(i);
            }
            // 更新 GB11 与 GB12/13 的上下文。
            pict_seq = match cur {
                Gcb::Pictographic => true,
                Gcb::Extend | Gcb::Zwj => pict_seq && p != Gcb::Zwj,
                _ => false,
            };
            ri_run = if cur == Gcb::RegionalIndicator {
                ri_run + 1
            } else {
                0
            };
        } else {
            pict_seq = cur == Gcb::Pictographic;
            ri_run = usize::from(cur == Gcb::RegionalIndicator);
        }
        prev = Some(cur);
    }
    if !text.is_empty() {
        ends.push(text.len());
    }
    ends
}

/// 断行类别（UAX #14 的极小子集，含 K2 中文禁则）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BreakClass {
    /// 行尾禁止：开括号、开引号。
    Open,
    /// 行首禁止：句读、闭括号、闭引号。
    Close,
    /// 英文分隔符（`.` `,` `:` 等）：前不断，后接字母数字时不断。
    Infix,
    /// 成对不拆的省略号与破折号。
    Inseparable,
    /// 拉丁字母与其他单词内字符。
    Alpha,
    /// 数字。
    Numeric,
    /// 数字后缀（%、‰、°）。
    Postfix,
    /// 数字前缀（$、¥、€、£）。
    Prefix,
    /// 空白，之后可断。
    Space,
    /// 不可断空格与连接符，两侧都不断。
    Glue,
    /// 断在其后（连字符）。
    After,
    /// 表意文字、假名、谚文、表情与其他可两侧断行的字符。
    Ideographic,
}

fn class_of_char(ch: char) -> BreakClass {
    use BreakClass as B;
    match ch {
        '（' | '《' | '【' | '「' | '『' | '“' | '‘' | '〈' | '〔' | '［' | '｛' | '(' | '['
        | '{' | '〖' => B::Open,
        '，' | '。' | '！' | '？' | '：' | '；' | '、' | '）' | '》' | '】' | '」' | '』' | '”'
        | '’' | '〉' | '〕' | '］' | '｝' | '．' | '・' | '〗' | 'ー' | '々' | ')' | ']' | '}'
        | '!' | '?' | ';' => B::Close,
        '.' | ',' | ':' | '/' => B::Infix,
        '…' | '—' | '‥' => B::Inseparable,
        '%' | '‰' | '°' | '℃' => B::Postfix,
        '$' | '¥' | '€' | '£' | '￥' => B::Prefix,
        '\u{00A0}' | '\u{202F}' | '\u{2060}' | '\u{FEFF}' | '\u{2007}' => B::Glue,
        '-' | '\u{00AD}' => B::After,
        '\'' | '"' | '_' | '&' | '#' | '@' => B::Alpha,
        c if c.is_whitespace() => B::Space,
        c if c.is_ascii_digit() => B::Numeric,
        c if c.is_alphabetic() && (c as u32) < 0x2E80 => B::Alpha,
        _ => B::Ideographic,
    }
}

/// 一个字素簇的断行类别，按首个标量判断。
pub(crate) fn break_class(grapheme: &str) -> BreakClass {
    grapheme
        .chars()
        .next()
        .map_or(BreakClass::Ideographic, class_of_char)
}

/// 两个相邻字素之间是否允许断行（K2 断行与溢出第 2、3 条）。
pub(crate) fn can_break(prev: &str, next: &str) -> bool {
    use BreakClass as B;
    let (a, b) = (break_class(prev), break_class(next));
    match (a, b) {
        (B::Glue, _) | (_, B::Glue) => false,
        (_, B::Space | B::Close | B::Infix | B::Postfix | B::After) => false,
        (B::Space, _) => true,
        (B::Open | B::Prefix, _) => false,
        (B::Inseparable, B::Inseparable) => prev != next,
        (B::Alpha | B::Numeric | B::Infix, B::Alpha | B::Numeric) => false,
        (B::Alpha | B::Numeric, B::Open) => !next.is_ascii(),
        (B::Numeric, B::Prefix) | (B::Postfix, B::Numeric) => false,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(text: &str) -> Vec<&str> {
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

    #[test]
    fn k2_six_graphemes_and_safe_byte_ends() {
        let text = "小狐e\u{301}👩\u{200D}🌾🇨🇳！";
        assert_eq!(text.len(), 31);
        assert_eq!(text.chars().count(), 10);
        assert_eq!(grapheme_ends(text), [3, 6, 9, 20, 28, 31]);
    }

    #[test]
    fn segmentation_covers_target_scope() {
        assert!(grapheme_ends("").is_empty());
        assert_eq!(split("a\r\nb"), ["a", "\r\n", "b"]);
        assert_eq!(split("👍🏽x"), ["👍🏽", "x"]);
        assert_eq!(split("❤️。"), ["❤️", "。"]);
        assert_eq!(split("🇯🇵🇨🇳🇺"), ["🇯🇵", "🇨🇳", "🇺"]);
        assert_eq!(split("👨‍👩‍👧"), ["👨‍👩‍👧"]);
        // ZWJ 之后不是象形符号时不连接（GB11 前提不满足）。
        assert_eq!(split("a\u{200D}b"), ["a\u{200D}", "b"]);
        assert_eq!(split("か\u{3099}き"), ["か\u{3099}", "き"]);
        assert_eq!(split("한글"), ["한", "글"]);
        assert_eq!(
            split("\u{1100}\u{1161}\u{11A8}a"),
            ["\u{1100}\u{1161}\u{11A8}", "a"]
        );
        assert_eq!(split("x\u{0}y"), ["x", "\u{0}", "y"]);
        // 开头的孤立组合符号自成一簇。
        assert_eq!(split("\u{301}a"), ["\u{301}", "a"]);
    }

    #[test]
    fn kinsoku_and_mixed_breaks() {
        assert!(!can_break("说", "："));
        assert!(can_break("：", "“"));
        assert!(!can_break("“", "快"));
        assert!(!can_break("跑", "！"));
        assert!(!can_break("！", "”"));
        assert!(!can_break("…", "…"));
        assert!(!can_break("—", "—"));
        assert!(can_break("…", "—"));
        assert!(!can_break("3", "."));
        assert!(!can_break(".", "1"));
        assert!(!can_break("5", "%"));
        assert!(!can_break("¥", "5"));
        assert!(!can_break("w", "o"));
        assert!(!can_break("20", "\u{00A0}"));
        assert!(!can_break("\u{00A0}", "kg"));
        assert!(can_break(" ", "w"));
        assert!(!can_break(" ", "，"));
        assert!(!can_break("f", "("));
        assert!(can_break("f", "（"));
        assert!(!can_break("w", " "));
        assert!(can_break("字", "A"));
        assert!(can_break("A", "字"));
        assert!(can_break("👩\u{200D}🌾", "字"));
        assert!(can_break("e\u{301}", "字"));
    }
}
