//! 显式替换与路径登记各自的失败和重试边界（UC-30～32）。
#![forbid(unsafe_code)]
use trellia_assets::{AssetServer, Assets, Image};

fn solid(v: u8) -> Image {
    Image {
        width: 2,
        height: 1,
        rgba: vec![v; 8],
    }
}

#[test]
fn batch_is_atomic_on_invalid_missing_duplicate_resized_or_over_limit() {
    let mut a = Assets::default();
    let x = a.add_with_path("x.png", solid(1));
    let y = a.add_with_path("y.png", solid(2));
    let mut other = Assets::default();
    other.add(solid(3));
    other.add(solid(4));
    let absent = other.add(solid(5));
    let old = a.image_epoch().clone();
    let mut short = solid(6);
    short.rgba.pop();
    let mut resized = solid(6);
    resized.width = 1;
    resized.height = 2;
    for (key, img, limit) in [
        (absent, solid(3), 2),
        (x, solid(4), 2),
        (y, short, 2),
        (y, resized, 2),
        (y, solid(5), 1),
    ] {
        assert!(
            a.replace_images(vec![(x, solid(7)), (key, img)], limit)
                .is_err()
        );
        assert_eq!(a.image_epoch(), &old);
        assert_eq!(a.expect(x).rgba, solid(1).rgba);
        assert_eq!(a.expect(y).rgba, solid(2).rgba);
    }
    a.replace_images(vec![(x, solid(7)), (y, solid(8))], 2)
        .unwrap();
    assert_ne!(a.image_epoch(), &old);
    assert_eq!(a.add_with_path("x.png", solid(9)), x);
    assert_eq!(a.expect(x).rgba, solid(7).rgba);
    assert_eq!(a.expect(y).rgba, solid(8).rgba);
    assert_eq!(a.len(), 2);
}

#[test]
fn missing_corrupt_and_limited_png_leave_previous_version_until_retry() {
    let dir = std::env::temp_dir().join(format!("trellia-p2-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let server = AssetServer::with_root(&dir);
    let mut a = Assets::default();
    let key = a.add_with_path(
        "p.png",
        Image {
            width: 8,
            height: 8,
            rgba: vec![0; 256],
        },
    );
    let old = a.image_epoch().clone();
    let update = |a: &mut Assets<Image>, limit| {
        let image = server.load_image_with_limit("p.png", Some(limit))?;
        a.replace_images(vec![(key, image)], limit)
    };
    let path = dir.join("p.png");
    assert!(update(&mut a, 8).is_err());
    std::fs::write(&path, b"broken").unwrap();
    assert!(update(&mut a, 8).is_err());
    std::fs::write(
        &path,
        include_bytes!("../../../assets/demo/placeholder_8x8.png"),
    )
    .unwrap();
    assert!(update(&mut a, 7).is_err());
    assert_eq!(a.image_epoch(), &old);
    assert_eq!(a.expect(key).rgba, vec![0; 256]);
    update(&mut a, 8).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&dir).unwrap();
    assert_ne!(a.image_epoch(), &old);
    assert_eq!(a.handle_by_path("p.png"), Some(key));
    assert_ne!(a.expect(key).rgba, vec![0; 256]);
}
