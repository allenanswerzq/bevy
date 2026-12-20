#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Native WebGPU (`navigator.gpu`) plugin for Bevy over its shared `wgpu`
//! device and queue.
//!
//! Key capabilities:
//!
//! - **Packed binary command stream**: `GPUCommandEncoder` and pass encoders
//!   append 32-bit opcodes to a `Uint32Array` in JavaScript and cross into Rust
//!   once at `encoder.finish()`.
//! - **Generational resource slab**: JavaScript WebGPU handles map to dense
//!   generational IDs on the Rust side.
//! - **Batched uniform staging**: `queue.writeBuffer` calls accumulate into a
//!   single staging upload flushed ahead of `queue.submit`.
//! - **Two Bevy ECS targets**:
//!   - [`WebGpuSurface`] maintains a GPU-backed [`WebGpuSurfaceImage`]
//!     (`Handle<Image>`) usable in `ImageNode`, `Sprite`, or `StandardMaterial`
//!     with zero CPU readback.
//!   - [`WebGpuCamera`] renders fullscreen into a [`bevy_camera::Camera3d`]
//!     `ViewTarget` with pointer, wheel, and keyboard input forwarding.
//!
//! # Quick Start
//!
//! ```no_run
//! use bevy_app::{App, Startup};
//! use bevy_ecs::system::Commands;
//! use bevy_js::JsModule;
//! use bevy_webgpu_js::prelude::*;
//!
//! fn setup(mut commands: Commands) {
//!     commands.spawn(WebGpuCamera::new(
//!         JsModule::name("shader.ts").from_source("export {};"),
//!     ));
//! }
//!
//! let mut app = App::new();
//! app.add_plugins(WebGpuJsPlugin::default())
//!     .add_systems(Startup, setup);
//! ```

extern crate alloc;

mod canvas;
mod commands;
mod components;
mod descriptors;
mod extension;
mod formats;
mod plugin;
mod slab;

/// Commonly used `bevy_webgpu_js` types.
pub mod prelude {
    pub use crate::{
        WebGpuBlitter, WebGpuCamera, WebGpuJsExtension, WebGpuJsPlugin, WebGpuSurface,
        WebGpuSurfaceImage,
    };
}

pub use canvas::WebGpuBlitter;
pub use components::{WebGpuCamera, WebGpuSurface, WebGpuSurfaceImage};
pub use extension::WebGpuJsExtension;
pub use plugin::WebGpuJsPlugin;
