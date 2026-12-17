use std::fmt;

/// 章节接纳、快照解码或迁移失败的位置和稳定分类。对应 UC-80、UC-82。
#[derive(Debug)]
pub struct Diagnostic {
    code: &'static str,
    chapter: Option<Box<str>>,
    node: Option<Box<str>>,
    field: Option<Box<str>>,
    position: Option<(usize, usize)>,
    detail: Box<str>,
}

impl Diagnostic {
    /// 错误分类，调用方可用它分组，无需解析报错文案。对应 UC-80、UC-82。
    #[must_use]
    pub fn code(&self) -> &'static str {
        self.code
    }
    /// 已有章节上下文时，返回所校验的章节 ID。对应 UC-80、UC-82。
    #[must_use]
    pub fn chapter(&self) -> Option<&str> {
        self.chapter.as_deref()
    }
    /// 静态错误所在节点，或失败操作的源等待点。对应 UC-80、UC-82。
    #[must_use]
    pub fn node(&self) -> Option<&str> {
        self.node.as_deref()
    }
    /// 出错字段、历史操作位置、选项 ID 或动作名。对应 UC-80、UC-82。
    #[must_use]
    pub fn field(&self) -> Option<&str> {
        self.field.as_deref()
    }
    /// 解析位置的行和列，均从 1 起算。对应 UC-80、UC-82。
    #[must_use]
    pub fn position(&self) -> Option<(usize, usize)> {
        self.position
    }

    pub(crate) fn new(code: &'static str, detail: impl Into<Box<str>>) -> Self {
        Self {
            code,
            chapter: None,
            node: None,
            field: None,
            position: None,
            detail: detail.into(),
        }
    }
    pub(crate) fn at(mut self, chapter: &str, node: Option<&str>, field: &str) -> Self {
        self.chapter = Some(chapter.into());
        self.node = node.map(Into::into);
        self.field = Some(field.into());
        self
    }
    pub(crate) fn located(mut self, line: usize, column: usize) -> Self {
        self.position = Some((line.max(1), column.max(1)));
        self
    }
    pub(crate) fn input(code: &'static str, prefix: &str) -> Self {
        let line = 1 + prefix.bytes().filter(|c| *c == b'\n').count();
        let column = 1 + prefix
            .rsplit('\n')
            .next()
            .unwrap_or_default()
            .chars()
            .count();
        Self::new(code, "input").located(line, column)
    }
}
impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code)?;
        if let Some((line, column)) = self.position {
            write!(f, " at {line}:{column}")?;
        }
        for (label, value) in [
            ("chapter", self.chapter()),
            ("node", self.node()),
            ("field", self.field()),
        ] {
            if let Some(id) = value {
                write!(f, " {label}={id}")?;
            }
        }
        write!(f, " {}", self.detail)
    }
}
impl std::error::Error for Diagnostic {}
