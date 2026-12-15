//! ADR-035：一份角色结构绑定多个动作片段和交互预设（G3.1）。
use crate::{Joint, Key, Marker, Slot, Step, Vec2};

/// 片段内一条稀疏属性轨道，按目标类型和稳定标识寻址（G3.1）。
#[derive(Clone, Debug)]
pub enum Track {
    /// 关节局部平移。
    Translation {
        /// 关节标识。
        joint: u32,
        /// 严格递增的键。
        keys: Vec<Key<Vec2>>,
    },
    /// 关节局部连续弧度。
    Rotation {
        /// 关节标识。
        joint: u32,
        /// 严格递增的键。
        keys: Vec<Key<f32>>,
    },
    /// 关节局部缩放。
    Scale {
        /// 关节标识。
        joint: u32,
        /// 严格递增的键。
        keys: Vec<Key<Vec2>>,
    },
    /// 插槽附件切换，None 表示清空。
    Attachment {
        /// 插槽标识。
        slot: u32,
        /// 严格递增的切换。
        keys: Vec<Step<Option<u32>>>,
    },
    /// 插槽可见性。
    Visibility {
        /// 插槽标识。
        slot: u32,
        /// 严格递增的切换。
        keys: Vec<Step<bool>>,
    },
    /// 插槽不透明度，值在闭区间 `[0,1]`。
    Opacity {
        /// 插槽标识。
        slot: u32,
        /// 严格递增的键。
        keys: Vec<Key<f32>>,
    },
    /// 整份绘制顺序，每键为全部插槽的排列。
    Order {
        /// 严格递增的切换。
        keys: Vec<Step<Vec<u32>>>,
    },
}
impl Track {
    /// 该轨道写入的属性（G3.1）。
    #[must_use]
    pub fn property(&self) -> Property {
        match *self {
            Self::Translation { joint, .. } => Property::Translation(joint),
            Self::Rotation { joint, .. } => Property::Rotation(joint),
            Self::Scale { joint, .. } => Property::Scale(joint),
            Self::Attachment { slot, .. } => Property::Attachment(slot),
            Self::Visibility { slot, .. } => Property::Visibility(slot),
            Self::Opacity { slot, .. } => Property::Opacity(slot),
            Self::Order { .. } => Property::Order,
        }
    }
}

/// 可被回应层接管的一个属性（G3.1、G3.3）。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Property {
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
    /// 整份绘制顺序。
    Order,
}
impl std::fmt::Display for Property {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Translation(id) => write!(f, "关节 {id} 平移"),
            Self::Rotation(id) => write!(f, "关节 {id} 旋转"),
            Self::Scale(id) => write!(f, "关节 {id} 缩放"),
            Self::Attachment(id) => write!(f, "插槽 {id} 附件"),
            Self::Visibility(id) => write!(f, "插槽 {id} 可见性"),
            Self::Opacity(id) => write!(f, "插槽 {id} 不透明度"),
            Self::Order => f.write_str("绘制顺序"),
        }
    }
}

/// 一个动作片段。只保存轨道和标记，不复制角色结构（G3.1）。
#[derive(Clone, Debug)]
pub struct Clip {
    /// 角色内稳定的动作标识。
    pub id: u32,
    /// 正时长，单位见 [crate::UNITS_PER_SECOND]。
    pub duration: u32,
    /// 是否循环。
    pub looping: bool,
    /// 每个属性至多一条轨道。
    pub tracks: Vec<Track>,
    /// 同刻按输入顺序交付，允许同名。
    pub markers: Vec<Marker>,
}
impl Clip {
    /// 无轨道的片段（G3.1）。
    #[must_use]
    pub fn new(id: u32, duration: u32, looping: bool) -> Self {
        Self {
            id,
            duration,
            looping,
            tracks: vec![],
            markers: vec![],
        }
    }
}

/// 点击等触发映射到的单次回应（G3.2、G3.3）。
#[derive(Clone, Debug)]
pub struct Response {
    /// 宿主提交的稳定触发标识。
    pub trigger: u32,
    /// 单次片段标识。
    pub clip: u32,
    /// 进入时长，不超过片段时长。
    pub enter: u32,
    /// 淡回待机的时长。
    pub exit: u32,
    /// 允许接管的属性，片段轨道必须都在其中。
    pub writes: Vec<Property>,
}

/// 一条循环待机加一个可替换的单次回应（G3.2）。首版只支持忙碌时忽略普通重入。
#[derive(Clone, Debug)]
pub struct Interaction {
    /// 循环待机片段。
    pub idle: u32,
    /// 触发唯一的回应预设。
    pub responses: Vec<Response>,
}

/// 待校验的角色版本：结构、片段与交互（G3.1）。结构中的关节和插槽不得带轨道。
#[derive(Clone, Debug, Default)]
pub struct Model {
    /// 角色标识，用于报错与区分已编译数据。
    pub id: u32,
    /// 关节静止姿态与父子关系。
    pub joints: Vec<Joint>,
    /// 插槽、附件与默认显示状态。
    pub slots: Vec<Slot>,
    /// 默认从后向前的完整插槽排列。
    pub order: Vec<u32>,
    /// 动作片段。
    pub clips: Vec<Clip>,
    /// 可选的交互预设。
    pub interaction: Option<Interaction>,
}
