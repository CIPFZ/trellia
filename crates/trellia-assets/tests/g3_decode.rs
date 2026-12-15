//! ADR-036：内存 PNG 先核对头部再解码，失败保留调用方给出的路径。
#![forbid(unsafe_code)]
use std::path::Path;
use trellia_assets::{AssetError, AssetServer, decode_png};

fn sample() -> Vec<u8> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    AssetServer::with_root(root)
        .read_bytes("demo/placeholder_8x8.png")
        .unwrap()
}

#[test]
fn header_is_checked_before_decoding_and_matches_output() {
    let bytes = sample();
    let mut seen = None;
    let image = decode_png(Path::new("角色/a.png"), &bytes, |w, h| {
        seen = Some((w, h));
        Ok(())
    })
    .unwrap();
    assert_eq!(seen, Some((8, 8)));
    assert_eq!((image.width, image.height, image.rgba.len()), (8, 8, 256));

    let e = decode_png(Path::new("角色/a.png"), &bytes, |_, _| {
        Err("清单要求 9×8".into())
    })
    .err()
    .expect("应当失败");
    assert!(matches!(&e, AssetError::Validation { path, .. } if path == Path::new("角色/a.png")));
    assert!(e.to_string().ends_with("8×8 清单要求 9×8"), "{e}");
}

#[test]
fn corrupt_header_and_truncated_pixels_are_decode_errors() {
    let bytes = sample();
    let mut called = false;
    let e = decode_png(Path::new("x.png"), &bytes[..12], |_, _| {
        called = true;
        Ok(())
    })
    .err()
    .expect("应当失败");
    assert!(matches!(e, AssetError::Image { .. }) && !called);
    // 头部完整但 IDAT 在中途截断：核对已通过，解码仍报错。
    let e = decode_png(Path::new("x.png"), &bytes[..55], |_, _| {
        called = true;
        Ok(())
    })
    .err()
    .expect("应当失败");
    assert!(matches!(e, AssetError::Image { .. }) && called, "{e}");
}
