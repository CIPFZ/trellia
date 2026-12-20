use super::*;
use crate::read_atlas_layout;

const SMALL: &str = "demo/placeholder_8x8.png";

fn server() -> AssetServer {
    AssetServer::with_root(concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets"))
}

// 手动推进与后台相同的取件和回件步骤，控制主线程插队点。
fn manual() -> ImagePreloader {
    ImagePreloader {
        server: server(),
        limits: Limits {
            max_requests: 2,
            max_rgba_bytes: 512,
            max_images: 1,
            ..Limits::default()
        },
        shared: Arc::default(),
        progress: Progress::default(),
    }
}

#[test]
fn late_reply_cannot_complete_same_path_again() {
    let mut p = manual();
    let mut table = Assets::default();
    p.request(SMALL, 1).unwrap();
    assert!(p.pump(&mut table).is_empty());
    let old = p.shared.take().unwrap();
    assert!(p.cancel(SMALL));
    assert!(!p.cancel(SMALL));
    p.request(SMALL, 1).unwrap();
    p.shared.finish(&old, server().load_image(SMALL));
    assert!(p.pump(&mut table).is_empty());
    assert!(table.is_empty());
    let current = p.shared.take().unwrap();
    p.shared.finish(&current, server().load_image(SMALL));
    assert!(p.cancel(SMALL));
    assert!(p.pump(&mut table).is_empty());
    assert_eq!(p.progress().cancelled, 2);
    assert_eq!(p.progress().pending, 0);
    assert!(table.is_empty());
}

#[test]
fn per_pump_limit_and_racing_registration() {
    let mut p = manual();
    let mut table = Assets::default();
    for key in ["low", "high"] {
        p.request(key, 0).unwrap();
    }
    p.request("high", 1).unwrap();
    assert!(p.pump(&mut table).is_empty());
    for key in ["high", "low"] {
        let task = p.shared.take().unwrap();
        assert_eq!(&*task, key);
        p.shared.finish(&task, server().load_image(SMALL));
    }
    let prior = table.add_with_path("high", server().load_image(SMALL).unwrap());
    let done = p.pump(&mut table);
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].result.as_ref().unwrap(), &prior);
    assert_eq!(table.len(), 1);
    assert_eq!(p.pump(&mut table).len(), 1);
    assert_eq!(table.len(), 2);
}

#[test]
fn staged_bytes_and_cancelled_reservation() {
    let mut p = manual();
    let mut table = Assets::default();
    for key in ["first", "second"] {
        p.request(key, 0).unwrap();
    }
    assert!(p.pump(&mut table).is_empty());
    let first = p.shared.take().unwrap();
    let second_path = "second";
    p.shared.finish(&first, server().load_image(SMALL));
    let second = p.shared.take().unwrap();
    assert!(!p.shared.lock().fits(257, 512));
    assert!(p.shared.lock().fits(256, 512));
    assert!(p.cancel(second_path));
    assert!(p.shared.admit(&second, 8, 8, p.limits).is_err());
    assert!(p.cancel("first"));
    assert!(p.shared.lock().fits(512, 512));
}

#[test]
fn late_layout_checks_new_and_shared_images() {
    let mut p = manual();
    let server = server();
    let layout = read_atlas_layout(&server, "demo/walker.atlas.ron").unwrap();
    let key = layout.image_path();
    let mut table = Assets::default();
    for cached in [false, true] {
        p.request(key, 1).unwrap();
        assert!(p.pump(&mut table).is_empty());
        let task = p.shared.take().unwrap();
        p.request_atlas(&layout, 0).unwrap();
        if cached {
            table.add_with_path(key, server.load_image(SMALL).unwrap());
        }
        p.shared.finish(&task, server.load_image(SMALL));
        let done = p.pump(&mut table);
        assert!(
            matches!(&done[0].result, Err(AssetError::Validation{path,..}) if path.ends_with(layout.path()))
        );
        assert_eq!(table.len(), usize::from(cached));
    }
}
