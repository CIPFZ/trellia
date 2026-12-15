use super::*;

#[test]
fn zoom_preserves_pointer_and_bounds() {
    let mut view = View::default();
    view.pan([14., -70.]);
    for p in [[75., 9.], [-88., 4.]] {
        let anchor = view.local(p);
        for factor in [1.5, 1000., 0.0001, 0., f32::NAN] {
            view.zoom_at(p, factor);
            assert!((0.125..=8.).contains(&view.zoom()));
            for (x, y) in view.local(p).into_iter().zip(anchor) {
                assert!((x - y).abs() < 0.001);
            }
        }
    }
    let saved = view;
    view.pan([f32::INFINITY, 1.]);
    assert_eq!(view, saved);
}

#[test]
fn listing_is_ordered_and_does_not_parse_or_write_files() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/animator-tests")
        .join(format!("list-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("图片")).unwrap();
    let file = dir.join("character.ron");
    std::fs::write(&file, b"not a character").unwrap();
    let entries = list(&dir).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].directory);
    assert_eq!(entries[1].path, file);
    assert_eq!(entries[1].bytes, 15);
    assert!(list(&file).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"not a character");
    std::fs::remove_dir_all(dir).unwrap();
}
