//! Sandboxed `QuickJS` JavaScript and TypeScript runtime plugin for Bevy.
//!
//! Each [`JsModule`] entity runs in its own isolated [`JsRuntime`] on Bevy's
//! main thread with strict memory, stack, and wall-clock time limits
//! ([`JsRuntimeSettings`]). ES `import`s resolve through [`JsImportMap`],
//! rendering or domain crates attach native APIs via [`JsExtension`] and
//! [`JsAppExt::add_js_extension`], and [`JsWebPlugin`] provides minimal browser
//! globals (`EventTarget`, timers, `requestAnimationFrame`, `fetch`, `Image`,
//! and a pluggable `HTMLCanvasElement`).

extern crate alloc;

mod import_map;
mod module;
mod plugin;
mod runtime;
mod web;

/// Commonly used `bevy_js` types.
pub mod prelude {
    pub use crate::{
        JsAppExt, JsError, JsExtension, JsExtensionData, JsImportMap, JsModule, JsModuleError,
        JsPlugin, JsRuntime, JsRuntimeSettings, JsRuntimes, JsSystems, JsWebExtension, JsWebPlugin,
    };
}

pub use import_map::JsImportMap;
pub use module::JsModule;
pub use plugin::{JsAppExt, JsModuleError, JsPlugin, JsRuntimes, JsSystems};
pub use rquickjs;
pub use runtime::{JsError, JsExtension, JsExtensionData, JsResult, JsRuntime, JsRuntimeSettings};
pub use web::{JsPointerState, JsWebExtension, JsWebPlugin};
