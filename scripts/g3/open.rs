//! G3.7 离线探针：同一份目录打开、释放 20 轮，配合观察器区分实际释放与分配器保留。
#![forbid(unsafe_code)]

use std::hint::black_box;
use std::path::Path;

use character_player::{Budget, open};

#[inline(never)]
fn mark(n: usize) {
    black_box(Vec::<u8>::with_capacity(black_box(n)));
}

fn rss() -> Option<u64> {
    let pid = std::process::id().to_string();
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &pid])
        .output()
        .ok()?;
    let kb = String::from_utf8_lossy(&out.stdout).trim().parse::<u64>().ok()?;
    kb.checked_mul(1024)
}

fn main() {
    let dir = std::env::args().nth(1).expect("目录");
    for round in 0..20 {
        mark(131027);
        let pkg = open(Path::new(&dir), &Budget::default()).expect("打开");
        mark(131023);
        let decoded = pkg.usage.decoded;
        drop(pkg);
        mark(131021);
        let bytes = rss().map_or_else(|| "NA".to_owned(), |n| n.to_string());
        eprintln!("round={round} decoded={decoded} rss={bytes}");
    }
}
