//! Bevy ECS integration (`OpenUiPlugin`, `OpenUiSurface`, keyed reconciler,
//! `OpenUiWidget` registry, and host events).

pub mod events;
pub mod plugin;
pub mod reconciler;
pub mod registry;

pub use events::{OpenUiActionEvent, OpenUiToolCall};
pub use plugin::{OpenUiDiagnostics, OpenUiPlugin, OpenUiSurface, OpenUiSystems, DEFAULT_LIBRARY};
pub use registry::{
    OpenUiChildSlot, OpenUiInteraction, OpenUiInteractionQueue, OpenUiLibrary, OpenUiRegistry,
    OpenUiSpawnedWidget, OpenUiWidget, OpenUiWidgetContext,
};
