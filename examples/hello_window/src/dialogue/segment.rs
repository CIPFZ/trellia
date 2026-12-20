//! 旧阅读器共用引擎的扩展字素与中文断行规则。

#[cfg(test)]
use trellia::ui::text::can_break;
pub(super) use trellia::ui::text::grapheme_ends;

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
            // 印度系连字、泰文元音、Prepend：旧的受限切分会多切（ADR-034 回归）。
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
