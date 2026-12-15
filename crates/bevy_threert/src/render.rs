//! Render-world `LiveCore` management and fullscreen GPU blit into Bevy's `ViewTarget`.

use alloc::{borrow::Cow, string::String};
use bevy_ecs::{
    entity::Entity,
    query::With,
    resource::Resource,
    system::{Commands, Query, Res, ResMut},
};
use bevy_math::Vec3;
use bevy_platform::{collections::HashMap, sync::Mutex};
use bevy_render::{
    camera::ExtractedCamera,
    renderer::{
        RenderAdapter, RenderContext, RenderDevice, RenderInstance, RenderQueue, ViewQuery,
    },
    view::{ExtractedView, ViewTarget},
};
use bytemuck::{Pod, Zeroable};
use std::path::PathBuf;
use threert_render::{
    desc,
    gpu::{Gpu, GpuOptions},
    live::{LiveCore, RenderingRequest},
    world,
};
use tracing::{error, info, warn};
use wgpu::util::DeviceExt;

use crate::{
    components::{
        ThreeRtDof, ThreeRtExposure, ThreeRtOutputMode, ThreeRtPickHit, ThreeRtPickResult,
        ThreeRtPostProcess, ThreeRtPreset, ThreeRtQuality, ThreeRtReconstruction,
    },
    convert::{
        camera_from_view, dof_to_desc, exposure_to_desc, post_process_to_overrides, preset_name,
        quality_to_threert, reconstruction_to_threert,
    },
    sync::{ExtractedThreeRtCamera, ThreeRtPickInbox, ThreeRtWorldBridge, CAMERA_OBJECT_ID},
};

const BLIT_SHADER_WGSL: &str = include_str!("blit.wgsl");
const BLIT_LINEAR_SHADER_WGSL: &str = include_str!("blit_linear.wgsl");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlitParams {
    width: u32,
    height: u32,
    decode_srgb: u32,
    _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct LinearBlitParams {
    width: u32,
    height: u32,
    use_auto_exposure: u32,
    encode_srgb: u32,
    manual_exposure: f32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

/// Cached raw `wgpu` blit pipelines keyed by target [`wgpu::TextureFormat`].
#[derive(Resource)]
pub(crate) struct ThreeRtBlitPipeline {
    shader: wgpu::ShaderModule,
    bind_group_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
    linear_shader: wgpu::ShaderModule,
    linear_bind_group_layout: wgpu::BindGroupLayout,
    linear_pipeline_layout: wgpu::PipelineLayout,
    linear_pipelines: HashMap<wgpu::TextureFormat, wgpu::RenderPipeline>,
}

impl ThreeRtBlitPipeline {
    fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bevy_threert_blit_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(BLIT_SHADER_WGSL)),
        });
        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bevy_threert_blit_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bevy_threert_blit_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });
        let linear_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bevy_threert_blit_linear_shader"),
            source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(BLIT_LINEAR_SHADER_WGSL)),
        });
        let linear_bind_group_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("bevy_threert_blit_linear_bgl"),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::FRAGMENT,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Storage { read_only: true },
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            });
        let linear_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("bevy_threert_blit_linear_layout"),
                bind_group_layouts: &[Some(&linear_bind_group_layout)],
                immediate_size: 0,
            });
        Self {
            shader,
            bind_group_layout,
            pipeline_layout,
            pipelines: HashMap::default(),
            linear_shader,
            linear_bind_group_layout,
            linear_pipeline_layout,
            linear_pipelines: HashMap::default(),
        }
    }

    fn pipeline_for(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.pipelines.entry(format).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bevy_threert_blit_pipeline"),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    fn linear_pipeline_for(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
    ) -> &wgpu::RenderPipeline {
        self.linear_pipelines.entry(format).or_insert_with(|| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bevy_threert_blit_linear_pipeline"),
                layout: Some(&self.linear_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.linear_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.linear_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

struct ThreeRtCameraState {
    live: LiveCore,
    blit_params: wgpu::Buffer,
    linear_blit_params: wgpu::Buffer,
    width: u32,
    height: u32,
    last_version: u64,
    last_stream_gen: u64,
    last_asset_root: PathBuf,
    last_quality: ThreeRtQuality,
    last_reconstruction: ThreeRtReconstruction,
    last_output_mode: ThreeRtOutputMode,
    last_preset: ThreeRtPreset,
    last_post: ThreeRtPostProcess,
    last_exposure: ThreeRtExposure,
    last_dof: Option<ThreeRtDof>,
}

/// Per-camera `ThreeRT` live renderer instances stored in the render world.
///
/// Each [`ThreeRtCameraState`] is wrapped in a [`Mutex`] because `LiveCore` is `Send`
/// but not `Sync` (it holds internal background-worker channels).
#[derive(Resource, Default)]
pub(crate) struct ThreeRtRenderStates {
    states: HashMap<Entity, Mutex<ThreeRtCameraState>>,
}

/// Initializes [`ThreeRtBlitPipeline`] during `RenderStartup`.
pub(crate) fn init_threert_blit_pipeline(mut commands: Commands, render_device: Res<RenderDevice>) {
    commands.insert_resource(ThreeRtBlitPipeline::new(render_device.wgpu_device()));
}

fn apply_camera_settings_to_world(
    world: &mut world::World,
    preset: &ThreeRtPreset,
    post: &ThreeRtPostProcess,
    exposure: ThreeRtExposure,
    dof: Option<ThreeRtDof>,
) {
    let cam_desc = desc::Camera {
        fov: 50.0,
        near: 0.1,
        far: 1000.0,
        exposure: exposure_to_desc(exposure),
        dof: dof.map(dof_to_desc),
    };
    if let Err(err) = world.set_camera_desc(CAMERA_OBJECT_ID, cam_desc) {
        warn!("bevy_threert: failed to update camera descriptor: {err}");
    }
    let target_preset = preset_name(preset);
    let target_overrides = post_process_to_overrides(post);
    if world.settings.preset != target_preset || world.settings.overrides != target_overrides {
        let mut settings = world.settings.clone();
        settings.preset = String::from(target_preset);
        settings.overrides = target_overrides;
        world.set_settings(settings);
    }
}

/// Synchronizes a camera view's preset, post-processing overrides, exposure, and depth-of-field
/// settings onto the shared [`ThreeRtWorldBridge::world`] without polluting `world.changes`
/// across multiple cameras.
fn sync_world_camera_settings(
    bridge: &mut ThreeRtWorldBridge,
    preset: &ThreeRtPreset,
    post: &ThreeRtPostProcess,
    exposure: ThreeRtExposure,
    dof: Option<ThreeRtDof>,
    preset_changed: bool,
    view_changed: bool,
) {
    let already_applied = bridge
        .applied_camera_settings
        .as_ref()
        .is_some_and(|(p, po, e, d)| p == preset && po == post && *e == exposure && *d == dof);
    if !already_applied {
        let saved_changes = core::mem::take(&mut bridge.world.changes);
        apply_camera_settings_to_world(&mut bridge.world, preset, post, exposure, dof);
        bridge.world.changes = saved_changes;
        bridge.applied_camera_settings = Some((preset.clone(), post.clone(), exposure, dof));
    }
    if preset_changed {
        bridge.world.changes.settings = true;
    }
    if view_changed {
        bridge.world.changes.view = true;
    }
}

fn set_occupancy_dirty(world: &world::World, dirty: Vec<(usize, usize)>) {
    if let Some(occ) = &world.voxel_occupancy {
        let mut guard = occ
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        guard.dirty = dirty;
    }
}

/// Drops `LiveCore` instances for cameras that were despawned, disabled, or had [`ThreeRtCamera`](crate::components::ThreeRtCamera) removed.
pub(crate) fn cleanup_threert_render_states(
    active_views: Query<(), With<ExtractedThreeRtCamera>>,
    mut render_states: ResMut<ThreeRtRenderStates>,
) {
    render_states
        .states
        .retain(|entity, _| active_views.contains(*entity));
}

/// Renders a [`ThreeRtCamera`](crate::components::ThreeRtCamera) view and blits its output
/// directly into Bevy's [`ViewTarget`] on the shared GPU device.
pub(crate) fn threert_render(
    view: ViewQuery<(
        Entity,
        &ExtractedThreeRtCamera,
        &ExtractedCamera,
        &ExtractedView,
        &ViewTarget,
    )>,
    mut bridge: ResMut<ThreeRtWorldBridge>,
    mut blit: ResMut<ThreeRtBlitPipeline>,
    mut render_states: ResMut<ThreeRtRenderStates>,
    render_instance: Res<RenderInstance>,
    render_adapter: Res<RenderAdapter>,
    render_device: Res<RenderDevice>,
    render_queue: Res<RenderQueue>,
    pick_inbox: Option<Res<ThreeRtPickInbox>>,
    #[cfg(all(
        feature = "dlss",
        not(feature = "force_disable_dlss"),
        target_arch = "x86_64",
        any(target_os = "linux", target_os = "windows")
    ))]
    dlss_sdk: Option<Res<crate::dlss::ThreeRtDlssSdk>>,
    mut ctx: RenderContext,
) {
    let (view_entity, cam, extracted_camera, extracted_view, view_target) = view.into_inner();

    let Some(viewport) = extracted_camera.physical_viewport_size else {
        return;
    };
    if viewport.x == 0 || viewport.y == 0 {
        return;
    }
    let (width, height) = (viewport.x, viewport.y);

    let wgpu_device = render_device.wgpu_device();
    let rt_camera = camera_from_view(
        &extracted_view.world_from_view,
        extracted_view.clip_from_view,
    );

    let asset_root_changed = render_states.states.get(&view_entity).is_some_and(|lock| {
        lock.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .last_asset_root
            != bridge.asset_root
    });
    if asset_root_changed {
        render_states.states.remove(&view_entity);
    }

    let newly_created = !render_states.states.contains_key(&view_entity);
    if newly_created {
        let gpu = match Gpu::from_device(
            (**render_instance).clone(),
            (**render_adapter).clone(),
            wgpu_device.clone(),
            (**render_queue).clone(),
            GpuOptions::default(),
        ) {
            Ok(gpu) => gpu,
            Err(err) => {
                error!("bevy_threert: failed to wrap Bevy wgpu device: {err:#}");
                return;
            }
        };
        #[cfg(all(
            feature = "dlss",
            not(feature = "force_disable_dlss"),
            target_arch = "x86_64",
            any(target_os = "linux", target_os = "windows")
        ))]
        let gpu = if let Some(dlss) = dlss_sdk.as_deref() {
            gpu.with_dlss_sdk(dlss.sdk.clone(), dlss.ray_reconstruction)
        } else {
            gpu
        };

        let hwrt = gpu.hwrt;
        let merged = gpu.merged;
        sync_world_camera_settings(
            &mut bridge,
            &cam.preset,
            &cam.post,
            cam.exposure,
            cam.dof,
            false,
            false,
        );

        let presets_dir = threert_render::default_presets_dir();
        let mut live = match LiveCore::new(
            gpu,
            &bridge.world,
            &bridge.asset_root,
            &presets_dir,
            width,
            height,
        ) {
            Ok(live) => live,
            Err(err) => {
                error!("bevy_threert: failed to create LiveCore: {err:#}");
                return;
            }
        };
        live.set_host_paced(true);
        live.set_skip_post(cam.output_mode == ThreeRtOutputMode::LinearHdr);
        live.bounces = cam.bounces.max(1);
        live.set_rays(cam.rays);
        live.set_rendering(RenderingRequest {
            quality: Some(quality_to_threert(cam.quality)),
            reconstruction: Some(reconstruction_to_threert(cam.reconstruction)),
            ..RenderingRequest::default()
        });
        live.set_time(bridge.elapsed_seconds);
        live.fixed_dt = Some(bridge.delta_seconds);
        live.set_camera(rt_camera);

        info!(
            "bevy_threert: initialized LiveCore ({width}x{height}, hwrt={hwrt}, merged={merged})"
        );

        let blit_params = wgpu_device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bevy_threert_blit_params"),
            contents: bytemuck::bytes_of(&BlitParams {
                width,
                height,
                decode_srgb: 0,
                _pad: 0,
            }),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let linear_blit_params =
            wgpu_device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bevy_threert_blit_linear_params"),
                contents: bytemuck::bytes_of(&LinearBlitParams {
                    width,
                    height,
                    use_auto_exposure: 0,
                    encode_srgb: 0,
                    manual_exposure: 1.0,
                    _pad0: 0,
                    _pad1: 0,
                    _pad2: 0,
                }),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            });

        render_states.states.insert(
            view_entity,
            Mutex::new(ThreeRtCameraState {
                live,
                blit_params,
                linear_blit_params,
                width,
                height,
                last_version: bridge.version,
                last_stream_gen: bridge.stream_gen,
                last_asset_root: bridge.asset_root.clone(),
                last_quality: cam.quality,
                last_reconstruction: cam.reconstruction,
                last_output_mode: cam.output_mode,
                last_preset: cam.preset.clone(),
                last_post: cam.post.clone(),
                last_exposure: cam.exposure,
                last_dof: cam.dof,
            }),
        );
    }

    let Some(state_lock) = render_states.states.get(&view_entity) else {
        return;
    };
    let mut state = state_lock
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);

    if state.width != width || state.height != height {
        if let Err(err) = state.live.resize(width, height) {
            error!("bevy_threert: failed to resize LiveCore to {width}x{height}: {err:#}");
            return;
        }
        state.width = width;
        state.height = height;
    }

    state.live.bounces = cam.bounces.max(1);
    if state.live.rays() != cam.rays {
        state.live.set_rays(cam.rays);
    }
    if state.last_quality != cam.quality || state.last_reconstruction != cam.reconstruction {
        state.live.set_rendering(RenderingRequest {
            quality: Some(quality_to_threert(cam.quality)),
            reconstruction: Some(reconstruction_to_threert(cam.reconstruction)),
            ..RenderingRequest::default()
        });
        state.last_quality = cam.quality;
        state.last_reconstruction = cam.reconstruction;
    }
    if state.last_output_mode != cam.output_mode {
        state
            .live
            .set_skip_post(cam.output_mode == ThreeRtOutputMode::LinearHdr);
        state.last_output_mode = cam.output_mode;
    }
    state.live.set_time(bridge.elapsed_seconds);
    state.live.fixed_dt = Some(bridge.delta_seconds);
    if cam.reset_history {
        state.live.reset_history();
    }

    // Apply incremental scene changes (or full rebuild if this camera missed intermediate frames).
    let mut force_rebuild = false;
    if newly_created {
        // LiveCore::new already loaded the current world, initial grid data, and full occupancy,
        // but does not drain per-frame grid sources or particle spawns.
        bridge.world.changes = world::Changes::default();
        bridge.world.grid_dirty.clear();
        bridge.world.grid_sources = bridge.frame_grid_sources.clone();
        bridge.world.particle_spawns = bridge.frame_particle_spawns.clone();
        set_occupancy_dirty(&bridge.world, Vec::new());
    } else if state.last_version == bridge.version {
        bridge.world.changes = world::Changes::default();
        bridge.world.grid_dirty.clear();
        bridge.world.grid_sources.clear();
        bridge.world.particle_spawns.clear();
        set_occupancy_dirty(&bridge.world, Vec::new());
    } else if state.last_version.wrapping_add(1) == bridge.version {
        bridge.world.changes = bridge.frame_changes.clone();
        bridge.world.grid_dirty = bridge.frame_grid_dirty.clone();
        bridge.world.grid_sources = bridge.frame_grid_sources.clone();
        bridge.world.particle_spawns = bridge.frame_particle_spawns.clone();
        set_occupancy_dirty(&bridge.world, bridge.frame_occupancy_dirty.clone());
    } else {
        force_rebuild = true;
        bridge.world.changes = world::Changes::default();
        bridge.world.grid_dirty.clear();
        bridge.world.grid_sources.clear();
        bridge.world.particle_spawns.clear();
        set_occupancy_dirty(&bridge.world, Vec::new());
    }

    let preset_changed = state.last_preset != cam.preset || state.last_post != cam.post;
    let view_changed = state.last_exposure != cam.exposure || state.last_dof != cam.dof;
    sync_world_camera_settings(
        &mut bridge,
        &cam.preset,
        &cam.post,
        cam.exposure,
        cam.dof,
        preset_changed && !force_rebuild,
        view_changed && !force_rebuild,
    );

    if force_rebuild {
        let _ = bridge.world.take_changes();
        if let Err(err) = state.live.rebuild(&bridge.world) {
            error!("bevy_threert: failed to rebuild scene: {err:#}");
            return;
        }
        if !bridge.frame_grid_sources.is_empty() || !bridge.frame_particle_spawns.is_empty() {
            bridge.world.changes = world::Changes::default();
            bridge.world.grid_dirty.clear();
            bridge.world.grid_sources = bridge.frame_grid_sources.clone();
            bridge.world.particle_spawns = bridge.frame_particle_spawns.clone();
            set_occupancy_dirty(&bridge.world, Vec::new());
            if let Err(err) = state.live.commit(&mut bridge.world) {
                error!("bevy_threert: failed to apply per-frame emitters after rebuild: {err:#}");
                return;
            }
        }
    } else if let Err(err) = state.live.commit(&mut bridge.world) {
        error!("bevy_threert: failed to commit scene edits: {err:#}");
        return;
    }

    // Upload live streaming textures in place after commit/rebuild so texture pages exist.
    if !newly_created && state.last_stream_gen != bridge.stream_gen {
        let writes = if state.last_stream_gen.wrapping_add(1) == bridge.stream_gen {
            &bridge.frame_stream_writes
        } else {
            &bridge.latest_streams
        };
        for (name, (sw, sh, rgba)) in writes {
            if let Err(err) = state.live.write_stream(name, *sw, *sh, rgba) {
                warn!("bevy_threert: failed to update stream texture {name:?}: {err:#}");
            }
        }
    }

    state.last_version = bridge.version;
    state.last_stream_gen = bridge.stream_gen;
    state.last_preset = cam.preset.clone();
    state.last_post = cam.post.clone();
    state.last_exposure = cam.exposure;
    state.last_dof = cam.dof;

    state.live.set_camera(rt_camera);
    if let Some(inbox) = pick_inbox.as_deref()
        && !bridge.pending_picks.is_empty()
    {
        let mut hits = Vec::new();
        for req in &bridge.pending_picks {
            if req.camera != cam.main_entity {
                continue;
            }
            let hit = state
                .live
                .pick(req.uv.x, req.uv.y)
                .map(|(name, pos, instance_index)| ThreeRtPickHit {
                    entity: bridge.object_entities.get(&name).copied(),
                    name,
                    position: Vec3::new(pos.x, pos.y, pos.z),
                    instance_index,
                });
            hits.push(ThreeRtPickResult {
                camera: req.camera,
                uv: req.uv,
                hit,
            });
        }
        if !hits.is_empty() {
            inbox
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .extend(hits);
        }
    }
    if cam.quality == ThreeRtQuality::Auto {
        state.live.govern_resolution(60);
    }

    let target_format = view_target.main_texture_format();
    let viewport_rect = extracted_camera.viewport.as_ref();
    let spp = cam.spp.clamp(1, 16);
    let ThreeRtCameraState {
        live,
        blit_params,
        linear_blit_params,
        ..
    } = &mut *state;

    let (pipeline, bind_group) = match cam.output_mode {
        ThreeRtOutputMode::Tonemapped => {
            let decode_srgb = u32::from(
                target_format.is_srgb()
                    || matches!(
                        target_format,
                        wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float
                    ),
            );
            let params = BlitParams {
                width,
                height,
                decode_srgb,
                _pad: 0,
            };
            render_queue.write_buffer(blit_params, 0, bytemuck::bytes_of(&params));

            let _ = blit.pipeline_for(wgpu_device, target_format);
            let pipeline = &blit.pipelines[&target_format];
            let bgl = &blit.bind_group_layout;

            let mut out_buffer: Option<wgpu::Buffer> = None;
            live.render(spp, |_encoder, out_buf| {
                out_buffer = Some(out_buf.clone());
            });
            let Some(out_buf) = out_buffer else {
                return;
            };
            let bind_group = wgpu_device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bevy_threert_blit_bg"),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: blit_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: out_buf.as_entire_binding(),
                    },
                ],
            });
            (pipeline, bind_group)
        }
        ThreeRtOutputMode::LinearHdr => {
            live.render(spp, |_encoder, _out_buf| {});
            let encode_srgb = u32::from(
                !target_format.is_srgb()
                    && !matches!(
                        target_format,
                        wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float
                    ),
            );
            let params = LinearBlitParams {
                width,
                height,
                use_auto_exposure: u32::from(live.auto_exposure_enabled()),
                encode_srgb,
                manual_exposure: live.manual_exposure(),
                _pad0: 0,
                _pad1: 0,
                _pad2: 0,
            };
            render_queue.write_buffer(linear_blit_params, 0, bytemuck::bytes_of(&params));

            let _ = blit.linear_pipeline_for(wgpu_device, target_format);
            let pipeline = &blit.linear_pipelines[&target_format];
            let bgl = &blit.linear_bind_group_layout;
            let bind_group = wgpu_device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bevy_threert_blit_linear_bg"),
                layout: bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: linear_blit_params.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: live.linear_buffer().binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: live.exposure_state_buffer().binding(),
                    },
                ],
            });
            (pipeline, bind_group)
        }
    };

    // Record the blit into Bevy's RenderContext so it runs strictly after MainPass
    // and before tonemapping, upscaling, and UI compositing.
    let mut pass = ctx
        .command_encoder()
        .begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bevy_threert_blit"),
            color_attachments: &[Some(view_target.get_unsampled_color_attachment())],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    if let Some(vp) = viewport_rect {
        pass.set_viewport(
            vp.physical_position.x as f32,
            vp.physical_position.y as f32,
            vp.physical_size.x as f32,
            vp.physical_size.y as f32,
            0.0,
            1.0,
        );
    }
    pass.set_pipeline(pipeline);
    pass.set_bind_group(0, &bind_group, &[]);
    pass.draw(0..3, 0..1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sync_world_camera_settings_preserves_dirty_flags_across_cameras() {
        let mut bridge = ThreeRtWorldBridge::default();
        let exp_a = ThreeRtExposure::Manual { ev100: 2.0 };
        let exp_b = ThreeRtExposure::Manual { ev100: 10.0 };
        let post_default = ThreeRtPostProcess::default();
        let post_custom = ThreeRtPostProcess {
            vignette: Some(0.35),
            ..ThreeRtPostProcess::default()
        };

        // Camera A initializes world to Cinematic.
        sync_world_camera_settings(
            &mut bridge,
            &ThreeRtPreset::Cinematic,
            &post_default,
            exp_a,
            None,
            false,
            false,
        );
        assert_eq!(bridge.world.settings.preset, "cinematic");
        assert!(bridge.world.settings.overrides.is_none());
        assert!(!bridge.world.changes.settings);
        assert!(!bridge.world.changes.view);

        // Camera B renders with Preview while preserving an unrelated pending scene edit.
        bridge.world.changes.environment = true;
        sync_world_camera_settings(
            &mut bridge,
            &ThreeRtPreset::Preview,
            &post_custom,
            exp_b,
            None,
            false,
            false,
        );
        assert_eq!(bridge.world.settings.preset, "preview");
        assert!(bridge.world.settings.overrides.is_some());
        assert!(bridge.world.changes.environment);
        assert!(!bridge.world.changes.settings);
        assert!(!bridge.world.changes.view);

        // Camera A now switches to Preview (which Camera B already left in bridge.world);
        // changes.settings and changes.view must still be flagged for Camera A's commit.
        bridge.world.changes = world::Changes::default();
        sync_world_camera_settings(
            &mut bridge,
            &ThreeRtPreset::Preview,
            &post_custom,
            exp_b,
            None,
            true,
            true,
        );
        assert_eq!(bridge.world.settings.preset, "preview");
        assert!(bridge.world.settings.overrides.is_some());
        assert!(bridge.world.changes.settings);
        assert!(bridge.world.changes.view);
    }
}
