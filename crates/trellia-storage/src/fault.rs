use std::{fmt, io};

/// UC-88。失败发生的操作。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Stage {
    /// 校验单名。
    Name,
    /// 打开或核对根。
    Root,
    /// 列举。
    List,
    /// 观察对象。
    Inspect,
    /// 限量读取。
    Read,
    /// 复核对象。
    Recheck,
    /// 取锁或复核独占。
    Lock,
    /// 显式释放。
    Unlock,
    /// 核对计划。
    Plan,
    /// 独占创建临时件。
    CreateTemp,
    /// 写入计划字节。
    Write,
    /// 同步临时件。
    FileSync,
    /// 关闭写句柄后重新核实。
    Prepare,
    /// 发布前复核与无覆盖链接。
    Link,
    /// 正式复读。
    Verify,
    /// 目录同步前后的最终复核。
    Confirm,
    /// 清理本次临时名。
    Cleanup,
    /// 调用方在链接后停止。
    Stop,
    /// 目录同步。
    Sync,
}

/// UC-88。可供宿主分支处理的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Reason {
    /// 无效单名。
    InvalidName,
    /// 无效根路径。
    InvalidPath,
    /// 文件类型不符或存在链接跳转。
    InvalidType,
    /// 缺失。
    Missing,
    /// 超限或预算不可表示。
    Limit,
    /// 根、对象或锁约束不再符合预期。
    Changed,
    /// 独占冲突。
    Busy,
    /// 新建时名字已存在。
    Conflict,
    /// 权限不足或只读文件系统。
    Denied,
    /// 能力不足。
    Unsupported,
    /// 与计划字节不符。
    Mismatch,
    /// 链接后由宿主显式停止。
    Stopped,
    /// 其他系统错误。
    Io,
}

/// UC-88。保留可取得的原始 I/O 信息，不含路径或内容。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Fault {
    /// 出错操作。
    pub stage: Stage,
    /// 可区分的失败原因。
    pub reason: Reason,
    /// 系统提供的错误类别。
    pub io_kind: Option<io::ErrorKind>,
    /// 系统提供的原始错误码。
    pub raw_os_error: Option<i32>,
    /// 本次取锁失败前已成功创建锁文件。
    pub lock_created: bool,
}

impl fmt::Display for Fault {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {:?}", self.stage, self.reason)
    }
}

impl std::error::Error for Fault {}

impl Stage {
    pub(crate) fn fault(self, reason: Reason) -> Fault {
        Fault {
            stage: self,
            reason,
            io_kind: None,
            raw_os_error: None,
            lock_created: false,
        }
    }
    pub(crate) fn io(self, error: io::Error) -> Fault {
        use io::ErrorKind::*;
        let reason = match error.kind() {
            AlreadyExists => Reason::Conflict,
            NotFound => Reason::Missing,
            PermissionDenied | ReadOnlyFilesystem => Reason::Denied,
            Unsupported => Reason::Unsupported,
            _ => Reason::Io,
        };
        Fault {
            io_kind: Some(error.kind()),
            raw_os_error: error.raw_os_error(),
            ..self.fault(reason)
        }
    }
}
