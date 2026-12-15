//! 播放器写出的文件（ADR-036）：只独占新建，从不打开、截断或替换已有路径。
//!
//! 新建用 `create_new`，由系统一次完成“不存在才创建”：已有文件、硬链接、符号链接（含悬空链接）
//! 与同名竞争中的后到者都直接失败。截图与日志在启动时一次预留，之后只经持有的句柄写入。
//! 清理只删除本次新建、仍为空且仍是同一个普通文件的路径。
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// 本次新建的一个文件。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Created {
    path: PathBuf,
    /// Unix 上为 (设备, inode)，用于确认路径仍指向本次新建的文件。
    id: Option<(u64, u64)>,
}

#[cfg(unix)]
fn identity(m: &Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((m.dev(), m.ino()))
}
#[cfg(not(unix))]
fn identity(_: &Metadata) -> Option<(u64, u64)> {
    None
}

impl Created {
    /// 新建的路径。
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// 路径仍是本次新建的同一个空普通文件时删除，返回是否删除。
    /// 已写入内容、被替换为其他文件或链接时保留不动。
    #[must_use = "返回 false 表示路径已不归本次所有，保留未删"]
    pub fn remove_if_untouched(&self) -> bool {
        let ours = std::fs::symlink_metadata(&self.path).is_ok_and(|m| {
            m.is_file() && m.len() == 0 && (self.id.is_none() || identity(&m) == self.id)
        });
        ours && std::fs::remove_file(&self.path).is_ok()
    }
}

/// 独占新建一个文件。目标已存在时报错并给出路径，不触碰原文件。
///
/// # Errors
/// 目标已存在（含链接）、上级目录不存在或无权限。
pub fn create_new(path: &Path) -> io::Result<(File, Created)> {
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| {
            let why = if e.kind() == io::ErrorKind::AlreadyExists {
                "已存在，播放器不覆盖已有文件，请换一个路径".to_owned()
            } else {
                e.to_string()
            };
            io::Error::new(e.kind(), format!("{}：{why}", path.display()))
        })?;
    let id = file.metadata().ok().as_ref().and_then(identity);
    Ok((
        file,
        Created {
            path: path.to_owned(),
            id,
        },
    ))
}

/// 一组在同一次启动中独占新建的文件。
#[derive(Debug)]
pub struct Reserved {
    files: Vec<(Created, Option<File>)>,
}

impl Reserved {
    /// 在目录下按名称依次独占新建，目录不存在时创建。
    /// 任一名称失败时撤销本次已建的空文件，再返回该错误。
    ///
    /// # Errors
    /// 目录不可创建，或任一目标已存在、不可创建。
    pub fn new(dir: &Path, names: &[&str]) -> io::Result<Self> {
        std::fs::create_dir_all(dir)
            .map_err(|e| io::Error::new(e.kind(), format!("{}：{e}", dir.display())))?;
        let mut files = Vec::with_capacity(names.len());
        for name in names {
            match create_new(&dir.join(name)) {
                Ok((file, created)) => files.push((created, Some(file))),
                Err(e) => {
                    Self { files }.discard();
                    return Err(e);
                }
            }
        }
        Ok(Self { files })
    }

    /// 按文件名取出句柄，每个只能取一次。
    pub fn take(&mut self, name: &str) -> Option<File> {
        self.files
            .iter_mut()
            .find(|(c, _)| c.path.file_name().is_some_and(|n| n == name))
            .and_then(|(_, f)| f.take())
    }

    /// 本次新建的文件。
    #[must_use]
    pub fn created(&self) -> Vec<Created> {
        self.files.iter().map(|(c, _)| c.clone()).collect()
    }

    /// 关闭句柄并撤销仍为空的预留。
    pub fn discard(self) {
        for (created, file) in self.files {
            drop(file);
            let _ = created.remove_if_untouched();
        }
    }
}

/// 把 RGB 像素写成二进制 PPM。
///
/// # Errors
/// 写入失败。
pub fn write_ppm(
    file: File,
    width: usize,
    height: usize,
    pixels: impl IntoIterator<Item = [u8; 3]>,
) -> io::Result<()> {
    let mut out = io::BufWriter::new(file);
    writeln!(out, "P6\n{width} {height}\n255")?;
    for p in pixels {
        out.write_all(&p)?;
    }
    out.flush()
}
