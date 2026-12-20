//! UC-88。按组件检查可信路径，使用存活句柄及独立的按名观察核对对象。
use super::*;
use std::{
    fs::{Metadata, OpenOptions},
    path::Component,
};

pub(super) fn device(s: &str) -> bool {
    let stem = s
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| n.chars().count() == 1 && "0123456789¹²³".contains(n))
    })
}

pub(super) fn validate(path: &Path) -> Result<(), Fault> {
    let raw = path.as_os_str().as_encoded_bytes();
    let invalid = path.components().any(|part| match part {
        Component::ParentDir => true,
        #[cfg(windows)]
        Component::Prefix(p) => !matches!(p.kind(), std::path::Prefix::Disk(_)),
        #[cfg(windows)]
        Component::Normal(p) => p
            .to_str()
            .is_none_or(|n| n.contains(':') || n.ends_with([' ', '.']) || device(n)),
        _ => false,
    });
    if invalid
        || !path.is_absolute()
        || path.parent().is_none()
        || raw.starts_with(b"//")
        || raw.contains(&0)
    {
        return Err(Stage::Root.fault(Reason::InvalidPath));
    }
    Ok(())
}

fn check(meta: &Metadata, dir: bool, stage: Stage) -> Result<(), Fault> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err(stage.fault(Reason::InvalidType));
        }
    }
    if (dir && meta.is_dir()) || (!dir && meta.is_file()) {
        Ok(())
    } else {
        Err(stage.fault(Reason::InvalidType))
    }
}

pub(super) type Key = (u64, u64);

pub(super) struct Info {
    pub key: Key,
    pub links: u64,
    pub meta: Metadata,
}

#[cfg(unix)]
fn info(meta: Metadata, stage: Stage) -> Result<Info, Fault> {
    use std::os::unix::fs::MetadataExt;
    if meta.ino() == 0 {
        return Err(stage.fault(Reason::Unsupported));
    }
    Ok(Info {
        key: (meta.dev(), meta.ino()),
        links: meta.nlink(),
        meta,
    })
}

pub(super) fn handle(f: &File, dir: bool, stage: Stage) -> Result<Info, Fault> {
    let meta = f.metadata().map_err(|e| stage.io(e))?;
    check(&meta, dir, stage)?;
    #[cfg(unix)]
    {
        info(meta, stage)
    }
    #[cfg(windows)]
    {
        let id = winapi_util::file::information(f).map_err(|e| stage.io(e))?;
        if id.file_index() == 0 || id.number_of_links() == 0 {
            return Err(stage.fault(Reason::Unsupported));
        }
        Ok(Info {
            key: (id.volume_serial_number(), id.file_index()),
            links: id.number_of_links(),
            meta,
        })
    }
}

fn options() -> OpenOptions {
    let mut op = OpenOptions::new();
    op.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT
        op.custom_flags(0x0220_0000);
    }
    op
}

pub(super) fn named(path: &Path, dir: bool, stage: Stage) -> Result<Info, Fault> {
    if dir {
        let mut ancestor = PathBuf::new();
        for part in path.components() {
            ancestor.push(part);
            if matches!(part, Component::Normal(_)) && ancestor != path {
                check(
                    &fs::symlink_metadata(&ancestor).map_err(|e| stage.io(e))?,
                    true,
                    stage,
                )?;
            }
        }
    }
    let meta = fs::symlink_metadata(path).map_err(|e| stage.io(e))?;
    check(&meta, dir, stage)?;
    #[cfg(unix)]
    {
        info(meta, stage)
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let f = options()
            .access_mode(0x80)
            .open(path)
            .map_err(|e| stage.io(e))?;
        handle(&f, dir, stage)
    }
}

// 在打开前先拒绝 FIFO、设备、符号链接等，避免阻塞或跟随跳转。
pub(super) fn open(path: &Path, dir: bool, stage: Stage) -> Result<(File, Info), Fault> {
    let expected = named(path, dir, stage)?;
    let file = options()
        .write(cfg!(windows) && stage == Stage::Sync)
        .open(path)
        .map_err(|e| stage.io(e))?;
    let actual = handle(&file, dir, stage)?;
    if expected.key != actual.key {
        return Err(stage.fault(Reason::Changed));
    }
    Ok((file, actual))
}
