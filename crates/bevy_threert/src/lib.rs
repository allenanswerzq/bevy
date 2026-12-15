//! Full compute path tracing for Bevy powered by `threert-render`.
//!
//! Add [`ThreeRtPlugin`] alongside `DefaultPlugins`, attach [`ThreeRtCamera`] to a `Camera3d`,
//! and add [`ThreeRtMesh3d`] (plus `MeshMaterial3d<StandardMaterial>`) to entities you want
//! path traced. Standard Bevy lights (`DirectionalLight`, `PointLight`, `SpotLight`),
//! `StandardMaterial` textures, and Bevy UI overlays work out of the box.
//!
//! Hardware ray queries are used automatically when the adapter supports them, with a
//! software BVH fallback on devices without hardware ray tracing.

extern crate alloc;

pub mod components;
mod convert;
#[cfg(all(
    feature = "dlss",
    not(feature = "force_disable_dlss"),
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows")
))]
pub mod dlss;
mod render;
mod sync;

/// Commonly used `bevy_threert` types.
pub mod prelude {
    pub use crate::components::{
        ThreeRtAssetRoot, ThreeRtBloom, ThreeRtCamera, ThreeRtCastShadow, ThreeRtColorGrading,
        ThreeRtCustomData, ThreeRtDensityGrid, ThreeRtDof, ThreeRtDynamicGeometry,
        ThreeRtEnvironment, ThreeRtExposure, ThreeRtFog, ThreeRtGpuParticles, ThreeRtGridSource,
        ThreeRtInstanceGeometry, ThreeRtInstancedMesh, ThreeRtLensDirt, ThreeRtLensFlare,
        ThreeRtLocalExposure, ThreeRtMaterialFn, ThreeRtMesh3d, ThreeRtMotionBlur,
        ThreeRtOutputMode, ThreeRtParticleCollide, ThreeRtParticleData,
        ThreeRtParticleProgramSource, ThreeRtParticleSpawn, ThreeRtParticles, ThreeRtPickHit,
        ThreeRtPickRequest, ThreeRtPickRequests, ThreeRtPickResult, ThreeRtPickResults,
        ThreeRtPostProcess, ThreeRtPostShader, ThreeRtPower, ThreeRtPreset, ThreeRtProceduralMesh,
        ThreeRtQuality, ThreeRtReconstruction, ThreeRtRectLight, ThreeRtShaderSource,
        ThreeRtShaders, ThreeRtSky, ThreeRtSkyClouds, ThreeRtSkyGlow, ThreeRtStreamTextures,
        ThreeRtSun, ThreeRtSway, ThreeRtToneOperator, ThreeRtVolume, ThreeRtVolumeShape,
        ThreeRtVolumetricFog, ThreeRtVoxelPaletteEntry, ThreeRtVoxels, VoxelGrid,
    };
    #[cfg(all(
        feature = "dlss",
        not(feature = "force_disable_dlss"),
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    pub use crate::dlss::{
        ThreeRtDlssInitPlugin, ThreeRtDlssProjectId, ThreeRtDlssRrSupported, ThreeRtDlssSdk,
        ThreeRtDlssSupported,
    };
    pub use crate::ThreeRtPlugin;
}

use bevy_app::{App, First, Plugin, PostUpdate};
use bevy_core_pipeline::{
    schedule::{Core3d, Core3dSystems},
    tonemapping::{check_tonemapping_none, tonemapping},
};
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_render::{
    settings::{WgpuFeatures, WgpuLimits},
    ExtractSchedule, Render, RenderApp, RenderStartup, RenderSystems,
};
use render::{
    cleanup_threert_render_states, init_threert_blit_pipeline, threert_render, ThreeRtRenderStates,
};
use sync::{
    clear_threert_frame_buffers, configure_threert_cameras, extract_threert_cameras,
    extract_threert_world, ThreeRtPickInbox, ThreeRtWorldBridge,
};
use threert_render::gpu::Gpu;

pub use components::*;
#[cfg(all(
    feature = "dlss",
    not(feature = "force_disable_dlss"),
    target_arch = "x86_64",
    any(target_os = "linux", target_os = "windows")
))]
pub use dlss::*;

/// Bevy plugin integrating `ThreeRT`'s real-time compute path tracer on Bevy's shared GPU device.
#[derive(Default)]
pub struct ThreeRtPlugin;

impl ThreeRtPlugin {
    /// Returns the optional [`WgpuFeatures`] `ThreeRT` can take advantage of on an adapter.
    ///
    /// Hardware ray queries are included when supported by `adapter_features`; without them,
    /// `ThreeRT` falls back automatically to its software BVH.
    pub fn required_wgpu_features(adapter_features: WgpuFeatures) -> WgpuFeatures {
        Gpu::recommended_features(adapter_features)
    }

    /// Returns the recommended [`WgpuLimits`] derived from `adapter_limits` for `ThreeRT`.
    pub fn required_wgpu_limits(adapter_limits: &WgpuLimits) -> WgpuLimits {
        Gpu::recommended_limits(adapter_limits)
    }
}

impl Plugin for ThreeRtPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ThreeRtShaders>()
            .init_resource::<ThreeRtAssetRoot>()
            .init_resource::<ThreeRtStreamTextures>()
            .init_resource::<ThreeRtPickRequests>()
            .init_resource::<ThreeRtPickResults>()
            .init_resource::<ThreeRtPickInbox>()
            .add_systems(First, clear_threert_frame_buffers)
            .add_systems(
                PostUpdate,
                configure_threert_cameras.before(check_tonemapping_none),
            );
    }

    fn finish(&self, app: &mut App) {
        #[cfg(all(
            feature = "dlss",
            not(feature = "force_disable_dlss"),
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        dlss::finish_dlss(app);

        let pick_inbox = app.world().resource::<ThreeRtPickInbox>().clone();
        let Some(render_app) = app.get_sub_app_mut(RenderApp) else {
            return;
        };

        render_app
            .init_resource::<ThreeRtWorldBridge>()
            .init_resource::<ThreeRtRenderStates>()
            .insert_resource(pick_inbox)
            .add_systems(RenderStartup, init_threert_blit_pipeline)
            .add_systems(
                ExtractSchedule,
                (extract_threert_cameras, extract_threert_world),
            )
            .add_systems(
                Render,
                cleanup_threert_render_states.in_set(RenderSystems::Prepare),
            )
            .add_systems(
                Core3d,
                threert_render
                    .after(Core3dSystems::MainPass)
                    .before(tonemapping),
            );
    }
}
