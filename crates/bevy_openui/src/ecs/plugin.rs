//! Bevy ECS plugin ([`OpenUiPlugin`]), surface component ([`OpenUiSurface`]),
//! and live diagnostics component ([`OpenUiDiagnostics`]).

use alloc::{string::String, vec::Vec};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::{
    component::Component,
    entity::Entity,
    lifecycle::RemovedComponents,
    query::With,
    schedule::{IntoScheduleConfigs, SystemSet},
    system::{Commands, NonSendMut, Query, Res},
};
use bevy_platform::collections::HashMap;
use bevy_reflect::TypePath;
use bevy_ui::Node;
use bevy_ui_widgets::{ButtonPlugin, CheckboxPlugin, SliderPlugin};
use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[cfg(feature = "bevy_feathers")]
use crate::library::feathers_library;
use crate::{
    ecs::{
        events::{OpenUiActionEvent, OpenUiToolCall},
        reconciler::ReconciledSurface,
        registry::{OpenUiInteraction, OpenUiInteractionQueue, OpenUiRegistry},
    },
    lang::{OpenUiError, OpenUiRuntime, OpenUiValue},
    library::default_library,
};

/// Default registered library ID provided by [`OpenUiPlugin`].
pub const DEFAULT_LIBRARY: &str = "default";

/// System set in [`PostUpdate`] where [`OpenUiPlugin`] parses, evaluates, and
/// reconciles [`OpenUiSurface`] entities into Bevy UI.
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpenUiSystems;

#[derive(Clone, Debug)]
enum SurfaceCommand {
    PushChunk(String),
    SetSource {
        source: String,
        is_streaming: bool,
    },
    FinishStream,
    ApplyPatch(String),
    SetState {
        name: String,
        value: OpenUiValue,
    },
    RestoreState(IndexMap<String, OpenUiValue>),
    CompleteToolCall {
        call_id: u64,
        result: Result<OpenUiValue, String>,
    },
}

/// Attach to any Bevy UI container entity (`Node`) to stream and render an
/// `OpenUI` Lang 1.0 program interactively.
#[derive(Component, TypePath, Clone, Debug)]
#[require(Node, OpenUiDiagnostics)]
pub struct OpenUiSurface {
    /// Registered library ID in [`OpenUiRegistry`] (defaults to `"default"`).
    pub library: String,
    /// Current full source text.
    source: String,
    /// Whether the LLM stream is still active.
    is_streaming: bool,
    /// Queued runtime commands applied on the next [`OpenUiSystems`] pass.
    pending: Vec<SurfaceCommand>,
}

impl Default for OpenUiSurface {
    fn default() -> Self {
        Self::streaming()
    }
}

impl OpenUiSurface {
    /// Creates a finalized [`OpenUiSurface`] from a complete `OpenUI` Lang program.
    #[must_use]
    pub fn new(source: impl Into<String>) -> Self {
        let src = source.into();
        Self {
            library: String::from(DEFAULT_LIBRARY),
            source: src.clone(),
            is_streaming: false,
            pending: vec![SurfaceCommand::SetSource {
                source: src,
                is_streaming: false,
            }],
        }
    }

    /// Creates an empty [`OpenUiSurface`] ready to receive chunks via [`Self::push_chunk`].
    #[must_use]
    pub fn streaming() -> Self {
        Self {
            library: String::from(DEFAULT_LIBRARY),
            source: String::new(),
            is_streaming: true,
            pending: Vec::new(),
        }
    }

    /// Selects a custom library registered in [`OpenUiRegistry`].
    #[must_use]
    pub fn with_library(mut self, library: impl Into<String>) -> Self {
        self.library = library.into();
        self
    }

    /// Returns the accumulated `OpenUI` Lang source text.
    #[must_use]
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Returns `true` while the surface is actively streaming chunks.
    #[must_use]
    pub const fn is_streaming(&self) -> bool {
        self.is_streaming
    }

    /// Appends a streamed LLM token chunk to the surface.
    pub fn push_chunk(&mut self, chunk: impl Into<String>) {
        let chunk = chunk.into();
        self.source.push_str(&chunk);
        self.is_streaming = true;
        self.pending.push(SurfaceCommand::PushChunk(chunk));
    }

    /// Replaces the full `OpenUI` Lang source text.
    pub fn set_source(&mut self, source: impl Into<String>, is_streaming: bool) {
        let source = source.into();
        self.source = source.clone();
        self.is_streaming = is_streaming;
        self.pending.push(SurfaceCommand::SetSource {
            source,
            is_streaming,
        });
    }

    /// Marks the stream complete, finalizing pending statements and launching `Query` calls.
    pub fn finish_stream(&mut self) {
        self.is_streaming = false;
        self.pending.push(SurfaceCommand::FinishStream);
    }

    /// Merges an incremental `OpenUI` Lang edit patch into the current program (§7).
    pub fn apply_patch(&mut self, patch: impl Into<String>) {
        self.is_streaming = false;
        self.pending.push(SurfaceCommand::ApplyPatch(patch.into()));
    }

    /// Updates a `$state` variable programmatically.
    pub fn set_state(&mut self, name: impl Into<String>, value: OpenUiValue) {
        self.pending.push(SurfaceCommand::SetState {
            name: name.into(),
            value,
        });
    }

    /// Restores persisted `$state` values from host storage.
    pub fn restore_state(&mut self, persisted: IndexMap<String, OpenUiValue>) {
        self.pending.push(SurfaceCommand::RestoreState(persisted));
    }

    /// Delivers the result of an [`OpenUiToolCall`] back to this surface's runtime.
    pub fn complete_tool_call(&mut self, call_id: u64, result: Result<OpenUiValue, String>) {
        self.pending
            .push(SurfaceCommand::CompleteToolCall { call_id, result });
    }
}

#[derive(Serialize)]
struct OpenUiSurfaceWireRef<'a> {
    library: &'a str,
    source: &'a str,
    is_streaming: bool,
}

#[derive(Deserialize)]
struct OpenUiSurfaceWire {
    library: String,
    source: String,
    is_streaming: bool,
}

impl Serialize for OpenUiSurface {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        OpenUiSurfaceWireRef {
            library: &self.library,
            source: &self.source,
            is_streaming: self.is_streaming,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for OpenUiSurface {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = OpenUiSurfaceWire::deserialize(deserializer)?;
        let pending = if wire.source.is_empty() && wire.is_streaming {
            Vec::new()
        } else {
            vec![SurfaceCommand::SetSource {
                source: wire.source.clone(),
                is_streaming: wire.is_streaming,
            }]
        };
        Ok(Self {
            library: wire.library,
            source: wire.source,
            is_streaming: wire.is_streaming,
            pending,
        })
    }
}

/// Live diagnostic state synchronized automatically onto every [`OpenUiSurface`] entity.
#[derive(Component, TypePath, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenUiDiagnostics {
    /// Active parser/runtime errors (only mutated when the list changes per §8.3).
    #[serde(with = "openui_errors_wire")]
    pub errors: Vec<OpenUiError>,
    /// Statement references not yet defined.
    pub unresolved: Vec<String>,
    /// Unreachable value statement names.
    pub orphans: Vec<String>,
    /// Whether the last parse needed implicit closing.
    pub incomplete: bool,
}

/// Serializes `Vec<OpenUiError>` without skipping `None` fields on non-human-readable
/// formats (such as `postcard`), while keeping compact JSON output intact.
mod openui_errors_wire {
    use alloc::{string::String, vec::Vec};
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use crate::lang::{OpenUiError, OpenUiErrorCode, OpenUiErrorSource};

    #[derive(Serialize)]
    struct ErrorRef<'a> {
        source: OpenUiErrorSource,
        code: OpenUiErrorCode,
        severity: Option<&'a str>,
        statement_id: Option<&'a str>,
        component: Option<&'a str>,
        path: Option<&'a str>,
        tool_name: Option<&'a str>,
        message: &'a str,
        hint: Option<&'a str>,
    }

    #[derive(Deserialize)]
    struct ErrorOwned {
        source: OpenUiErrorSource,
        code: OpenUiErrorCode,
        severity: Option<String>,
        statement_id: Option<String>,
        component: Option<String>,
        path: Option<String>,
        tool_name: Option<String>,
        message: String,
        hint: Option<String>,
    }

    pub(super) fn serialize<S: Serializer>(
        errors: &[OpenUiError],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        if serializer.is_human_readable() {
            return errors.serialize(serializer);
        }
        let wire: Vec<ErrorRef<'_>> = errors
            .iter()
            .map(|e| ErrorRef {
                source: e.source,
                code: e.code,
                severity: e.severity.as_deref(),
                statement_id: e.statement_id.as_deref(),
                component: e.component.as_deref(),
                path: e.path.as_deref(),
                tool_name: e.tool_name.as_deref(),
                message: &e.message,
                hint: e.hint.as_deref(),
            })
            .collect();
        wire.serialize(serializer)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Vec<OpenUiError>, D::Error> {
        if deserializer.is_human_readable() {
            return Vec::<OpenUiError>::deserialize(deserializer);
        }
        let wire = Vec::<ErrorOwned>::deserialize(deserializer)?;
        Ok(wire
            .into_iter()
            .map(|e| OpenUiError {
                source: e.source,
                code: e.code,
                severity: e.severity,
                statement_id: e.statement_id,
                component: e.component,
                path: e.path,
                tool_name: e.tool_name,
                message: e.message,
                hint: e.hint,
            })
            .collect())
    }
}

struct SurfaceRuntimeEntry {
    library_id: String,
    runtime: OpenUiRuntime,
    reconciler: ReconciledSurface,
}

#[derive(Default)]
struct OpenUiSurfaceStore {
    surfaces: HashMap<Entity, SurfaceRuntimeEntry>,
}

/// Bevy plugin mounting [`OpenUiSurface`] entities directly onto `bevy_ui` and
/// `bevy_ui_widgets` entities with zero JavaScript runtime overhead.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenUiPlugin;

impl Plugin for OpenUiPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<ButtonPlugin>() {
            app.add_plugins(ButtonPlugin);
        }
        if !app.is_plugin_added::<CheckboxPlugin>() {
            app.add_plugins(CheckboxPlugin);
        }
        if !app.is_plugin_added::<SliderPlugin>() {
            app.add_plugins(SliderPlugin);
        }

        app.init_resource::<OpenUiRegistry>();
        let default_lib = select_default_library(app);
        let mut registry = app.world_mut().resource_mut::<OpenUiRegistry>();
        if registry.get(DEFAULT_LIBRARY).is_none() {
            registry.register_library(default_lib);
        }
        app.world_mut().init_non_send::<OpenUiSurfaceStore>();
        app.world_mut().init_non_send::<OpenUiInteractionQueue>();

        app.add_systems(Update, process_openui_interactions);
        app.add_systems(PostUpdate, reconcile_openui_surfaces.in_set(OpenUiSystems));
    }
}

fn select_default_library(app: &App) -> crate::ecs::OpenUiLibrary {
    #[cfg(feature = "bevy_feathers")]
    if app.is_plugin_added::<bevy_feathers::FeathersCorePlugin>() {
        return feathers_library();
    }
    let _ = app;
    default_library()
}

fn process_openui_interactions(
    mut commands: Commands,
    interactions: NonSendMut<OpenUiInteractionQueue>,
    mut store: NonSendMut<OpenUiSurfaceStore>,
    registry: Res<OpenUiRegistry>,
    mut surfaces: Query<&mut OpenUiDiagnostics, With<OpenUiSurface>>,
) {
    let events = interactions.drain();
    if events.is_empty() {
        return;
    }

    let mut touched: Vec<Entity> = Vec::new();
    for event in events {
        match event {
            OpenUiInteraction::TriggerAction {
                surface,
                plan,
                form_name,
            } => {
                if let Some(entry) = store.surfaces.get_mut(&surface) {
                    entry.runtime.trigger_action(&plan, form_name);
                    if !touched.contains(&surface) {
                        touched.push(surface);
                    }
                }
            }
            OpenUiInteraction::UpdateBinding {
                surface,
                state_var,
                form_name,
                field_name,
                component_type,
                value,
            } => {
                if let Some(entry) = store.surfaces.get_mut(&surface) {
                    if let Some(field) = field_name {
                        entry.runtime.set_form_field(
                            form_name.as_deref(),
                            field,
                            component_type,
                            value.clone(),
                        );
                    }
                    if let Some(var) = state_var {
                        entry.runtime.set_state(&var, value);
                    }
                    if !touched.contains(&surface) {
                        touched.push(surface);
                    }
                }
            }
        }
    }

    for entity in touched {
        let Some(entry) = store.surfaces.get_mut(&entity) else {
            continue;
        };
        if let Some(lib) = registry.get(&entry.library_id) {
            let root = entry.runtime.result().root.clone();
            entry
                .reconciler
                .reconcile(&mut commands, entity, lib, &interactions, root.as_ref());
        }
        if let Ok(mut diag) = surfaces.get_mut(entity) {
            sync_diagnostics(&mut diag, entry.runtime.result());
        }
        emit_runtime_events(&mut commands, entity, &mut entry.runtime);
    }
}

fn reconcile_openui_surfaces(
    mut commands: Commands,
    mut store: NonSendMut<OpenUiSurfaceStore>,
    interactions: NonSendMut<OpenUiInteractionQueue>,
    registry: Res<OpenUiRegistry>,
    mut removed: RemovedComponents<OpenUiSurface>,
    mut surfaces: Query<(Entity, &mut OpenUiSurface, &mut OpenUiDiagnostics)>,
) {
    for entity in removed.read() {
        if let Some(mut entry) = store.surfaces.remove(&entity) {
            entry.reconciler.despawn_all(&mut commands);
        }
    }

    for (entity, mut surface, mut diagnostics) in &mut surfaces {
        let Some(lib) = registry.get(&surface.library) else {
            continue;
        };

        let needs_init = store
            .surfaces
            .get(&entity)
            .is_none_or(|e| e.library_id != surface.library);
        if needs_init {
            if let Some(mut old) = store.surfaces.remove(&entity) {
                old.reconciler.despawn_all(&mut commands);
            }
            let mut runtime = OpenUiRuntime::new(lib.spec.clone());
            if !surface.source.is_empty() && surface.pending.is_empty() {
                runtime.set_source(&surface.source, surface.is_streaming);
            }
            store.surfaces.insert(
                entity,
                SurfaceRuntimeEntry {
                    library_id: surface.library.clone(),
                    runtime,
                    reconciler: ReconciledSurface::default(),
                },
            );
        }

        let pending = core::mem::take(&mut surface.pending);
        if !needs_init && pending.is_empty() {
            continue;
        }

        let Some(entry) = store.surfaces.get_mut(&entity) else {
            continue;
        };
        for cmd in pending {
            match cmd {
                SurfaceCommand::PushChunk(chunk) => {
                    entry.runtime.push_chunk(&chunk);
                }
                SurfaceCommand::SetSource {
                    source,
                    is_streaming,
                } => {
                    entry.runtime.set_source(&source, is_streaming);
                }
                SurfaceCommand::FinishStream => {
                    entry.runtime.finish_stream();
                }
                SurfaceCommand::ApplyPatch(patch) => {
                    entry.runtime.apply_patch(&patch);
                    surface.source = String::from(entry.runtime.source());
                }
                SurfaceCommand::SetState { name, value } => {
                    entry.runtime.set_state(&name, value);
                }
                SurfaceCommand::RestoreState(persisted) => {
                    entry.runtime.restore_state(persisted);
                    entry.runtime.re_evaluate();
                }
                SurfaceCommand::CompleteToolCall { call_id, result } => {
                    entry.runtime.complete_tool_call(call_id, result);
                }
            }
        }

        let root = entry.runtime.result().root.clone();
        entry
            .reconciler
            .reconcile(&mut commands, entity, lib, &interactions, root.as_ref());
        sync_diagnostics(&mut diagnostics, entry.runtime.result());
        emit_runtime_events(&mut commands, entity, &mut entry.runtime);
    }
}

fn sync_diagnostics(diag: &mut OpenUiDiagnostics, eval: &crate::lang::OpenUiEvalResult) {
    if diag.errors != eval.errors {
        diag.errors = eval.errors.clone();
    }
    if diag.unresolved != eval.unresolved {
        diag.unresolved = eval.unresolved.clone();
    }
    if diag.orphans != eval.orphans {
        diag.orphans = eval.orphans.clone();
    }
    if diag.incomplete != eval.incomplete {
        diag.incomplete = eval.incomplete;
    }
}

fn emit_runtime_events(commands: &mut Commands, entity: Entity, runtime: &mut OpenUiRuntime) {
    for call in runtime.drain_tool_calls() {
        commands.trigger(OpenUiToolCall::from_pending(entity, call));
    }
    for action in runtime.drain_actions() {
        commands.trigger(OpenUiActionEvent::from_triggered(entity, action));
    }
}
