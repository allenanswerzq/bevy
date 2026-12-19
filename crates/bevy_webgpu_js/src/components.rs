//! Public ECS components for rendering JS/TS WebGPU scenes into Bevy [`Image`]
//! handles ([`WebGpuSurface`]) or fullscreen `Camera3d` targets ([`WebGpuCamera`]).

use std::path::PathBuf;

use bevy_asset::Handle;
use bevy_camera::Camera3d;
use bevy_ecs::component::Component;
use bevy_image::Image;
use bevy_js::JsModule;
use bevy_render::view::Msaa;

/// Attach to any entity to run a JS/TS WebGPU module and render its output
/// directly into a Bevy [`Image`] ([`WebGpuSurfaceImage`]).
///
/// The resulting [`WebGpuSurfaceImage`] handle drops straight into
/// `bevy_ui::ImageNode`, `bevy_sprite::Sprite`, or `StandardMaterial` with zero
/// CPU readback.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct WebGpuSurface {
    /// Entry JS/TS ES module executed on Bevy's shared GPU device.
    pub module: JsModule,
    /// Target surface width in pixels.
    pub width: u32,
    /// Target surface height in pixels.
    pub height: u32,
    /// Optional sandboxed read-only directory granted to `fetch()` calls.
    pub assets_dir: Option<PathBuf>,
    /// Pause rendering when `false` while keeping the GPU runtime alive.
    pub enabled: bool,
}

impl WebGpuSurface {
    /// Creates a [`WebGpuSurface`] for `module` at `(width, height)` pixels.
    #[must_use]
    pub fn new(module: JsModule, width: u32, height: u32) -> Self {
        Self {
            module,
            width: width.max(1),
            height: height.max(1),
            assets_dir: None,
            enabled: true,
        }
    }

    /// Grants sandboxed read-only `fetch()` access to `dir` for this surface.
    #[must_use]
    pub fn with_assets_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.assets_dir = Some(dir.into());
        self
    }
}

/// Handle to the GPU-backed Bevy [`Image`] maintained automatically by
/// [`crate::WebGpuJsPlugin`] for a [`WebGpuSurface`] entity.
#[derive(Component, Clone, Debug)]
pub struct WebGpuSurfaceImage(pub Handle<Image>);

/// Attach to a [`Camera3d`] entity to run a JS/TS WebGPU module fullscreen,
/// forwarding Bevy pointer/wheel/keyboard input and blitting directly into the
/// camera's `ViewTarget`.
///
/// [`crate::WebGpuJsPlugin`] automatically disables Bevy tonemapping, dithering,
/// and MSAA on `WebGpuCamera` entities so display-referred WebGPU output is not
/// double-tonemapped while Bevy UI overlays composite normally on top.
#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(Camera3d, Msaa::Off)]
pub struct WebGpuCamera {
    /// Entry JS/TS ES module executed on Bevy's shared GPU device.
    pub module: JsModule,
    /// Optional sandboxed read-only directory granted to `fetch()` calls.
    pub assets_dir: Option<PathBuf>,
    /// Pause rendering when `false` while keeping the GPU runtime alive.
    pub enabled: bool,
}

impl WebGpuCamera {
    /// Creates a fullscreen [`WebGpuCamera`] running `module`.
    #[must_use]
    pub fn new(module: JsModule) -> Self {
        Self {
            module,
            assets_dir: None,
            enabled: true,
        }
    }

    /// Grants sandboxed read-only `fetch()` access to `dir` for this camera.
    #[must_use]
    pub fn with_assets_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.assets_dir = Some(dir.into());
        self
    }
}
