//! G3.7 P1～P5：可搬移目录、定位失败、拒绝无效清单、预算边界与同尺寸换色（ADR-036）。
use std::path::{Path, PathBuf};
use std::process::Command;

use character_player::{Budget, LoadError, Stage, open};
use trellia_assets::decode_png;

fn fox_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/demo/fox")
}
/// 每个测试独占的空目录。
fn fresh(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join("g3-dir")
        .join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
fn copy_fox(dst: &Path) {
    std::fs::create_dir_all(dst.join("images")).unwrap();
    std::fs::copy(fox_dir().join("character.ron"), dst.join("character.ron")).unwrap();
    for e in std::fs::read_dir(fox_dir().join("images")).unwrap() {
        let e = e.unwrap();
        std::fs::copy(e.path(), dst.join("images").join(e.file_name())).unwrap();
    }
}
fn edit(dir: &Path, from: &str, to: &str) {
    let path = dir.join("character.ron");
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains(from), "清单中找不到 {from}");
    std::fs::write(path, text.replacen(from, to, 1)).unwrap();
}
fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = vec![(
        dir.join("character.ron"),
        std::fs::read(dir.join("character.ron")).unwrap(),
    )];
    let mut images: Vec<_> = std::fs::read_dir(dir.join("images"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    images.sort();
    out.extend(images.into_iter().map(|p| {
        let b = std::fs::read(&p).unwrap();
        (p, b)
    }));
    out
}
fn err(dir: &Path) -> LoadError {
    open(dir, &Budget::default()).err().expect("应当失败")
}
fn bin(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_character_player"))
        .args(args)
        .current_dir(cwd)
        // 加载器不得退回资产根查找；即使设置了也不应被使用。
        .env("TRELLIA_ASSETS", "/nonexistent")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).unwrap(),
        String::from_utf8(out.stderr).unwrap(),
    )
}
const TABLE: &[&str] = &[
    "--until",
    "7920",
    "--step",
    "120",
    "--op",
    "0:click",
    "--sample",
    "0,1680,1800,1920,4800,5400,6480,7200,7560,7920",
];

/// 只用标准库写出未压缩的 RGBA8 PNG，供换色试验使用。
fn png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    fn crc(data: &[u8]) -> u32 {
        let mut c = !0u32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 == 1 {
                    0xedb8_8320 ^ (c >> 1)
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    let mut raw = Vec::new();
    for row in rgba.chunks(w as usize * 4) {
        raw.push(0);
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let blocks: Vec<_> = raw.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        z.push(u8::from(i + 1 == blocks.len()));
        let n = block.len() as u16;
        z.extend(n.to_le_bytes());
        z.extend((!n).to_le_bytes());
        z.extend_from_slice(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw {
        a = (a + u32::from(x)) % 65521;
        b = (b + a) % 65521;
    }
    z.extend(((b << 16) | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut chunk = |kind: &[u8], body: &[u8]| {
        out.extend((body.len() as u32).to_be_bytes());
        let mut c = kind.to_vec();
        c.extend_from_slice(body);
        out.extend_from_slice(&c);
        out.extend(crc(&c).to_be_bytes());
    };
    let mut ihdr = w.to_be_bytes().to_vec();
    ihdr.extend(h.to_be_bytes());
    ihdr.extend([8, 6, 0, 0, 0]);
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &z);
    chunk(b"IEND", &[]);
    out
}

#[test]
fn p1_moved_twice_from_an_empty_cwd() {
    let root = fresh("p1");
    let cwd = root.join("空 工作目录");
    std::fs::create_dir_all(&cwd).unwrap();
    let mut dir = root.join("角色 目录 一").join("小狐狸 v1");
    copy_fox(&dir);
    let mut outputs = Vec::new();
    for next in [root.join("另 一处").join("狐 狸"), root.join("第三 处")] {
        let d = dir.to_str().unwrap();
        let (code, out, stderr) = bin(&cwd, &["check", d]);
        assert_eq!(code, 0, "{stderr}");
        assert!(
            out.ends_with("检查通过\n") && stderr.is_empty(),
            "{out}{stderr}"
        );
        let manifest = dir.join("character.ron");
        let mut args = vec!["replay", manifest.to_str().unwrap()];
        args.extend_from_slice(TABLE);
        let (code, out, stderr) = bin(&cwd, &args);
        assert_eq!(code, 0, "{stderr}");
        assert!(stderr.is_empty(), "离线回放不应初始化窗口或音频：{stderr}");
        outputs.push(out);
        std::fs::create_dir_all(next.parent().unwrap()).unwrap();
        std::fs::rename(&dir, &next).unwrap();
        dir = next;
    }
    let (code, out, _) = bin(&cwd, &["check", dir.to_str().unwrap()]);
    assert_eq!(code, 0, "{out}");
    assert_eq!(outputs[0], outputs[1]);
    let o = &outputs[0];
    assert!(o.contains("t=1800 提示 回应 代次=1 动作=20 轮次=0 时刻=1800 标记 1 铃声"));
    assert!(o.contains("t=1680 待机 10:1680/0") && o.contains("t=6480 待机 10:1680/1"));
    assert_eq!(
        std::fs::read_dir(&cwd).unwrap().count(),
        0,
        "不在工作目录写文件"
    );
}

#[test]
fn p2_broken_images_are_located_then_repaired() {
    let source = snapshot(&fox_dir());
    let dir = fresh("p2");
    copy_fox(&dir);
    let open_png = dir.join("images/open.png");
    let good = std::fs::read(&open_png).unwrap();
    let fist = std::fs::read(dir.join("images/fist.png")).unwrap();
    let cases: [(&dyn Fn(), &str); 3] = [
        (&|| std::fs::remove_file(&open_png).unwrap(), "文件不存在"),
        (
            &|| std::fs::write(&open_png, &good[..40]).unwrap(),
            "图片 3 不是有效 PNG",
        ),
        (
            &|| std::fs::write(&open_png, &fist).unwrap(),
            "52×56 与清单不符，图片 3 应为 68×68",
        ),
    ];
    for (break_it, needle) in cases {
        break_it();
        let e = err(&dir);
        assert_eq!(
            (e.stage, e.path.as_deref()),
            (Stage::Image, Some("images/open.png")),
            "{e}"
        );
        assert!(e.message.contains(needle), "{e}");
        let (code, _, stderr) = bin(&dir, &["check", "."]);
        assert_eq!(code, 1);
        assert!(
            stderr.contains("[图片] images/open.png") && stderr.contains(needle),
            "{stderr}"
        );
        std::fs::write(&open_png, &good).unwrap();
        assert!(open(&dir, &Budget::default()).is_ok());
    }
    let wrong = "Attachment(slot: 3, keys: [(at: 1800, value: Some(3))";
    edit(
        &dir,
        wrong,
        "Attachment(slot: 3, keys: [(at: 1800, value: Some(5))",
    );
    let e = err(&dir);
    assert_eq!(e.stage, Stage::Structure);
    assert!(
        e.message.contains("附件 5 属于插槽 4，不能装在插槽 3"),
        "{e}"
    );
    edit(
        &dir,
        "Attachment(slot: 3, keys: [(at: 1800, value: Some(5))",
        wrong,
    );
    assert!(open(&dir, &Budget::default()).is_ok());
    assert_eq!(snapshot(&fox_dir()), source, "原样例不被改写");
}

#[test]
fn p3_invalid_manifests_are_rejected_before_using_images() {
    let cases: &[(&str, &str, Stage, &str)] = &[
        (
            "requires: [\"interaction\"]",
            "requires: [\"interaction\", \"skeleton-ik\"]",
            Stage::Version,
            "未知必需能力 \"skeleton-ik\"",
        ),
        (
            "format: (major: 1, minor: 0)",
            "format: (major: 2, minor: 0)",
            Stage::Version,
            "不支持格式 2.0",
        ),
        (
            "units_per_second: 7200",
            "units_per_second: 60",
            Stage::Version,
            "不支持时基 60",
        ),
        (
            "requires: [\"interaction\"]",
            "requires: []",
            Stage::Version,
            "须在 requires 中声明",
        ),
        (
            "(id: 20, name: \"挥手\"",
            "(id: 10, name: \"挥手\"",
            Stage::Structure,
            "动作 10 重复",
        ),
        (
            "(id: 1, name: \"躯干\", parent: None)",
            "(id: 1, name: \"躯干\", parent: Some(3))",
            Stage::Structure,
            "关节",
        ),
        (
            "\"images/body.png\"",
            "\"../body.png\"",
            Stage::Structure,
            "不得包含 . 或 .. 段",
        ),
        (
            "\"images/body.png\"",
            "\"/tmp/body.png\"",
            Stage::Structure,
            "必须是相对路径",
        ),
        (
            "\"images/body.png\"",
            "\"images\\\\body.png\"",
            Stage::Structure,
            "反斜杠",
        ),
        (
            "\"images/body.png\"",
            "\"C:images/body.png\"",
            Stage::Structure,
            "盘符",
        ),
        (
            "\"images/eyes-closed.png\"",
            "\"images/BODY.png\"",
            Stage::Structure,
            "仅大小写不同",
        ),
        (
            "(id: 6, path: \"images/eyes-closed.png\", size: (112, 44)),",
            "(id: 6, path: \"images/eyes-closed.png\", size: (112, 44)),\n        (id: 7, path: \"images/extra.png\", size: (1, 1)),",
            Stage::Structure,
            "图片 7（images/extra.png）未被任何附件引用",
        ),
        (
            "rest: (translation: (46, -54))",
            "rest: (translation: (NaN, -54))",
            Stage::Structure,
            "关节 2 静止值无效",
        ),
        (
            "character: (id: 1, name: \"小狐狸\")",
            "character: (id: 1, name: \"小狐狸\", colour: \"red\")",
            Stage::Manifest,
            "colour",
        ),
        (
            "reentry: Ignore",
            "reentry: Queue",
            Stage::Manifest,
            "Queue",
        ),
        (
            "trigger: 100",
            "trigger: 4294967296",
            Stage::Manifest,
            "RON 解析失败",
        ),
        (
            "(id: 1, name: \"躯干\", parent: None)",
            "(id: 1, name: \"躯干\")",
            Stage::Manifest,
            "parent",
        ),
    ];
    for (i, &(from, to, stage, needle)) in cases.iter().enumerate() {
        let dir = fresh(&format!("p3-{i}"));
        copy_fox(&dir);
        edit(&dir, from, to);
        // 删掉一张图：若加载器先读图片，错误会落在图片阶段。
        std::fs::remove_file(dir.join("images/fist.png")).unwrap();
        let before = std::fs::read(dir.join("character.ron")).unwrap();
        let e = err(&dir);
        assert_eq!(e.stage, stage, "{to}：{e}");
        assert!(e.to_string().contains(needle), "{to}：{e}");
        assert_eq!(std::fs::read(dir.join("character.ron")).unwrap(), before);
    }
}

#[test]
fn p3_paths_on_disk_must_match_exactly_and_stay_inside() {
    let dir = fresh("p3-disk");
    copy_fox(&dir);
    edit(&dir, "\"images/body.png\"", "\"images/Body.png\"");
    let e = err(&dir);
    assert_eq!(
        (e.stage, e.path.as_deref()),
        (Stage::Image, Some("images/Body.png"))
    );
    assert!(
        e.message.contains("大小写不符") && e.message.contains("body.png"),
        "{e}"
    );
    #[cfg(unix)]
    {
        let dir = fresh("p3-link");
        copy_fox(&dir.join("fox"));
        std::fs::rename(dir.join("fox/images/body.png"), dir.join("outside.png")).unwrap();
        std::os::unix::fs::symlink("../../outside.png", dir.join("fox/images/body.png")).unwrap();
        let e = err(&dir.join("fox"));
        assert!(e.message.contains("链接指向角色目录之外"), "{e}");
        // 目录内的链接可用。
        std::fs::rename(dir.join("outside.png"), dir.join("fox/images/real.png")).unwrap();
        std::fs::remove_file(dir.join("fox/images/body.png")).unwrap();
        std::os::unix::fs::symlink("real.png", dir.join("fox/images/body.png")).unwrap();
        assert!(open(&dir.join("fox"), &Budget::default()).is_ok());
    }
}

#[test]
fn p3_newer_minor_accepts_only_ignorable_extras() {
    let dir = fresh("p3-minor");
    copy_fox(&dir);
    edit(
        &dir,
        "format: (major: 1, minor: 0),",
        "format: (major: 1, minor: 3),\n    extras: {\"editor\": (zoom: 2, grid: true)},",
    );
    let pkg = open(&dir, &Budget::default()).unwrap();
    assert_eq!((pkg.format.major, pkg.format.minor), (1, 3));
    edit(&dir, "    extras:", "    layers: [],\n    extras:");
    let e = err(&dir);
    assert!(
        e.stage == Stage::Manifest && e.message.contains("layers"),
        "{e}"
    );
}

#[test]
fn p4_budgets_pass_at_the_limit_and_fail_one_past_it() {
    let dir = fresh("p4");
    copy_fox(&dir);
    let pkg = open(&dir, &Budget::default()).unwrap();
    let manifest = std::fs::metadata(dir.join("character.ron")).unwrap().len();
    let largest = pkg
        .pictures
        .iter()
        .map(|p| std::fs::metadata(dir.join(&p.path)).unwrap().len())
        .max()
        .unwrap();
    assert_eq!((pkg.usage.decoded, pkg.pictures.len()), (843_776, 6));
    let exact = Budget {
        manifest,
        images: 6,
        side: 472,
        file: largest,
        decoded: 843_776,
    };
    assert!(open(&dir, &exact).is_ok());
    let over: [(Budget, &str); 5] = [
        (
            Budget {
                manifest: manifest - 1,
                ..exact
            },
            "清单文件",
        ),
        (Budget { images: 5, ..exact }, "不同图片 6 张，超过上限 5"),
        (Budget { side: 471, ..exact }, "超过单边上限 471"),
        (
            Budget {
                file: largest - 1,
                ..exact
            },
            "超过上限",
        ),
        (
            Budget {
                decoded: 843_775,
                ..exact
            },
            "解码 RGBA8 合计 843776 字节，超过上限 843775",
        ),
    ];
    for (budget, needle) in over {
        let e = open(&dir, &budget).err().expect("超限应失败");
        assert_eq!(e.stage, Stage::Budget, "{e}");
        assert!(e.message.contains(needle), "{e}");
    }
    // 数量、单边和解码合计在读任何图片之前判定。
    std::fs::remove_file(dir.join("images/body.png")).unwrap();
    for b in [
        Budget { images: 5, ..exact },
        Budget { side: 471, ..exact },
        Budget {
            decoded: 843_775,
            ..exact
        },
    ] {
        assert_eq!(open(&dir, &b).err().unwrap().stage, Stage::Budget);
    }
    // 同一张图被两个附件使用只计一次。
    let dir = fresh("p4-shared");
    copy_fox(&dir);
    edit(
        &dir,
        "        (id: 6, path: \"images/eyes-closed.png\", size: (112, 44)),\n",
        "",
    );
    edit(&dir, "(id: 6, image: 6,", "(id: 6, image: 5,");
    std::fs::remove_file(dir.join("images/eyes-closed.png")).unwrap();
    let shared = Budget {
        images: 5,
        decoded: 843_776 - 112 * 44 * 4,
        ..Budget::default()
    };
    let pkg = open(&dir, &shared).unwrap();
    assert_eq!((pkg.pictures.len(), pkg.usage.decoded), (5, shared.decoded));
    assert_eq!(pkg.attachments[&5], pkg.attachments[&6]);
}

#[test]
fn p5_same_size_recolour_opens_as_new_content_and_bad_version_leaves_old_intact() {
    let root = fresh("p5");
    let (v1, v2, v3) = (root.join("v1"), root.join("v2"), root.join("v3"));
    for d in [&v1, &v2, &v3] {
        copy_fox(d);
    }
    let path = v2.join("images/body.png");
    let mut body = decode_png(&path, &std::fs::read(&path).unwrap(), |_, _| Ok(())).unwrap();
    for px in body.rgba.chunks_mut(4) {
        px.swap(0, 2);
    }
    std::fs::write(&path, png(body.width, body.height, &body.rgba)).unwrap();
    std::fs::write(v3.join("images/body.png"), b"not a png").unwrap();
    let old = open(&v1, &Budget::default()).unwrap();
    let new = open(&v2, &Budget::default()).unwrap();
    let pixels = |p: &character_player::Package| p.picture(1).unwrap().image.rgba.clone();
    assert_eq!(pixels(&new), body.rgba);
    assert_ne!(pixels(&old), pixels(&new));
    let before = pixels(&old);
    assert_eq!(err(&v3).stage, Stage::Image);
    // 失败的新版本不影响已经打开的旧版本。
    assert_eq!(pixels(&old), before);
    let script =
        character_player::Script::parse(&TABLE.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
            .unwrap();
    assert_eq!(
        character_player::replay(&old, &script).unwrap(),
        character_player::replay(&new, &script).unwrap(),
        "换色不改变动作"
    );
    #[cfg(feature = "window")]
    {
        use trellia::prelude::{Assets, Image};
        // 每次打开都装配新的资源容器，不复用旧表中的同号句柄。
        let app = character_player::window::app(new, &Default::default()).unwrap();
        let images = app.world().resources.expect::<Assets<Image>>();
        assert!(images.iter().any(|(_, i)| i.rgba == body.rgba));
        assert!(images.iter().all(|(_, i)| i.rgba != before));
    }
}
