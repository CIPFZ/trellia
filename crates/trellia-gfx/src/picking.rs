//! ECS 精灵的矩形命中（UC-20、21、24、26、40）。

use glam::Vec2;
use trellia_assets::Assets;
use trellia_core::{App, Entity, GameInputEvent, Input, Plugin, Transform2D, World};

use crate::{Atlas, DrawCmd, DrawKind, DrawList, Rect, Sprite, Viewport, draw::DrawOrder};

/// 配合 [`crate::GfxPlugin`] 记录带 [`Pickable`] 的精灵。默认关闭。对应 UC-21、40。
pub struct SpritePickingPlugin;

impl Plugin for SpritePickingPlugin {
    fn name(&self) -> &'static str {
        "SpritePickingPlugin"
    }

    fn build(&self, app: &mut App) {
        app.insert_resource(Picking::default());
    }
}

#[derive(Default)]
pub(crate) struct Picking {
    next_blocked: bool,
    blocked: bool,
}

impl SpritePickingPlugin {
    /// 后端在 `App::frame` 前提供本帧 UI 对悬停的遮挡。未启用时不执行判断。
    /// 不改变输入快照和各次按下的归属。对应 UC-40、42、74。
    pub fn prepare_hover(world: &mut World, blocked: impl FnOnce() -> bool) {
        if let Some(state) = world.resources.get_mut::<Picking>() {
            state.next_blocked = blocked();
        }
    }
}

pub(crate) fn begin_input(world: &mut World) {
    if let Some(state) = world.resources.get_mut::<Picking>() {
        state.blocked = std::mem::take(&mut state.next_blocked);
    }
}

/// 可参与点选的精灵标记。未标记的精灵不遮挡其他命中。对应 UC-21、40。
#[derive(Clone, Copy, Debug, Default)]
pub struct Pickable;

/// 一次矩形命中。对应 UC-21、24、40。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpriteHit {
    /// 完整实体标识，含代际。
    pub entity: Entity,
    /// 原图帧左上角起算的连续像素坐标，已消除缩放和水平翻转。
    /// 水平翻转时，画面左边界对应原帧宽度。
    pub frame_px: Vec2,
}

#[derive(Clone, Debug)]
pub(crate) struct Entry {
    pub(crate) order: DrawOrder,
    entity: Entity,
    dst: Rect,
    size: Vec2,
    flip_x: bool,
}

fn valid(rect: Rect) -> bool {
    let size = rect.size();
    size.is_finite() && size.cmpgt(Vec2::ZERO).all()
}

impl Entry {
    pub(crate) fn new(entity: Entity, cmd: &DrawCmd) -> Option<Self> {
        let DrawKind::Sprite {
            dst,
            src_px,
            flip_x,
            ..
        } = cmd.kind
        else {
            return None;
        };
        (valid(dst) && valid(src_px)).then(|| Self {
            order: cmd.order(),
            entity,
            dst,
            size: src_px.size(),
            flip_x,
        })
    }

    fn hit(&self, w: &World, point: Vec2) -> Option<SpriteHit> {
        if !self.dst.contains(point) {
            return None;
        }
        // 动画和运动可能已推进，位置和帧内坐标始终取自画面。只复核参与资格。
        let entity = self.entity;
        w.get::<Pickable>(entity)?;
        w.get::<Transform2D>(entity)?;
        let sprite = w.get::<Sprite>(entity)?;
        let (_, frame) = sprite.frame_data(w.resources.get::<Assets<Atlas>>()?)?;
        if !valid(frame.src_px) || !sprite.scale.is_finite() || sprite.scale <= 0. {
            return None;
        }
        let mut uv = (point - self.dst.min) / self.dst.size();
        if self.flip_x {
            uv.x = 1. - uv.x;
        }
        Some(SpriteHit {
            entity,
            frame_px: uv * self.size,
        })
    }
}

/// 在最近提交的 ECS 精灵中，按绘制顺序从前往后查找逻辑坐标下的首个命中。
/// 含左上边界，不含右下边界，透明区域也能命中。画面外、未启用插件或尚未绘制时返回 `None`。
///
/// 在 Update 中对每个 [`Input::presses`] 落点单独调用。此函数不判断 UI，
/// 帧末指针请用 [`hovered_sprite`]。结果依赖渲染插值，不用于固定步查询。对应 UC-20、21、26、40。
#[must_use]
pub fn pick_sprite(world: &World, point: Vec2) -> Option<SpriteHit> {
    world.resources.get::<Picking>()?;
    if !world
        .resources
        .get::<Viewport>()?
        .logical_rect()
        .contains(point)
    {
        return None;
    }
    world
        .resources
        .get::<DrawList>()?
        .picks
        .iter()
        .rev()
        .find_map(|p| p.hit(world, point))
}

/// 在 Update 中用帧末悬停位置调用 [`pick_sprite`]。UI 遮挡、失焦、
/// 零尺寸窗口和发生指针取消的帧返回 `None`。对应 UC-20、40、42、87。
#[must_use]
pub fn hovered_sprite(world: &World) -> Option<SpriteHit> {
    let input = world.resources.get::<Input>()?;
    let point = input.mouse_pos?;
    if world.resources.get::<Picking>()?.blocked
        || !input.focused()
        || !input.window_size_px.cmpgt(Vec2::ZERO).all()
        || input.events().iter().any(|e| {
            matches!(
                e,
                GameInputEvent::CancelHeld
                    | GameInputEvent::PointerGone
                    | GameInputEvent::Focused(false)
            )
        })
    {
        return None;
    }
    pick_sprite(world, point)
}
