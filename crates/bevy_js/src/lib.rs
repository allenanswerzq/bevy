#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Sandboxed `QuickJS` JavaScript, TypeScript, and JSX/TSX runtime plugin for Bevy.
//!
//! Each [`JsModule`] entity runs in its own isolated [`JsRuntime`] on Bevy's
//! main thread with strict memory, stack, and wall-clock time limits
//! ([`JsRuntimeSettings`]). ES `import`s resolve through [`JsImportMap`]
//! (with automatic `oxc` TypeScript and JSX/TSX transpilation),
//! rendering or domain crates attach native APIs via [`JsExtension`] and
//! [`JsAppExt::add_js_extension`], and [`JsWebPlugin`] provides minimal browser
//! globals (`EventTarget`, timers, `requestAnimationFrame`, `fetch`, `Image`,
//! and a pluggable `HTMLCanvasElement`).
//!
//! # Quick Start
//!
//! ```no_run
//! use bevy_app::{App, Startup};
//! use bevy_ecs::system::Commands;
//! use bevy_js::prelude::*;
//!
//! fn setup(mut commands: Commands) {
//!     commands.spawn(JsModule::name("hello.ts").from_source(
//!         r#"
//!         let elapsed = 0;
//!         export function update(dt: number) {
//!           elapsed += dt;
//!         }
//!         "#,
//!     ));
//! }
//!
//! let mut app = App::new();
//! app.add_plugins(JsPlugin::default())
//!     .add_systems(Startup, setup);
//! ```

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
