//! Run unmodified vanilla `three.js` (r187 `WebGPURenderer` + `TSL`) natively inside Bevy
//! on Bevy's shared `wgpu` device and queue.
//!
//! Modeled on ThreeRT's `webgpu` renderer: `navigator.gpu` is implemented over `wgpu 30`
//! using a generational resource slab, a typed-array binary command stream, and batched
//! `queue.writeBuffer` staging uploads.
//!
//! Add [`ThreeJsPlugin`] alongside `DefaultPlugins`, configure [`ThreeJsModules`] with your
//! `three.js/build` directory, and attach [`ThreeJsCamera`] to a `Camera3d` entity.

extern crate alloc;

mod canvas;
mod cmd;
pub mod components;
mod desc;
mod fmt;
mod js_c2d;
mod js_gpu;
#[cfg(feature = "threert")]
mod js_path;
mod render;
mod res;
pub mod runtime;

/// Commonly used `bevy_threejs` types.
pub mod prelude {
    pub use crate::components::{ThreeJsCamera, ThreeJsModules};
    pub use crate::runtime::{ModuleRegistry, ThreeJsRuntime};
    pub use crate::ThreeJsPlugin;
}

use bevy_app::{App, Plugin};
use bevy_core_pipeline::{
    schedule::{Core3d, Core3dSystems},
    tonemapping::tonemapping,
};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_render::{ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems};

use render::{
    ExtractedThreeJsInput, ThreeJsRenderStates, cleanup_threejs_render_states, extract_threejs_cameras,
    init_threejs_blit_pipeline, threejs_render,
};

pub use components::{ThreeJsCamera, ThreeJsModules};
pub use runtime::{ModuleRegistry, ThreeJsRuntime};

/// Bevy plugin integrating vanilla `three.js r187` `WebGPURenderer` + `TSL` on Bevy's shared GPU.
#[derive(Default)]
pub struct ThreeJsPlugin;

impl Plugin for ThreeJsPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ThreeJsModules>();
    }

    fn finish(&self, app: &mut App) {
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };

        render_app.world_mut().init_non_send::<ThreeJsRenderStates>();
        render_app
            .init_resource::<ExtractedThreeJsInput>()
            .add_systems(RenderStartup, init_threejs_blit_pipeline)
            .add_systems(ExtractSchedule, extract_threejs_cameras)
            .add_systems(
                Render,
                cleanup_threejs_render_states.in_set(RenderSystems::Prepare),
            )
            .add_systems(
                Core3d,
                threejs_render
                    .after(Core3dSystems::MainPass)
                    .before(tonemapping),
            );
    }
}
