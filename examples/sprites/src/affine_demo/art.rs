//! 原创几何像素图集。每格 64×64，透明边缘，头部右侧有单边天线。
use super::*;

const ORANGE: u32 = 0xff9c46;
const RED: u32 = 0xcc4b3c;
const DARK: u32 = 0x142033;

fn pixel(part: i32, x: i32, y: i32) -> Option<u32> {
    let disk = |a: i32, b: i32, r: i32| (x - a).pow(2) + (y - b).pow(2) <= r * r;
    let panel = |cx: i32, cy: i32, w: i32, h: i32, r: i32| {
        ((x - cx).abs() - (w - r)).max(0).pow(2) + ((y - cy).abs() - (h - r)).max(0).pow(2) <= r * r
    };
    Some(match part {
        0 if disk(48, 6, 4) => MINT,
        0 if (47..=49).contains(&x) && y > 6 && y < 19 => PAPER,
        0 if panel(28, 37, 2, 5, 2) || panel(44, 37, 2, 5, 2) => MINT,
        0 if panel(36, 38, 19, 11, 7) => DARK,
        0 if panel(33, 34, 26, 17, 9) => PAPER,
        0 if panel(32, 37, 28, 19, 10) => ORANGE,
        0 if disk(6, 37, 6) => RED,
        1 if disk(36, 31, 7) => DARK,
        1 if panel(32, 28, 22, 20, 7) => ORANGE,
        1 if panel(32, 33, 24, 22, 8) => RED,
        1 if panel(19, 54, 11, 6, 3) || panel(46, 54, 11, 6, 3) => PAPER,
        2 if disk(12, 32, 5) => MINT,
        2 if disk(12, 32, 10) || disk(52, 32, 9) => DARK,
        2 if panel(32, 32, 22, 7, 4) => PAPER,
        3 if disk(35, 31, 13)
            || panel(45, 20, 4, 12, 4)
            || panel(35, 18, 4, 13, 4)
            || disk(23, 26, 6) =>
        {
            PAPER
        }
        3 if panel(35, 43, 13, 6, 3) => RED,
        4 if (x - 32).abs() + (y - 32).abs() < 23 => MINT,
        4 if (x - 32).abs() + (y - 32).abs() < 32 => DARK,
        _ => return None,
    })
}

pub(super) fn atlas() -> Image {
    let mut rgba = Vec::with_capacity(320 * 64 * 4);
    for y in 0..64 {
        for x in 0..320 {
            let bytes = pixel(x / 64, x % 64, y).map_or([0; 4], |c| {
                let [_, r, g, b] = c.to_be_bytes();
                [r, g, b, 255]
            });
            rgba.extend(bytes);
        }
    }
    Image {
        width: 320,
        height: 64,
        rgba,
    }
}
