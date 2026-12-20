//! 自绘控件可单独使用的段落排版、分页和安全字形边界。对应 UC-25、UC-83。
//! 一般阅读面板使用 [`super::TextReader`] 即可。

mod layout;
mod segment;
mod shaping;
pub use layout::{Layout, Line, Measure, Metrics, Page, SafeEnd, layout};
pub use segment::{can_break, grapheme_ends};
pub use shaping::{EguiMeasure, ParagraphStyle, line_job, measure, truncated};
