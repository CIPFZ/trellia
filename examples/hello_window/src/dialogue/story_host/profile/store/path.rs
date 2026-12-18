//! UC-86。命令行、装配和工作线程共享的无 I/O 路径检查。
use std::path::{Component, Path};

/// UC-86。仅接受非根的本地绝对路径，目录类型及链接另由工作线程逐级核实。
pub(crate) fn valid_path(path: &Path) -> bool {
    let raw = path.as_os_str().as_encoded_bytes();
    if !path.is_absolute() || path.parent().is_none() || raw.starts_with(b"//") || raw.contains(&0)
    {
        return false;
    }
    path.components().all(|part| match part {
        Component::ParentDir => false,
        #[cfg(windows)]
        Component::Prefix(p) => matches!(p.kind(), std::path::Prefix::Disk(_)),
        #[cfg(windows)]
        Component::Normal(p) => {
            let Some(name) = p.to_str() else { return false };
            let stem = name
                .split('.')
                .next()
                .unwrap_or_default()
                .trim_end()
                .to_ascii_uppercase();
            !name.contains(':')
                && !name.ends_with([' ', '.'])
                && !matches!(
                    stem.as_str(),
                    "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                )
                && !["COM", "LPT"].iter().any(|p| {
                    stem.strip_prefix(p)
                        .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s))
                })
        }
        _ => true,
    })
}
