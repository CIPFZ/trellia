//! 输出文件安全（ADR-036）：日志、截图与启动失败都不覆盖、不截断已有文件。
//! 破坏性用例只作用于 target 下的临时副本，不触碰仓库素材。
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};

use character_player::output::{Reserved, create_new, write_ppm};

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("g3-output")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 小狐狸目录的完整副本。
#[cfg(feature = "window")]
fn fox_copy(name: &str) -> PathBuf {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox");
    let dir = scratch(name).join("fox");
    std::fs::create_dir_all(dir.join("images")).unwrap();
    std::fs::copy(src.join("character.ron"), dir.join("character.ron")).unwrap();
    for e in std::fs::read_dir(src.join("images")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dir.join("images").join(e.file_name())).unwrap();
    }
    dir
}

/// 目录下所有文件的相对路径与内容。
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            if m.is_dir() {
                stack.push(p);
            } else {
                let bytes = if m.is_file() {
                    std::fs::read(&p).unwrap()
                } else {
                    Vec::new()
                };
                out.push((p.strip_prefix(dir).unwrap().to_owned(), bytes));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn create_new_refuses_existing_paths_and_links() {
    let dir = scratch("create-new");
    let old = dir.join("old.txt");
    std::fs::write(&old, b"keep me").unwrap();
    let e = create_new(&old).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
    assert!(e.to_string().contains("old.txt"), "{e}");
    // 硬链接指向同一文件，同样拒绝。
    let hard = dir.join("hard.txt");
    std::fs::hard_link(&old, &hard).unwrap();
    assert!(create_new(&hard).is_err());
    #[cfg(unix)]
    {
        let soft = dir.join("soft.txt");
        std::os::unix::fs::symlink(&old, &soft).unwrap();
        assert!(create_new(&soft).is_err());
        // 悬空链接也不跟随，不会在链接目标处新建文件。
        let target = dir.join("target.txt");
        let dangling = dir.join("dangling.txt");
        std::os::unix::fs::symlink(&target, &dangling).unwrap();
        assert!(create_new(&dangling).is_err());
        assert!(!target.exists());
    }
    assert_eq!(std::fs::read(&old).unwrap(), b"keep me");
    // 上级目录不存在：不可创建。
    let e = create_new(&dir.join("missing/log.txt")).unwrap_err();
    assert_eq!(e.kind(), std::io::ErrorKind::NotFound);
}

#[test]
fn concurrent_same_name_creation_has_one_winner() {
    let dir = scratch("race");
    for round in 0..20 {
        let path = Arc::new(dir.join(format!("log-{round}.txt")));
        let gate = Arc::new(Barrier::new(8));
        let wins: usize = (0..8)
            .map(|_| {
                let (path, gate) = (path.clone(), gate.clone());
                std::thread::spawn(move || {
                    gate.wait();
                    create_new(&path).is_ok()
                })
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| usize::from(h.join().unwrap()))
            .sum();
        assert_eq!(wins, 1, "第 {round} 轮");
    }
    // 两组同名预留竞争：恰有一组成功，失败的一组不删除对方的文件。
    let out = Arc::new(dir.join("shots"));
    let gate = Arc::new(Barrier::new(2));
    let results: Vec<bool> = (0..2)
        .map(|_| {
            let (out, gate) = (out.clone(), gate.clone());
            std::thread::spawn(move || {
                gate.wait();
                Reserved::new(&out, &["a.ppm", "b.ppm", "c.ppm"]).map(std::mem::forget)
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|h| h.join().unwrap().is_ok())
        .collect();
    assert_eq!(results.iter().filter(|&&ok| ok).count(), 1, "{results:?}");
    let names: Vec<_> = snapshot(&out).into_iter().map(|(p, _)| p).collect();
    assert_eq!(names.len(), 3, "{names:?}");
}

#[test]
fn reservation_rolls_back_only_what_it_created() {
    let dir = scratch("reserve");
    std::fs::write(dir.join("2-bell.ppm"), b"earlier shot").unwrap();
    let before = snapshot(&dir);
    let e = Reserved::new(&dir, &["1-blink.ppm", "2-bell.ppm", "3-blink.ppm"]).unwrap_err();
    assert!(e.to_string().contains("2-bell.ppm"), "{e}");
    assert_eq!(snapshot(&dir), before);
    // 输出目录位置已是普通文件：不可创建。
    assert!(Reserved::new(&dir.join("2-bell.ppm"), &["x.ppm"]).is_err());
    assert_eq!(snapshot(&dir), before);
    // 正常写出：句柄只取一次，已写入的文件不会被撤销。
    let mut r = Reserved::new(&dir.join("run"), &["a.ppm", "b.ppm"]).unwrap();
    let created = r.created();
    write_ppm(r.take("a.ppm").unwrap(), 2, 1, [[1, 2, 3], [4, 5, 6]]).unwrap();
    assert!(r.take("a.ppm").is_none());
    r.discard();
    assert_eq!(
        std::fs::read(created[0].path()).unwrap(),
        b"P6\n2 1\n255\n\x01\x02\x03\x04\x05\x06"
    );
    assert!(!created[1].path().exists());
    assert!(!created[0].remove_if_untouched());
    #[cfg(unix)]
    {
        // 路径被换成链接后不再删除。
        let (_, c) = create_new(&dir.join("swap.txt")).unwrap();
        std::fs::remove_file(c.path()).unwrap();
        std::os::unix::fs::symlink(dir.join("2-bell.ppm"), c.path()).unwrap();
        assert!(!c.remove_if_untouched());
        assert!(std::fs::symlink_metadata(c.path()).is_ok());
    }
}

#[cfg(feature = "window")]
mod window {
    use super::*;
    use character_player::window::{Options, Show, app, outputs};
    use character_player::{Budget, open};
    use trellia::prelude::HeadlessRunner;

    fn options(log: Option<PathBuf>, capture: Option<PathBuf>) -> Options {
        Options {
            font: None,
            capture,
            log,
        }
    }
    fn start(fox: &Path, o: &Options) -> Result<trellia::prelude::App, String> {
        app(open(fox, &Budget::default()).unwrap(), o)
    }

    /// 日志指向角色清单、PNG 或已有日志时拒绝启动，原文件逐字节不变，目录仍可打开。
    #[test]
    fn log_never_truncates_existing_files() {
        let fox = fox_copy("log-existing");
        let old_log = fox.parent().unwrap().join("old.log");
        std::fs::write(&old_log, "earlier run\n").unwrap();
        let root = fox.parent().unwrap().to_owned();
        let before = snapshot(&root);
        for target in [
            fox.join("character.ron"),
            fox.join("images/body.png"),
            old_log.clone(),
        ] {
            assert!(target.exists(), "{}", target.display());
            let e = start(&fox, &options(Some(target.clone()), None))
                .err()
                .unwrap();
            assert!(e.contains("已存在"), "{e}");
            let e = start(&fox, &options(Some(target), Some(root.join("shots"))))
                .err()
                .unwrap();
            assert!(e.contains("已存在"), "{e}");
        }
        assert_eq!(snapshot(&root), before);
        open(&fox, &Budget::default()).unwrap();
        // 日志上级目录不存在：不可创建，也不留下任何东西。
        let missing = root.join("missing/run.log");
        assert!(start(&fox, &options(Some(missing), None)).is_err());
        assert_eq!(snapshot(&root), before);
    }

    /// 截图目录已有同名截图、重复执行截图、目录位置是文件：拒绝启动且不改动已有文件。
    #[test]
    fn capture_refuses_existing_outputs() {
        let fox = fox_copy("capture");
        let root = fox.parent().unwrap().to_owned();
        let shots = root.join("shots");
        std::fs::create_dir_all(&shots).unwrap();
        std::fs::write(shots.join("2-bell.ppm"), b"earlier").unwrap();
        let before = snapshot(&root);
        let fox_before = snapshot(&fox);
        let e = start(&fox, &options(None, Some(shots.clone())))
            .err()
            .unwrap();
        assert!(e.contains("2-bell.ppm"), "{e}");
        assert_eq!(snapshot(&root), before);
        // 第一次正常：预留五张截图与 log.txt，经句柄写入完整记录。
        let fresh = root.join("fresh");
        let first = start(&fox, &options(None, Some(fresh.clone()))).unwrap();
        let created = outputs(&first);
        assert_eq!(created.len(), 6);
        // 重复执行：第二次在任何写入前失败，第一次的文件不受影响。
        assert!(start(&fox, &options(None, Some(fresh.clone()))).is_err());
        drop(first);
        let log = std::fs::read_to_string(fresh.join("log.txt")).unwrap();
        assert_eq!(log, "op 1 Accepted\n");
        let after = snapshot(&fresh);
        assert!(start(&fox, &options(None, Some(fresh.clone()))).is_err());
        assert_eq!(snapshot(&fresh), after);
        // 目录位置是普通文件。
        let e = start(&fox, &options(None, Some(fox.join("character.ron"))));
        assert!(e.is_err());
        assert_eq!(snapshot(&fox), fox_before);
    }

    /// 正常日志：逐行写入新文件。
    #[test]
    fn normal_log_streams_into_a_new_file() {
        let fox = fox_copy("log-normal");
        let path = fox.parent().unwrap().join("run.log");
        let mut r = HeadlessRunner::new(start(&fox, &options(Some(path.clone()), None)).unwrap());
        let body = {
            let show = r.app().world().resources.expect::<Show>();
            let b = show.performer().pose().parts()[0];
            b.origin + (b.u + b.v) * 0.5
        };
        r.click(body);
        r.frames(70);
        drop(r);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("marker 1"), "{text}");
        assert!(start(&fox, &options(Some(path.clone()), None)).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
    }

    fn play(args: &[&std::ffi::OsStr]) -> std::process::Output {
        std::process::Command::new(env!("CARGO_BIN_EXE_character_player"))
            .arg("play")
            .args(args)
            .output()
            .unwrap()
    }

    /// 复现：日志指向 character.ron、字体无效。启动失败，清单逐字节不变，check 仍通过。
    #[test]
    fn failed_startup_keeps_files_and_cleans_only_its_own() {
        let fox = fox_copy("startup");
        let root = fox.parent().unwrap().to_owned();
        let missing = root.join("no-such-font.ttf");
        let bogus = root.join("bogus.ttf");
        std::fs::write(&bogus, b"not a font").unwrap();
        let before = snapshot(&root);
        let manifest = fox.join("character.ron");
        let out = play(&[
            fox.as_os_str(),
            "--font".as_ref(),
            missing.as_os_str(),
            "--log".as_ref(),
            manifest.as_os_str(),
        ]);
        assert_eq!(out.status.code(), Some(1));
        let out = play(&[
            fox.as_os_str(),
            "--font".as_ref(),
            bogus.as_os_str(),
            "--log".as_ref(),
            manifest.as_os_str(),
        ]);
        assert_eq!(out.status.code(), Some(1));
        assert_eq!(snapshot(&root), before);
        let check = std::process::Command::new(env!("CARGO_BIN_EXE_character_player"))
            .arg("check")
            .arg(&fox)
            .output()
            .unwrap();
        assert!(check.status.success());
        // 字体缺失在新建任何输出之前失败。
        let log = root.join("new.log");
        let out = play(&[
            fox.as_os_str(),
            "--font".as_ref(),
            missing.as_os_str(),
            "--log".as_ref(),
            log.as_os_str(),
        ]);
        assert_eq!(out.status.code(), Some(1));
        assert!(!log.exists());
        // 字体无法解析时后端在开窗前失败：撤销本次新建且仍为空的日志。
        let out = play(&[
            fox.as_os_str(),
            "--font".as_ref(),
            bogus.as_os_str(),
            "--log".as_ref(),
            log.as_os_str(),
        ]);
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(!log.exists());
        assert_eq!(snapshot(&root), before);
    }
}
