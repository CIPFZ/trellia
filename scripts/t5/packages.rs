//! CPU-only G3 decoder. Check all other limits by relaxing exactly four bytes.
use character_player::{Budget, open};
use std::path::Path;

fn main() {
    let budget = Budget::default();
    let error = open(Path::new("over"), &budget).err().unwrap().to_string();
    assert!(
        error.contains("134217732") && error.contains("134217728"),
        "{error}"
    );
    assert!(
        open(Path::new("broken"), &budget)
            .err()
            .unwrap()
            .to_string()
            .contains("open.png")
    );
    let extra = open(
        Path::new("over"),
        &Budget {
            decoded: budget.decoded + 4,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(extra.usage.decoded, 134217732);
    assert_eq!(extra.pictures.len(), 9);
    drop(extra);
    for name in ["A", "B", "wide"] {
        let p = open(Path::new(name), &budget).unwrap();
        assert_eq!(p.pictures.len(), 6);
        assert_eq!(
            p.usage.decoded,
            843776 + if name == "wide" { 272 } else { 0 }
        );
        println!("{name} {} {}", p.usage.files, p.usage.decoded);
    }
    for i in 0..20 {
        let pkg = open(Path::new("A"), &budget).unwrap();
        let owner = std::sync::Arc::downgrade(&pkg.character);
        drop(pkg);
        assert!(owner.upgrade().is_none());
        eprintln!("closed {i} definitions=0");
    }
    let a = open(Path::new("full"), &budget).unwrap();
    let b = open(Path::new("full"), &budget).unwrap();
    for p in [&a, &b] {
        assert_eq!(p.usage.decoded, 128 << 20);
        assert_eq!(p.pictures.len(), 8);
        for (i, item) in p.pictures.iter().enumerate() {
            assert_eq!(item.image.rgba[0], (i + 1) as u8);
            assert_eq!(item.image.rgba.len(), 16 << 20);
        }
    }
    assert_ne!(
        a.pictures[0].image.rgba.as_ptr(),
        b.pictures[0].image.rgba.as_ptr()
    );
    println!(
        "double {} {}",
        a.usage.files + b.usage.files,
        a.usage.decoded + b.usage.decoded
    );
    std::hint::black_box((a, b));
}
