//! 从一份角色目录得到整组可用的绑定（ADR-036）。读盘、解析、校验与解码都在宿主侧。
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use trellia_animation::{
    Attachment, Character, Clip, Curve, Interaction, Joint, Key, Marker, Model, Property, Response,
    Slot, Step, Track, Transform, Vec2,
};
use trellia_assets::{AssetError, Image, decode_png};

use crate::format::{
    CAPABILITIES, CurveEntry, Header, KeyEntry, MAJOR, Manifest, PropertyEntry, StepEntry,
    TrackEntry, TransformEntry, UNITS_PER_SECOND, Version,
};

/// 目录入口缺省的清单文件名。
pub const MANIFEST: &str = "character.ron";

/// 可复现的读取与解码预算，由宿主配置（G3.5）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Budget {
    /// 清单文件字节数。
    pub manifest: u64,
    /// 不同图片的张数。
    pub images: usize,
    /// 单边像素。
    pub side: u32,
    /// 单个图片文件字节数。
    pub file: u64,
    /// 全部图片解码后的 RGBA8 字节数，同图只计一次。
    pub decoded: u64,
}
impl Default for Budget {
    fn default() -> Self {
        Self {
            manifest: 4 << 20,
            images: 256,
            side: 4096,
            file: 32 << 20,
            decoded: 128 << 20,
        }
    }
}

/// 失败发生的阶段。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// 确定目录边界。
    Directory,
    /// 读取或解析清单。
    Manifest,
    /// 版本、能力与时基。
    Version,
    /// 结构、片段、目标、顺序、预设和标记。
    Structure,
    /// 读取与解码预算。
    Budget,
    /// 图片文件与解码。
    Image,
}
impl fmt::Display for Stage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Directory => "目录",
            Self::Manifest => "清单",
            Self::Version => "版本",
            Self::Structure => "结构",
            Self::Budget => "预算",
            Self::Image => "图片",
        })
    }
}

/// 打开目录失败：阶段、相对路径和原因（含对象、期望与实际值）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadError {
    /// 阶段。
    pub stage: Stage,
    /// 相对目录的路径；目录本身的问题为 None。
    pub path: Option<String>,
    /// 原因。
    pub message: String,
}
impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.path {
            Some(p) => write!(f, "[{}] {p}：{}", self.stage, self.message),
            None => write!(f, "[{}] {}", self.stage, self.message),
        }
    }
}
impl std::error::Error for LoadError {}

fn fail<T>(stage: Stage, path: Option<&str>, message: impl Into<String>) -> Result<T, LoadError> {
    Err(LoadError {
        stage,
        path: path.map(str::to_owned),
        message: message.into(),
    })
}

/// 解码后的一张图片。
pub struct Picture {
    /// 图片标识。
    pub id: u32,
    /// 清单中的相对路径。
    pub path: String,
    /// RGBA8 像素。
    pub image: Image,
}

/// 实际读取量。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Usage {
    /// 清单字节。
    pub manifest: u64,
    /// 图片文件字节合计。
    pub files: u64,
    /// RGBA8 字节合计。
    pub decoded: u64,
}

/// 已通过全部校验的一份目录。
pub struct Package {
    /// 规范化后的目录。
    pub root: PathBuf,
    /// 清单版本。
    pub format: Version,
    /// 必需能力。
    pub requires: Vec<String>,
    /// 角色显示名。
    pub name: String,
    /// 共享结构、片段与预设。
    pub character: Arc<Character>,
    /// 按图片标识排序。
    pub pictures: Vec<Picture>,
    /// 附件标识到 `pictures` 下标。
    pub attachments: BTreeMap<u32, usize>,
    /// 标记名称。
    pub cues: BTreeMap<u32, String>,
    /// 片段名称。
    pub clips: BTreeMap<u32, String>,
    /// 触发标识与名称，保持清单顺序。
    pub triggers: Vec<(u32, String)>,
    /// 关节标识，保持清单顺序。
    pub joints: Vec<u32>,
    /// 插槽标识，保持清单顺序。
    pub slots: Vec<u32>,
    /// 读取量。
    pub usage: Usage,
}
impl Package {
    /// 附件对应的图片。
    #[must_use]
    pub fn picture(&self, attachment: u32) -> Option<&Picture> {
        self.attachments
            .get(&attachment)
            .map(|&i| &self.pictures[i])
    }

    /// 检查模式的可读报告。
    #[must_use]
    pub fn report(&self, budget: &Budget) -> String {
        use std::fmt::Write;
        let mut s = String::new();
        let c = &self.character;
        let requires = if self.requires.is_empty() {
            "无".to_owned()
        } else {
            self.requires.join("、")
        };
        let _ = writeln!(
            s,
            "格式 {}.{}，必需能力 {requires}，时基 {UNITS_PER_SECOND}",
            self.format.major, self.format.minor
        );
        let _ = writeln!(
            s,
            "角色 {} {}：关节 {}、插槽 {}、附件 {}",
            c.id(),
            self.name,
            self.joints.len(),
            self.slots.len(),
            self.attachments.len()
        );
        for info in c.clips() {
            let name = &self.clips[&info.id];
            let mode = if info.looping { "循环" } else { "单次" };
            let _ = writeln!(s, "动作 {} {name}：{} {mode}", info.id, info.duration);
        }
        for (trigger, name) in &self.triggers {
            let _ = writeln!(s, "触发 {trigger} {name}");
        }
        for (id, name) in &self.cues {
            let _ = writeln!(s, "提示 {id} {name}");
        }
        for p in &self.pictures {
            let _ = writeln!(
                s,
                "图片 {} {}：{}×{}",
                p.id, p.path, p.image.width, p.image.height
            );
        }
        let u = self.usage;
        let _ = writeln!(
            s,
            "预算：清单 {}/{} 字节，图片 {}/{} 张，文件合计 {} 字节（单张上限 {}），解码 RGBA8 {}/{} 字节，单边上限 {}",
            u.manifest,
            budget.manifest,
            self.pictures.len(),
            budget.images,
            u.files,
            budget.file,
            u.decoded,
            budget.decoded,
            budget.side
        );
        s
    }
}

/// 打开一份目录。`entry` 可以是目录，也可以是其中的清单文件。
/// 任何必需项失败都不会返回部分结果。
///
/// # Errors
/// 返回首个失败的阶段、相对路径与原因。
pub fn open(entry: &Path, budget: &Budget) -> Result<Package, LoadError> {
    read(entry, budget, None)
}

/// 加载后保留同一清单的对象、父链、轨道与原始键（UC-22、30～32）。
/// # Errors
/// 与 [open] 相同。校验失败不交付索引或部分包。
pub fn inspect(entry: &Path, budget: &Budget) -> Result<(Package, Manifest), LoadError> {
    let mut index = None;
    let package = read(entry, budget, Some(&mut index))?;
    match index {
        Some(m) => Ok((package, m)),
        None => fail(Stage::Manifest, None, "缺少对象索引"),
    }
}

fn read(
    entry: &Path,
    budget: &Budget,
    index: Option<&mut Option<Manifest>>,
) -> Result<Package, LoadError> {
    let (root, name) = locate(entry)?;
    let bytes = read_limited(&root.join(&name), budget.manifest)
        .or_else(|e| e.report(Stage::Manifest, &name, "清单"))?;
    let Ok(text) = std::str::from_utf8(&bytes) else {
        return fail(Stage::Manifest, Some(&name), "不是 UTF-8 文本");
    };
    let header: Header = ron::from_str(text).or_else(|e| parse_error(&name, &e))?;
    check_header(&header, &name)?;
    let manifest: Manifest = ron::from_str(text).or_else(|e| parse_error(&name, &e))?;
    if manifest.interaction.is_some() && !manifest.requires.iter().any(|r| r == "interaction") {
        return fail(
            Stage::Version,
            Some(&name),
            "含交互预设时须在 requires 中声明 \"interaction\"",
        );
    }
    let plan = plan(&manifest, &name)?;
    let mut seen = BTreeSet::new();
    if let Some(c) = manifest.cues.iter().find(|c| !seen.insert(c.id)) {
        return fail(Stage::Structure, Some(&name), format!("提示 {} 重复", c.id));
    }
    let triggers = manifest.interaction.as_ref().map_or_else(Vec::new, |i| {
        i.responses
            .iter()
            .map(|r| (r.trigger, r.name.clone()))
            .collect()
    });
    let format = manifest.format;
    let requires = manifest.requires.clone();
    let title = manifest.character.name.clone();
    let cues = manifest
        .cues
        .iter()
        .map(|c| (c.id, c.name.clone()))
        .collect();
    let clips = manifest
        .clips
        .iter()
        .map(|c| (c.id, c.name.clone()))
        .collect();
    let joints = manifest.joints.iter().map(|j| j.id).collect();
    let slots = manifest.slots.iter().map(|s| s.id).collect();
    if let Some(out) = index {
        *out = Some(manifest.clone());
    }
    let (model, attachments) = model(manifest, &plan, &name)?;
    let character =
        Character::build(model).or_else(|e| fail(Stage::Structure, Some(&name), e.to_string()))?;
    check_budget(&plan, budget)?;
    let mut usage = Usage {
        manifest: bytes.len() as u64,
        ..Usage::default()
    };
    let mut pictures = Vec::with_capacity(plan.len());
    for p in &plan {
        let path = resolve(&root, &p.path)?;
        let data = read_limited(&path, budget.file)
            .or_else(|e| e.report(Stage::Image, &p.path, &format!("图片 {}", p.id)))?;
        let image = decode_png(Path::new(&p.path), &data, |w, h| {
            if (w, h) == p.size {
                Ok(())
            } else {
                Err(format!(
                    "与清单不符，图片 {} 应为 {}×{}",
                    p.id, p.size.0, p.size.1
                ))
            }
        })
        .or_else(|e| match e {
            AssetError::Validation { reason, .. } => fail(Stage::Image, Some(&p.path), reason),
            AssetError::Image { source, .. } => fail(
                Stage::Image,
                Some(&p.path),
                format!("图片 {} 不是有效 PNG：{source}", p.id),
            ),
            other => fail(Stage::Image, Some(&p.path), other.to_string()),
        })?;
        usage.files += data.len() as u64;
        usage.decoded += image.rgba.len() as u64;
        pictures.push(Picture {
            id: p.id,
            path: p.path.clone(),
            image,
        });
    }
    Ok(Package {
        root,
        format,
        requires,
        name: title,
        character,
        pictures,
        attachments,
        cues,
        clips,
        triggers,
        joints,
        slots,
        usage,
    })
}

fn locate(entry: &Path) -> Result<(PathBuf, String), LoadError> {
    let shown = entry.display().to_string();
    let meta = std::fs::metadata(entry)
        .or_else(|e| fail(Stage::Directory, None, format!("无法访问 {shown}：{e}")))?;
    let (dir, name) = if meta.is_dir() {
        (entry.to_path_buf(), MANIFEST.to_owned())
    } else {
        let Some(name) = entry.file_name().and_then(|n| n.to_str()) else {
            return fail(
                Stage::Directory,
                None,
                format!("{shown} 不是有效的清单文件名"),
            );
        };
        let dir = match entry.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        };
        (dir, name.to_owned())
    };
    let root = dir
        .canonicalize()
        .or_else(|e| fail(Stage::Directory, None, format!("无法解析 {shown}：{e}")))?;
    Ok((root, name))
}

enum ReadError {
    Io(std::io::Error),
    Over(u64, u64),
}
impl ReadError {
    fn report<T>(self, stage: Stage, path: &str, what: &str) -> Result<T, LoadError> {
        match self {
            Self::Io(e) => fail(stage, Some(path), format!("{what}无法读取：{e}")),
            Self::Over(size, limit) => fail(
                Stage::Budget,
                Some(path),
                format!("{what}文件 {size} 字节，超过上限 {limit}"),
            ),
        }
    }
}

/// 读盘前先查大小，读取时再以上限截断，防止读取期间文件增长。
fn read_limited(path: &Path, limit: u64) -> Result<Vec<u8>, ReadError> {
    let meta = std::fs::metadata(path).map_err(ReadError::Io)?;
    if !meta.is_file() {
        return Err(ReadError::Io(std::io::Error::other("不是普通文件")));
    }
    if meta.len() > limit {
        return Err(ReadError::Over(meta.len(), limit));
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(limit.saturating_add(1)).read_to_end(&mut data))
        .map_err(ReadError::Io)?;
    if data.len() as u64 > limit {
        return Err(ReadError::Over(data.len() as u64, limit));
    }
    Ok(data)
}

fn parse_error<T>(name: &str, e: &ron::error::SpannedError) -> Result<T, LoadError> {
    fail(Stage::Manifest, Some(name), format!("RON 解析失败 {e}"))
}

fn check_header(h: &Header, name: &str) -> Result<(), LoadError> {
    let Version { major, minor } = h.format;
    if major != MAJOR {
        return fail(
            Stage::Version,
            Some(name),
            format!("不支持格式 {major}.{minor}，本播放器读取 {MAJOR}.x"),
        );
    }
    if h.units_per_second != UNITS_PER_SECOND {
        return fail(
            Stage::Version,
            Some(name),
            format!(
                "不支持时基 {}，首版只接受每秒 {UNITS_PER_SECOND}",
                h.units_per_second
            ),
        );
    }
    if let Some(cap) = h
        .requires
        .iter()
        .find(|c| !CAPABILITIES.contains(&c.as_str()))
    {
        return fail(
            Stage::Version,
            Some(name),
            format!("未知必需能力 \"{cap}\"，已知 {CAPABILITIES:?}"),
        );
    }
    Ok(())
}

/// 一张可达图片的读取计划。
struct Planned {
    id: u32,
    path: String,
    size: (u32, u32),
}

/// 校验图片表的路径、尺寸、重复与可达性，按标识排序。
fn plan(m: &Manifest, name: &str) -> Result<Vec<Planned>, LoadError> {
    let structure = |message: String| LoadError {
        stage: Stage::Structure,
        path: Some(name.to_owned()),
        message,
    };
    let mut by_id = BTreeMap::new();
    let mut folded: BTreeMap<String, u32> = BTreeMap::new();
    for img in &m.images {
        portable(&img.path)
            .map_err(|e| structure(format!("图片 {} 路径 \"{}\" {e}", img.id, img.path)))?;
        if img.size.0 == 0 || img.size.1 == 0 {
            return Err(structure(format!("图片 {} 尺寸必须为正整数", img.id)));
        }
        if let Some(prev) = folded.insert(img.path.to_lowercase(), img.id) {
            return Err(structure(format!(
                "图片 {} 与图片 {prev} 的路径相同或仅大小写不同：{}",
                img.id, img.path
            )));
        }
        if by_id.insert(img.id, img).is_some() {
            return Err(structure(format!("图片 {} 重复", img.id)));
        }
    }
    let mut used = BTreeSet::new();
    for slot in &m.slots {
        for a in &slot.attachments {
            if !by_id.contains_key(&a.image) {
                return Err(structure(format!(
                    "插槽 {} 附件 {} 引用不存在的图片 {}",
                    slot.id, a.id, a.image
                )));
            }
            used.insert(a.image);
        }
    }
    if let Some(img) = by_id.values().find(|i| !used.contains(&i.id)) {
        return Err(structure(format!(
            "图片 {}（{}）未被任何附件引用",
            img.id, img.path
        )));
    }
    Ok(by_id
        .into_values()
        .map(|i| Planned {
            id: i.id,
            path: i.path.clone(),
            size: i.size,
        })
        .collect())
}

/// 只接受以 `/` 分隔的相对普通文件名，便于跨平台搬移。
fn portable(path: &str) -> Result<(), &'static str> {
    if path.is_empty() || path.starts_with('/') {
        return Err("必须是相对路径");
    }
    if path.contains('\\') || path.contains(':') {
        return Err("不得包含反斜杠、冒号或盘符");
    }
    if path.chars().any(char::is_control) {
        return Err("不得包含控制字符");
    }
    for part in path.split('/') {
        match part {
            "" => return Err("不得包含空段"),
            "." | ".." => return Err("不得包含 . 或 .. 段"),
            _ if part.ends_with(['.', ' ']) => return Err("文件名不得以点或空格结尾"),
            _ => {}
        }
    }
    if !path.ends_with(".png") {
        return Err("须为 .png 文件");
    }
    Ok(())
}

/// 逐段按实际目录项核对大小写，并确认链接不越出目录。
fn resolve(root: &Path, rel: &str) -> Result<PathBuf, LoadError> {
    let image = |message: String| LoadError {
        stage: Stage::Image,
        path: Some(rel.to_owned()),
        message,
    };
    let mut at = root.to_path_buf();
    for part in rel.split('/') {
        let entries = std::fs::read_dir(&at).map_err(|e| image(format!("无法列出目录：{e}")))?;
        let mut exact = false;
        let mut folded = None;
        for entry in entries.flatten() {
            let n = entry.file_name();
            let Some(n) = n.to_str() else { continue };
            if n == part {
                exact = true;
                break;
            }
            if n.to_lowercase() == part.to_lowercase() {
                folded = Some(n.to_owned());
            }
        }
        if !exact {
            return Err(match folded {
                Some(n) => image(format!("大小写不符，目录中为 \"{n}\"")),
                None => image("文件不存在".into()),
            });
        }
        at.push(part);
    }
    let real = at
        .canonicalize()
        .map_err(|e| image(format!("无法解析：{e}")))?;
    if !real.starts_with(root) {
        return Err(image("链接指向角色目录之外".into()));
    }
    Ok(at)
}

fn check_budget(plan: &[Planned], b: &Budget) -> Result<(), LoadError> {
    if plan.len() > b.images {
        return fail(
            Stage::Budget,
            None,
            format!("不同图片 {} 张，超过上限 {}", plan.len(), b.images),
        );
    }
    let mut total: u64 = 0;
    for p in plan {
        let (w, h) = p.size;
        if w.max(h) > b.side {
            return fail(
                Stage::Budget,
                Some(&p.path),
                format!("图片 {} 为 {w}×{h}，超过单边上限 {}", p.id, b.side),
            );
        }
        total = u64::from(w)
            .checked_mul(u64::from(h))
            .and_then(|n| n.checked_mul(4))
            .and_then(|n| total.checked_add(n))
            .ok_or_else(|| LoadError {
                stage: Stage::Budget,
                path: Some(p.path.clone()),
                message: "解码字节数溢出".into(),
            })?;
    }
    if total > b.decoded {
        return fail(
            Stage::Budget,
            None,
            format!("解码 RGBA8 合计 {total} 字节，超过上限 {}", b.decoded),
        );
    }
    Ok(())
}

fn v((x, y): (f32, f32)) -> Vec2 {
    Vec2::new(x, y)
}
fn transform(t: TransformEntry) -> Transform {
    Transform {
        translation: v(t.translation),
        rotation: t.rotation,
        scale: v(t.scale),
    }
}
fn keys<A, B>(keys: Vec<KeyEntry<A>>, f: impl Fn(A) -> B) -> Vec<Key<B>> {
    keys.into_iter()
        .map(|k| Key {
            at: k.at,
            value: f(k.value),
            curve: match k.curve {
                CurveEntry::Hold => Curve::Hold,
                CurveEntry::Linear => Curve::Linear,
                CurveEntry::Smooth => Curve::Smooth,
            },
        })
        .collect()
}
fn steps<T>(keys: Vec<StepEntry<T>>) -> Vec<Step<T>> {
    keys.into_iter()
        .map(|k| Step {
            at: k.at,
            value: k.value,
        })
        .collect()
}

/// 转为纯求值库的模型。结构校验交给 `Character::build`。
fn model(
    m: Manifest,
    plan: &[Planned],
    name: &str,
) -> Result<(Model, BTreeMap<u32, usize>), LoadError> {
    let index: BTreeMap<u32, usize> = plan.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    let mut attachments = BTreeMap::new();
    let mut slots = Vec::with_capacity(m.slots.len());
    for s in &m.slots {
        let mut list = Vec::with_capacity(s.attachments.len());
        for a in &s.attachments {
            let p = &plan[index[&a.image]];
            let mut att = Attachment::new(
                a.id,
                Vec2::new(p.size.0 as f32, p.size.1 as f32),
                v(a.anchor),
            );
            att.mount = transform(a.mount);
            list.push(att);
            attachments.insert(a.id, index[&a.image]);
        }
        let Some(first) = list.first().cloned() else {
            return fail(
                Stage::Structure,
                Some(name),
                format!("插槽 {} 至少需要一个附件", s.id),
            );
        };
        let mut slot = Slot::new(s.id, s.joint, first);
        slot.attachments = list;
        slot.rest = s.initial;
        slot.visible = s.visible;
        slot.opacity = s.opacity;
        slots.push(slot);
    }
    let joints = m
        .joints
        .iter()
        .map(|j| {
            let mut joint = Joint::new(j.id, j.parent);
            joint.rest = transform(j.rest);
            joint
        })
        .collect();
    let clips = m
        .clips
        .into_iter()
        .map(|c| {
            let mut clip = Clip::new(c.id, c.duration, c.looping);
            clip.tracks = c.tracks.into_iter().map(track).collect();
            clip.markers = c
                .markers
                .iter()
                .map(|k| Marker { at: k.at, id: k.id })
                .collect();
            clip
        })
        .collect();
    let interaction = m.interaction.map(|i| Interaction {
        idle: i.idle,
        responses: i
            .responses
            .iter()
            .map(|r| Response {
                trigger: r.trigger,
                clip: r.clip,
                enter: r.enter,
                exit: r.exit,
                writes: r.writes.iter().map(|&p| property(p)).collect(),
            })
            .collect(),
    });
    let model = Model {
        id: m.character.id,
        joints,
        slots,
        order: m.order,
        clips,
        interaction,
    };
    Ok((model, attachments))
}

fn track(t: TrackEntry) -> Track {
    match t {
        TrackEntry::Translation { joint, keys: k } => Track::Translation {
            joint,
            keys: keys(k, v),
        },
        TrackEntry::Rotation { joint, keys: k } => Track::Rotation {
            joint,
            keys: keys(k, |x| x),
        },
        TrackEntry::Scale { joint, keys: k } => Track::Scale {
            joint,
            keys: keys(k, v),
        },
        TrackEntry::Attachment { slot, keys: k } => Track::Attachment {
            slot,
            keys: steps(k),
        },
        TrackEntry::Visibility { slot, keys: k } => Track::Visibility {
            slot,
            keys: steps(k),
        },
        TrackEntry::Opacity { slot, keys: k } => Track::Opacity {
            slot,
            keys: keys(k, |x| x),
        },
        TrackEntry::Order { keys: k } => Track::Order { keys: steps(k) },
    }
}
fn property(p: PropertyEntry) -> Property {
    match p {
        PropertyEntry::Translation(j) => Property::Translation(j),
        PropertyEntry::Rotation(j) => Property::Rotation(j),
        PropertyEntry::Scale(j) => Property::Scale(j),
        PropertyEntry::Attachment(s) => Property::Attachment(s),
        PropertyEntry::Visibility(s) => Property::Visibility(s),
        PropertyEntry::Opacity(s) => Property::Opacity(s),
        PropertyEntry::Order => Property::Order,
    }
}
