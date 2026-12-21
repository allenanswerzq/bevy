#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Pure-Rust **`OpenUI` Lang 1.0** streaming generative UI engine and native
//! Bevy ECS reconciler over `bevy_ui` and `bevy_ui_widgets`.
//!
//! - [`lang`] implements the display-agnostic `OpenUI` 1.0 specification:
//!   markdown fence extraction, streaming `auto_close`, a declarative `pest`
//!   PEG grammar, schema-aware hoisted materialization, graceful error recovery,
//!   incremental [`merge_patch`], `$state` two-way bindings, built-in
//!   `@Count`–`@Each` functions, `Query`/`Mutation` lifecycles, action plans,
//!   and LLM system prompt generation ([`generate_system_prompt`]).
//! - [`ecs`] mounts [`OpenUiSurface`] entities into live Bevy UI hierarchies
//!   using keyed in-place reconciliation (preserving focus and scroll while
//!   tokens stream) and emits [`OpenUiActionEvent`] and [`OpenUiToolCall`]
//!   [`EntityEvent`](bevy_ecs::event::EntityEvent)s back to host systems.
//! - [`library::default_library`] ships a ready-to-use dark-slate widget set
//!   (`Stack`, `Card`, `Grid`, `Divider`, `Header`, `Text`, `Tag`, `Metric`,
//!   `Progress`, `Button`, `Buttons`, `Checkbox`, `Slider`, `Select`,
//!   `SelectItem`, `Input`, `Form`, `FormControl`, `Table`, `Col`).
//!
//! # Quick Start
//!
//! ```no_run
//! use bevy_app::{App, Startup};
//! use bevy_ecs::system::Commands;
//! use bevy_openui::prelude::*;
//!
//! fn setup(mut commands: Commands) {
//!     commands.spawn(OpenUiSurface::new(
//!         r#"
//!         root = Card([header, kpi], "Live Status")
//!         header = Header("Hello Bevy", "Streamed from OpenUI Lang 1.0")
//!         kpi = Metric("FPS", 60, "+0%")
//!         "#,
//!     ));
//! }
//!
//! let mut app = App::new();
//! app.add_plugins(OpenUiPlugin)
//!     .add_systems(Startup, setup);
//! ```

extern crate alloc;

pub mod ecs;
pub mod lang;
pub mod library;

/// Commonly used `bevy_openui` types.
pub mod prelude {
    #[cfg(feature = "bevy_feathers")]
    pub use crate::feathers_library;
    pub use crate::{
        default_library, generate_system_prompt, merge_patch, OpenUiActionEvent, OpenUiActionPlan,
        OpenUiActionSpec, OpenUiActionStep, OpenUiChildSlot, OpenUiComponentSpec,
        OpenUiDiagnostics, OpenUiElement, OpenUiError, OpenUiErrorCode, OpenUiEvalResult,
        OpenUiFunctionSpec, OpenUiLibrary, OpenUiLibrarySpec, OpenUiParamSpec, OpenUiPlugin,
        OpenUiPromptOptions, OpenUiPropType, OpenUiRegistry, OpenUiRuntime, OpenUiSpawnedWidget,
        OpenUiSurface, OpenUiSystems, OpenUiToolCall, OpenUiToolSpec, OpenUiValue, OpenUiWidget,
        OpenUiWidgetContext, DEFAULT_LIBRARY,
    };
}

pub use ecs::{
    OpenUiActionEvent, OpenUiChildSlot, OpenUiDiagnostics, OpenUiInteraction,
    OpenUiInteractionQueue, OpenUiLibrary, OpenUiPlugin, OpenUiRegistry, OpenUiSpawnedWidget,
    OpenUiSurface, OpenUiSystems, OpenUiToolCall, OpenUiWidget, OpenUiWidgetContext,
    DEFAULT_LIBRARY,
};
pub use lang::{
    generate_system_prompt, merge_patch, validate_field, OpenUiActionPlan, OpenUiActionSpec,
    OpenUiActionStep, OpenUiComponentSpec, OpenUiElement, OpenUiError, OpenUiErrorCode,
    OpenUiErrorSource, OpenUiEvalResult, OpenUiFormField, OpenUiFunctionImpl, OpenUiFunctionSpec,
    OpenUiLibrarySpec, OpenUiMutationDef, OpenUiMutationState, OpenUiParamSpec,
    OpenUiPendingToolCall, OpenUiPromptOptions, OpenUiPropType, OpenUiQueryDef, OpenUiRuntime,
    OpenUiStreamParser, OpenUiToolSpec, OpenUiTriggeredAction, OpenUiValue,
};
pub use library::default_library;
#[cfg(feature = "bevy_feathers")]
pub use library::feathers_library;
