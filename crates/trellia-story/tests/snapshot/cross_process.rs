//! 使用子进程的标准输入传递已编码字节，不共享进度对象或存储目录。
use super::*;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    process::{Command, Stdio},
};

const LAPS: [usize; 4] = [254, 255, 256, 10_000];
const CHILD: &str = "TRELLIA_SNAPSHOT_PIPE";
const VERIFIED: &str = "verified 14 original + 14 renamed, 42 continuations, 4 ferries";

type Path = Vec<&'static str>;

fn prefixes() -> BTreeMap<Path, Vec<Path>> {
    let mut map = BTreeMap::<_, Vec<_>>::new();
    for (a, b) in [
        ("light", "signal"),
        ("light", "bottle"),
        ("leave", "bottle"),
    ] {
        let route = ["", a, "", "", b, ""];
        for n in 0..=route.len() {
            map.entry(route[..n].to_vec())
                .or_default()
                .push(route[n..].to_vec());
        }
    }
    assert_eq!(map.len(), 14);
    map
}

fn write_frame(out: &mut impl Write, data: &[u8]) {
    out.write_all(&(data.len() as u32).to_le_bytes()).unwrap();
    out.write_all(data).unwrap();
}

fn read_frame(input: &mut impl Read) -> Vec<u8> {
    let mut size = [0; 4];
    input.read_exact(&mut size).unwrap();
    let len = u32::from_le_bytes(size) as usize;
    assert!((1..=1024 * 1024).contains(&len));
    let mut bytes = vec![0; len];
    input.read_exact(&mut bytes).unwrap();
    bytes
}

fn check_copy(actual: &Session, direct: &Session) {
    let a = actual.view().point();
    let b = direct.view().point();
    assert_eq!(a.node(), b.node());
    assert_eq!(a.line_id(), b.line_id());
    assert_eq!(a.text(), b.text());
    assert_eq!(a.value("lit"), b.value("lit"));
    assert_eq!(
        a.options().collect::<Vec<_>>(),
        b.options().collect::<Vec<_>>()
    );
    assert_eq!(bytes(actual), bytes(direct));
}

fn verify(mut input: impl Read, old: &Arc<Chapter>, new: &Arc<Chapter>) {
    let mut count = 0;
    for (prefix, suffixes) in prefixes() {
        for (book, updated) in [(old, false), (new, true)] {
            let data = read_frame(&mut input);
            let action = |id: &'static str| {
                if updated && id == "signal" {
                    "raise"
                } else {
                    id
                }
            };
            for suffix in &suffixes {
                let mut loaded = resume(book, &data);
                let mut direct = start(book);
                for id in &prefix {
                    step(&mut direct, action(id));
                }
                check_copy(&loaded, &direct);
                for id in suffix {
                    assert_eq!(step(&mut loaded, action(id)), step(&mut direct, action(id)));
                    check_copy(&loaded, &direct);
                }
                assert!(loaded.view().point().is_end());
                assert_eq!(step(&mut loaded, "").stop, Stop::NoChange);
                count += 1;
            }
        }
    }
    assert_eq!(count, 42);
    let ferry = chapter(FERRY);
    for _ in LAPS {
        let mut s = resume(&ferry, &read_frame(&mut input));
        assert!(s.view().truncated());
        assert_eq!(s.view().history().count(), 128);
        assert_eq!(
            step(&mut s, "leave").events,
            [Event::Ending("harbor".into())]
        );
    }
    assert_eq!(input.read(&mut [0]).unwrap(), 0);
    println!("{VERIFIED}");
}

#[test]
fn r1_r3_cross_process() {
    let old = chapter(FOG);
    let new = chapter(&renamed(FOG));
    if std::env::var_os(CHILD).is_some() {
        verify(std::io::stdin().lock(), &old, &new);
        return;
    }
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "cross_process::r1_r3_cross_process",
            "--nocapture",
        ])
        .env(CHILD, "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = child.stdin.take().unwrap();
    for prefix in prefixes().keys() {
        let original = bytes(&walk(&old, prefix));
        let saved = Snapshot::decode(&old, &original).unwrap();
        let migrated = saved.migrate(&old, &new, RENAME.as_bytes()).unwrap();
        assert_eq!(saved.encode().unwrap(), original);
        write_frame(&mut out, &original);
        write_frame(&mut out, &migrated.encode().unwrap());
    }
    let mut s = start(&chapter(FERRY));
    let mut lap = 0;
    for n in LAPS {
        for _ in lap..n {
            step(&mut s, "again");
        }
        lap = n;
        write_frame(&mut out, &bytes(&s));
    }
    drop(out);
    let result = child.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains(VERIFIED),
        "{stdout}"
    );
}
