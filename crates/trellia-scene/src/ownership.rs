//! 场景实例身份与显式实体归属（UC-04、60～62）。

use std::sync::{Arc, Weak};

use trellia_core::{
    CommandBuffer, Entity, Resources, World,
    hecs::{DynamicBundle, EntityBuilder},
};

use crate::Scene;

/// 一个场景实例的实体归属凭据（UC-04、UC-60～62）。
///
/// 可以克隆后交给系统。暂停时仍有效，退出后失效，同名重入会得到新凭据。
/// 普通 `World::spawn` 和 `CommandBuffer::spawn` 不自动归属。将凭据本身放入
/// 组件也不会建立归属，创建时请调用 [spawn](Self::spawn) 或 [defer](Self::defer)。
#[derive(Clone, Debug)]
pub struct SceneOwner {
    instance: Weak<()>,
    world: Arc<()>,
}

impl PartialEq for SceneOwner {
    fn eq(&self, other: &Self) -> bool {
        self.instance.ptr_eq(&other.instance)
    }
}
impl Eq for SceneOwner {}

#[derive(Default)]
pub(super) struct SceneContext {
    world: Arc<()>,
    current: Option<SceneOwner>,
}

struct OwnedBy(SceneOwner);

impl SceneOwner {
    /// 取得当前正在执行的场景回调所属实例，包括下层绘制、暂停和退出（UC-60、UC-61）。
    /// 回调外返回 `None`，普通系统可使用 [SceneStack::top_owner](crate::SceneStack::top_owner)。
    #[must_use]
    pub fn current(world: &World) -> Option<Self> {
        world.resources.get::<SceneContext>()?.current.clone()
    }

    fn valid(&self, resources: &Resources) -> bool {
        // 先匹配 World。栈项独占实例强引用，检查期间不升级弱引用，
        // 以免其他线程误用凭据时延长原实例寿命。
        resources.get::<SceneContext>().is_some_and(|ctx| {
            Arc::ptr_eq(&self.world, &ctx.world) && self.instance.strong_count() != 0
        })
    }

    fn bundle(&self, bundle: impl DynamicBundle) -> EntityBuilder {
        let mut builder = EntityBuilder::new();
        builder.add_bundle(bundle).add(OwnedBy(self.clone()));
        builder
    }

    /// 立即创建本实例所属实体。凭据已失效或来自其他 World 时返回 `None`（UC-04、UC-60）。
    pub fn spawn(&self, world: &mut World, bundle: impl DynamicBundle) -> Option<Entity> {
        self.valid(&world.resources)
            .then(|| world.spawn(self.bundle(bundle).build()))
    }

    /// 延迟创建本实例所属实体。应用时凭据已失效或属于其他 World 则跳过（UC-04、UC-62）。
    pub fn defer(&self, commands: &mut CommandBuffer, bundle: impl DynamicBundle) {
        commands.spawn_if(self.bundle(bundle), |resources, bundle| {
            bundle
                .get::<&OwnedBy>()
                .is_some_and(|owner| owner.0.valid(resources))
        });
    }
}

pub(super) struct Entry {
    pub(super) scene: Box<dyn Scene>,
    instance: Arc<()>,
    world: Arc<()>,
}

impl Entry {
    pub(super) fn enter(scene: Box<dyn Scene>, world: &mut World) -> Self {
        let mut entry = Self {
            scene,
            instance: Arc::new(()),
            world: world.resources.expect::<SceneContext>().world.clone(),
        };
        entry.run(world, Scene::on_enter);
        entry
    }

    pub(super) fn owner(&self) -> SceneOwner {
        SceneOwner {
            instance: Arc::downgrade(&self.instance),
            world: self.world.clone(),
        }
    }

    pub(super) fn run(
        &mut self,
        world: &mut World,
        callback: impl FnOnce(&mut (dyn Scene + 'static), &mut World),
    ) {
        world.resources.expect_mut::<SceneContext>().current = Some(self.owner());
        callback(self.scene.as_mut(), world);
        world.resources.expect_mut::<SceneContext>().current = None;
    }

    pub(super) fn exit(mut self, world: &mut World) {
        self.run(world, Scene::on_exit);
        let owner = self.owner();
        // 先结束查询，再按查询顺序销毁完整 Entity。提前销毁并复用的编号没有旧标记。
        let entities: Vec<_> = world
            .query::<(Entity, &OwnedBy)>()
            .iter()
            .filter_map(|(e, mark)| (mark.0 == owner).then_some(e))
            .collect();
        for e in entities {
            let _ = world.despawn(e);
        }
    }
}
