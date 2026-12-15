//! ADR-030。关节和安装均为角色局部坐标。图集映射仅存在于示例宿主。
use super::*;
use std::sync::Arc;
use trellia_animation::{
    Attachment, Character, Curve, Definition, Joint, Key as Frame, Marker, Slot, Step,
};

pub(super) const HAND: u32 = 5;
pub(super) const OPEN: u32 = 3;
pub(super) const FIST: u32 = 4;
pub(super) const BACK: [u32; 5] = [3, 4, HAND, 1, 2];
const FRONT: [u32; 5] = [1, 2, 3, 4, HAND];

// 保留原图集前四格，用程序绘制的拳头替换徽章。
pub(super) fn atlas() -> Image {
    let mut image = art::atlas();
    for y in 0..64i32 {
        for x in 0..64i32 {
            let color: u32 = match (x, y) {
                (22..=48, 38..=48) => 0xcc4b3c,
                (29 | 36 | 43, 16..=23) => 0xff9c46,
                (22..=48, 16..=31) => PAPER,
                _ if (x - 35).pow(2) + (y - 28).pow(2) <= 15 * 15 => PAPER,
                _ if (x - 23).pow(2) + (y - 31).pow(2) <= 7 * 7 => 0xff9c46,
                _ => 0,
            };
            let i = ((y * 320 + 256 + x) * 4) as usize;
            image.rgba[i..i + 4].copy_from_slice(&if color == 0 {
                [0; 4]
            } else {
                (color << 8 | 255).to_be_bytes()
            });
        }
    }
    image
}

pub(super) fn tile(attachment: u32) -> Rect {
    // 上臂和前臂有各自的附件标识，共用同一格像素。
    let i = if attachment == 6 { 2 } else { attachment };
    Rect::from_min_size(Vec2::new(i as f32 * 64., 0.), Vec2::splat(64.))
}

fn angles(values: [f32; 5]) -> Vec<Frame<f32>> {
    values
        .into_iter()
        .enumerate()
        .map(|(i, value)| Frame {
            at: i as u32 * 1800,
            value: value.to_radians(),
            curve: Curve::Smooth,
        })
        .collect()
}

fn piece(id: u32, pivot: Vec2, scale: f32) -> Attachment {
    let mut a = Attachment::new(id, Vec2::splat(64.), pivot);
    a.mount.scale = Vec2::splat(scale);
    a
}

pub(super) fn shared() -> Arc<Character> {
    let mut d = Definition::new(7200, true);
    let body = Joint::new(1, None);
    let mut head = Joint::new(2, Some(1));
    head.rest.translation = Vec2::new(0., -100.);
    head.rotation = angles([0., -6., 0., 6., 0.]);
    let mut shoulder = Joint::new(3, Some(1));
    shoulder.rest.translation = Vec2::new(24., -74.);
    shoulder.rest.rotation = 0.55;
    let mut elbow = Joint::new(4, Some(3));
    elbow.rest.translation = Vec2::new(48., 0.);
    elbow.rotation = angles([-104., -137., -111., -146., -104.]);
    let mut wrist = Joint::new(HAND, Some(4));
    wrist.rest.translation = Vec2::new(56., 0.);
    wrist.rotation = angles([90., 120., 90., 60., 90.]);
    d.joints = vec![body, head, shoulder, elbow, wrist];
    let arm = Vec2::new(12., 32.);
    let palm = Vec2::new(35., 43.);
    let mut hand = Slot::new(HAND, HAND, piece(FIST, palm, 1.15));
    hand.attachments.push(piece(OPEN, palm, 1.15));
    hand.changes = vec![
        Step {
            at: 1800,
            value: Some(OPEN),
        },
        Step {
            at: 5400,
            value: Some(FIST),
        },
    ];
    d.slots = vec![
        Slot::new(1, 1, piece(1, Vec2::new(32., 60.), 2.)),
        Slot::new(2, 2, piece(0, Vec2::new(32., 54.), 2.3)),
        Slot::new(3, 3, piece(2, arm, 1.2)),
        Slot::new(4, 4, piece(6, arm, 1.4)),
        hand,
    ];
    d.order = FRONT.to_vec();
    d.markers = vec![
        Marker { at: 0, id: 0 },
        Marker { at: 1800, id: 1 },
        Marker { at: 5400, id: 2 },
    ];
    Character::compile(d).expect("示例角色定义有效")
}
