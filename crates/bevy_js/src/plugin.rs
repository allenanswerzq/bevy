//! Bevy ECS plugin (`JsPlugin`) running [`JsModule`] components on entities.

use alloc::{sync::Arc, vec::Vec};
use core::fmt;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::{
    change_detection::Tick,
    component::Component,
    entity::Entity,
    lifecycle::RemovedComponents,
    query::{Changed, With},
    schedule::{IntoScheduleConfigs, SystemSet},
    system::{Query, SystemState},
    world::World,
};
use bevy_platform::collections::HashMap;
use bevy_reflect::TypePath;
use bevy_time::Time;
use serde::{Deserialize, Serialize};
use tracing::{error, warn};

use crate::{
    import_map::JsImportMap,
    module::JsModule,
    runtime::{JsError, JsExtension, JsResult, JsRuntime, JsRuntimeSettings},
};

/// System set in [`Update`] where [`JsPlugin`] loads, ticks, and unloads modules.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct JsSystems;

/// Attached to a [`JsModule`] entity when loading or ticking its runtime fails.
#[derive(Component, TypePath, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct JsModuleError(pub JsError);

struct LoadedModule {
    runtime: JsRuntime,
    has_update: bool,
    has_unload: bool,
}

impl LoadedModule {
    fn unload(&self) {
        if self.has_unload
            && let Err(err) = self.runtime.call_export::<_, ()>("unload", ())
        {
            warn!(target: "bevy_js", module = %self.runtime.name(), error = %err, "unload failed");
        }
    }
}

/// Callback wrapping JS execution with scoped `&mut World` access for a module entity.
type WorldScopeHook = Arc<dyn Fn(&mut World, Entity, &mut dyn FnMut()) + Send + Sync>;

/// Callback invoked right after a module runtime unloads, fails to load, or is removed.
type ModuleUnloadHook = Arc<dyn Fn(&mut World, Entity) + Send + Sync>;

/// Callback invoked on a live [`JsRuntime`] right before `export function unload()`.
type BeforeUnloadHook = Arc<dyn Fn(&JsRuntime) + Send + Sync>;

/// `NonSend` resource owning the live [`JsRuntime`] for each [`JsModule`] entity.
#[derive(Default)]
pub struct JsRuntimes {
    settings: JsRuntimeSettings,
    extensions: Vec<Arc<dyn JsExtension>>,
    world_scope: Option<WorldScopeHook>,
    before_unload_hooks: Vec<BeforeUnloadHook>,
    on_unload_hooks: Vec<ModuleUnloadHook>,
    modules: HashMap<Entity, LoadedModule>,
    processed_ticks: HashMap<Entity, Tick>,
}

impl fmt::Debug for JsRuntimes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsRuntimes")
            .field("settings", &self.settings)
            .field("extensions", &self.extensions.len())
            .field("active_modules", &self.modules.len())
            .finish()
    }
}

impl JsRuntimes {
    /// Registers a [`JsExtension`] installed into subsequently loaded modules.
    ///
    /// If an extension with the same [`JsExtension::name`] is already
    /// registered, it is replaced in place.
    pub fn register_extension(&mut self, ext: impl JsExtension) {
        let ext: Arc<dyn JsExtension> = Arc::new(ext);
        if let Some(existing) = self
            .extensions
            .iter_mut()
            .find(|item| item.name() == ext.name())
        {
            *existing = ext;
        } else {
            self.extensions.push(ext);
        }
    }

    /// Installs a hook wrapping JS evaluation (`load`, `update`, `unload`) with
    /// `&mut World` access for the active [`JsModule`] entity.
    pub fn set_world_scope(
        &mut self,
        hook: impl Fn(&mut World, Entity, &mut dyn FnMut()) + Send + Sync + 'static,
    ) {
        self.world_scope = Some(Arc::new(hook));
    }

    /// Registers a host cleanup callback invoked whenever a [`JsModule`] entity
    /// unloads, reloads, is removed, or fails to load.
    pub fn add_unload_hook(&mut self, hook: impl Fn(&mut World, Entity) + Send + Sync + 'static) {
        self.on_unload_hooks.push(Arc::new(hook));
    }

    /// Registers a hook invoked on each live [`JsRuntime`] right before its
    /// `export function unload()` runs (inside the active world scope).
    pub fn add_before_unload_hook(&mut self, hook: impl Fn(&JsRuntime) + Send + Sync + 'static) {
        self.before_unload_hooks.push(Arc::new(hook));
    }

    fn run_unload_callbacks(&self, loaded: &LoadedModule) {
        for hook in &self.before_unload_hooks {
            hook(&loaded.runtime);
        }
        loaded.unload();
    }

    /// Executes `f` inside the configured world-scope hook (if any) for `entity`.
    pub fn run_in_world<R>(&self, world: &mut World, entity: Entity, f: impl FnOnce() -> R) -> R {
        let Some(hook) = &self.world_scope else {
            return f();
        };
        let mut f = Some(f);
        let mut out = None;
        hook(world, entity, &mut || {
            if let Some(call) = f.take() {
                out = Some(call());
            }
        });
        out.expect("JsRuntimes world_scope hook must invoke its callback")
    }

    /// Runs all registered module-unload hooks for `entity`.
    fn notify_unloaded(&self, world: &mut World, entity: Entity) {
        for hook in &self.on_unload_hooks {
            hook(world, entity);
        }
    }

    /// Borrows the live [`JsRuntime`] for `entity`, if loaded.
    #[must_use]
    pub fn get(&self, entity: Entity) -> Option<&JsRuntime> {
        self.modules.get(&entity).map(|loaded| &loaded.runtime)
    }

    /// Iterates over all active `(Entity, &JsRuntime)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (Entity, &JsRuntime)> {
        self.modules
            .iter()
            .map(|(&entity, loaded)| (entity, &loaded.runtime))
    }

    /// Returns the number of currently loaded module runtimes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.modules.len()
    }

    /// Calls `unload()` (if exported) and drops the live [`JsRuntime`] for
    /// `entity`, returning `true` if one was loaded.
    pub fn unload(&mut self, entity: Entity) -> bool {
        let Some(loaded) = self.modules.remove(&entity) else {
            return false;
        };
        self.run_unload_callbacks(&loaded);
        true
    }

    /// Returns `true` when no module runtimes are loaded.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }

    /// Returns `true` when any loaded module exports an `update(dt)` function.
    #[must_use]
    pub fn has_any_update(&self) -> bool {
        self.modules.values().any(|loaded| loaded.has_update)
    }

    /// Returns `true` when the module of `entity` exports an `update(dt)` function.
    #[must_use]
    pub fn has_update(&self, entity: Entity) -> bool {
        self.modules
            .get(&entity)
            .is_some_and(|loaded| loaded.has_update)
    }

    /// Calls `unload()` on every loaded module and drops all runtimes.
    pub fn unload_all(&mut self) {
        let entries: Vec<LoadedModule> = self.modules.drain().map(|(_, loaded)| loaded).collect();
        for loaded in entries {
            self.run_unload_callbacks(&loaded);
        }
    }

    /// Calls `unload()` (inside the active world scope), drops the runtime for
    /// `entity`, and runs registered unload hooks.
    pub fn unload_in_world(&mut self, world: &mut World, entity: Entity) -> bool {
        self.processed_ticks.remove(&entity);
        self.unload_runtime(world, entity)
    }

    /// Unloads every loaded module inside the active world scope and runs
    /// registered unload hooks for each module.
    pub fn unload_all_in_world(&mut self, world: &mut World) {
        self.processed_ticks.clear();
        let entities: Vec<Entity> = self.modules.keys().copied().collect();
        for entity in entities {
            self.unload_runtime(world, entity);
        }
    }

    /// Unloads the script of `entity` because it failed with `error`, and keeps that in
    /// [`JsModuleError`]. The script only loads again once its [`JsModule`] changes.
    pub fn fail_in_world(&mut self, world: &mut World, entity: Entity, error: JsError) {
        let Some(runtime) = self.get(entity) else {
            return;
        };
        error!(target: "bevy_js", module = %runtime.name(), error = %error, "script failed");
        self.unload_runtime(world, entity);
        if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
            entity_mut.insert(JsModuleError(error));
        }
    }

    fn unload_runtime(&mut self, world: &mut World, entity: Entity) -> bool {
        let Some(loaded) = self.modules.remove(&entity) else {
            return false;
        };
        self.run_in_world(world, entity, || self.run_unload_callbacks(&loaded));
        drop(loaded);
        self.notify_unloaded(world, entity);
        true
    }

    /// Unloads any existing runtime for `entity`, loads `module` inside the
    /// active world scope, updates [`JsModuleError`] on `entity`, and records
    /// `entity`'s current [`JsModule`] change tick so [`JsSystems`] will not
    /// reload it a second time on the next frame.
    pub fn load_in_world(
        &mut self,
        world: &mut World,
        entity: Entity,
        module: &JsModule,
        import_map: &JsImportMap,
    ) -> JsResult<()> {
        self.unload_in_world(world, entity);
        if let Ok(entity_ref) = world.get_entity(entity)
            && let Some(ticks) = entity_ref.get_change_ticks::<JsModule>()
        {
            self.processed_ticks.insert(entity, ticks.changed);
        }
        let result = self.run_in_world(world, entity, || self.load(module, import_map));
        match result {
            Ok(loaded) => {
                self.modules.insert(entity, loaded);
                if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
                    entity_mut.remove::<JsModuleError>();
                }
                Ok(())
            }
            Err(err) => {
                error!(target: "bevy_js", module = %module.name, error = %err, "load failed");
                self.notify_unloaded(world, entity);
                if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
                    entity_mut.insert(JsModuleError(err.clone()));
                }
                Err(err)
            }
        }
    }
    /// Temporarily removes [`JsRuntimes`] from `world`, invokes
    /// `f(world, &mut runtimes)`, and restores [`JsRuntimes`] unconditionally
    /// on return or unwind.
    pub fn scope<R>(world: &mut World, f: impl FnOnce(&mut World, &mut Self) -> R) -> Option<R> {
        let mut scope = RuntimesScope::take(world)?;
        let RuntimesScope { world, runtimes } = &mut scope;
        let runtimes = runtimes.as_mut().expect("runtimes present in scope");
        Some(f(world, runtimes))
    }

    fn load(&self, module: &JsModule, import_map: &JsImportMap) -> JsResult<LoadedModule> {
        let runtime = JsRuntime::with_import_map(&module.name, self.settings, import_map.clone())?;
        for ext in &self.extensions {
            runtime.install_extension(ext.as_ref())?;
        }
        runtime.load_module(module)?;
        let has_update = runtime.has_export_fn("update");
        let has_unload = runtime.has_export_fn("unload");
        Ok(LoadedModule {
            runtime,
            has_update,
            has_unload,
        })
    }
}

/// Extension methods on [`App`] for registering [`JsExtension`]s regardless of
/// plugin ordering.
pub trait JsAppExt {
    /// Registers a [`JsExtension`] to be installed into every [`JsRuntime`].
    ///
    /// Safe to call either before or after adding [`JsPlugin`].
    fn add_js_extension(&mut self, ext: impl JsExtension) -> &mut Self;
}

impl JsAppExt for App {
    fn add_js_extension(&mut self, ext: impl JsExtension) -> &mut Self {
        self.world_mut().init_non_send::<JsRuntimes>();
        self.world_mut()
            .non_send_mut::<JsRuntimes>()
            .register_extension(ext);
        self
    }
}

/// Bevy plugin executing [`JsModule`] components in sandboxed `QuickJS` runtimes.
#[derive(Clone, Default)]
pub struct JsPlugin {
    settings: JsRuntimeSettings,
    extensions: Vec<Arc<dyn JsExtension>>,
}

impl fmt::Debug for JsPlugin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JsPlugin")
            .field("settings", &self.settings)
            .field("extensions", &self.extensions.len())
            .finish()
    }
}

impl JsPlugin {
    /// Overrides the [`JsRuntimeSettings`] applied to every module runtime.
    #[must_use]
    pub const fn with_settings(mut self, settings: JsRuntimeSettings) -> Self {
        self.settings = settings;
        self
    }

    /// Registers a [`JsExtension`] installed into every [`JsRuntime`].
    #[must_use]
    pub fn with_extension(mut self, ext: impl JsExtension) -> Self {
        self.extensions.push(Arc::new(ext));
        self
    }
}

impl Plugin for JsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<JsImportMap>();
        // Merge into any existing `JsRuntimes` so plugins calling
        // `app.add_js_extension(...)` before `JsPlugin` keep their extensions.
        app.world_mut().init_non_send::<JsRuntimes>();
        {
            let mut runtimes = app.world_mut().non_send_mut::<JsRuntimes>();
            runtimes.settings = self.settings;
            runtimes.extensions.extend(self.extensions.iter().cloned());
        }
        app.add_systems(Update, step_modules.in_set(JsSystems));
    }
}

type StepModulesState<'w, 's> = (
    RemovedComponents<'w, 's, JsModule>,
    Query<'w, 's, (Entity, &'static JsModule), Changed<JsModule>>,
    Query<'w, 's, Entity, With<JsModule>>,
);

/// RAII guard returning [`JsRuntimes`] to `world` even if a callback unwinds.
struct RuntimesScope<'w> {
    world: &'w mut World,
    runtimes: Option<JsRuntimes>,
}

impl<'w> RuntimesScope<'w> {
    fn take(world: &'w mut World) -> Option<Self> {
        let runtimes = world.remove_non_send::<JsRuntimes>()?;
        Some(Self {
            world,
            runtimes: Some(runtimes),
        })
    }
}

impl Drop for RuntimesScope<'_> {
    fn drop(&mut self) {
        if let Some(runtimes) = self.runtimes.take() {
            self.world.insert_non_send(runtimes);
        }
    }
}

fn step_modules(world: &mut World, state: &mut SystemState<StepModulesState<'_, '_>>) {
    let delta_secs = world
        .get_resource::<Time>()
        .map_or(0.0, Time::delta_secs_f64);

    let (removed, changed, active) = {
        let Ok((mut removed_reader, changed_query, active_query)) = state.get_mut(world) else {
            return;
        };
        let removed: Vec<Entity> = removed_reader.read().collect();
        let changed: Vec<(Entity, JsModule)> = changed_query
            .iter()
            .map(|(entity, module)| (entity, module.clone()))
            .collect();
        let active: Vec<Entity> = active_query.iter().collect();
        (removed, changed, active)
    };

    JsRuntimes::scope(world, |world, runtimes| {
        for entity in removed {
            runtimes.unload_in_world(world, entity);
            if let Ok(mut entity_mut) = world.get_entity_mut(entity) {
                entity_mut.remove::<JsModuleError>();
            }
        }

        for (entity, module) in &changed {
            let tick = world
                .get_entity(*entity)
                .ok()
                .and_then(|e| e.get_change_ticks::<JsModule>())
                .map(|t| t.changed);
            if tick.is_some() && runtimes.processed_ticks.get(entity).copied() == tick {
                continue;
            }
            let import_map = world
                .get_resource::<JsImportMap>()
                .cloned()
                .unwrap_or_default();
            let _ = runtimes.load_in_world(world, *entity, module, &import_map);
        }

        for entity in active {
            let Some(has_update) = runtimes.modules.get(&entity).map(|l| l.has_update) else {
                continue;
            };
            if !has_update {
                continue;
            }
            let result = runtimes.run_in_world(world, entity, || {
                runtimes.modules[&entity]
                    .runtime
                    .call_export::<_, ()>("update", (delta_secs,))
            });
            if let Err(err) = result {
                runtimes.fail_in_world(world, entity, err);
            }
        }
    });
}
