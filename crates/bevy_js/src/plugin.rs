//! Bevy ECS plugin (`JsPlugin`) running [`JsModule`] components on entities.

use alloc::{sync::Arc, vec::Vec};
use core::fmt;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::{
    component::Component,
    entity::Entity,
    lifecycle::RemovedComponents,
    query::{Changed, With},
    schedule::{IntoScheduleConfigs, SystemSet},
    system::{Commands, NonSendMut, Query, Res},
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

/// `NonSend` resource owning the live [`JsRuntime`] for each [`JsModule`] entity.
#[derive(Default)]
pub struct JsRuntimes {
    settings: JsRuntimeSettings,
    extensions: Vec<Arc<dyn JsExtension>>,
    modules: HashMap<Entity, LoadedModule>,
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
    pub fn register_extension(&mut self, ext: impl JsExtension) {
        self.extensions.push(Arc::new(ext));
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

    /// Removes and drops the live [`JsRuntime`] for `entity`, if present.
    pub fn remove(&mut self, entity: Entity) -> bool {
        self.modules.remove(&entity).is_some()
    }

    /// Calls `unload()` (if exported) and drops the live [`JsRuntime`] for
    /// `entity`, returning `true` if one was loaded.
    pub fn unload(&mut self, entity: Entity) -> bool {
        let Some(loaded) = self.modules.remove(&entity) else {
            return false;
        };
        loaded.unload();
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

    /// Calls `unload()` on every loaded module and drops all runtimes.
    pub fn unload_all(&mut self) {
        for (_, loaded) in self.modules.drain() {
            loaded.unload();
        }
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

fn step_modules(
    mut commands: Commands,
    mut runtimes: NonSendMut<JsRuntimes>,
    import_map: Res<JsImportMap>,
    time: Option<Res<Time>>,
    mut removed: RemovedComponents<JsModule>,
    changed: Query<(Entity, &JsModule), Changed<JsModule>>,
    active: Query<Entity, With<JsModule>>,
) {
    for entity in removed.read() {
        if let Some(previous) = runtimes.modules.remove(&entity) {
            previous.unload();
        }
        if let Ok(mut entity_commands) = commands.get_entity(entity) {
            entity_commands.remove::<JsModuleError>();
        }
    }

    for (entity, module) in &changed {
        if let Some(previous) = runtimes.modules.remove(&entity) {
            previous.unload();
        }
        match runtimes.load(module, &import_map) {
            Ok(loaded) => {
                runtimes.modules.insert(entity, loaded);
                commands.entity(entity).remove::<JsModuleError>();
            }
            Err(err) => {
                error!(target: "bevy_js", module = %module.name, error = %err, "load failed");
                commands.entity(entity).insert(JsModuleError(err));
            }
        }
    }

    let delta_secs = time.as_deref().map_or(0.0, Time::delta_secs_f64);
    for entity in &active {
        let Some(loaded) = runtimes.modules.get(&entity) else {
            continue;
        };
        if loaded.has_update
            && let Err(err) = loaded.runtime.call_export::<_, ()>("update", (delta_secs,))
        {
            error!(target: "bevy_js", module = %loaded.runtime.name(), error = %err, "update failed");
            runtimes.modules.remove(&entity);
            commands.entity(entity).insert(JsModuleError(err));
        }
    }
}
