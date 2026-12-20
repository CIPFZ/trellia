//! UC-30～32。仅通过公开入口驱动准备期。
use trellia_assets::{AssetError, AssetServer, Assets, Image};
use trellia_core::World;
use trellia_gfx::{
    Atlas, load_atlas_into,
    preload::{Completion, ImagePreloader, Limits},
    read_atlas_layout,
};

const SMALL: &str = "demo/placeholder_8x8.png";
const PNG: &str = "demo/walker.png";
const ATLAS: &str = "demo/walker.atlas.ron";

fn server() -> AssetServer {
    AssetServer::with_root(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"))
}

fn drain(loader: &mut ImagePreloader, images: &mut Assets<Image>) -> Vec<Completion> {
    let mut done = Vec::new();
    while loader.progress().pending > 0 {
        done.extend(loader.pump(images));
        std::thread::yield_now();
    }
    done
}

#[test]
fn preloaded_images_bind_via_strict_loader() {
    let server = server();
    let layout = read_atlas_layout(&server, ATLAS).unwrap();
    let mut loader = ImagePreloader::new(
        &server,
        Limits {
            max_requests: 2,
            ..Limits::default()
        },
    )
    .unwrap();
    let mut images = Assets::default();
    loader.request(SMALL, 1).unwrap();
    loader.request(PNG, 0).unwrap();
    loader.request_atlas(&layout, 2).unwrap();
    loader.request_atlas(&layout, 2).unwrap();
    assert_eq!(loader.progress().pending, 2);
    assert!(loader.request("extra", 3).is_err());
    let done = drain(&mut loader, &mut images);
    assert_eq!(done.len(), 2);
    assert_eq!(done[0].path, PNG);
    let handle = *done[0].result.as_ref().unwrap();
    assert_eq!(images.get(handle).unwrap().rgba.len(), 128 * 192 * 4);
    assert_eq!(loader.progress().succeeded, 2);
    let mut world = World::new();
    world.resources.insert(loader);
    world.resources.insert(server);
    world.resources.insert(images);
    let id = load_atlas_into(&mut world, ATLAS).unwrap();
    assert_eq!(
        world.resources.expect::<Assets<Atlas>>().expect(id).image,
        handle
    );
    assert_eq!(world.resources.expect::<Assets<Image>>().len(), 2);
}

#[test]
fn limits_reject_oversized_before_next_job() {
    let server = server();
    let mut images = Assets::default();
    for limits in [
        Limits {
            max_file_bytes: std::fs::metadata(server.root().join(SMALL)).unwrap().len() as usize,
            ..Limits::default()
        },
        Limits {
            max_rgba_bytes: 256,
            ..Limits::default()
        },
        Limits {
            max_side: Some(8),
            ..Limits::default()
        },
    ] {
        let mut loader = ImagePreloader::new(&server, limits).unwrap();
        loader.request(PNG, 1).unwrap();
        loader.request(SMALL, 1).unwrap();
        let mut table = Assets::default();
        let done = drain(&mut loader, &mut table);
        assert!(
            matches!(&done[0].result, Err(AssetError::Validation { path, .. }) if path == &server.root().join(PNG))
        );
        assert_eq!(table.len(), 1);
        assert!(done[1].result.is_ok());
        assert_eq!(loader.progress().failed, 1);
    }
    let mut loader = ImagePreloader::new(&server, Limits::default()).unwrap();
    loader.request("missing.png", 1).unwrap();
    loader.request(ATLAS, 0).unwrap();
    let done = drain(&mut loader, &mut images);
    assert!(matches!(done[0].result, Err(AssetError::Io { .. })));
    assert!(matches!(done[1].result, Err(AssetError::Image { .. })));
    assert!(images.is_empty());
    let existing = images.add_with_path("missing.png", server.load_image(SMALL).unwrap());
    loader.request("missing.png", 0).unwrap();
    assert_eq!(
        drain(&mut loader, &mut images)
            .pop()
            .unwrap()
            .result
            .unwrap(),
        existing
    );
}

#[test]
fn cached_pixels_and_every_layout_are_checked() {
    let server = server();
    let layout = read_atlas_layout(&server, ATLAS).unwrap();
    let mut loader = ImagePreloader::new(&server, Limits::default()).unwrap();
    let mut images = Assets::default();
    let handle = images.add_with_path(PNG, server.load_image(SMALL).unwrap());
    loader.request(PNG, 1).unwrap();
    loader.request_atlas(&layout, 2).unwrap();
    let done = drain(&mut loader, &mut images);
    assert!(
        matches!(&done[0].result, Err(AssetError::Validation{path,..}) if path == &server.root().join(ATLAS))
    );
    assert_eq!(images.handle_by_path(PNG), Some(handle));
    images.get_mut(handle).unwrap().rgba.clear();
    loader.request(PNG, 1).unwrap();
    assert!(drain(&mut loader, &mut images)[0].result.is_err());
    let mut other =
        ImagePreloader::new(&AssetServer::with_root("elsewhere"), Limits::default()).unwrap();
    assert!(other.request_atlas(&layout, 1).is_err());
    assert_eq!(other.progress().pending, 0);
}

#[test]
fn invalid_keys_limits_and_additional_layouts_are_bounded() {
    let server = server();
    for limits in [
        Limits {
            max_images: 0,
            ..Limits::default()
        },
        Limits {
            max_requests: 0,
            ..Limits::default()
        },
        Limits {
            max_file_bytes: 0,
            ..Limits::default()
        },
        Limits {
            max_rgba_bytes: 0,
            ..Limits::default()
        },
        Limits {
            max_side: Some(0),
            ..Limits::default()
        },
    ] {
        assert!(ImagePreloader::new(&server, limits).is_err());
    }
    let mut loader = ImagePreloader::new(
        &server,
        Limits {
            max_requests: 1,
            ..Limits::default()
        },
    )
    .unwrap();
    for path in [
        "",
        "/a",
        "../b",
        "a/../b",
        r"C:\a",
        r"..\a",
        r"\\host\a",
        "C:a",
    ] {
        assert!(loader.request(path, 0).is_err(), "{path}");
    }
    let layout = read_atlas_layout(&server, ATLAS).unwrap();
    let other = read_atlas_layout(&server, &format!("./{ATLAS}")).unwrap();
    loader.request_atlas(&layout, 1).unwrap();
    loader.request_atlas(&layout, 2).unwrap();
    assert!(loader.request_atlas(&other, 2).is_err());
    assert!(loader.cancel(PNG));
    loader.request_atlas(&other, 2).unwrap();
}

#[test]
fn paused_worker_resumes_after_pump() {
    let server = server();
    let mut loader = ImagePreloader::new(
        &server,
        Limits {
            max_rgba_bytes: 256,
            ..Limits::default()
        },
    )
    .unwrap();
    let mut images = Assets::default();
    for path in [
        SMALL,
        "./demo/placeholder_8x8.png",
        "demo/./placeholder_8x8.png",
    ] {
        loader.request(path, 0).unwrap();
    }
    while loader.progress().pending > 0 {
        let done = loader.pump(&mut images);
        assert!(done.len() <= 1);
        std::thread::yield_now();
    }
    assert_eq!(images.len(), 3);
}

#[test]
fn repaired_png_retries_and_all_shared_layouts_must_fit() {
    use std::{fs, path::Path};

    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target");
    fs::create_dir_all(&target).unwrap();
    let root = target.join(format!("preload-repair-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let local = AssetServer::with_root(&root);
    for (name, width) in [("fits.ron", 8), ("wide.ron", 9)] {
        let text =
            format!(r#"Atlas(image:"sheet.png",frames:[(name:"frame",x:0,y:0,w:{width},h:8)])"#);
        fs::write(root.join(name), text).unwrap();
    }
    let fits = read_atlas_layout(&local, "fits.ron").unwrap();
    let wide = read_atlas_layout(&local, "wide.ron").unwrap();
    let mut loader = ImagePreloader::new(&local, Limits::default()).unwrap();
    let mut images = Assets::default();

    let png = root.join("sheet.png");
    fs::write(&png, b"broken").unwrap();
    loader.request_atlas(&fits, 0).unwrap();
    assert!(matches!(
        drain(&mut loader, &mut images)[0].result,
        Err(AssetError::Image { .. })
    ));
    assert!(images.is_empty());

    fs::copy(server().root().join(SMALL), &png).unwrap();
    loader.request_atlas(&fits, 0).unwrap();
    loader.request_atlas(&wide, 1).unwrap();
    let done = drain(&mut loader, &mut images);
    assert_eq!(done.len(), 1);
    assert!(
        matches!(&done[0].result, Err(AssetError::Validation { path, .. }) if path == &root.join("wide.ron"))
    );
    assert!(images.is_empty());

    fs::copy(server().root().join(PNG), &png).unwrap();
    loader.request_atlas(&fits, 0).unwrap();
    loader.request_atlas(&wide, 1).unwrap();
    let done = drain(&mut loader, &mut images);
    assert_eq!(done.len(), 1);
    assert!(done[0].result.is_ok());
    assert_eq!(images.len(), 1);
    assert_eq!(loader.progress().failed, 2);
    assert_eq!(loader.progress().succeeded, 1);
    fs::remove_dir_all(root).unwrap();
}
