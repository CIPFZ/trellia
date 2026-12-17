//! UC-84 F1。仅执行参数解析和读取，独立于窗口系统及字体安装情况。

use super::parse_args;

#[test]
fn f1_rejects_extra_arguments_without_echoing_them() {
    let extra = "secret\u{202e}\u{85}第二章.ron";
    for args in [
        vec!["--story-file", "第一章.ron", extra],
        vec!["--story-file", "第一章.ron", "--story-file", extra],
        vec!["--story-file", "第一章.ron", "--capture", extra],
    ] {
        let err = parse_args(args.into_iter().map(Into::into)).err().unwrap();
        assert!(!err.contains("secret") && !err.contains(['\u{202e}', '\u{85}']));
    }
}

#[cfg(feature = "story")]
mod input {
    use super::super::{bounded_input, read_preview};
    use std::fs;
    use std::io::{self, Cursor, Read};
    use std::path::PathBuf;

    const MAX: usize = 256 * 1024;
    const END: &[u8] =
        br#"(format:1,work:"test",version:"1",chapter:"abc",start:"a",vars:[],nodes:[("a",End)])"#;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new() -> Self {
            let root = std::env::temp_dir();
            // macOS 的临时目录可能经过 /var 链接。只解析夹具根目录。
            #[cfg(unix)]
            let root = root.canonicalize().unwrap();
            let path = root.join(format!("trellia-trial-{}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn f1_reads_at_most_one_byte_over_the_limit_and_rejects_drift() {
        let mut reader = Cursor::new(vec![42; MAX + 1024]);
        assert!(bounded_input(&mut reader, MAX as u64).is_err());
        assert_eq!(reader.position(), (MAX + 1) as u64);
        for n in [3, 5] {
            assert!(bounded_input(&mut Cursor::new(vec![1; n]), 4).is_err());
        }
        struct Broken;
        impl Read for Broken {
            fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::other("secret"))
            }
        }
        let mut partial = END.chain(Broken);
        let err = bounded_input(&mut partial, END.len() as u64).unwrap_err();
        assert!(!err.contains("secret"));
    }

    #[test]
    fn f1_read_one_regular_chapter_only() {
        let scratch = Scratch::new();
        let dir = scratch.0.join("子目录.ron");
        fs::create_dir(&dir).unwrap();
        assert!(read_preview(&dir).is_err());
        let file = dir.join("第一 章.RoN");
        assert!(read_preview(&file).is_err());
        for bad in [&b""[..], &[0xff], b"not a chapter"] {
            fs::write(&file, bad).unwrap();
            assert!(read_preview(&file).is_err());
        }
        fs::write(&file, "secret\u{202e}\u{85}".repeat(1024)).unwrap();
        let err = read_preview(&file).err().unwrap();
        assert!(err.len() <= 256 && !err.contains("secret"));
        assert!(!err.contains(['\u{202e}', '\u{85}']));
        let mut padded = END.to_vec();
        padded.resize(MAX, b' ');
        fs::write(&file, &padded).unwrap();
        assert!(read_preview(&file).is_ok());
        assert_eq!(fs::read(&file).unwrap(), padded);
        padded.push(b' ');
        fs::write(&file, &padded).unwrap();
        assert!(read_preview(&file).is_err());
        fs::write(&file, END).unwrap();
        let other = dir.join("chapter.txt");
        fs::copy(&file, &other).unwrap();
        assert!(read_preview(&other).is_err());

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStringExt;
            use std::os::unix::fs::symlink;
            let link = scratch.0.join("link.ron");
            symlink(&file, &link).unwrap();
            assert!(read_preview(&link).is_err());
            let alias = scratch.0.join("alias");
            symlink(&dir, &alias).unwrap();
            assert!(read_preview(&alias.join("第一 章.RoN")).is_err());
            let raw = dir.join(std::ffi::OsString::from_vec(b"\xff.ron".to_vec()));
            // 文件系统未必接受非 UTF-8 文件名，只验证命令行不做有损转换。
            let opts =
                super::parse_args(["--story-file".into(), raw.clone().into_os_string()]).unwrap();
            assert_eq!(opts.preview.as_deref(), Some(raw.as_path()));
        }
    }
}
