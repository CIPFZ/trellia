//! ADR-030（G2）、ADR-035（G3）：角色内部关节、附件采样、演出时钟与双层交互。
//! 只处理数学和时间，不读设备、文件、图像、系统时钟或模拟事件。
#![forbid(unsafe_code)]

mod character;
mod clock;
mod definition;
mod model;
mod performer;
mod pose;

pub use character::{Character, ClipInfo};
pub use clock::{Event, Notice, Player};
pub use definition::{Attachment, Curve, Definition, Joint, Key, Marker, Slot, Step, Transform};
pub use glam::{Affine2, Vec2};
pub use model::{Clip, Interaction, Model, Property, Response, Track};
pub use performer::{
    Ack, Advance, Control, Cue, Frame, Layer, Op, Performer, Phase, Status, Verdict,
};
pub use pose::{Part, Pose, SlotState};

/// 每秒整数时间单位数（F5）。
pub const UNITS_PER_SECOND: u32 = 7200;

/// 单次推进最多交付的标记与完成通知总数（ADR-030）。
pub const MAX_NOTICES: usize = 4096;

/// 装配、定位或求值错误（ADR-030）。不合法输入包含目标上下文。
#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// 定义、绑定或数值不合法。
    Invalid(String),
    /// 轮次、余量或序号超限。
    Overflow,
    /// 本次推进超过通知预算，可以拆分重试。
    TooManyNotices,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(s) => f.write_str(s),
            Self::Overflow => f.write_str("播放时钟超出整数表示范围"),
            Self::TooManyNotices => write!(f, "本次通知超过 {MAX_NOTICES} 条，请拆分增量"),
        }
    }
}
impl std::error::Error for Error {}
