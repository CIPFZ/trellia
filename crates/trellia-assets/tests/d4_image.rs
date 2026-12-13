//! UC-30、32 图像元数据与解码边界。
#![forbid(unsafe_code)]
use trellia_assets::{
    AssetError, AssetServer, Image, ImageIssue, checked_rgba8_len, validate_image,
};

#[test]
fn rgba_size_checks_structure_allocation_and_both_limits() {
    for side in [1, 2048, 4096] {
        let limit = Some(side as usize);
        assert_eq!(
            checked_rgba8_len(side, side, limit),
            Ok(4 * side as usize * side as usize)
        );
        for (w, h) in [(1, side + 1), (side + 1, 1)] {
            assert_eq!(
                checked_rgba8_len(w, h, limit),
                Err(ImageIssue::SideLimit {
                    max_side: side as usize
                })
            );
            assert!(checked_rgba8_len(w, h, None).is_ok());
        }
    }
    for (w, h) in [(0, 0), (0, 1), (1, 0)] {
        assert_eq!(checked_rgba8_len(w, h, None), Err(ImageIssue::ZeroSide));
    }
    assert_eq!(
        checked_rgba8_len(u32::MAX, u32::MAX, None),
        Err(ImageIssue::ByteOverflow)
    );
    let side = 1u32 << ((usize::BITS - 2) / 2);
    assert_eq!(
        checked_rgba8_len(side, side, None),
        Err(ImageIssue::ByteOverflow)
    );
    assert_eq!(
        checked_rgba8_len(side, side / 2, None),
        Err(ImageIssue::AllocationTooLarge)
    );
    for actual in [3, 5] {
        let img = Image {
            width: 1,
            height: 1,
            rgba: vec![0; actual],
        };
        assert_eq!(
            validate_image(&img, None),
            Err(ImageIssue::RgbaLength {
                expected: 4,
                actual
            })
        );
    }
}

#[test]
fn check_png_dimensions_before_decoding_and_keep_file_errors() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    let server = AssetServer::with_root(root);
    let png = "demo/walker.png";
    let ok = server.load_image_with_limit(png, Some(192)).unwrap();
    assert_eq!(ok.rgba, server.load_image(png).unwrap().rgba);
    assert!(
        matches!(server.load_image_with_limit(png,Some(191)),Err(AssetError::Validation{path,reason}) if path==server.root().join(png) && reason.contains("191"))
    );
    assert!(matches!(
        server.load_image_with_limit("missing.d4", Some(1)),
        Err(AssetError::Io { .. })
    ));
    let dir = std::env::temp_dir().join(format!("trellia-d4-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    let path = dir.join("cut.png");
    std::fs::write(&path, &server.read_bytes(png).unwrap()[..400]).unwrap();
    let cut = AssetServer::with_root(&dir);
    let limited = cut.load_image_with_limit("cut.png", Some(64));
    let ordinary = cut.load_image("cut.png");
    std::fs::remove_file(&path).unwrap();
    std::fs::remove_dir(dir).unwrap();
    assert!(matches!(limited,Err(AssetError::Validation{path:p,..}) if p==path));
    assert!(matches!(ordinary,Err(AssetError::Image{path:p,..}) if p==path));
}
