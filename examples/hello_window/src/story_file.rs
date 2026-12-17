//! UC-84。仅供 dialogue 可执行入口使用。信任用户指定的本地目录，不跟随链接。
use std::{
    fs::{self, File, Metadata},
    io::Read,
    path::{Component, Path, PathBuf},
};
use trellia::story::{Chapter, Diagnostic};

const MAX_BYTES: usize = 256 * 1024;

#[cfg(windows)]
fn check_windows_path(path: &Path) -> Result<(), &'static str> {
    use std::path::Prefix;
    // 在任何元数据查询前拒绝 UNC、设备命名空间、相对盘符、备用数据流。
    for part in path.components() {
        match part {
            Component::Prefix(prefix) => {
                if !matches!(prefix.kind(), Prefix::Disk(_)) {
                    return Err("path nonlocal 请使用本地路径");
                }
                if !path.is_absolute() {
                    return Err("path drive-relative 不支持盘符相对路径");
                }
            }
            Component::RootDir if !path.is_absolute() => {
                return Err("path nonlocal 请使用本地路径");
            }
            Component::Normal(name) => {
                let name = name
                    .to_str()
                    .ok_or("path nonunicode 不支持此 Windows 文件名")?;
                if name.contains(':') {
                    return Err("path stream 不支持备用数据流");
                }
                let stem = name
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .trim_end()
                    .to_ascii_uppercase();
                if name.ends_with([' ', '.'])
                    || matches!(
                        stem.as_str(),
                        "NUL" | "CON" | "CONIN$" | "CONOUT$" | "PRN" | "AUX"
                    )
                    || ["COM", "LPT"].into_iter().any(|prefix| {
                        stem.strip_prefix(prefix).is_some_and(|suffix| {
                            suffix.chars().count() == 1 && "0123456789¹²³".contains(suffix)
                        })
                    })
                {
                    return Err("path device 路径包含设备名或无效结尾");
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn check_type(m: &Metadata, file: bool) -> Result<(), &'static str> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes() & 0x400 != 0 {
            return Err("path reparse 不支持 Windows 重解析点");
        }
    }
    if !m.is_file() && !m.is_dir() {
        return Err("path link/special 不支持链接或特殊文件");
    }
    if file != m.is_file() {
        return Err("path type 需指向普通文件，父级应为目录");
    }
    Ok(())
}

fn open(path: &Path) -> Result<File, String> {
    #[cfg(windows)]
    check_windows_path(path)?;
    if !path
        .extension()
        .is_some_and(|s| s.eq_ignore_ascii_case("ron"))
    {
        return Err("path extension 请选择 .ron 文件".into());
    }
    // 保留 .. 之前的路径组件，避免先规范化而绕过对中间链接的检查。
    let mut prefix = PathBuf::new();
    let mut parts = path.components().peekable();
    while let Some(part) = parts.next() {
        prefix.push(part);
        if matches!(part, Component::Normal(_)) {
            let m = fs::symlink_metadata(&prefix)
                .map_err(|err| format!("path metadata 无法检查路径（{:?}）", err.kind()))?;
            check_type(&m, parts.peek().is_none())?;
        }
    }
    File::open(path).map_err(|err| format!("path open 无法打开文件（{:?}）", err.kind()))
}

pub(super) fn bounded_input(reader: &mut impl Read, len: u64) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|err| format!("input read 读取失败（{:?}）", err.kind()))?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("input bytes={}，章节上限为 256 KiB", bytes.len()));
    }
    if bytes.len() as u64 != len {
        return Err("input size drift 文件长度已变化，请重新试读".into());
    }
    Ok(bytes)
}

fn diagnosis(err: Diagnostic) -> String {
    // 对未通过校验的 ID 也只回显有限 ASCII，解析器原文可能含控制符与整段对白。
    let location = |s: Option<&str>| {
        s.filter(|v| {
            v.len() <= 48
                && v.bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"_-.[]".contains(&c))
        })
        .unwrap_or("-")
        .to_owned()
    };
    if let Some((line, column)) = err.position() {
        format!("chapter {} {line}:{column} 章节格式错误", err.code())
    } else {
        format!(
            "chapter {} node={} field={} 章节校验失败",
            err.code(),
            location(err.node()),
            location(err.field())
        )
    }
}

pub(super) fn read_preview(path: &Path) -> Result<Chapter, String> {
    let mut file = open(path)?;
    let meta = file
        .metadata()
        .map_err(|err| format!("path handle 无法检查已打开的文件（{:?}）", err.kind()))?;
    check_type(&meta, true)?;
    let bytes = bounded_input(&mut file, meta.len())?;
    if file
        .metadata()
        .map_err(|err| format!("input recheck 无法复查文件长度（{:?}）", err.kind()))?
        .len()
        != meta.len()
    {
        return Err("input size drift 文件长度已变化，请重新试读".into());
    }
    Chapter::from_ron(&bytes).map_err(diagnosis)
}
