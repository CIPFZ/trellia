//! 应用侧准备示例。只在测试和离线测量中编译，不参与预检或绘制。
use std::collections::HashMap;
use trellia_assets::{AssetError, AssetServer, Assets, Handle, Image, validate_image};
use trellia_core::World;
use trellia_gfx::{
    AnimationClip, Atlas, AtlasLayout, ClipTiming, load_atlas_into, load_clip_into,
    read_atlas_layout, read_clip_timing,
};

pub struct Sheet {
    pub layout: AtlasLayout,
    pub clips: Vec<ClipTiming>,
}
impl Sheet {
    pub fn read(
        s: &AssetServer,
        path: &str,
        keys: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> Result<Self, AssetError> {
        let layout = read_atlas_layout(s, path)?;
        let clips = keys
            .into_iter()
            .map(|key| read_clip_timing(s, &layout, key.as_ref()))
            .collect::<Result<_, _>>()?;
        Ok(Self { layout, clips })
    }
}

fn conflict(layout: &AtlasLayout, key: &str, reason: &str) -> AssetError {
    AssetError::Validation {
        path: layout.root().join(key),
        reason: format!("候选与已接受定义不一致：{reason}"),
    }
}

// 一次检查整份清单，跨组共享同键必须对应同一份定义。
pub fn check_manifest<'a>(
    server: &AssetServer,
    sheets: impl Iterator<Item = &'a Sheet>,
) -> Result<(), AssetError> {
    let mut layouts = HashMap::new();
    let mut clips = HashMap::new();
    for sheet in sheets {
        let l = &sheet.layout;
        if l.root() != server.root() || layouts.insert(l.path(), l).is_some_and(|old| old != l) {
            return Err(conflict(l, l.path(), "根目录或布局版本"));
        }
        for c in &sheet.clips {
            if c.layout() != l || clips.insert(c.path(), c).is_some_and(|old| old != c) {
                return Err(conflict(l, c.path(), "片段绑定或时序版本"));
            }
        }
    }
    Ok(())
}

// 只在整个候选成功后返回图片清单。已有缓存沿用 ADR-019 的成功项。
pub fn prepare(w: &mut World, group: &[Sheet]) -> Result<Vec<Handle<Image>>, AssetError> {
    let mut keys = Vec::new();
    for sheet in group {
        let l = &sheet.layout;
        let fail = |why| conflict(l, l.path(), why);
        if w.resources.get::<AssetServer>().map(AssetServer::root) != Some(l.root()) {
            return Err(fail("资产根"));
        }
        let a = load_atlas_into(w, l.path())?;
        let atlas = w.resources.expect::<Assets<Atlas>>().expect(a);
        let images = w.resources.expect::<Assets<Image>>();
        if images.handle_by_path(l.image_path()) != Some(atlas.image) {
            return Err(fail("图像引用"));
        }
        let image = images.get(atlas.image).ok_or_else(|| fail("缺图"))?;
        l.validate_bounds(image.width, image.height)?;
        // 旧 Atlas 只存 f32。对超出逐像素精确范围的候选不推断整数结构等价。
        if image.width.max(image.height) > (1 << 24) {
            return Err(fail("该尺寸无法由旧绘制矩形可靠核对"));
        }
        validate_image(image, None).map_err(|_| fail("RGBA"))?;
        if atlas.frames != l.frames()
            || atlas.by_name.len() != l.frames().len()
            || !l
                .frames()
                .iter()
                .enumerate()
                .all(|(i, f)| atlas.frame(&f.name) == Some(i))
        {
            return Err(fail("有序帧、矩形、索引或锚点"));
        }
        keys.push(atlas.image);
        for timing in &sheet.clips {
            let key = load_clip_into(w, a, timing.path())?;
            let clip = w.resources.expect::<Assets<AnimationClip>>().expect(key);
            if timing.layout() != l
                || clip.atlas != Some(a)
                || clip.name != timing.name()
                || clip.looping != timing.looping()
                || clip.frames != timing.frames()
            {
                return Err(conflict(l, timing.path(), "片段绑定、帧序、时长或事件"));
            }
        }
    }
    Ok(keys)
}
