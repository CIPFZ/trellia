//! 扩展字素切分与断行类别（ADR-031 第 3 条，ADR-034）。
//!
//! 字素边界完全交给 unicode-segmentation 的扩展字素簇（UAX #29）；本模块只补中文禁则
//! 与中英数字混排的断行类别，未声明完整实现 UAX #14。

use unicode_segmentation::UnicodeSegmentation;

/// 返回每个扩展字素簇的结束字节偏移，按升序排列，最后一项等于 `text.len()`。空串返回空表。 对应 UC-25、UC-83。
#[must_use]
pub fn grapheme_ends(text: &str) -> Vec<usize> {
    text.grapheme_indices(true)
        .map(|(start, g)| start + g.len())
        .collect()
}

/// 断行类别（UAX #14 的极小子集，含 K2 中文禁则）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BreakClass {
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
fn break_class(grapheme: &str) -> BreakClass {
    grapheme
        .chars()
        .next()
        .map_or(BreakClass::Ideographic, class_of_char)
}

/// 两个相邻字素之间是否允许断行（K2 断行与溢出第 2、3 条）。 对应 UC-25、UC-83。
#[must_use]
pub fn can_break(prev: &str, next: &str) -> bool {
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
