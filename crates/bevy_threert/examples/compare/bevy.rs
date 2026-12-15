//! Idiomatic Bevy ECS scene builder and headless `ThreeRtPlugin` renderer.

use alloc::sync::Arc;
use std::f32::consts::PI;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use bevy_app::{App, First, Last, SubApps, TaskPoolPlugin, Update};
use bevy_asset::{AssetPlugin, Assets, Handle, RenderAssetUsages};
use bevy_camera::{
    visibility::Visibility, Camera3d, CameraPlugin, Hdr, PerspectiveProjection, Projection,
    RenderTarget,
};
use bevy_color::LinearRgba;
use bevy_core_pipeline::{
    tonemapping::{DebandDither, Tonemapping},
    CorePipelinePlugin,
};
use bevy_diagnostic::FrameCountPlugin;
use bevy_ecs::{entity::Entity, name::Name, observer::On, resource::Resource, world::World};
use bevy_image::{Image, ImageAddressMode, ImagePlugin, ImageSampler, ImageSamplerDescriptor};
use bevy_light::{DirectionalLight, LightPlugin, PointLight, SpotLight};
use bevy_material::AlphaMode;
use bevy_math::Vec3;
use bevy_mesh::{
    morph::{MorphAttributes, MorphWeights},
    skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    Indices, Mesh, MeshBuilder, MeshPlugin, Meshable, PrimitiveTopology, VertexAttributeValues,
};
use bevy_pbr::{MeshMaterial3d, PbrPlugin, StandardMaterial};
use bevy_render::{
    error_handler::{RenderErrorHandler, RenderErrorPolicy},
    renderer::RenderDevice,
    view::screenshot::{Screenshot, ScreenshotCaptured},
    RenderPlugin,
};
use bevy_shape::{Cuboid, Plane3d, Rectangle, Sphere};
use bevy_threert::prelude::*;
use bevy_time::{Time, TimePlugin, Virtual};
use bevy_transform::{components::Transform, TransformPlugin};
use bevy_window::{ExitCondition, WindowPlugin};
use wgpu::{Extent3d, PollType, TextureDimension, TextureFormat};

use crate::report::RenderConfig;
use crate::scene::{
    build_skinned_pillar_data, build_wave_grid_data, Alpha, Bloom, Camera as SceneCamera,
    ColorGrading, Dof, Edit, Fog, GridSource, LensFlare, Light, Material, OutputMode,
    ParticleCollide, ParticleSpawn, PickHitOutcome, PickOutcome, PixelFormat, PostProcess, Preset,
    Scene, Shape, Sky, SkyClouds, SkyGlow, Sway, Texture, ToneOperator, VolumeShape,
};

#[derive(Resource)]
struct SceneHandles {
    objects: Vec<Entity>,
    instanced: Vec<Entity>,
    skinned_morphs: Vec<(Entity, Vec<Entity>)>,
    lights: Vec<Entity>,
    volumes: Vec<Entity>,
    voxels: Vec<Entity>,
    particles: Vec<Entity>,
    gpu_particles: Vec<Entity>,
    cameras: Vec<Entity>,
    images: Vec<Handle<Image>>,
    image_formats: Vec<PixelFormat>,
    meshes: Vec<Handle<Mesh>>,
    materials: Vec<Handle<StandardMaterial>>,
}

#[derive(Resource, Default)]
struct PendingCompareFrame {
    edits: Vec<Edit>,
    picks: Vec<ThreeRtPickRequest>,
}

fn apply_pending_compare_work(world: &mut World) {
    let (edits, picks) = {
        let mut pending = world.resource_mut::<PendingCompareFrame>();
        (
            core::mem::take(&mut pending.edits),
            core::mem::take(&mut pending.picks),
        )
    };
    if !edits.is_empty() {
        let handles = world
            .remove_resource::<SceneHandles>()
            .expect("SceneHandles");
        apply_edits(world, &handles, &edits);
        world.insert_resource(handles);
    }
    if !picks.is_empty() {
        world.resource_mut::<ThreeRtPickRequests>().0.extend(picks);
    }
}

/// Renders every camera view of `scene` through a single headless Bevy `App` with
/// `ThreeRtPlugin` into exact-size `RenderTarget::Image`s and captures the final frame via
/// `Screenshot::image`.
pub fn render(scene: &Scene, config: RenderConfig, out_pngs: &[&Path]) -> Result<Vec<PickOutcome>> {
    #[derive(Resource, Default)]
    struct CapturedRenderError(Option<String>);

    let views = scene.camera_views();
    if out_pngs.len() != views.len() {
        return Err(anyhow!(
            "expected {} output PNG path(s) for '{}', got {}",
            views.len(),
            scene.name,
            out_pngs.len()
        ));
    }

    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        FrameCountPlugin,
        TimePlugin,
        TransformPlugin,
        WindowPlugin {
            primary_window: None,
            exit_condition: ExitCondition::DontExit,
            ..Default::default()
        },
        AssetPlugin::default(),
        RenderPlugin {
            synchronous_pipeline_compilation: true,
            ..Default::default()
        },
        ImagePlugin::default(),
        MeshPlugin,
        CameraPlugin,
        LightPlugin,
        CorePipelinePlugin,
        PbrPlugin::default(),
        ThreeRtPlugin,
    ));
    app.init_resource::<CapturedRenderError>();
    app.init_resource::<PendingCompareFrame>();
    app.add_systems(Update, apply_pending_compare_work);
    app.insert_resource(RenderErrorHandler(|error, main_world, _| {
        let msg = format!("{:?}: {}", error.ty, error.description);
        main_world.resource_mut::<CapturedRenderError>().0 = Some(msg);
        RenderErrorPolicy::StopRendering
    }));

    app.finish();
    app.cleanup();

    // Keep shader time pinned at 0.0 to match native `LiveCore::set_time(0.0)`.
    app.world_mut().resource_mut::<Time<Virtual>>().pause();

    let target_handles: Vec<Handle<Image>> = {
        let mut images = app.world_mut().resource_mut::<Assets<Image>>();
        views
            .iter()
            .map(|_| {
                images.add(Image::new_target_texture(
                    config.width,
                    config.height,
                    TextureFormat::Rgba8UnormSrgb,
                    None,
                ))
            })
            .collect()
    };

    let handles = spawn_scene(app.world_mut(), scene, config, &views, &target_handles);
    let primary_camera = handles.cameras[0];
    app.world_mut().insert_resource(handles);
    let mut sub_apps = std::mem::take(app.sub_apps_mut());
    let captured: Vec<Arc<Mutex<Option<Image>>>> =
        views.iter().map(|_| Arc::new(Mutex::new(None))).collect();
    let frame_dt = (scene.frame_dt > 0.0).then(|| Duration::from_secs_f32(scene.frame_dt));

    for frame_idx in 0..config.frames {
        if frame_idx > 0
            && let Some(dt) = frame_dt
        {
            sub_apps
                .main
                .world_mut()
                .resource_mut::<Time<Virtual>>()
                .advance_by(dt);
        }
        for step in &scene.edit_frames {
            if step.after_frame == frame_idx {
                sub_apps
                    .main
                    .world_mut()
                    .resource_mut::<PendingCompareFrame>()
                    .edits
                    .extend(step.edits.iter().cloned());
            }
        }
        if frame_idx + 1 == config.frames {
            for (target_handle, slot_arc) in target_handles.iter().zip(&captured) {
                let slot = Arc::clone(slot_arc);
                sub_apps
                    .main
                    .world_mut()
                    .spawn(Screenshot::image(target_handle.clone()))
                    .observe(move |event: On<ScreenshotCaptured>| {
                        *slot.lock().unwrap() = Some(event.image.clone());
                    });
            }
            if !scene.pick_checks.is_empty() {
                let mut pending = sub_apps
                    .main
                    .world_mut()
                    .resource_mut::<PendingCompareFrame>();
                for check in &scene.pick_checks {
                    pending.picks.push(ThreeRtPickRequest {
                        camera: primary_camera,
                        uv: check.uv,
                    });
                }
            }
        }
        sub_apps.update();
        wait_for_gpu(&sub_apps)?;
        if let Some(err) = sub_apps
            .main
            .world()
            .resource::<CapturedRenderError>()
            .0
            .as_ref()
        {
            return Err(anyhow!("Bevy RenderError on frame {frame_idx}: {err}"));
        }
    }

    // Drain the async screenshot readback without running `RenderApp` again so the captured
    // frame index matches native `LiveCore` 1:1. Tick `Last` so single-threaded task pools
    // advance `AsyncComputeTaskPool`, then poll the GPU and run `Update` to fire observers.
    for _ in 0..400 {
        sub_apps.main.world_mut().run_schedule(Last);
        wait_for_gpu(&sub_apps)?;
        sub_apps.main.world_mut().run_schedule(Update);
        if captured.iter().all(|slot| slot.lock().unwrap().is_some()) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }

    for (slot_arc, out_png) in captured.iter().zip(out_pngs) {
        let img = slot_arc
            .lock()
            .unwrap()
            .take()
            .ok_or_else(|| anyhow!("timed out waiting for Bevy Screenshot::image readback"))?;
        let dyn_img = img
            .try_into_dynamic()
            .map_err(|e| anyhow!("failed to decode Bevy screenshot image: {e:?}"))?;
        let rgb = dyn_img.to_rgb8();
        if rgb.width() != config.width || rgb.height() != config.height {
            return Err(anyhow!(
                "Bevy screenshot dimensions {}x{} != expected {}x{}",
                rgb.width(),
                rgb.height(),
                config.width,
                config.height
            ));
        }
        rgb.save(out_png)
            .with_context(|| format!("failed to write {}", out_png.display()))?;
    }

    let mut pick_outcomes = Vec::new();
    if !scene.pick_checks.is_empty() {
        // Run `First` once so `clear_threert_frame_buffers` publishes `ThreeRtPickInbox`
        // into `ThreeRtPickResults` without invoking `RenderApp` again.
        sub_apps.main.world_mut().run_schedule(First);
        let results = sub_apps.main.world().resource::<ThreeRtPickResults>();
        for res in &results.0 {
            pick_outcomes.push(PickOutcome {
                uv: res.uv,
                hit: res.hit.as_ref().map(|h| PickHitOutcome {
                    name: h.name.clone(),
                    position: h.position,
                    instance_index: h.instance_index,
                    resolved_entity: h.entity.is_some(),
                }),
            });
        }
    }
    Ok(pick_outcomes)
}

fn wait_for_gpu(sub_apps: &SubApps) -> Result<()> {
    sub_apps
        .main
        .world()
        .resource::<RenderDevice>()
        .wgpu_device()
        .poll(PollType::Wait {
            submission_index: None,
            timeout: None,
        })
        .map(|_| ())
        .map_err(|e| anyhow!("wgpu device poll failed: {e:?}"))
}

fn spawn_scene(
    world: &mut World,
    scene: &Scene,
    config: RenderConfig,
    views: &[(String, &SceneCamera)],
    targets: &[Handle<Image>],
) -> SceneHandles {
    {
        let mut shaders = world.resource_mut::<ThreeRtShaders>();
        for shader in &scene.shaders {
            shaders.insert_material_fn(
                shader.name,
                ThreeRtShaderSource::new(shader.code).with_helpers(shader.helpers),
            );
        }
        for shader in &scene.volume_fns {
            shaders.insert_volume_fn(
                shader.name,
                ThreeRtShaderSource::new(shader.code).with_helpers(shader.helpers),
            );
        }
        for shader in &scene.grid_programs {
            shaders.insert_grid_program(
                shader.name,
                ThreeRtShaderSource::new(shader.code).with_helpers(shader.helpers),
            );
        }
        for shader in &scene.geometry_fns {
            shaders.insert_geometry_fn(
                shader.name,
                ThreeRtShaderSource::new(shader.code).with_helpers(shader.helpers),
            );
        }
        for shader in &scene.particle_fns {
            shaders.insert_particle_fn(
                shader.name,
                ThreeRtShaderSource::new(shader.code).with_helpers(shader.helpers),
            );
        }
        for prog in &scene.particle_programs {
            shaders.insert_particle_program(
                prog.name,
                ThreeRtParticleProgramSource::new(prog.emit, prog.update)
                    .with_helpers(prog.helpers),
            );
        }
        for shader in &scene.post_fns {
            shaders.insert_post_fn(
                shader.name,
                ThreeRtShaderSource::new(shader.code).with_helpers(shader.helpers),
            );
        }
    }

    let images: Vec<Handle<Image>> = {
        let mut assets = world.resource_mut::<Assets<Image>>();
        scene
            .textures
            .iter()
            .map(|tex| assets.add(build_image(tex)))
            .collect()
    };
    let image_formats: Vec<PixelFormat> = scene.textures.iter().map(|t| t.format).collect();
    {
        let mut streams = world.resource_mut::<ThreeRtStreamTextures>();
        for (tex, handle) in scene.textures.iter().zip(&images) {
            if let Some(stream_name) = tex.stream_name {
                streams.register(handle, stream_name);
            }
        }
    }

    world.insert_resource(build_environment(&scene.sky, scene.fog, &images));

    let meshes: Vec<Handle<Mesh>> = {
        let mut assets = world.resource_mut::<Assets<Mesh>>();
        scene
            .shapes
            .iter()
            .map(|shape| assets.add(build_mesh(*shape)))
            .collect()
    };

    let materials: Vec<Handle<StandardMaterial>> = {
        let mut assets = world.resource_mut::<Assets<StandardMaterial>>();
        scene
            .materials
            .iter()
            .map(|mat| assets.add(build_material(mat, &images)))
            .collect()
    };

    let mut objects = Vec::with_capacity(scene.objects.len());
    for obj in &scene.objects {
        let mat = &scene.materials[obj.material.0];
        let visibility = if obj.visible {
            Visibility::Visible
        } else {
            Visibility::Hidden
        };
        let mut entity = world.spawn((
            Name::new(obj.name),
            ThreeRtMesh3d(meshes[obj.shape.0].clone()),
            MeshMaterial3d(materials[obj.material.0].clone()),
            Transform {
                translation: obj.position,
                rotation: obj.rotation,
                scale: obj.scale,
            },
            visibility,
        ));
        if !obj.cast_shadow {
            entity.insert(ThreeRtCastShadow(false));
        }
        if obj.power != 1.0 {
            entity.insert(ThreeRtPower(obj.power));
        }
        if obj.custom != [0.0; 4] {
            entity.insert(ThreeRtCustomData(obj.custom));
        }
        if obj.dynamic_geometry {
            entity.insert(ThreeRtDynamicGeometry);
        }
        if let Some(sway) = obj.sway {
            entity.insert(convert_sway(sway));
        }
        if let Some(ref mf) = mat.material_fn {
            entity.insert(ThreeRtMaterialFn::new(mf.name).with_params(mf.params.clone()));
        }
        objects.push(entity.id());
    }

    let mut instanced = Vec::with_capacity(scene.instanced_meshes.len());
    for inst in &scene.instanced_meshes {
        let mat = &scene.materials[inst.material.0];
        let mut comp = ThreeRtInstancedMesh::mesh(
            meshes[inst.shape.0].clone(),
            materials[inst.material.0].clone(),
            inst.matrices.clone(),
        )
        .with_capacity(inst.capacity);
        if let Some(count) = inst.count {
            comp = comp.with_count(count);
        }
        if let Some(ref colors) = inst.colors {
            comp = comp.with_colors(colors.clone());
        }
        if let Some(ref custom) = inst.custom {
            comp = comp.with_custom(custom.clone());
        }
        let mut entity = world.spawn((
            Name::new(inst.name),
            comp,
            Transform {
                translation: inst.position,
                rotation: inst.rotation,
                scale: inst.scale,
            },
            Visibility::Visible,
        ));
        if !inst.cast_shadow {
            entity.insert(ThreeRtCastShadow(false));
        }
        if let Some(sway) = inst.sway {
            entity.insert(convert_sway(sway));
        }
        if let Some(ref mf) = mat.material_fn {
            entity.insert(ThreeRtMaterialFn::new(mf.name).with_params(mf.params.clone()));
        }
        instanced.push(entity.id());
    }

    let mut skinned_morphs = Vec::with_capacity(scene.skinned_morphs.len());
    for sm in &scene.skinned_morphs {
        let data = build_skinned_pillar_data(sm.height, sm.half_width, sm.rings);
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.positions);
        mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals);
        mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs);
        mesh.insert_indices(Indices::U32(data.indices));
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(data.joint_indices),
        );
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, data.joint_weights);
        let morph_attrs: Vec<MorphAttributes> = data
            .morph_deltas
            .into_iter()
            .map(|(p, n)| MorphAttributes::new(p, n, Vec3::ZERO))
            .collect();
        mesh = mesh.with_morph_targets(morph_attrs);
        let mesh_handle = world.resource_mut::<Assets<Mesh>>().add(mesh);
        let ibp_handle = world
            .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
            .add(SkinnedMeshInverseBindposes::from(
                sm.inverse_bindposes.clone(),
            ));
        let joint_entities: Vec<Entity> = sm
            .joint_transforms
            .iter()
            .map(|&(pos, rot, scale)| {
                world
                    .spawn(Transform {
                        translation: pos,
                        rotation: rot,
                        scale,
                    })
                    .id()
            })
            .collect();
        let weights = MorphWeights::new(sm.morph_weights.clone(), Some(mesh_handle.clone()))
            .expect("valid morph weights");
        let mat = &scene.materials[sm.material.0];
        let mut entity = world.spawn((
            Name::new(sm.name),
            ThreeRtMesh3d(mesh_handle),
            MeshMaterial3d(materials[sm.material.0].clone()),
            SkinnedMesh {
                inverse_bindposes: ibp_handle,
                joints: joint_entities.clone(),
            },
            weights,
            Transform::default(),
            Visibility::Visible,
        ));
        if !sm.cast_shadow {
            entity.insert(ThreeRtCastShadow(false));
        }
        if let Some(ref mf) = mat.material_fn {
            entity.insert(ThreeRtMaterialFn::new(mf.name).with_params(mf.params.clone()));
        }
        skinned_morphs.push((entity.id(), joint_entities));
    }

    let mut lights = Vec::with_capacity(scene.lights.len());
    for light in &scene.lights {
        let entity = match light {
            Light::Directional {
                name,
                color,
                illuminance,
                position,
                target,
                cast_shadow,
                is_sun,
            } => {
                let mut e = world.spawn((
                    Name::new(*name),
                    DirectionalLight {
                        color: color.to_bevy(),
                        illuminance: *illuminance,
                        shadow_maps_enabled: *cast_shadow,
                        ..Default::default()
                    },
                    Transform::from_translation(*position).looking_at(*target, Vec3::Y),
                ));
                if *is_sun {
                    e.insert(ThreeRtSun);
                }
                e.id()
            }
            Light::Point {
                name,
                color,
                candela,
                radius,
                range,
                position,
                cast_shadow,
                power,
            } => {
                let mut e = world.spawn((
                    Name::new(*name),
                    PointLight {
                        color: color.to_bevy(),
                        intensity: *candela * 4.0 * PI,
                        radius: *radius,
                        range: *range,
                        shadow_maps_enabled: *cast_shadow,
                        ..Default::default()
                    },
                    Transform::from_translation(*position),
                ));
                if *power != 1.0 {
                    e.insert(ThreeRtPower(*power));
                }
                e.id()
            }
            Light::Spot {
                name,
                color,
                candela,
                radius,
                range,
                inner_angle,
                outer_angle,
                position,
                target,
                cast_shadow,
            } => world
                .spawn((
                    Name::new(*name),
                    SpotLight {
                        color: color.to_bevy(),
                        intensity: *candela * 4.0 * PI,
                        radius: *radius,
                        range: *range,
                        inner_angle: *inner_angle,
                        outer_angle: *outer_angle,
                        shadow_maps_enabled: *cast_shadow,
                        ..Default::default()
                    },
                    Transform::from_translation(*position).looking_at(*target, Vec3::Y),
                ))
                .id(),
            Light::Rect {
                name,
                color,
                nits,
                width,
                height,
                position,
                rotation,
                cast_shadow,
                visible,
            } => world
                .spawn((
                    Name::new(*name),
                    ThreeRtRectLight {
                        color: color.to_bevy(),
                        intensity: *nits,
                        width: *width,
                        height: *height,
                        cast_shadow: *cast_shadow,
                        visible: *visible,
                        ..Default::default()
                    },
                    Transform::from_translation(*position).with_rotation(*rotation),
                ))
                .id(),
        };
        lights.push(entity);
    }

    let mut volumes = Vec::with_capacity(scene.volumes.len());
    for vol in &scene.volumes {
        let mut entity = world.spawn((
            Name::new(vol.name),
            ThreeRtVolume {
                function: String::from(vol.function),
                params: vol.params.clone(),
                shape: match vol.shape {
                    VolumeShape::Box => ThreeRtVolumeShape::Box,
                    VolumeShape::Sphere => ThreeRtVolumeShape::Sphere,
                },
                majorant: vol.majorant,
                anisotropy: vol.anisotropy,
                homogeneous: vol.homogeneous,
                animated: vol.animated,
            },
            Transform {
                translation: vol.position,
                rotation: vol.rotation,
                scale: vol.scale,
            },
            Visibility::Visible,
        ));
        if vol.custom != [0.0; 4] {
            entity.insert(ThreeRtCustomData(vol.custom));
        }
        if let Some(ref grid) = vol.grid {
            entity.insert(ThreeRtDensityGrid {
                dims: grid.dims,
                channels: grid.channels,
                data: grid.data.clone(),
                program: grid.program.map(String::from),
                program_params: grid.program_params.clone(),
                sources: grid
                    .sources
                    .iter()
                    .copied()
                    .map(convert_grid_source)
                    .collect(),
            });
        }
        volumes.push(entity.id());
    }

    for proc_mesh in &scene.procedural_meshes {
        let mut entity = world.spawn((
            Name::new(proc_mesh.name),
            ThreeRtProceduralMesh {
                function: String::from(proc_mesh.function),
                boxes: proc_mesh.boxes.clone(),
                data: proc_mesh.data.clone(),
                asset: None,
                materials: proc_mesh
                    .materials
                    .iter()
                    .map(|id| materials[id.0].clone())
                    .collect(),
            },
            Transform {
                translation: proc_mesh.position,
                rotation: proc_mesh.rotation,
                scale: proc_mesh.scale,
            },
            Visibility::Visible,
        ));
        if !proc_mesh.cast_shadow {
            entity.insert(ThreeRtCastShadow(false));
        }
        if proc_mesh.custom != [0.0; 4] {
            entity.insert(ThreeRtCustomData(proc_mesh.custom));
        }
    }

    let mut voxels = Vec::with_capacity(scene.voxels.len());
    for vox in &scene.voxels {
        let mut comp = ThreeRtVoxels {
            voxel_size: vox.voxel_size,
            origin: vox.origin,
            ..ThreeRtVoxels::default()
        };
        for entry in &vox.palette {
            comp.add_material(ThreeRtVoxelPaletteEntry {
                color: entry.color.to_bevy(),
                roughness: entry.roughness,
                metallic: entry.metallic,
                emissive: entry.emissive,
            });
        }
        for edit in &vox.voxels {
            comp.set(edit.x, edit.y, edit.z, edit.material);
        }
        let mut entity = world.spawn((
            Name::new(vox.name),
            comp,
            Transform {
                translation: vox.position,
                rotation: vox.rotation,
                scale: vox.scale,
            },
            Visibility::Visible,
        ));
        if !vox.cast_shadow {
            entity.insert(ThreeRtCastShadow(false));
        }
        voxels.push(entity.id());
    }

    let mut particles = Vec::with_capacity(scene.particles.len());
    for part in &scene.particles {
        let mat = &scene.materials[part.material.0];
        let mut entity = world.spawn((
            Name::new(part.name),
            ThreeRtParticles {
                count: part.count,
                emitter: String::from(part.emitter),
                params: part.params.clone(),
                material: materials[part.material.0].clone(),
                emitter_area: part.emitter_area,
            },
            Transform {
                translation: part.position,
                rotation: part.rotation,
                scale: part.scale,
            },
            Visibility::Visible,
        ));
        if part.cast_shadow {
            entity.insert(ThreeRtCastShadow(true));
        }
        if part.power != 1.0 {
            entity.insert(ThreeRtPower(part.power));
        }
        if part.custom != [0.0; 4] {
            entity.insert(ThreeRtCustomData(part.custom));
        }
        if part.data_rows > 0 {
            entity.insert(ThreeRtParticleData::new(part.data_rows, part.data.clone()));
        }
        if let Some(ref mf) = mat.material_fn {
            entity.insert(ThreeRtMaterialFn::new(mf.name).with_params(mf.params.clone()));
        }
        particles.push(entity.id());
    }

    let mut gpu_particles = Vec::with_capacity(scene.gpu_particles.len());
    for gp in &scene.gpu_particles {
        let mat = &scene.materials[gp.material.0];
        let mut entity = world.spawn((
            Name::new(gp.name),
            ThreeRtGpuParticles {
                capacity: gp.capacity,
                program: String::from(gp.program),
                params: gp.params.clone(),
                material: materials[gp.material.0].clone(),
                emitter_area: gp.emitter_area,
                rate: gp.rate,
                collide: convert_collide(gp.collide),
                spawns: Vec::new(),
            },
            Transform {
                translation: gp.position,
                rotation: gp.rotation,
                scale: gp.scale,
            },
            Visibility::Visible,
        ));
        if gp.cast_shadow {
            entity.insert(ThreeRtCastShadow(true));
        }
        if gp.power != 1.0 {
            entity.insert(ThreeRtPower(gp.power));
        }
        if gp.custom != [0.0; 4] {
            entity.insert(ThreeRtCustomData(gp.custom));
        }
        if let Some(ref mf) = mat.material_fn {
            entity.insert(ThreeRtMaterialFn::new(mf.name).with_params(mf.params.clone()));
        }
        gpu_particles.push(entity.id());
    }

    let mut cameras = Vec::with_capacity(views.len());
    for ((view_name, camera), target) in views.iter().zip(targets) {
        let preset = match camera.preset {
            Preset::Cinematic => ThreeRtPreset::Cinematic,
            Preset::Preview => ThreeRtPreset::Preview,
        };
        let output_mode = match camera.output_mode {
            OutputMode::Tonemapped => ThreeRtOutputMode::Tonemapped,
            OutputMode::LinearHdr => ThreeRtOutputMode::LinearHdr,
        };
        let dof = camera.dof.map(
            |Dof {
                 focus_distance,
                 f_stop,
                 sensor_width,
             }| ThreeRtDof {
                focus_distance,
                f_stop,
                sensor_width,
            },
        );
        let mut cam = world.spawn((
            Name::new(format!("CompareCamera_{view_name}")),
            Camera3d::default(),
            RenderTarget::Image(target.clone().into()),
            Projection::Perspective(PerspectiveProjection {
                fov: camera.fov_deg.to_radians(),
                near: camera.near,
                far: camera.far,
                ..Default::default()
            }),
            ThreeRtCamera {
                spp: config.spp,
                bounces: config.bounces_for(scene.bounces),
                quality: ThreeRtQuality::Native,
                output_mode,
                preset,
                post: convert_post_process(&camera.post),
                exposure: ThreeRtExposure::Manual {
                    ev100: camera.ev100,
                },
                dof,
                rays: true,
                reset_history: false,
                ..ThreeRtCamera::default()
            },
            Transform::from_translation(camera.position).looking_at(camera.target, Vec3::Y),
        ));
        if camera.output_mode == OutputMode::LinearHdr {
            cam.insert((Hdr, Tonemapping::None, DebandDither::Disabled));
        } else if camera.hdr {
            cam.insert(Hdr);
        }
        cameras.push(cam.id());
    }

    SceneHandles {
        objects,
        instanced,
        skinned_morphs,
        lights,
        volumes,
        voxels,
        particles,
        gpu_particles,
        cameras,
        images,
        image_formats,
        meshes,
        materials,
    }
}

fn apply_edits(world: &mut World, handles: &SceneHandles, edits: &[Edit]) {
    for edit in edits {
        match edit {
            Edit::MoveObject {
                object,
                position,
                rotation,
            } => {
                let entity = handles.objects[object.0];
                if let Some(mut transform) = world.get_mut::<Transform>(entity) {
                    transform.translation = *position;
                    transform.rotation = *rotation;
                }
            }
            Edit::SetObjectVisible { object, visible } => {
                let entity = handles.objects[object.0];
                if let Some(mut vis) = world.get_mut::<Visibility>(entity) {
                    *vis = if *visible {
                        Visibility::Visible
                    } else {
                        Visibility::Hidden
                    };
                }
            }
            Edit::SetLightPower { light, power } => {
                let entity = handles.lights[light.0];
                world.entity_mut(entity).insert(ThreeRtPower(*power));
            }
            Edit::SetMaterialColor { material, color } => {
                let handle = handles.materials[material.0].clone();
                let mut materials = world.resource_mut::<Assets<StandardMaterial>>();
                if let Some(mut mat) = materials.get_mut(&handle) {
                    mat.base_color = color.to_bevy();
                }
            }
            Edit::SetGridSources { volume, sources } => {
                let entity = handles.volumes[volume.0];
                if let Some(mut grid) = world.get_mut::<ThreeRtDensityGrid>(entity) {
                    grid.sources = sources.iter().copied().map(convert_grid_source).collect();
                }
            }
            Edit::SetVoxels { voxels, edits } => {
                let entity = handles.voxels[voxels.0];
                if let Some(mut comp) = world.get_mut::<ThreeRtVoxels>(entity) {
                    for edit in edits {
                        comp.set(edit.x, edit.y, edit.z, edit.material);
                    }
                }
            }
            Edit::UpdateShape { shape, new_shape } => {
                let handle = handles.meshes[shape.0].clone();
                let mut meshes = world.resource_mut::<Assets<Mesh>>();
                if let Some(mut mesh) = meshes.get_mut(&handle) {
                    *mesh = build_mesh(*new_shape);
                }
            }
            Edit::UpdateParticles {
                particles,
                params,
                position,
                power,
                custom,
            } => {
                let entity = handles.particles[particles.0];
                if let Some(mut comp) = world.get_mut::<ThreeRtParticles>(entity) {
                    comp.params = params.clone();
                }
                if let Some(mut transform) = world.get_mut::<Transform>(entity) {
                    transform.translation = *position;
                }
                world
                    .entity_mut(entity)
                    .insert((ThreeRtPower(*power), ThreeRtCustomData(*custom)));
            }
            Edit::UpdateInstances {
                instanced,
                count,
                matrices,
                colors,
                custom,
            } => {
                let entity = handles.instanced[instanced.0];
                if let Some(mut comp) = world.get_mut::<ThreeRtInstancedMesh>(entity) {
                    comp.count = *count;
                    comp.matrices = matrices.clone();
                    comp.colors = colors.clone();
                    comp.custom = custom.clone();
                }
            }
            Edit::WriteStreamTexture { texture, rgba } => {
                let handle = handles.images[texture.0].clone();
                let format = handles.image_formats[texture.0];
                let (_, data) = build_image_bytes(format, rgba);
                let mut images = world.resource_mut::<Assets<Image>>();
                if let Some(mut img) = images.get_mut(&handle) {
                    img.data = Some(data);
                }
            }
            Edit::SetCameraPost { post } => {
                let cam_entity = handles.cameras[0];
                if let Some(mut cam) = world.get_mut::<ThreeRtCamera>(cam_entity) {
                    cam.post = convert_post_process(post);
                }
            }
            Edit::PoseSkinnedMorph {
                object,
                morph_weights,
                joint_transforms,
            } => {
                let (entity, ref joints) = handles.skinned_morphs[object.0];
                if let Some(mut mw) = world.get_mut::<MorphWeights>(entity) {
                    let dst = mw.weights_mut();
                    for (d, &s) in dst.iter_mut().zip(morph_weights.iter()) {
                        *d = s;
                    }
                }
                for (&joint_entity, &(pos, rot, scale)) in joints.iter().zip(joint_transforms) {
                    if let Some(mut tf) = world.get_mut::<Transform>(joint_entity) {
                        tf.translation = pos;
                        tf.rotation = rot;
                        tf.scale = scale;
                    }
                }
            }
            Edit::UpdateParticleData {
                particles,
                rows,
                data,
            } => {
                let entity = handles.particles[particles.0];
                if let Some(mut pdata) = world.get_mut::<ThreeRtParticleData>(entity) {
                    pdata.rows = *rows;
                    pdata.data = data.clone();
                } else if *rows > 0 {
                    world
                        .entity_mut(entity)
                        .insert(ThreeRtParticleData::new(*rows, data.clone()));
                }
            }
            Edit::SpawnGpuParticles {
                gpu_particles,
                spawns,
            } => {
                let entity = handles.gpu_particles[gpu_particles.0];
                if let Some(mut gp) = world.get_mut::<ThreeRtGpuParticles>(entity) {
                    for &s in spawns {
                        gp.spawn(convert_spawn(s));
                    }
                }
            }
        }
    }
}

fn convert_grid_source(src: GridSource) -> ThreeRtGridSource {
    ThreeRtGridSource {
        position: src.position,
        radius: src.radius,
        field_a: src.field_a,
        field_b: src.field_b,
    }
}

fn convert_sway(sway: Sway) -> ThreeRtSway {
    ThreeRtSway {
        direction: sway.direction,
        strength: sway.strength,
        frequency: sway.frequency,
        stiffness: sway.stiffness,
        phase: sway.phase,
    }
}

fn convert_collide(collide: ParticleCollide) -> ThreeRtParticleCollide {
    ThreeRtParticleCollide {
        plane: collide.plane,
        voxels: collide.voxels,
        restitution: collide.restitution,
        friction: collide.friction,
    }
}

fn convert_spawn(spawn: ParticleSpawn) -> ThreeRtParticleSpawn {
    ThreeRtParticleSpawn {
        position: spawn.position,
        tag: spawn.tag,
        color: spawn.color,
    }
}

fn convert_post_process(post: &PostProcess) -> ThreeRtPostProcess {
    ThreeRtPostProcess {
        tonemapper: post.tonemapper.map(|op| match op {
            ToneOperator::UeFilmic => ThreeRtToneOperator::UeFilmic,
            ToneOperator::Linear => ThreeRtToneOperator::Linear,
            ToneOperator::Reinhard => ThreeRtToneOperator::Reinhard,
            ToneOperator::Cineon => ThreeRtToneOperator::Cineon,
            ToneOperator::AcesFilmic => ThreeRtToneOperator::AcesFilmic,
            ToneOperator::Agx => ThreeRtToneOperator::Agx,
            ToneOperator::Neutral => ThreeRtToneOperator::Neutral,
        }),
        color_grading: post.color_grading.map(
            |ColorGrading {
                 expand_gamut,
                 blue_correction,
                 white_temp,
                 white_tint,
                 saturation,
                 contrast,
                 shadows_gain,
                 highlights_gain,
             }| ThreeRtColorGrading {
                expand_gamut,
                blue_correction,
                white_temp,
                white_tint,
                saturation,
                contrast,
                shadows_gain,
                highlights_gain,
            },
        ),
        bloom: post.bloom.as_ref().map(|b: &Bloom| ThreeRtBloom {
            intensity: b.intensity,
            threshold: b.threshold,
            size_scale: b.size_scale,
            sizes: None,
            tints: None,
        }),
        vignette: post.vignette,
        film_grain: None,
        chromatic_aberration: post.chromatic_aberration,
        local_exposure: None,
        motion_blur: None,
        lens_flare: post.lens_flare.map(|lf: LensFlare| ThreeRtLensFlare {
            intensity: lf.intensity,
            threshold: lf.threshold,
            ghost_dispersal: lf.ghost_dispersal,
            halo_radius: lf.halo_radius,
            chroma_shift: lf.chroma_shift,
        }),
        lens_dirt: None,
        shaders: post.shaders.as_ref().map(|shaders| {
            shaders
                .iter()
                .map(|s| ThreeRtPostShader::new(s.id).with_params(s.params.clone()))
                .collect()
        }),
    }
}

fn build_mesh(shape: Shape) -> Mesh {
    match shape {
        Shape::Box {
            width,
            height,
            depth,
        } => Cuboid::new(width, height, depth).mesh().build(),
        Shape::GroundPlane { width, depth } => Plane3d::default().mesh().size(width, depth).build(),
        Shape::Quad { width, height } => Rectangle::new(width, height).mesh().build(),
        Shape::Sphere {
            radius,
            sectors,
            stacks,
        } => Sphere::new(radius).mesh().uv(sectors, stacks),
        Shape::WaveGrid {
            width,
            depth,
            segs_x,
            segs_z,
            amplitude,
            phase,
        } => {
            let data = build_wave_grid_data(width, depth, segs_x, segs_z, amplitude, phase);
            let mut mesh = Mesh::new(
                PrimitiveTopology::TriangleList,
                RenderAssetUsages::default(),
            );
            mesh.insert_attribute(Mesh::ATTRIBUTE_POSITION, data.positions);
            mesh.insert_attribute(Mesh::ATTRIBUTE_NORMAL, data.normals);
            mesh.insert_attribute(Mesh::ATTRIBUTE_UV_0, data.uvs);
            mesh.insert_indices(Indices::U32(data.indices));
            mesh
        }
    }
}

fn build_image_bytes(format: PixelFormat, rgba: &[u8]) -> (TextureFormat, Vec<u8>) {
    match format {
        PixelFormat::Rgba8Srgb => (TextureFormat::Rgba8UnormSrgb, rgba.to_vec()),
        PixelFormat::Bgra8Srgb => {
            let mut bgra = Vec::with_capacity(rgba.len());
            for px in rgba.as_chunks::<4>().0 {
                bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            (TextureFormat::Bgra8UnormSrgb, bgra)
        }
        PixelFormat::R8Unorm => {
            let r = rgba.as_chunks::<4>().0.iter().map(|px| px[0]).collect();
            (TextureFormat::R8Unorm, r)
        }
        PixelFormat::Rg8Unorm => {
            let mut rg = Vec::with_capacity(rgba.len() / 2);
            for px in rgba.as_chunks::<4>().0 {
                rg.extend_from_slice(&[px[0], px[1]]);
            }
            (TextureFormat::Rg8Unorm, rg)
        }
    }
}

fn build_image(tex: &Texture) -> Image {
    let (format, data) = build_image_bytes(tex.format, &tex.rgba);
    let mut image = Image::new(
        Extent3d {
            width: tex.width,
            height: tex.height,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        data,
        format,
        RenderAssetUsages::default(),
    );
    let addr = if tex.wrap {
        ImageAddressMode::Repeat
    } else {
        ImageAddressMode::ClampToEdge
    };
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: addr,
        address_mode_v: addr,
        ..Default::default()
    });
    image
}

fn build_material(mat: &Material, images: &[Handle<Image>]) -> StandardMaterial {
    StandardMaterial {
        base_color: mat.color.to_bevy(),
        perceptual_roughness: mat.roughness,
        metallic: mat.metalness,
        reflectance: mat.reflectance,
        clearcoat: mat.clearcoat,
        clearcoat_perceptual_roughness: mat.clearcoat_roughness,
        specular_transmission: mat.transmission,
        ior: mat.ior,
        emissive: LinearRgba::rgb(mat.emissive[0], mat.emissive[1], mat.emissive[2]),
        base_color_texture: mat.base_color_texture.map(|id| images[id.0].clone()),
        metallic_roughness_texture: mat
            .metallic_roughness_texture
            .map(|id| images[id.0].clone()),
        occlusion_texture: mat.occlusion_texture.map(|id| images[id.0].clone()),
        alpha_mode: match mat.alpha {
            Alpha::Opaque => AlphaMode::Opaque,
            Alpha::Mask(t) => AlphaMode::Mask(t),
        },
        double_sided: mat.double_sided,
        ..Default::default()
    }
}

fn build_environment(sky: &Sky, fog: Option<Fog>, images: &[Handle<Image>]) -> ThreeRtEnvironment {
    let sky = match sky {
        Sky::Color { color, intensity } => ThreeRtSky::Color {
            color: color.to_bevy(),
            intensity: *intensity,
            sky_light_intensity: 1.0,
        },
        Sky::Atmosphere {
            ground_albedo,
            rayleigh_scale,
            mie_scale,
            mie_anisotropy,
            sky_light_intensity,
            dynamic,
            horizon_glow,
            aerial,
        } => ThreeRtSky::Atmosphere {
            ground_albedo: *ground_albedo,
            rayleigh_scale: *rayleigh_scale,
            mie_scale: *mie_scale,
            mie_anisotropy: *mie_anisotropy,
            sky_light_intensity: *sky_light_intensity,
            dynamic: *dynamic,
            glow: None,
            horizon_glow: *horizon_glow,
            aerial: *aerial,
            altitude: None,
        },
        Sky::Gradient {
            zenith,
            horizon,
            ground,
            intensity,
            horizon_exponent,
            glow,
            clouds,
        } => ThreeRtSky::Gradient {
            zenith: zenith.to_bevy(),
            horizon: horizon.to_bevy(),
            ground: ground.to_bevy(),
            intensity: *intensity,
            horizon_exponent: *horizon_exponent,
            glow: glow.map(
                |SkyGlow {
                     color,
                     intensity,
                     height,
                     width,
                     power,
                 }| ThreeRtSkyGlow {
                    color: color.to_bevy(),
                    intensity,
                    height,
                    width,
                    power,
                },
            ),
            clouds: clouds.as_ref().map(|c: &SkyClouds| ThreeRtSkyClouds {
                coverage: c.coverage,
                color: c.color.to_bevy(),
                scale: c.scale,
                seed: c.seed,
                map: c.map.map(|id| images[id.0].clone()),
                threshold: c.threshold,
                gain: c.gain,
                projection: c.projection,
                bias: c.bias,
                fade: c.fade,
            }),
            sky_light_intensity: 1.0,
        },
    };
    ThreeRtEnvironment {
        sky,
        fog: fog.map(|f| ThreeRtFog {
            density: f.density,
            height_falloff: f.height_falloff,
            height: f.height,
            color: f.color.to_bevy(),
            intensity: f.intensity,
            start_distance: f.start_distance,
            max_opacity: f.max_opacity,
            volumetric: f.volumetric.map(|v| ThreeRtVolumetricFog {
                scattering: v.scattering,
                anisotropy: v.anisotropy,
                extinction_scale: v.extinction_scale,
                albedo: v.albedo.map(crate::scene::Rgb::to_bevy),
                distance: v.distance,
            }),
        }),
        ..Default::default()
    }
}
