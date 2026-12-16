//! 独立临时资产根。只分派公开加载入口，不替加载器预检、补登记或回滚。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::{fs, io};

use trellia_assets::{AssetError, AssetServer, Assets, Handle, Image};
use trellia_core::World;
use trellia_gfx::{AnimationClip, Atlas, load_atlas, load_atlas_into, load_clip, load_clip_into};

pub const ATLAS: &str = "demo/walker.atlas.ron";
pub const PNG: &str = "demo/walker.png";
pub const BITE: &str = "demo/walker_bite.anim.ron";
pub const SMALL: &str = "demo/placeholder_8x8.png";
pub const FRAME: &str = r#"(name:"bite_0",x:0,y:0,w:8,h:8)"#;

pub struct Root(PathBuf);

impl Root {
    pub(super) fn allocate(
        parent: &Path,
        next: &AtomicUsize,
        mut create: impl FnMut(&Path) -> io::Result<()>,
    ) -> Result<Self, String> {
        const ATTEMPTS: usize = 128;
        let mut attempt = 0;
        loop {
            attempt += 1;
            let i = next
                .try_update(Relaxed, Relaxed, |n| n.checked_add(1))
                .map_err(|_| "D1 临时目录序号耗尽")?;
            let path = parent.join(format!("trellia-d1-{}-{i}", std::process::id()));
            match create(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && attempt < ATTEMPTS => {
                    continue;
                }
                Err(e) => {
                    return Err(format!(
                        "create_dir {} (尝试 {attempt}): {e}",
                        path.display()
                    ));
                }
            }
        }
    }

    pub fn new() -> Self {
        // 测试进程只共享候选序号，不发布目录内容。失败和 Drop 都不回收序号。
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = Self::allocate(&std::env::temp_dir(), &NEXT, |path| fs::create_dir(path))
            .unwrap_or_else(|e| panic!("{e}"));
        let demo = root.path("demo");
        fs::create_dir(&demo).unwrap_or_else(|e| panic!("create_dir {}: {e}", demo.display()));
        for file in [ATLAS, PNG, BITE] {
            root.copy(file, file);
        }
        root
    }

    pub fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }

    pub fn copy(&self, source: &str, rel: &str) {
        let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets");
        fs::copy(assets.join(source), self.path(rel)).unwrap();
    }

    pub fn write(&self, rel: &str, content: &str) {
        fs::write(self.path(rel), content).unwrap();
    }

    pub fn atlas(&self, rel: &str, image: &str, frames: &str) {
        self.write(rel, &format!(r#"Atlas(image:"{image}",frames:[{frames}])"#));
    }

    pub fn server(&self) -> AssetServer {
        AssetServer::with_root(&self.0)
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        if let Err(err) = fs::remove_dir_all(&self.0) {
            eprintln!("D1 临时目录清理失败 {:?}: {err}", self.0);
        }
    }
}

#[derive(Default)]
pub struct Tables {
    images: Assets<Image>,
    atlases: Assets<Atlas>,
    clips: Assets<AnimationClip>,
}

pub enum Loader {
    Direct(AssetServer, Box<Tables>),
    Into(Box<World>),
}

pub fn both<T>(mut run: impl FnMut(&Root, &mut Loader) -> T) -> [T; 2] {
    [false, true].map(|into| {
        let root = Root::new();
        let mut loader = if into {
            let mut w = World::new();
            w.resources.insert(root.server());
            w.resources.insert(Assets::<Image>::default());
            w.resources.insert(Assets::<Atlas>::default());
            w.resources.insert(Assets::<AnimationClip>::default());
            Loader::Into(Box::new(w))
        } else {
            Loader::Direct(root.server(), Box::default())
        };
        eprintln!("D1 {}", if into { "World" } else { "direct" });
        run(&root, &mut loader)
    })
}

impl Loader {
    pub fn atlas(&mut self, path: &str) -> Result<Handle<Atlas>, AssetError> {
        match self {
            Self::Direct(s, t) => load_atlas(s, &mut t.images, &mut t.atlases, path),
            Self::Into(w) => load_atlas_into(w, path),
        }
    }

    pub fn clip(
        &mut self,
        atlas: Handle<Atlas>,
        path: &str,
    ) -> Result<Handle<AnimationClip>, AssetError> {
        match self {
            Self::Direct(s, t) => load_clip(s, &t.atlases, &mut t.clips, atlas, path),
            Self::Into(w) => load_clip_into(w, atlas, path),
        }
    }

    pub fn images(&self) -> &Assets<Image> {
        match self {
            Self::Direct(_, t) => &t.images,
            Self::Into(w) => w.resources.expect(),
        }
    }
    pub fn atlases(&self) -> &Assets<Atlas> {
        match self {
            Self::Direct(_, t) => &t.atlases,
            Self::Into(w) => w.resources.expect(),
        }
    }
    pub fn clips(&self) -> &Assets<AnimationClip> {
        match self {
            Self::Direct(_, t) => &t.clips,
            Self::Into(w) => w.resources.expect(),
        }
    }

    pub fn counts(&self) -> (usize, usize, usize, usize) {
        (
            self.images().len(),
            self.atlases().len(),
            self.clips().len(),
            self.images().iter().map(|(_, img)| img.rgba.len()).sum(),
        )
    }

    pub fn variant(&mut self, original: Handle<Atlas>, missing: bool) -> Handle<Atlas> {
        let mut atlas = self.atlases().expect(original).clone();
        if missing {
            atlas.frames.retain(|f| f.name != "bite_1");
        } else {
            atlas.frames.reverse();
        }
        atlas.by_name = atlas
            .frames
            .iter()
            .enumerate()
            .map(|(i, f)| (f.name.clone(), i))
            .collect();
        match self {
            Self::Direct(_, t) => t.atlases.add(atlas),
            Self::Into(w) => w.resources.expect_mut::<Assets<Atlas>>().add(atlas),
        }
    }

    pub fn indices(&self, clip: Handle<AnimationClip>) -> Vec<usize> {
        self.clips()
            .expect(clip)
            .frames
            .iter()
            .map(|f| f.atlas_frame)
            .collect()
    }

    pub fn names(&self, atlas: Handle<Atlas>, clip: Handle<AnimationClip>) -> Vec<&str> {
        let frames = &self.atlases().expect(atlas).frames;
        self.indices(clip)
            .into_iter()
            .map(|i| frames.get(i).map_or("<越界>", |f| f.name.as_str()))
            .collect()
    }
}

pub fn validation(error: AssetError, root: &Root, rel: &str, detail: &str) {
    let AssetError::Validation { path, reason } = error else {
        panic!("{error:?}")
    };
    assert_eq!(path, root.path(rel));
    assert!(reason.contains(detail), "{reason}");
    eprintln!("Validation {rel} {reason}");
}
