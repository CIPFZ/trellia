//! 资产句柄与容器（SPEC.md 5.1）。

use std::any::type_name;
use std::collections::HashMap;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;

/// 可存入 [`Assets`] 的资产类型。对应 UC-30、UC-31。
pub trait Asset: Send + Sync + 'static {}

/// 轻量、`Copy`、带类型的资产句柄（UC-31）。内部为 `u32` 索引，不做代际校验（v1 资产不卸载）。
///
/// 不同资产类型的句柄不可互换：
///
/// ```compile_fail
/// use trellia_assets::{Assets, AudioBytes, AudioKind, Handle, Image};
/// let mut sounds = Assets::<AudioBytes>::default();
/// let h = sounds.add(AudioBytes { bytes: Vec::new().into(), kind: AudioKind::Wav });
/// let wrong: Handle<Image> = h; // 编译错误：类型不匹配
/// ```
pub struct Handle<T> {
    id: u32,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Handle<T> {
    fn new(id: u32) -> Self {
        Self {
            id,
            _marker: PhantomData,
        }
    }
}

// 手动实现，不要求 T 满足这些 trait。
impl<T> Clone for Handle<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for Handle<T> {}
impl<T> PartialEq for Handle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}
impl<T> Eq for Handle<T> {}
impl<T> Hash for Handle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}
impl<T> fmt::Debug for Handle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Handle<{}>({})", type_name::<T>(), self.id)
    }
}

use crate::{AssetError, Image, validate_image};
use std::sync::{Arc, OnceLock};

/// 同一类型资产的容器，作为独立 `Resource` 存入 `World.resources`。对应 UC-30、UC-31。
///
/// `by_path` 只用于按路径查找、从不迭代；`iter` 按添加顺序迭代。
pub struct Assets<T: Asset> {
    items: Vec<T>,
    by_path: HashMap<String, Handle<T>>,
    id: OnceLock<TableId>,
    // 仅在图片后端第一次查询或显式替换时创建，其他资产不分配版本表。
    versions: OnceLock<Box<Versions>>,
}

impl<T: Asset> Default for Assets<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            by_path: HashMap::new(),
            id: OnceLock::new(),
            versions: OnceLock::new(),
        }
    }
}

impl<T: Asset> Assets<T> {
    /// 按需取得本表的身份。新增、修改条目不改变身份，内容须另行核对（UC-31）。
    #[must_use]
    pub fn table_id(&self) -> &TableId {
        self.id.get_or_init(|| TableId(Arc::new(())))
    }

    /// 添加资产并返回新句柄。
    pub fn add(&mut self, item: T) -> Handle<T> {
        let handle = Handle::new(self.items.len() as u32);
        self.items.push(item);
        handle
    }

    /// 以路径为键添加资产；同路径重复添加时丢弃 `item` 并返回已有句柄。
    pub fn add_with_path(&mut self, path: &str, item: T) -> Handle<T> {
        if let Some(handle) = self.by_path.get(path) {
            return *handle;
        }
        let handle = self.add(item);
        self.by_path.insert(path.to_owned(), handle);
        handle
    }

    /// 借用资产。
    #[must_use]
    pub fn get(&self, h: Handle<T>) -> Option<&T> {
        self.items.get(h.id as usize)
    }

    /// 可变借用 CPU 资产。窗口同尺寸换图请用 [Assets::replace_images]，借用本身不失效纹理。
    pub fn get_mut(&mut self, h: Handle<T>) -> Option<&mut T> {
        self.items.get_mut(h.id as usize)
    }

    /// 借用一定存在的资产。
    ///
    /// # Panics
    ///
    /// 句柄不属于本容器时 panic。
    #[must_use]
    pub fn expect(&self, h: Handle<T>) -> &T {
        self.get(h).unwrap_or_else(|| panic!("资产不存在: {h:?}"))
    }

    /// 按路径查找已加载资产的句柄。
    #[must_use]
    pub fn handle_by_path(&self, path: &str) -> Option<Handle<T>> {
        self.by_path.get(path).copied()
    }

    /// 仅在失败诊断时反查已登记路径，匿名资产返回 None（UC-31、UC-32）。
    #[must_use]
    pub fn path_by_handle(&self, handle: Handle<T>) -> Option<&str> {
        self.by_path
            .iter()
            .find_map(|(path, &key)| (key == handle).then_some(path.as_str()))
    }

    /// 资产数量。
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// 是否为空（ADR-004）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// 按添加顺序迭代全部资产。
    pub fn iter(&self) -> impl Iterator<Item = (Handle<T>, &T)> {
        self.items
            .iter()
            .enumerate()
            .map(|(i, item)| (Handle::new(i as u32), item))
    }
}

/// 进程内的表身份。克隆只保留标记，不持有资产数据（UC-31）。
#[derive(Clone, Debug)]
pub struct TableId(Arc<()>);

impl PartialEq for TableId {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for TableId {}

/// 仅用于比较同一进程内的图片来源，不持有图片数据，不可作为持久标识（UC-31）。
#[derive(Clone, Debug, Default)]
pub struct ImageVersion(Arc<()>);

impl PartialEq for ImageVersion {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}
impl Eq for ImageVersion {}

#[derive(Default)]
struct Versions {
    // 从未替换的图片共享表标记。每次成功发布只为这一批创建一个新标记。
    initial: ImageVersion,
    latest: Option<ImageVersion>,
    edited: HashMap<Handle<Image>, ImageVersion>,
}

impl Assets<Image> {
    fn versions(&self) -> &Versions {
        self.versions.get_or_init(Box::default)
    }

    /// 后端据此判断是否换表或有显式替换。新增图片不影响已有项（UC-31）。
    #[must_use]
    pub fn image_epoch(&self) -> &ImageVersion {
        let versions = self.versions();
        versions.latest.as_ref().unwrap_or(&versions.initial)
    }

    /// 缓存须同时比较句柄和版本。未替换的同表图片共享版本（UC-31）。
    #[must_use]
    pub fn image_version(&self, key: Handle<Image>) -> Option<&ImageVersion> {
        self.get(key)?;
        let versions = self.versions();
        Some(versions.edited.get(&key).unwrap_or(&versions.initial))
    }

    /// 在帧边界一次替换本表内一批同尺寸图片，保留路径和句柄（UC-30～32）。
    /// 传入当前有效单边上限。先在准备期加载全部候选并检查其他必需依赖。
    /// 仅保证 CPU 发布原子性，设备提交仍由后端检查。跨尺寸改版需重建配套表。
    ///
    /// # Errors
    /// 缺失、重复、尺寸改变、超限或字节数错误时返回校验错误，整批保留旧值。
    pub fn replace_images(
        &mut self,
        replacements: Vec<(Handle<Image>, Image)>,
        max_side: usize,
    ) -> Result<(), AssetError> {
        if replacements.is_empty() {
            return Ok(());
        }
        let mut seen = std::collections::HashSet::with_capacity(replacements.len());
        for &(key, ref image) in &replacements {
            let invalid = |reason: String| AssetError::Validation {
                path: self
                    .path_by_handle(key)
                    .map_or_else(|| format!("{key:?}").into(), Into::into),
                reason,
            };
            let old = self.get(key).ok_or_else(|| invalid("图片未登记".into()))?;
            if !seen.insert(key) {
                return Err(invalid("重复替换同一图片".into()));
            }
            validate_image(image, Some(max_side)).map_err(|e| invalid(e.to_string()))?;
            if (old.width, old.height) != (image.width, image.height) {
                return Err(invalid(format!(
                    "替换需保持 {}×{}，实际 {}×{}",
                    old.width, old.height, image.width, image.height
                )));
            }
        }
        let version = ImageVersion::default();
        let mut versions = self.versions.take().unwrap_or_default();
        for (key, image) in replacements {
            self.items[key.id as usize] = image;
            versions.edited.insert(key, version.clone());
        }
        versions.latest = Some(version);
        self.versions = OnceLock::from(versions);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AudioBytes, AudioKind, Image};

    fn image(w: u32) -> Image {
        Image {
            width: w,
            height: 1,
            rgba: vec![0; w as usize * 4],
        }
    }

    fn assert_copy<T: Copy>(_: T) {}

    #[test]
    fn handle_is_copy_and_typed() {
        // 类型不可互换由 Handle 文档中的 compile_fail 文档测试保证。
        let mut images = Assets::<Image>::default();
        let mut sounds = Assets::<AudioBytes>::default();
        let h = images.add(image(2));
        let s = sounds.add(AudioBytes {
            bytes: Vec::new().into(),
            kind: AudioKind::Ogg,
        });
        assert_copy(h);
        assert_copy(s);
        let copy = h;
        assert_eq!(images.expect(h).width, images.expect(copy).width);
        assert_eq!(sounds.get(s).map(|a| a.kind), Some(AudioKind::Ogg));
    }

    #[test]
    fn add_with_path_dedups() {
        let mut images = Assets::<Image>::default();
        let a = images.add_with_path("demo/a.png", image(1));
        let b = images.add_with_path("demo/a.png", image(2));
        assert_eq!(a, b);
        assert_eq!(images.len(), 1);
        assert_eq!(images.expect(a).width, 1);
        assert_eq!(images.handle_by_path("demo/a.png"), Some(a));
        assert_eq!(images.handle_by_path("demo/b.png"), None);
    }

    #[test]
    fn iter_in_insertion_order() {
        let mut images = Assets::<Image>::default();
        assert!(images.is_empty());
        let a = images.add(image(1));
        let b = images.add(image(2));
        let handles: Vec<_> = images.iter().map(|(h, _)| h).collect();
        assert_eq!(handles, vec![a, b]);
        images.get_mut(b).expect("存在").width = 9;
        assert_eq!(images.expect(b).width, 9);
    }
}
