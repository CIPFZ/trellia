//! D5 同一来源被替换后，名称和尺寸都不能保证像素相同（UC-30～32）。
#![forbid(unsafe_code)]
use trellia_assets::{AssetError, AssetServer, Assets, Image};

#[test]
fn replacing_a_file_changes_cold_pixels_but_not_the_registered_original() {
    let dir = std::env::temp_dir().join(format!("trellia-d5-source-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let s = AssetServer::with_root(&dir);
    let path = dir.join("test.png");
    let write = |width, v| {
        image::save_buffer(
            &path,
            &[v, 1, 2, 255].repeat(width as usize),
            width,
            1,
            image::ColorType::Rgba8,
        )
        .unwrap()
    };
    write(2, 3);
    let read = || s.load_image("test.png").unwrap();
    let mut images = Assets::<Image>::default();
    let k = images.add_with_path("test.png", read());
    let original = images.expect(k);
    write(2, 9);
    let changed = read();
    assert_eq!(
        (changed.width, changed.height),
        (original.width, original.height)
    );
    assert_ne!(changed.rgba, original.rgba);
    write(3, 3);
    assert_eq!(read().width, 3);
    std::fs::remove_file(&path).unwrap();
    assert!(matches!(
        s.load_image("test.png"),
        Err(AssetError::Io { .. })
    ));
    std::fs::write(&path, b"damaged").unwrap();
    assert!(matches!(
        s.load_image("test.png"),
        Err(AssetError::Image { .. })
    ));
    write(2, 3);
    assert!(read() == *original);
    assert_eq!(images.handle_by_path("test.png"), Some(k));
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(&dir).unwrap();
}
