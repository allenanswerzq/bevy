//! Shared NVIDIA DLSS Super Resolution and Ray Reconstruction setup for `bevy_threert`.
//!
//! Requires an NVIDIA RTX GPU on Windows or Linux with the Vulkan backend and the
//! `dlss` Cargo feature (without `force_disable_dlss`).
//!
//! # Usage
//! 1. Insert [`ThreeRtDlssProjectId`] into the `App` before `DefaultPlugins`.
//! 2. Add [`ThreeRtDlssInitPlugin`] before `RenderPlugin` (`DefaultPlugins`).
//! 3. Add [`ThreeRtPlugin`](crate::ThreeRtPlugin) after `DefaultPlugins`.
//! 4. Check `Option<Res<ThreeRtDlssSupported>>` or `Option<Res<ThreeRtDlssRrSupported>>`
//!    and set [`ThreeRtCamera::reconstruction`](crate::ThreeRtCamera::reconstruction) to
//!    [`ThreeRtReconstruction::Dlss`](crate::ThreeRtReconstruction::Dlss),
//!    [`ThreeRtReconstruction::DlssRr`](crate::ThreeRtReconstruction::DlssRr), or
//!    [`ThreeRtReconstruction::Auto`](crate::ThreeRtReconstruction::Auto).
//!
//! Applications that initialize `dlss_wgpu::DlssSdk` through another plugin can also
//! insert [`ThreeRtDlssSdk`] directly into `RenderApp` instead of using
//! [`ThreeRtDlssInitPlugin`].

use bevy_app::{App, Plugin};
use bevy_ecs::resource::Resource;
use bevy_render::{
    renderer::{
        raw_vulkan_init::{AdditionalVulkanFeatures, RawVulkanInitSettings},
        RenderDevice,
    },
    RenderApp,
};
use dlss_wgpu::FeatureSupport;
use threert_render::gpu::DlssSdk;
use tracing::info;
use uuid::Uuid;

/// Application-specific NVIDIA NGX project ID used to initialize DLSS for `bevy_threert`.
#[derive(Resource, Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreeRtDlssProjectId(pub Uuid);

/// Present in the main world when NVIDIA DLSS Super Resolution is supported on this device.
#[derive(Resource, Clone, Copy, Debug)]
pub struct ThreeRtDlssSupported;

/// Present in the main world when NVIDIA DLSS Ray Reconstruction is supported on this device.
#[derive(Resource, Clone, Copy, Debug)]
pub struct ThreeRtDlssRrSupported;

/// Shared NVIDIA `dlss_wgpu::DlssSdk` handle stored in `RenderApp` and attached to every
/// `ThreeRT` camera `Gpu` created on Bevy's shared Vulkan device.
#[derive(Resource, Clone)]
pub struct ThreeRtDlssSdk {
    /// Shared `dlss_wgpu::DlssSdk` instance bound to Bevy's `RenderDevice`.
    pub sdk: DlssSdk,
    /// Whether NGX reported DLSS Ray Reconstruction support on this device.
    pub ray_reconstruction: bool,
}

/// Registers NVIDIA NGX Vulkan instance and device extensions on Bevy's
/// [`RawVulkanInitSettings`].
///
/// Must be added before [`RenderPlugin`](bevy_render::RenderPlugin) (for example before
/// `DefaultPlugins`), after inserting [`ThreeRtDlssProjectId`].
#[derive(Default)]
pub struct ThreeRtDlssInitPlugin;

impl Plugin for ThreeRtDlssInitPlugin {
    #[expect(
        unsafe_code,
        reason = "registering NGX Vulkan extensions through RawVulkanInitSettings requires unsafe callbacks"
    )]
    fn build(&self, app: &mut App) {
        let project_id = app
            .world()
            .get_resource::<ThreeRtDlssProjectId>()
            .expect(
                "The `dlss` feature is enabled and ThreeRtDlssInitPlugin was added, \
                 but ThreeRtDlssProjectId was not inserted before ThreeRtDlssInitPlugin.",
            )
            .0;
        let mut raw_vulkan_settings = app
            .world_mut()
            .get_resource_or_init::<RawVulkanInitSettings>();

        // SAFETY: NGX only appends required instance extensions when supported and never removes existing ones.
        unsafe {
            raw_vulkan_settings.add_create_instance_callback(
                move |args, additional_vulkan_features| {
                    let mut support = FeatureSupport::default();
                    if dlss_wgpu::register_instance_extensions(project_id, args, &mut support)
                        .is_ok()
                    {
                        if support.super_resolution_supported {
                            additional_vulkan_features.insert::<ThreeRtDlssSupported>();
                        }
                        if support.ray_reconstruction_supported {
                            additional_vulkan_features.insert::<ThreeRtDlssRrSupported>();
                        }
                    }
                },
            );
        }

        // SAFETY: NGX only appends required device extensions when supported and never removes existing ones.
        unsafe {
            raw_vulkan_settings.add_create_device_callback(
                move |args, adapter, additional_vulkan_features| {
                    let mut support = FeatureSupport::default();
                    if dlss_wgpu::register_device_extensions(
                        project_id,
                        args,
                        adapter,
                        &mut support,
                    )
                    .is_ok()
                    {
                        if support.super_resolution_supported {
                            additional_vulkan_features.insert::<ThreeRtDlssSupported>();
                        } else {
                            additional_vulkan_features.remove::<ThreeRtDlssSupported>();
                        }
                        if support.ray_reconstruction_supported {
                            additional_vulkan_features.insert::<ThreeRtDlssRrSupported>();
                        } else {
                            additional_vulkan_features.remove::<ThreeRtDlssRrSupported>();
                        }
                    } else {
                        additional_vulkan_features.remove::<ThreeRtDlssSupported>();
                        additional_vulkan_features.remove::<ThreeRtDlssRrSupported>();
                    }
                },
            );
        }
    }
}

/// Finalizes [`ThreeRtDlssSdk`] in `RenderApp` and publishes support markers in the main world.
pub(crate) fn finish_dlss(app: &mut App) {
    if let Some(existing) = app
        .get_sub_app(RenderApp)
        .and_then(|render_app| render_app.world().get_resource::<ThreeRtDlssSdk>())
    {
        let rr = existing.ray_reconstruction;
        app.insert_resource(ThreeRtDlssSupported);
        if rr {
            app.insert_resource(ThreeRtDlssRrSupported);
        }
        return;
    }

    let Some(project_id) = app.world().get_resource::<ThreeRtDlssProjectId>().copied() else {
        return;
    };
    let Some(render_app) = app.get_sub_app(RenderApp) else {
        return;
    };
    let Some(features) = render_app
        .world()
        .get_resource::<AdditionalVulkanFeatures>()
    else {
        return;
    };
    if !features.has::<ThreeRtDlssSupported>() {
        return;
    }
    let ray_reconstruction = features.has::<ThreeRtDlssRrSupported>();
    let wgpu_device = render_app
        .world()
        .resource::<RenderDevice>()
        .wgpu_device()
        .clone();

    let sdk = match dlss_wgpu::DlssSdk::new(project_id.0, wgpu_device) {
        Ok(sdk) => sdk,
        Err(err) => {
            info!("bevy_threert: DLSS unavailable on this device: {err}");
            return;
        }
    };

    app.insert_resource(ThreeRtDlssSupported);
    if ray_reconstruction {
        app.insert_resource(ThreeRtDlssRrSupported);
    }
    app.sub_app_mut(RenderApp).insert_resource(ThreeRtDlssSdk {
        sdk,
        ray_reconstruction,
    });
}
