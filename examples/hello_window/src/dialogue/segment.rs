//! 扩展字素切分与断行类别（ADR-031 第 3 条，ADR-032）。
//!
//! 字素边界完全交给 unicode-segmentation 的扩展字素簇（UAX #29）；本模块只补中文禁则
//! 与中英数字混排的断行类别，未声明完整实现 UAX #14。

use unicode_segmentation::UnicodeSegmentation;

/// 返回每个扩展字素簇的结束字节偏移，按升序排列，最后一项等于 `text.len()`。空串返回空表。
pub(crate) fn grapheme_ends(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(start, g)| start + g.len())
        .collect()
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
    fn extended_graphemes_are_never_split() {
        assert!(grapheme_ends("").is_empty());
        let cases: &[(&str, &[&str])] = &[
            ("a\r\nb", &["a", "\r\n", "b"]),
            ("x\u{0}y", &["x", "\u{0}", "y"]),
            // 组合附加符号：单个、叠加多个、开头孤立。
            (
                "e\u{301}\u{302}\u{303}字",
                &["e\u{301}\u{302}\u{303}", "字"],
            ),
            ("\u{301}a", &["\u{301}", "a"]),
            ("か\u{3099}き", &["か\u{3099}", "き"]),
            // 表情：肤色、变体选择符、ZWJ 家庭、彩虹旗、键帽。
            ("👍🏽x", &["👍🏽", "x"]),
            ("❤️。", &["❤️", "。"]),
            (
                "👨\u{200D}👩\u{200D}👧\u{200D}👦",
                &["👨\u{200D}👩\u{200D}👧\u{200D}👦"],
            ),
            ("🏳️\u{200D}🌈", &["🏳️\u{200D}🌈"]),
            ("1\u{FE0F}\u{20E3}#", &["1\u{FE0F}\u{20E3}", "#"]),
            ("a\u{200D}b", &["a\u{200D}", "b"]),
            // 区域旗帜成对，奇数个时末尾单独；标签旗帜整体。
            ("🇯🇵🇨🇳🇺", &["🇯🇵", "🇨🇳", "🇺"]),
            (
                "🏴\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}字",
                &[
                    "🏴\u{E0067}\u{E0062}\u{E0073}\u{E0063}\u{E0074}\u{E007F}",
                    "字",
                ],
            ),
            // 谚文音节与字母组合。
            ("한글", &["한", "글"]),
            (
                "\u{1100}\u{1161}\u{11A8}a",
                &["\u{1100}\u{1161}\u{11A8}", "a"],
            ),
            // 印度系连字、泰文元音、Prepend：旧的受限切分会多切（ADR-032 回归）。
            ("क्षत्रिय", &["क्ष", "त्रि", "य"]),
            ("กำลัง", &["กำ", "ลั", "ง"]),
            ("நி", &["நி"]),
            ("\u{0600}\u{0661}", &["\u{0600}\u{0661}"]),
        ];
        for (text, want) in cases {
            assert_eq!(&split(text), want, "{text:?}");
        }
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
