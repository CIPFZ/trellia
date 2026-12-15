//! 角色目录清单 1.0 的 RON 形状（ADR-036）。只描述作者数据，不序列化编译结果或运行实例。
use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};

/// 当前读取器的主版本。
pub const MAJOR: u32 = 1;
/// 当前读取器完整理解的次版本。
pub const MINOR: u32 = 0;
/// 当前读取器认识的必需能力。
pub const CAPABILITIES: &[&str] = &["interaction"];
/// 首版唯一支持的时基。
pub const UNITS_PER_SECOND: u64 = 7200;

/// 显式要求可选值写出 `None` 或 `Some(..)`，不按缺省猜测。
fn explicit<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    Option::deserialize(d)
}

/// 主次版本。
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Version {
    /// 主版本，不同即不兼容。
    pub major: u32,
    /// 次版本，新增项只能放在 `extras`。
    pub minor: u32,
}

/// 先于全部结构读取的文件头，忽略其余字段。
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Header {
    pub format: Version,
    pub requires: Vec<String>,
    pub units_per_second: u64,
}

/// 完整清单。未知字段一律报错，较新次版本的可忽略内容放在 `extras`。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// 格式版本。
    pub format: Version,
    /// 必需能力。
    pub requires: Vec<String>,
    /// 每秒时间单位。
    pub units_per_second: u64,
    /// 角色标识与显示名。
    pub character: Meta,
    /// 图片表。
    pub images: Vec<ImageEntry>,
    /// 关节。
    pub joints: Vec<JointEntry>,
    /// 插槽与附件。
    pub slots: Vec<SlotEntry>,
    /// 默认绘制顺序，从后向前。
    pub order: Vec<u32>,
    /// 动作片段。
    pub clips: Vec<ClipEntry>,
    /// 标记标识到可读名称。
    #[serde(default)]
    pub cues: Vec<CueEntry>,
    /// 交互预设。
    #[serde(default)]
    pub interaction: Option<InteractionEntry>,
    /// 明确可忽略的扩展项。
    #[serde(default)]
    pub extras: BTreeMap<String, ron::Value>,
}

/// 角色标识与显示名。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meta {
    /// 角色标识。
    pub id: u32,
    /// 显示名，允许中文。
    pub name: String,
}

/// 图片表的一项。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImageEntry {
    /// 图片标识。
    pub id: u32,
    /// 相对清单所在目录、以 `/` 分隔的 PNG 路径。
    pub path: String,
    /// 预期宽高（像素）。
    pub size: (u32, u32),
}

/// 局部变换。缺省为单位变换。
#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct TransformEntry {
    /// 平移，逻辑像素。
    pub translation: (f32, f32),
    /// 连续弧度。
    pub rotation: f32,
    /// 缩放。
    pub scale: (f32, f32),
}
impl Default for TransformEntry {
    fn default() -> Self {
        Self {
            translation: (0., 0.),
            rotation: 0.,
            scale: (1., 1.),
        }
    }
}

/// 关节。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JointEntry {
    /// 关节标识。
    pub id: u32,
    /// 显示名。
    #[serde(default)]
    pub name: String,
    /// 父关节，根关节写 `None`。
    #[serde(deserialize_with = "explicit")]
    pub parent: Option<u32>,
    /// 静止变换。
    #[serde(default)]
    pub rest: TransformEntry,
}

/// 附件。首版保留区域为整图。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttachmentEntry {
    /// 附件标识。
    pub id: u32,
    /// 图片标识。
    pub image: u32,
    /// 原图像素中的对齐点。
    pub anchor: (f32, f32),
    /// 安装变换。
    #[serde(default)]
    pub mount: TransformEntry,
}

/// 插槽。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SlotEntry {
    /// 插槽标识。
    pub id: u32,
    /// 显示名。
    #[serde(default)]
    pub name: String,
    /// 绑定关节。
    pub joint: u32,
    /// 初始附件，空槽写 `None`。
    #[serde(deserialize_with = "explicit")]
    pub initial: Option<u32>,
    /// 初始可见性，缺省可见。
    #[serde(default = "yes")]
    pub visible: bool,
    /// 初始不透明度，缺省 1。
    #[serde(default = "one")]
    pub opacity: f32,
    /// 备选附件。
    pub attachments: Vec<AttachmentEntry>,
}
fn yes() -> bool {
    true
}
fn one() -> f32 {
    1.
}

/// 插值方式，缺省线性。
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub enum CurveEntry {
    /// 保持到下一键。
    Hold,
    /// 线性。
    #[default]
    Linear,
    /// 平滑。
    Smooth,
}

/// 连续关键帧。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyEntry<T> {
    /// 片段内时刻。
    pub at: u32,
    /// 值。
    pub value: T,
    /// 到下一键的插值。
    #[serde(default)]
    pub curve: CurveEntry,
}

/// 离散关键帧。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepEntry<T> {
    /// 片段内时刻。
    pub at: u32,
    /// 值。
    pub value: T,
}

/// 按类型和稳定标识寻址的轨道。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum TrackEntry {
    /// 关节平移。
    Translation {
        /// 关节标识。
        joint: u32,
        /// 关键帧。
        keys: Vec<KeyEntry<(f32, f32)>>,
    },
    /// 关节旋转，连续弧度。
    Rotation {
        /// 关节标识。
        joint: u32,
        /// 关键帧。
        keys: Vec<KeyEntry<f32>>,
    },
    /// 关节缩放。
    Scale {
        /// 关节标识。
        joint: u32,
        /// 关键帧。
        keys: Vec<KeyEntry<(f32, f32)>>,
    },
    /// 插槽附件。
    Attachment {
        /// 插槽标识。
        slot: u32,
        /// 关键帧，`None` 为显式空槽。
        keys: Vec<StepEntry<Option<u32>>>,
    },
    /// 插槽可见性。
    Visibility {
        /// 插槽标识。
        slot: u32,
        /// 关键帧。
        keys: Vec<StepEntry<bool>>,
    },
    /// 插槽不透明度。
    Opacity {
        /// 插槽标识。
        slot: u32,
        /// 关键帧。
        keys: Vec<KeyEntry<f32>>,
    },
    /// 完整绘制顺序。
    Order {
        /// 关键帧。
        keys: Vec<StepEntry<Vec<u32>>>,
    },
}

/// 标记。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkerEntry {
    /// 片段内时刻。
    pub at: u32,
    /// 标记标识。
    pub id: u32,
}

/// 动作片段。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ClipEntry {
    /// 片段标识。
    pub id: u32,
    /// 显示名。
    #[serde(default)]
    pub name: String,
    /// 正时长。
    pub duration: u32,
    /// 是否循环。
    pub looping: bool,
    /// 轨道。
    #[serde(default)]
    pub tracks: Vec<TrackEntry>,
    /// 标记，同刻保留作者顺序。
    #[serde(default)]
    pub markers: Vec<MarkerEntry>,
}

/// 提示名称。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CueEntry {
    /// 标记标识。
    pub id: u32,
    /// 可读名称。
    pub name: String,
}

/// 回应可写的属性。
#[derive(Clone, Copy, Debug, Deserialize)]
pub enum PropertyEntry {
    /// 关节平移。
    Translation(u32),
    /// 关节旋转。
    Rotation(u32),
    /// 关节缩放。
    Scale(u32),
    /// 插槽附件。
    Attachment(u32),
    /// 插槽可见性。
    Visibility(u32),
    /// 插槽不透明度。
    Opacity(u32),
    /// 绘制顺序。
    Order,
}

/// 忙碌时的重入策略。首版只有忽略。
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
pub enum Reentry {
    /// 回应进行中忽略普通触发。
    #[default]
    Ignore,
}

/// 一个触发及其回应。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponseEntry {
    /// 触发标识，宿主把输入映射为它。
    pub trigger: u32,
    /// 显示名。
    #[serde(default)]
    pub name: String,
    /// 单次回应片段。
    pub clip: u32,
    /// 进入时长。
    pub enter: u32,
    /// 退出时长。
    pub exit: u32,
    /// 允许写入的属性。
    pub writes: Vec<PropertyEntry>,
    /// 重入策略。
    #[serde(default)]
    pub reentry: Reentry,
}

/// 交互预设。
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InteractionEntry {
    /// 默认待机，必须循环。
    pub idle: u32,
    /// 触发与回应。
    pub responses: Vec<ResponseEntry>,
}
