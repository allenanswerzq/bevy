//! Extensible [`OpenUiWidget`] trait and [`OpenUiRegistry`] resource pairing
//! `OpenUI` component schemas with native Bevy UI spawners and in-place updaters.

use alloc::{string::String, sync::Arc, vec::Vec};

use bevy_ecs::{entity::Entity, resource::Resource, system::Commands};
use bevy_platform::{collections::HashMap, sync::Mutex};

use crate::lang::{
    OpenUiActionPlan, OpenUiComponentSpec, OpenUiElement, OpenUiLibrarySpec, OpenUiValue,
};

/// Internal interaction message queued by Bevy UI widget observers back to the
/// owning [`crate::OpenUiSurface`] runtime.
#[derive(Clone, Debug)]
pub enum OpenUiInteraction {
    /// Execute an [`OpenUiActionPlan`] (for example from a `Button` press).
    TriggerAction {
        /// Target surface root entity.
        surface: Entity,
        /// Action plan to execute.
        plan: OpenUiActionPlan,
        /// Enclosing form name, if any.
        form_name: Option<String>,
    },
    /// Update a two-way bound `$state` variable and/or form field.
    UpdateBinding {
        /// Target surface root entity.
        surface: Entity,
        /// Bound `$var` name, if two-way bound.
        state_var: Option<String>,
        /// Enclosing form name, if inside a `Form`.
        form_name: Option<String>,
        /// Input field name.
        field_name: Option<String>,
        /// Component kind label (`"checkbox"`, `"slider"`, `"select"`, `"input"`).
        component_type: &'static str,
        /// New field value.
        value: OpenUiValue,
    },
}

/// Thread-safe inbox shared between spawned widget observers and [`crate::OpenUiPlugin`].
#[derive(Clone, Default)]
pub struct OpenUiInteractionQueue(pub(crate) Arc<Mutex<Vec<OpenUiInteraction>>>);

impl OpenUiInteractionQueue {
    /// Enqueues an interaction for processing on the next frame.
    pub fn push(&self, interaction: OpenUiInteraction) {
        let mut guard = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.push(interaction);
    }

    /// Drains all queued interactions.
    pub(crate) fn drain(&self) -> Vec<OpenUiInteraction> {
        let mut guard = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        core::mem::take(&mut *guard)
    }
}

/// Context passed to [`OpenUiWidget::spawn`] and [`OpenUiWidget::update`].
pub struct OpenUiWidgetContext<'w, 's, 'a> {
    /// Bevy [`Commands`] for spawning/mutating UI entities.
    pub commands: &'a mut Commands<'w, 's>,
    /// Root [`crate::OpenUiSurface`] entity owning this widget.
    pub surface: Entity,
    /// Nearest enclosing `Form` name, if any.
    pub form_name: Option<&'a str>,
    /// Shared queue for wiring widget observers back to the `OpenUI` runtime.
    pub interactions: &'a OpenUiInteractionQueue,
}

/// Declares child slots on a reconciled [`OpenUiWidget`] so the reconciler
/// mounts, reorders, and despawns child elements automatically.
#[derive(Clone, Debug)]
pub struct OpenUiChildSlot<'a> {
    /// Stable slot identifier (e.g. `"children"`, `"buttons"`, `"field"`).
    pub slot_name: &'static str,
    /// Bevy parent entity where child elements in this slot should mount.
    pub container: Entity,
    /// Child [`OpenUiElement`]s in display order.
    pub children: Vec<&'a OpenUiElement>,
}

/// Result returned by [`OpenUiWidget::spawn`].
pub struct OpenUiSpawnedWidget {
    /// Root Bevy UI entity attached into the parent container.
    pub root: Entity,
    /// Optional container entity for default `"children"` slot (defaults to `root`).
    pub content: Option<Entity>,
}

impl OpenUiSpawnedWidget {
    /// Convenience constructor when children attach directly to `root`.
    #[must_use]
    pub const fn new(root: Entity) -> Self {
        Self {
            root,
            content: None,
        }
    }

    /// Constructor specifying a separate inner `content` container entity for children.
    #[must_use]
    pub const fn with_content(root: Entity, content: Entity) -> Self {
        Self {
            root,
            content: Some(content),
        }
    }
}

/// Bridges one `OpenUI` component schema to native Bevy UI entities.
pub trait OpenUiWidget: Send + Sync + 'static {
    /// Component schema used for parsing, validation, and LLM prompt generation.
    fn spec(&self) -> OpenUiComponentSpec;

    /// Spawns the initial Bevy UI entity (or small internal subtree) for `element`.
    fn spawn(&self, ctx: &mut OpenUiWidgetContext, element: &OpenUiElement) -> OpenUiSpawnedWidget;

    /// Patches the existing Bevy UI entity in place when props or bindings change.
    fn update(
        &self,
        ctx: &mut OpenUiWidgetContext,
        entity: Entity,
        content: Entity,
        prev: &OpenUiElement,
        next: &OpenUiElement,
    );

    /// Extracts ordered child element slots rendered inside this widget.
    ///
    /// The default implementation mounts `element.props["children"]` into `content`.
    fn child_slots<'a>(
        &self,
        _root: Entity,
        content: Entity,
        element: &'a OpenUiElement,
    ) -> Vec<OpenUiChildSlot<'a>> {
        let mut children = Vec::new();
        if let Some(items) = element.prop_array("children") {
            for item in items {
                if let Some(el) = item.as_element() {
                    children.push(el);
                }
            }
        }
        if children.is_empty() {
            Vec::new()
        } else {
            vec![OpenUiChildSlot {
                slot_name: "children",
                container: content,
                children,
            }]
        }
    }

    /// Optional form scope name introduced for descendants (used by `Form`).
    fn form_scope<'a>(&self, _element: &'a OpenUiElement) -> Option<&'a str> {
        None
    }
}

/// A registered `OpenUI` library pairing its [`OpenUiLibrarySpec`] with native
/// Bevy widget implementations.
#[derive(Clone)]
pub struct OpenUiLibrary {
    /// Schema specification used by [`crate::OpenUiRuntime`] and prompt generation.
    pub spec: OpenUiLibrarySpec,
    /// Widget implementations keyed by component name.
    pub widgets: HashMap<String, Arc<dyn OpenUiWidget>>,
}

impl OpenUiLibrary {
    /// Creates an empty library with metadata.
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        version: impl Into<String>,
        root: impl Into<Option<String>>,
    ) -> Self {
        Self {
            spec: OpenUiLibrarySpec::new(id, version, root),
            widgets: HashMap::default(),
        }
    }

    /// Registers a widget and automatically adds its [`OpenUiComponentSpec`] to `self.spec`.
    #[must_use]
    pub fn with_widget(mut self, widget: impl OpenUiWidget) -> Self {
        let spec = widget.spec();
        let name = spec.name.clone();
        self.spec.components.insert(name.clone(), spec);
        self.widgets.insert(name, Arc::new(widget));
        self
    }
}

/// Resource storing all registered [`OpenUiLibrary`] sets available to
/// [`crate::OpenUiSurface`] entities.
#[derive(Resource, Clone, Default)]
pub struct OpenUiRegistry {
    libraries: HashMap<String, OpenUiLibrary>,
}

impl OpenUiRegistry {
    /// Registers or replaces a named library.
    pub fn register_library(&mut self, library: OpenUiLibrary) {
        self.libraries.insert(library.spec.id.clone(), library);
    }

    /// Looks up a registered library by ID (default is `"default"`).
    #[must_use]
    pub fn get(&self, id: &str) -> Option<&OpenUiLibrary> {
        self.libraries.get(id)
    }

    /// Mutably borrows a registered library so apps can extend `"default"` with custom widgets/functions/actions.
    #[must_use]
    pub fn get_mut(&mut self, id: &str) -> Option<&mut OpenUiLibrary> {
        self.libraries.get_mut(id)
    }
}
