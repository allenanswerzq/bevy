//! Native WebGPU (`navigator.gpu`) for Bevy over its shared `wgpu 30` device
//! and queue.
//!
//! - **Packed binary command stream** (`commands.rs`): `GPUCommandEncoder` and
//!   pass encoders append 32-bit opcodes to a `Uint32Array` in JS and cross
//!   into Rust once at `encoder.finish()`.
//! - **Generational resource slab** (`slab.rs`): JS WebGPU objects hold integer
//!   handles into a Rust slab.
//! - **Batched uniform staging** (`extension.rs`): `queue.writeBuffer` calls
//!   accumulate into one staging upload flushed ahead of `queue.submit`.
//! - **Two Bevy ECS targets** (`components.rs`, `plugin.rs`):
//!   - [`WebGpuSurface`] -> [`WebGpuSurfaceImage`] (`Handle<Image>`) for
//!     `bevy_ui::ImageNode`, `Sprite`, or `StandardMaterial` with zero CPU readback.
//!   - [`WebGpuCamera`] -> fullscreen `Camera3d` `ViewTarget` with Bevy
//!     pointer/wheel/keyboard input forwarding.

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
