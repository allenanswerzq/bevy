//! Native `threert-render` (`LiveCore`) scene builder and headless renderer.

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use std::f32::consts::{FRAC_PI_2, PI};
use std::path::Path;
use std::sync::RwLock;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use bevy_math::{ops, Mat3, Mat4, Quat, Vec3};
use threert_render::{
    desc,
    glam::{Mat4 as RtMat4, Quat as RtQuat, Vec3 as RtVec3},
    gpu::Gpu,
    live::{Camera as RtCamera, LiveCore, Quality, RenderingRequest},
    voxel_core::{self, MeshPart, VoxelGrid},
    world::{self as rt_world, World as RtWorld},
};

use crate::report::RenderConfig;
use crate::scene::{
    build_skinned_pillar_data, build_wave_grid_data, Alpha, Bloom, Camera as SceneCamera,
    ColorGrading, Dof, Edit, Fog, GridSource, LensFlare, Light, Material, OutputMode,
    ParticleCollide, ParticleSpawn, PickHitOutcome, PickOutcome, PostProcess, Scene, Shape,
    SkinnedPillarMesh, Sky, SkyClouds, SkyGlow, Sway, ToneOperator, VolumeShape, VoxelMaterial,
};

const CAMERA_ID: u32 = 1;

struct NativeVolume {
    object_id: u32,
    has_grid: bool,
    sources: Vec<GridSource>,
}

struct NativeVoxelPart {
    object_id: u32,
    geo_id: u32,
}

struct NativeVoxelObject {
    name: &'static str,
    voxel_size: f32,
    origin: Vec3,
    palette: Vec<VoxelMaterial>,
    grid: VoxelGrid,
    matrix: RtMat4,
    cast_shadow: bool,
    parts: BTreeMap<u8, NativeVoxelPart>,
}

struct NativeParticles {
    object_id: u32,
    name: &'static str,
    count: u32,
    emitter: &'static str,
    material_id: u32,
    emitter_area: f32,
    cast_shadow: bool,
    rotation: Quat,
    scale: Vec3,
}

struct NativeInstanced {
    object_id: u32,
    capacity: u32,
}

struct NativeSkinnedMorph {
    geo_id: u32,
    pillar: SkinnedPillarMesh,
    inverse_bindposes: Vec<Mat4>,
}

#[derive(Clone, Copy)]
struct NativeStreamTexture {
    name: &'static str,
    width: u32,
    height: u32,
}

struct NativeWorld {
    world: RtWorld,
    next_id: u32,
    camera: RtCamera,
    stream_textures: Vec<Option<NativeStreamTexture>>,
    pending_stream_writes: Vec<(String, u32, u32, Vec<u8>)>,
    geometries: Vec<u32>,
    objects: Vec<u32>,
    object_scales: Vec<Vec3>,
    instanced: Vec<NativeInstanced>,
    skinned_morphs: Vec<NativeSkinnedMorph>,
    lights: Vec<u32>,
    volumes: Vec<NativeVolume>,
    voxels: Vec<NativeVoxelObject>,
    particles: Vec<NativeParticles>,
    gpu_particles: Vec<u32>,
    any_voxel_collide: bool,
    materials: Vec<u32>,
    material_descs: Vec<desc::Material>,
}

impl NativeWorld {
    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }
}

/// Renders every camera view of `scene` directly through `threert_render::live::LiveCore`
/// on a headless GPU device.
pub fn render(scene: &Scene, config: RenderConfig, out_pngs: &[&Path]) -> Result<Vec<PickOutcome>> {
    let views = scene.camera_views();
    if out_pngs.len() != views.len() {
        return Err(anyhow!(
            "expected {} output PNG path(s) for '{}', got {}",
            views.len(),
            scene.name,
            out_pngs.len()
        ));
    }
    let mut primary_picks = Vec::new();
    for (idx, ((_, camera), out_png)) in views.iter().zip(out_pngs).enumerate() {
        let picks = render_view(scene, camera, config, out_png, idx == 0)?;
        if idx == 0 {
            primary_picks = picks;
        }
    }
    Ok(primary_picks)
}

fn render_view(
    scene: &Scene,
    camera: &SceneCamera,
    config: RenderConfig,
    out_png: &Path,
    is_primary: bool,
) -> Result<Vec<PickOutcome>> {
    let mut native = build_world(scene, camera)?;
    let gpu = Gpu::new()?;
    let presets = threert_render::default_presets_dir();
    let mut live = LiveCore::new(
        gpu,
        &native.world,
        Path::new("."),
        &presets,
        config.width,
        config.height,
    )?;
    live.set_host_paced(true);
    live.set_skip_post(camera.output_mode == OutputMode::LinearHdr);
    live.bounces = config.bounces_for(scene.bounces);
    live.set_rays(true);
    live.set_rendering(RenderingRequest {
        quality: Some(Quality::Native),
        ..RenderingRequest::default()
    });
    live.set_time(0.0);
    live.fixed_dt = Some(0.0);
    live.set_camera(native.camera);

    let mut elapsed = Duration::ZERO;
    let frame_dt = (scene.frame_dt > 0.0).then(|| Duration::from_secs_f32(scene.frame_dt));
    let mut pick_outcomes = Vec::new();

    for frame_idx in 0..config.frames {
        let step_dt = if frame_idx > 0
            && let Some(dt) = frame_dt
        {
            elapsed += dt;
            scene.frame_dt
        } else {
            0.0
        };
        let elapsed_secs = elapsed.as_secs_f32();
        live.set_time(elapsed_secs);
        live.fixed_dt = Some(step_dt);

        for step in &scene.edit_frames {
            if step.after_frame == frame_idx {
                apply_edits(&mut native, &step.edits, is_primary)?;
            }
        }
        for vol in &native.volumes {
            if vol.has_grid && !vol.sources.is_empty() {
                let mut packed = Vec::with_capacity(vol.sources.len() * 12);
                for src in &vol.sources {
                    packed.extend_from_slice(&pack_grid_source(*src));
                }
                native.world.add_grid_sources(vol.object_id, &packed)?;
            }
        }
        native.world.apply_sway(elapsed_secs);
        let occ_dirty = native.world.voxel_occupancy.as_ref().is_some_and(|o| {
            !o.read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .dirty
                .is_empty()
        });
        if native.world.changes.any()
            || !native.world.grid_dirty.is_empty()
            || !native.world.grid_sources.is_empty()
            || !native.world.particle_spawns.is_empty()
            || occ_dirty
        {
            live.commit(&mut native.world)?;
        }
        for (name, w, h, rgba) in native.pending_stream_writes.drain(..) {
            live.write_stream(&name, w, h, &rgba)?;
        }
        if is_primary && frame_idx + 1 == config.frames && !scene.pick_checks.is_empty() {
            for check in &scene.pick_checks {
                let hit = live
                    .pick(check.uv.x, check.uv.y)
                    .map(|(name, pos, instance_index)| PickHitOutcome {
                        name,
                        position: Vec3::new(pos.x, pos.y, pos.z),
                        instance_index,
                        resolved_entity: true,
                    });
                pick_outcomes.push(PickOutcome { uv: check.uv, hit });
            }
        }
        live.render(config.spp, |_, _| {});
    }

    match camera.output_mode {
        OutputMode::Tonemapped => {
            let bgra = live.read_bgra()?;
            save_bgra_png(out_png, &bgra, config.width, config.height)?;
        }
        OutputMode::LinearHdr => {
            let hdr = live.read_hdr()?;
            save_linear_hdr_png(
                out_png,
                &hdr,
                live.manual_exposure(),
                config.width,
                config.height,
            )?;
        }
    }
    Ok(pick_outcomes)
}

fn build_world(scene: &Scene, camera: &SceneCamera) -> Result<NativeWorld> {
    let mut world = RtWorld::default();
    let mut next_id = CAMERA_ID + 1;
    let mut alloc = || {
        let id = next_id;
        next_id += 1;
        id
    };

    let cam_desc = desc::Camera {
        fov: camera.fov_deg,
        near: camera.near,
        far: camera.far,
        exposure: desc::Exposure::Manual {
            ev100: camera.ev100,
        },
        dof: camera.dof.map(
            |Dof {
                 focus_distance,
                 f_stop,
                 sensor_width,
             }| desc::Dof {
                focus_distance,
                f_stop,
                sensor_width,
            },
        ),
    };
    world.set_object(
        CAMERA_ID,
        String::from("camera"),
        None,
        rt_world::Kind::Camera(cam_desc),
        false,
        true,
    )?;
    world.set_settings(rt_world::Settings {
        name: String::from(scene.name),
        preset: String::from(camera.preset.as_str()),
        camera: Some(CAMERA_ID),
        overrides: post_process_to_overrides(&camera.post),
        ..rt_world::Settings::default()
    });

    for shader in &scene.shaders {
        world.set_shader(
            shader.name,
            String::from(shader.code),
            String::from(shader.helpers),
        );
    }
    for shader in &scene.volume_fns {
        world.set_volume_fn(
            shader.name,
            String::from(shader.code),
            String::from(shader.helpers),
        );
    }
    for shader in &scene.grid_programs {
        world.set_grid_program(
            shader.name,
            String::from(shader.code),
            String::from(shader.helpers),
        );
    }
    for shader in &scene.geometry_fns {
        world.set_geometry_fn(
            shader.name,
            String::from(shader.code),
            String::from(shader.helpers),
        );
    }
    for shader in &scene.particle_fns {
        world.set_particle_fn(
            shader.name,
            String::from(shader.code),
            String::from(shader.helpers),
        );
    }
    for prog in &scene.particle_programs {
        world.set_particle_program(
            prog.name,
            String::from(prog.emit),
            String::from(prog.update),
            String::from(prog.helpers),
        );
    }
    for shader in &scene.post_fns {
        world.set_post_fn(
            shader.name,
            String::from(shader.code),
            String::from(shader.helpers),
        );
    }

    let mut textures = Vec::with_capacity(scene.textures.len());
    let mut stream_textures = Vec::with_capacity(scene.textures.len());
    for tex in &scene.textures {
        let id = alloc();
        let (source, stream_info) = if let Some(stream_name) = tex.stream_name {
            (
                rt_world::TextureSource::Stream {
                    name: String::from(stream_name),
                    width: tex.width,
                    height: tex.height,
                    rgba: Arc::new(tex.rgba.clone()),
                },
                Some(NativeStreamTexture {
                    name: stream_name,
                    width: tex.width,
                    height: tex.height,
                }),
            )
        } else {
            (
                rt_world::TextureSource::Pixels {
                    width: tex.width,
                    height: tex.height,
                    rgba: Arc::new(tex.rgba.clone()),
                },
                None,
            )
        };
        world.set_texture(
            id,
            rt_world::Texture {
                source,
                srgb: tex.format.is_srgb(),
                wrap: tex.wrap,
                repeat: [1.0, 1.0],
                offset: [0.0, 0.0],
            },
        )?;
        textures.push(id);
        stream_textures.push(stream_info);
    }

    let mut geometries = Vec::with_capacity(scene.shapes.len());
    for shape in &scene.shapes {
        let id = alloc();
        world.set_geometry(id, build_geometry(*shape))?;
        geometries.push(id);
    }

    let mut materials = Vec::with_capacity(scene.materials.len());
    let mut material_descs = Vec::with_capacity(scene.materials.len());
    for mat in &scene.materials {
        let id = alloc();
        let desc = build_material(mat, &textures);
        world.set_material(id, desc.clone());
        materials.push(id);
        material_descs.push(desc);
    }

    let mut objects = Vec::with_capacity(scene.objects.len());
    let mut object_scales = Vec::with_capacity(scene.objects.len());
    for obj in &scene.objects {
        let id = alloc();
        world.set_object(
            id,
            String::from(obj.name),
            None,
            rt_world::Kind::Mesh {
                geometry: geometries[obj.shape.0],
                material: materials[obj.material.0],
                own_blas: obj.dynamic_geometry,
                materials: Vec::new(),
            },
            obj.cast_shadow,
            true,
        )?;
        world.set_matrix(id, matrix_from_trs(obj.position, obj.rotation, obj.scale))?;
        world.set_visible(id, obj.visible)?;
        if obj.power != 1.0 {
            world.set_power(id, obj.power)?;
        }
        if obj.custom != [0.0; 4] {
            world.set_custom(id, obj.custom)?;
        }
        if let Some(sway) = obj.sway {
            world.set_sway(id, Some(convert_sway(sway)))?;
        }
        objects.push(id);
        object_scales.push(obj.scale);
    }

    let mut instanced = Vec::with_capacity(scene.instanced_meshes.len());
    for inst in &scene.instanced_meshes {
        let id = alloc();
        let capacity = inst.capacity.max(inst.matrices.len() as u32).max(1);
        world.set_object(
            id,
            String::from(inst.name),
            None,
            rt_world::Kind::Instanced {
                geometry: geometries[inst.shape.0],
                procedural: false,
                materials: vec![materials[inst.material.0]],
                capacity,
            },
            inst.cast_shadow,
            false,
        )?;
        world.set_matrix(
            id,
            matrix_from_trs(inst.position, inst.rotation, inst.scale),
        )?;
        if let Some(sway) = inst.sway {
            world.set_sway(id, Some(convert_sway(sway)))?;
        }
        let count = inst
            .count
            .unwrap_or(inst.matrices.len() as u32)
            .min(capacity);
        let (flat_matrices, flat_colors, flat_custom) = pack_instances(
            capacity,
            &inst.matrices,
            inst.colors.as_deref(),
            inst.custom.as_deref(),
        );
        world.set_instances(id, count, Some(flat_matrices), flat_colors, flat_custom)?;
        instanced.push(NativeInstanced {
            object_id: id,
            capacity,
        });
    }

    let mut skinned_morphs = Vec::with_capacity(scene.skinned_morphs.len());
    for sm in &scene.skinned_morphs {
        let pillar = build_skinned_pillar_data(sm.height, sm.half_width, sm.rings);
        let geo = deform_pillar_to_geometry(
            &pillar,
            &sm.morph_weights,
            &sm.inverse_bindposes,
            &sm.joint_transforms,
        );
        let geo_id = alloc();
        world.set_geometry(geo_id, geo)?;
        let obj_id = alloc();
        world.set_object(
            obj_id,
            String::from(sm.name),
            None,
            rt_world::Kind::Mesh {
                geometry: geo_id,
                material: materials[sm.material.0],
                own_blas: true,
                materials: Vec::new(),
            },
            sm.cast_shadow,
            true,
        )?;
        world.set_matrix(obj_id, RtMat4::IDENTITY)?;
        skinned_morphs.push(NativeSkinnedMorph {
            geo_id,
            pillar,
            inverse_bindposes: sm.inverse_bindposes.clone(),
        });
    }

    let mut lights = Vec::with_capacity(scene.lights.len());
    let mut sun_id = None;
    for light in &scene.lights {
        let id = alloc();
        let (name, light_desc, matrix, cast_shadow, power, is_sun) = match light {
            Light::Directional {
                name,
                color,
                illuminance,
                position,
                target,
                cast_shadow,
                is_sun,
            } => (
                *name,
                desc::Light::Directional {
                    color: color.to_linear_rgb(),
                    cast_shadow: *cast_shadow,
                    intensity: *illuminance,
                    angular_diameter: 0.545,
                    volumetric_scattering: 1.0,
                    specular_scale: 1.0,
                },
                matrix_look_at(*position, *target, Vec3::Y),
                *cast_shadow,
                1.0,
                *is_sun,
            ),
            Light::Point {
                name,
                color,
                candela,
                radius,
                range,
                position,
                cast_shadow,
                power,
            } => (
                *name,
                desc::Light::Point {
                    color: color.to_linear_rgb(),
                    cast_shadow: *cast_shadow,
                    intensity: *candela,
                    radius: *radius,
                    range: *range,
                    volumetric_scattering: 1.0,
                    specular_scale: 1.0,
                },
                matrix_from_trs(*position, Quat::IDENTITY, Vec3::ONE),
                *cast_shadow,
                *power,
                false,
            ),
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
            } => {
                let penumbra = if *outer_angle > 1e-5 {
                    (1.0 - inner_angle / outer_angle).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                (
                    *name,
                    desc::Light::Spot {
                        color: color.to_linear_rgb(),
                        cast_shadow: *cast_shadow,
                        intensity: *candela,
                        radius: *radius,
                        range: *range,
                        angle: *outer_angle,
                        penumbra,
                        volumetric_scattering: 1.0,
                        specular_scale: 1.0,
                    },
                    matrix_look_at(*position, *target, Vec3::Y),
                    *cast_shadow,
                    1.0,
                    false,
                )
            }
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
            } => (
                *name,
                desc::Light::Rect {
                    color: color.to_linear_rgb(),
                    cast_shadow: *cast_shadow,
                    intensity: *nits,
                    width: *width,
                    height: *height,
                    range: 0.0,
                    barn_door_angle: 90.0,
                    volumetric_scattering: 1.0,
                    specular_scale: 1.0,
                    visible: *visible,
                },
                matrix_from_trs(*position, *rotation, Vec3::ONE),
                *cast_shadow,
                1.0,
                false,
            ),
        };
        world.set_object(
            id,
            String::from(name),
            None,
            rt_world::Kind::Light(light_desc),
            cast_shadow,
            true,
        )?;
        world.set_matrix(id, matrix)?;
        if power != 1.0 {
            world.set_power(id, power)?;
        }
        if is_sun {
            sun_id = Some(id);
        }
        lights.push(id);
    }

    let mut volumes = Vec::with_capacity(scene.volumes.len());
    for vol in &scene.volumes {
        let grid_id = if let Some(ref grid) = vol.grid {
            let gid = alloc();
            let program = grid
                .program
                .map(|p| (String::from(p), grid.program_params.clone()));
            world.set_grid(gid, grid.dims, grid.channels, grid.data.as_deref(), program)?;
            Some(gid)
        } else {
            None
        };
        let obj_id = alloc();
        let shape = match vol.shape {
            VolumeShape::Box => 0,
            VolumeShape::Sphere => 1,
        };
        world.set_object(
            obj_id,
            String::from(vol.name),
            None,
            rt_world::Kind::Volume {
                function: String::from(vol.function),
                params: vol.params.clone(),
                shape,
                majorant: vol.majorant,
                g: vol.anisotropy,
                homogeneous: vol.homogeneous,
                animated: vol.animated,
                grid: grid_id,
            },
            false,
            true,
        )?;
        world.set_matrix(
            obj_id,
            matrix_from_trs(vol.position, vol.rotation, vol.scale),
        )?;
        if vol.custom != [0.0; 4] {
            world.set_custom(obj_id, vol.custom)?;
        }
        let sources = vol
            .grid
            .as_ref()
            .map(|g| g.sources.clone())
            .unwrap_or_default();
        volumes.push(NativeVolume {
            object_id: obj_id,
            has_grid: grid_id.is_some(),
            sources,
        });
    }

    for proc_mesh in &scene.procedural_meshes {
        let geo_id = alloc();
        let flat_boxes: Vec<f32> = proc_mesh.boxes.iter().flatten().copied().collect();
        world.set_proc_geometry(
            geo_id,
            String::from(proc_mesh.function),
            flat_boxes,
            proc_mesh.data.clone(),
        )?;
        let obj_id = alloc();
        let mat_ids = proc_mesh
            .materials
            .iter()
            .map(|id| materials[id.0])
            .collect();
        world.set_object(
            obj_id,
            String::from(proc_mesh.name),
            None,
            rt_world::Kind::Procedural {
                geometry: geo_id,
                materials: mat_ids,
            },
            proc_mesh.cast_shadow,
            true,
        )?;
        world.set_matrix(
            obj_id,
            matrix_from_trs(proc_mesh.position, proc_mesh.rotation, proc_mesh.scale),
        )?;
        if proc_mesh.custom != [0.0; 4] {
            world.set_custom(obj_id, proc_mesh.custom)?;
        }
    }

    let mut voxels = Vec::with_capacity(scene.voxels.len());
    for vox in &scene.voxels {
        let mut grid = VoxelGrid::default();
        for edit in &vox.voxels {
            if edit.material == 0 {
                grid.set(edit.x, edit.y, edit.z, 0);
                grid.prune((edit.x >> 3, edit.y >> 3, edit.z >> 3));
            } else {
                grid.set(edit.x, edit.y, edit.z, edit.material);
            }
        }
        let matrix = matrix_from_trs(vox.position, vox.rotation, vox.scale);
        let meshed = voxel_core::greedy_mesh(
            &grid,
            vox.origin.to_array(),
            vox.voxel_size.max(1e-4),
            &mut |_, _, _| false,
        );
        let mut parts = BTreeMap::new();
        for part in meshed.parts {
            let mat_idx = part.material;
            let entry = vox.palette[(mat_idx as usize).saturating_sub(1)];
            let object_id = alloc();
            let geo_id = alloc();
            let mat_id = alloc();
            world.set_material(mat_id, voxel_material_to_desc(entry));
            world.set_geometry(geo_id, voxel_part_to_geometry(part))?;
            world.set_object(
                object_id,
                format!("{}#{mat_idx}", vox.name),
                None,
                rt_world::Kind::Mesh {
                    geometry: geo_id,
                    material: mat_id,
                    own_blas: true,
                    materials: Vec::new(),
                },
                vox.cast_shadow,
                true,
            )?;
            world.set_matrix(object_id, matrix)?;
            parts.insert(mat_idx, NativeVoxelPart { object_id, geo_id });
        }
        voxels.push(NativeVoxelObject {
            name: vox.name,
            voxel_size: vox.voxel_size,
            origin: vox.origin,
            palette: vox.palette.clone(),
            grid,
            matrix,
            cast_shadow: vox.cast_shadow,
            parts,
        });
    }

    let mut particles = Vec::with_capacity(scene.particles.len());
    for part in &scene.particles {
        let object_id = alloc();
        let material_id = materials[part.material.0];
        world.set_object(
            object_id,
            String::from(part.name),
            None,
            rt_world::Kind::Particles {
                count: part.count,
                emitter: String::from(part.emitter),
                params: part.params.clone(),
                material: material_id,
                emitter_area: part.emitter_area,
            },
            part.cast_shadow,
            true,
        )?;
        world.set_matrix(
            object_id,
            matrix_from_trs(part.position, part.rotation, part.scale),
        )?;
        if part.power != 1.0 {
            world.set_power(object_id, part.power)?;
        }
        if part.custom != [0.0; 4] {
            world.set_custom(object_id, part.custom)?;
        }
        if part.data_rows > 0 {
            let rows = part.data_rows.min(rt_world::MAX_PARTICLE_ROWS);
            let flat = pack_particle_data(part.count, rows, &part.data);
            world.set_particle_data(object_id, rows, &flat)?;
        }
        particles.push(NativeParticles {
            object_id,
            name: part.name,
            count: part.count,
            emitter: part.emitter,
            material_id,
            emitter_area: part.emitter_area,
            cast_shadow: part.cast_shadow,
            rotation: part.rotation,
            scale: part.scale,
        });
    }

    let mut gpu_particles = Vec::with_capacity(scene.gpu_particles.len());
    let mut any_voxel_collide = false;
    for gp in &scene.gpu_particles {
        any_voxel_collide |= gp.collide.voxels;
        let object_id = alloc();
        world.set_object(
            object_id,
            String::from(gp.name),
            None,
            rt_world::Kind::GpuParticles {
                capacity: gp.capacity,
                program: String::from(gp.program),
                params: gp.params.clone(),
                material: materials[gp.material.0],
                emitter_area: gp.emitter_area,
                rate: gp.rate,
                collide: convert_collide(gp.collide),
            },
            gp.cast_shadow,
            true,
        )?;
        world.set_matrix(
            object_id,
            matrix_from_trs(gp.position, gp.rotation, gp.scale),
        )?;
        if gp.power != 1.0 {
            world.set_power(object_id, gp.power)?;
        }
        if gp.custom != [0.0; 4] {
            world.set_custom(object_id, gp.custom)?;
        }
        gpu_particles.push(object_id);
    }

    if any_voxel_collide {
        world.voxel_occupancy =
            build_native_voxel_occupancy(&voxels).map(|occ| Arc::new(RwLock::new(occ)));
    }

    world.set_environment(build_environment(&scene.sky, scene.fog, sun_id, &textures));
    world.apply_sway(0.0);
    let _ = world.take_changes();
    world.grid_dirty.clear();
    world.grid_sources.clear();
    world.particle_spawns.clear();

    let tan_half_fov = ops::tan(camera.fov_deg.to_radians() * 0.5);
    let rt_camera = RtCamera::look_at(
        to_vec3(camera.position),
        to_vec3(camera.target),
        tan_half_fov,
    );

    Ok(NativeWorld {
        world,
        next_id,
        camera: rt_camera,
        stream_textures,
        pending_stream_writes: Vec::new(),
        geometries,
        objects,
        object_scales,
        instanced,
        skinned_morphs,
        lights,
        volumes,
        voxels,
        particles,
        gpu_particles,
        any_voxel_collide,
        materials,
        material_descs,
    })
}

fn apply_edits(native: &mut NativeWorld, edits: &[Edit], is_primary: bool) -> Result<()> {
    for edit in edits {
        match edit {
            Edit::MoveObject {
                object,
                position,
                rotation,
            } => {
                let id = native.objects[object.0];
                let scale = native.object_scales[object.0];
                native
                    .world
                    .set_matrix(id, matrix_from_trs(*position, *rotation, scale))?;
            }
            Edit::SetObjectVisible { object, visible } => {
                let id = native.objects[object.0];
                native.world.set_visible(id, *visible)?;
            }
            Edit::SetLightPower { light, power } => {
                let id = native.lights[light.0];
                native.world.set_power(id, *power)?;
            }
            Edit::SetMaterialColor { material, color } => {
                let id = native.materials[material.0];
                let desc = &mut native.material_descs[material.0];
                desc.color = color.to_linear_rgb();
                native.world.set_material(id, desc.clone());
            }
            Edit::SetGridSources { volume, sources } => {
                native.volumes[volume.0].sources = sources.clone();
            }
            Edit::SetVoxels { voxels, edits } => {
                let vox = &mut native.voxels[voxels.0];
                for edit in edits {
                    if edit.material == 0 {
                        vox.grid.set(edit.x, edit.y, edit.z, 0);
                        vox.grid.prune((edit.x >> 3, edit.y >> 3, edit.z >> 3));
                    } else {
                        vox.grid.set(edit.x, edit.y, edit.z, edit.material);
                    }
                }
                let meshed = voxel_core::greedy_mesh(
                    &vox.grid,
                    vox.origin.to_array(),
                    vox.voxel_size.max(1e-4),
                    &mut |_, _, _| false,
                );
                let mut old_parts = std::mem::take(&mut vox.parts);
                let mut new_parts = BTreeMap::new();
                let vox_name = vox.name;
                let vox_matrix = vox.matrix;
                let vox_cast_shadow = vox.cast_shadow;
                let vox_palette = vox.palette.clone();
                for part in meshed.parts {
                    let mat_idx = part.material;
                    let geo = voxel_part_to_geometry(part);
                    if let Some(existing) = old_parts.remove(&mat_idx) {
                        native.world.set_geometry(existing.geo_id, geo)?;
                        new_parts.insert(mat_idx, existing);
                    } else {
                        let entry = vox_palette[(mat_idx as usize).saturating_sub(1)];
                        let object_id = native.alloc_id();
                        let geo_id = native.alloc_id();
                        let mat_id = native.alloc_id();
                        native
                            .world
                            .set_material(mat_id, voxel_material_to_desc(entry));
                        native.world.set_geometry(geo_id, geo)?;
                        native.world.set_object(
                            object_id,
                            format!("{vox_name}#{mat_idx}"),
                            None,
                            rt_world::Kind::Mesh {
                                geometry: geo_id,
                                material: mat_id,
                                own_blas: true,
                                materials: Vec::new(),
                            },
                            vox_cast_shadow,
                            true,
                        )?;
                        native.world.set_matrix(object_id, vox_matrix)?;
                        new_parts.insert(mat_idx, NativeVoxelPart { object_id, geo_id });
                    }
                }
                for stale in old_parts.into_values() {
                    native.world.remove(stale.object_id);
                    native.world.drop_geometry(stale.geo_id);
                }
                native.voxels[voxels.0].parts = new_parts;
                if native.any_voxel_collide {
                    refresh_native_voxel_occupancy(&mut native.world, &native.voxels);
                }
            }
            Edit::UpdateShape { shape, new_shape } => {
                let geo_id = native.geometries[shape.0];
                native
                    .world
                    .set_geometry(geo_id, build_geometry(*new_shape))?;
            }
            Edit::UpdateParticles {
                particles,
                params,
                position,
                power,
                custom,
            } => {
                let part = &native.particles[particles.0];
                native.world.set_object(
                    part.object_id,
                    String::from(part.name),
                    None,
                    rt_world::Kind::Particles {
                        count: part.count,
                        emitter: String::from(part.emitter),
                        params: params.clone(),
                        material: part.material_id,
                        emitter_area: part.emitter_area,
                    },
                    part.cast_shadow,
                    true,
                )?;
                native.world.set_matrix(
                    part.object_id,
                    matrix_from_trs(*position, part.rotation, part.scale),
                )?;
                native.world.set_power(part.object_id, *power)?;
                native.world.set_custom(part.object_id, *custom)?;
            }
            Edit::UpdateInstances {
                instanced,
                count,
                matrices,
                colors,
                custom,
            } => {
                let inst = &native.instanced[instanced.0];
                let eff_count = count.unwrap_or(matrices.len() as u32).min(inst.capacity);
                let (flat_matrices, flat_colors, flat_custom) = pack_instances(
                    inst.capacity,
                    matrices,
                    colors.as_deref(),
                    custom.as_deref(),
                );
                let prev_has_colors = native
                    .world
                    .instanced
                    .get(&inst.object_id)
                    .is_some_and(|t| t.colors.is_some());
                let prev_has_custom = native
                    .world
                    .instanced
                    .get(&inst.object_id)
                    .is_some_and(|t| t.custom.is_some());
                native.world.set_instances(
                    inst.object_id,
                    eff_count,
                    Some(flat_matrices),
                    flat_colors,
                    flat_custom,
                )?;
                if prev_has_colors && colors.is_none() {
                    if let Some(table) = native.world.instanced.get_mut(&inst.object_id) {
                        table.colors = None;
                    }
                    native.world.changes.structural = true;
                }
                if prev_has_custom && custom.is_none() {
                    if let Some(table) = native.world.instanced.get_mut(&inst.object_id) {
                        table.custom = None;
                    }
                    native.world.changes.instanced.insert(inst.object_id);
                }
            }
            Edit::WriteStreamTexture { texture, rgba } => {
                let Some(st) = native.stream_textures[texture.0] else {
                    return Err(anyhow!("texture {} is not a stream texture", texture.0));
                };
                native.pending_stream_writes.push((
                    String::from(st.name),
                    st.width,
                    st.height,
                    rgba.clone(),
                ));
            }
            Edit::SetCameraPost { post } => {
                if is_primary {
                    let mut settings = native.world.settings.clone();
                    settings.overrides = post_process_to_overrides(post);
                    native.world.set_settings(settings);
                }
            }
            Edit::PoseSkinnedMorph {
                object,
                morph_weights,
                joint_transforms,
            } => {
                let sm = &native.skinned_morphs[object.0];
                let geo = deform_pillar_to_geometry(
                    &sm.pillar,
                    morph_weights,
                    &sm.inverse_bindposes,
                    joint_transforms,
                );
                native.world.set_geometry(sm.geo_id, geo)?;
            }
            Edit::UpdateParticleData {
                particles,
                rows,
                data,
            } => {
                let part = &native.particles[particles.0];
                let desired_rows = (*rows).min(rt_world::MAX_PARTICLE_ROWS);
                if desired_rows > 0 {
                    let flat = pack_particle_data(part.count, desired_rows, data);
                    native
                        .world
                        .set_particle_data(part.object_id, desired_rows, &flat)?;
                } else {
                    native.world.set_particle_data(part.object_id, 0, &[])?;
                }
            }
            Edit::SpawnGpuParticles {
                gpu_particles,
                spawns,
            } => {
                let obj_id = native.gpu_particles[gpu_particles.0];
                let mut packed = Vec::with_capacity(spawns.len() * 8);
                for &spawn in spawns {
                    packed.extend_from_slice(&pack_particle_spawn(spawn));
                }
                native.world.spawn_particles(obj_id, &packed)?;
            }
        }
    }
    Ok(())
}

fn pack_grid_source(src: GridSource) -> [f32; 12] {
    [
        src.position.x,
        src.position.y,
        src.position.z,
        src.radius,
        src.field_a[0],
        src.field_a[1],
        src.field_a[2],
        src.field_a[3],
        src.field_b[0],
        src.field_b[1],
        src.field_b[2],
        src.field_b[3],
    ]
}

fn convert_sway(sway: Sway) -> rt_world::Sway {
    rt_world::Sway {
        direction: sway.direction,
        strength: sway.strength,
        frequency: sway.frequency,
        stiffness: sway.stiffness.max(0.0),
        phase: sway.phase,
    }
}

fn convert_collide(collide: ParticleCollide) -> rt_world::ParticleCollide {
    rt_world::ParticleCollide {
        plane: collide.plane,
        voxels: collide.voxels,
        restitution: collide.restitution.clamp(0.0, 1.0),
        friction: collide.friction.clamp(0.0, 1.0),
    }
}

fn pack_particle_spawn(spawn: ParticleSpawn) -> [f32; 8] {
    [
        spawn.position.x,
        spawn.position.y,
        spawn.position.z,
        spawn.tag,
        spawn.color[0],
        spawn.color[1],
        spawn.color[2],
        spawn.color[3],
    ]
}

fn pack_particle_data(count: u32, rows: u32, data: &[[f32; 4]]) -> Vec<f32> {
    let total_rows = count as usize * rows as usize;
    let mut flat = Vec::with_capacity(total_rows * 4);
    for i in 0..total_rows {
        flat.extend_from_slice(&data.get(i).copied().unwrap_or([0.0; 4]));
    }
    flat
}

fn pack_instances(
    capacity: u32,
    matrices: &[Mat4],
    colors: Option<&[[f32; 3]]>,
    custom: Option<&[[f32; 4]]>,
) -> (Vec<f32>, Option<Vec<f32>>, Option<Vec<f32>>) {
    let cap = capacity as usize;
    let mut flat_matrices = Vec::with_capacity(cap * 16);
    for i in 0..cap {
        let m = matrices.get(i).copied().unwrap_or(Mat4::IDENTITY);
        flat_matrices.extend_from_slice(&m.to_cols_array());
    }
    let flat_colors = colors.map(|cols| {
        let mut out = Vec::with_capacity(cap * 3);
        for i in 0..cap {
            out.extend_from_slice(&cols.get(i).copied().unwrap_or([1.0, 1.0, 1.0]));
        }
        out
    });
    let flat_custom = custom.map(|cust| {
        let mut out = Vec::with_capacity(cap * 4);
        for i in 0..cap {
            out.extend_from_slice(&cust.get(i).copied().unwrap_or([0.0; 4]));
        }
        out
    });
    (flat_matrices, flat_colors, flat_custom)
}

fn deform_pillar_to_geometry(
    pillar: &SkinnedPillarMesh,
    morph_weights: &[f32],
    inverse_bindposes: &[Mat4],
    joint_transforms: &[(Vec3, Quat, Vec3)],
) -> rt_world::Geometry {
    let vcount = pillar.positions.len();
    let mut posed_positions: Vec<Vec3> = pillar
        .positions
        .iter()
        .map(|&p| Vec3::from_array(p))
        .collect();
    let mut posed_normals: Vec<Vec3> = pillar
        .normals
        .iter()
        .map(|&n| Vec3::from_array(n))
        .collect();

    let target_count = pillar.morph_deltas.len() / vcount.max(1);
    for (target_idx, &weight) in morph_weights.iter().take(target_count).enumerate() {
        if weight == 0.0 || !weight.is_finite() {
            continue;
        }
        let base = target_idx * vcount;
        for v in 0..vcount {
            let (dp, dn) = pillar.morph_deltas[base + v];
            posed_positions[v] += dp * weight;
            posed_normals[v] += dn * weight;
        }
    }
    for n in &mut posed_normals {
        *n = n.normalize_or(Vec3::Y);
    }

    let joint_count = joint_transforms.len().min(inverse_bindposes.len());
    if joint_count > 0 {
        let joints: Vec<Mat4> = joint_transforms
            .iter()
            .zip(inverse_bindposes.iter())
            .map(|(&(pos, rot, scale), &ibp)| {
                Mat4::from_scale_rotation_translation(scale, rot, pos) * ibp
            })
            .collect();
        for v in 0..vcount {
            let idx = pillar.joint_indices[v];
            let w = pillar.joint_weights[v];
            let mut skin = Mat4::ZERO;
            let mut weight_sum = 0.0f32;
            for k in 0..4 {
                let wk = w[k];
                let ji = idx[k] as usize;
                if wk != 0.0 && wk.is_finite() && ji < joints.len() {
                    skin += joints[ji] * wk;
                    weight_sum += wk;
                }
            }
            if weight_sum.abs() <= 1e-6 {
                skin = Mat4::IDENTITY;
            }
            posed_positions[v] = skin.transform_point3(posed_positions[v]);
            let upper = Mat3::from_mat4(skin);
            let normal_mat = if upper.determinant().abs() > 1e-12 {
                upper.inverse().transpose()
            } else {
                upper
            };
            posed_normals[v] = (normal_mat * posed_normals[v]).normalize_or(Vec3::Y);
        }
    }

    let mut positions = Vec::with_capacity(vcount * 3);
    for p in posed_positions {
        positions.extend_from_slice(&p.to_array());
    }
    let mut normals = Vec::with_capacity(vcount * 3);
    for n in posed_normals {
        normals.extend_from_slice(&n.to_array());
    }
    let mut uvs = Vec::with_capacity(vcount * 2);
    for uv in &pillar.uvs {
        uvs.push(uv[0]);
        uvs.push(1.0 - uv[1]);
    }
    rt_world::Geometry {
        positions,
        normals,
        uvs,
        indices: pillar.indices.clone(),
        groups: Vec::new(),
        colors: Vec::new(),
    }
}

fn build_native_voxel_occupancy(voxels: &[NativeVoxelObject]) -> Option<rt_world::Occupancy> {
    const MAX_OCCUPANCY_WORDS: usize = 1 << 24;
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    let mut cell = f32::MAX;
    for vox in voxels {
        let Some((blo, bhi)) = vox.grid.bounds() else {
            continue;
        };
        let size = vox.voxel_size.max(1e-4);
        let local_lo = vox.origin + Vec3::new(blo[0] as f32, blo[1] as f32, blo[2] as f32) * size;
        let local_hi = vox.origin + Vec3::new(bhi[0] as f32, bhi[1] as f32, bhi[2] as f32) * size;
        let mat = Mat4::from_cols_array(&vox.matrix.to_cols_array());
        for c in 0..8 {
            let corner = Vec3::new(
                if (c & 1) == 0 { local_lo.x } else { local_hi.x },
                if (c & 2) == 0 { local_lo.y } else { local_hi.y },
                if (c & 4) == 0 { local_lo.z } else { local_hi.z },
            );
            let world_p = mat.transform_point3(corner);
            lo = lo.min(world_p);
            hi = hi.max(world_p);
        }
        let sx = mat.x_axis.truncate().length();
        let sy = mat.y_axis.truncate().length();
        let sz = mat.z_axis.truncate().length();
        let min_scale = sx.min(sy).min(sz).max(1e-3);
        cell = cell.min((size * min_scale).max(1e-3));
    }
    if lo.x > hi.x || !cell.is_finite() {
        return None;
    }
    let (origin, dims) = loop {
        let origin = lo - Vec3::splat(cell);
        let n = ((hi + Vec3::splat(cell) - origin) / cell).ceil();
        let dims = [
            n.x.max(1.0) as u32,
            n.y.max(1.0) as u32,
            n.z.max(1.0) as u32,
        ];
        let words = (dims[0] as usize)
            .div_ceil(32)
            .saturating_mul(dims[1] as usize)
            .saturating_mul(dims[2] as usize);
        if words <= MAX_OCCUPANCY_WORDS {
            break (origin, dims);
        }
        cell *= 2.0;
    };
    let row_words = (dims[0] as usize).div_ceil(32);
    let mut words = vec![0u32; row_words * dims[1] as usize * dims[2] as usize];
    let n_i32 = dims.map(|v| v as i32);
    for vox in voxels {
        if vox.grid.bricks.is_empty() {
            continue;
        }
        let size = vox.voxel_size.max(1e-4);
        let mat = Mat4::from_cols_array(&vox.matrix.to_cols_array());
        let to_cells = |p: Vec3| (mat.transform_point3(vox.origin + p * size) - origin) / cell;
        let base = to_cells(Vec3::splat(0.5));
        let ax = to_cells(Vec3::new(1.5, 0.5, 0.5)) - base;
        let ay = to_cells(Vec3::new(0.5, 1.5, 0.5)) - base;
        let az = to_cells(Vec3::new(0.5, 0.5, 1.5)) - base;
        for (bk, br) in &vox.grid.bricks {
            let b0 = Vec3::new(bk.0 as f32, bk.1 as f32, bk.2 as f32) * 8.0;
            for (v, &m) in br.iter().enumerate() {
                if m == 0 {
                    continue;
                }
                let p = b0 + Vec3::new((v & 7) as f32, ((v >> 3) & 7) as f32, (v >> 6) as f32);
                let q = (base + ax * p.x + ay * p.y + az * p.z).floor();
                let c = [q.x as i32, q.y as i32, q.z as i32];
                if c[0] < 0
                    || c[0] >= n_i32[0]
                    || c[1] < 0
                    || c[1] >= n_i32[1]
                    || c[2] < 0
                    || c[2] >= n_i32[2]
                {
                    continue;
                }
                let w = (c[1] as usize * dims[2] as usize + c[2] as usize) * row_words
                    + c[0] as usize / 32;
                words[w] |= 1u32 << (c[0] as u32 % 32);
            }
        }
    }
    Some(rt_world::Occupancy {
        origin: origin.to_array(),
        cell,
        dims,
        words,
        dirty: Vec::new(),
    })
}

fn diff_occupancy_words(old: &[u32], new: &[u32]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut start: Option<usize> = None;
    for (i, (&a, &b)) in old.iter().zip(new.iter()).enumerate() {
        if a != b {
            if start.is_none() {
                start = Some(i);
            }
        } else if let Some(s) = start.take() {
            ranges.push((s, i));
        }
    }
    if let Some(s) = start {
        ranges.push((s, new.len()));
    }
    ranges
}

fn refresh_native_voxel_occupancy(world: &mut RtWorld, voxels: &[NativeVoxelObject]) {
    match build_native_voxel_occupancy(voxels) {
        Some(new_occ) => {
            let mut replace_with = Some(new_occ);
            if let Some(existing_arc) = &world.voxel_occupancy {
                let mut existing = existing_arc
                    .write()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let candidate = replace_with.as_ref().unwrap();
                if existing.origin == candidate.origin
                    && existing.cell == candidate.cell
                    && existing.dims == candidate.dims
                    && existing.words.len() == candidate.words.len()
                {
                    let candidate = replace_with.take().unwrap();
                    let dirty = diff_occupancy_words(&existing.words, &candidate.words);
                    if !dirty.is_empty() {
                        existing.words = candidate.words;
                        existing.dirty = dirty;
                    }
                }
            }
            if let Some(new_occ) = replace_with {
                world.voxel_occupancy = Some(Arc::new(RwLock::new(new_occ)));
                world.changes.structural = true;
            }
        }
        None => {
            if world.voxel_occupancy.take().is_some() {
                world.changes.structural = true;
            }
        }
    }
}

fn json_f32(v: f32) -> Option<serde_json::Value> {
    serde_json::Number::from_f64(f64::from(v)).map(serde_json::Value::Number)
}

fn insert_f32(map: &mut serde_json::Map<String, serde_json::Value>, key: &str, v: Option<f32>) {
    if let Some(num) = v.and_then(json_f32) {
        map.insert(String::from(key), num);
    }
}

fn insert_rgb(
    map: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    v: Option<[f32; 3]>,
) {
    let Some(rgb) = v else {
        return;
    };
    if let (Some(r), Some(g), Some(b)) = (json_f32(rgb[0]), json_f32(rgb[1]), json_f32(rgb[2])) {
        map.insert(String::from(key), serde_json::Value::Array(vec![r, g, b]));
    }
}

fn post_process_to_overrides(post: &PostProcess) -> Option<serde_json::Value> {
    let mut post_map = serde_json::Map::new();
    if let Some(op) = post.tonemapper {
        let name = match op {
            ToneOperator::UeFilmic => "ue-filmic",
            ToneOperator::Linear => "linear",
            ToneOperator::Reinhard => "reinhard",
            ToneOperator::Cineon => "cineon",
            ToneOperator::AcesFilmic => "aces-filmic",
            ToneOperator::Agx => "agx",
            ToneOperator::Neutral => "neutral",
        };
        let mut tm = serde_json::Map::new();
        tm.insert(
            String::from("type"),
            serde_json::Value::String(String::from(name)),
        );
        post_map.insert(String::from("tonemapper"), serde_json::Value::Object(tm));
    }
    if let Some(ColorGrading {
        expand_gamut,
        blue_correction,
        white_temp,
        white_tint,
        saturation,
        contrast,
        shadows_gain,
        highlights_gain,
    }) = post.color_grading
    {
        let mut m = serde_json::Map::new();
        insert_f32(&mut m, "expandGamut", expand_gamut);
        insert_f32(&mut m, "blueCorrection", blue_correction);
        insert_f32(&mut m, "whiteTemp", white_temp);
        insert_f32(&mut m, "whiteTint", white_tint);
        insert_rgb(&mut m, "saturation", saturation);
        insert_rgb(&mut m, "contrast", contrast);
        insert_rgb(&mut m, "shadowsGain", shadows_gain);
        insert_rgb(&mut m, "highlightsGain", highlights_gain);
        if !m.is_empty() {
            post_map.insert(String::from("colorGrading"), serde_json::Value::Object(m));
        }
    }
    if let Some(Bloom {
        intensity,
        threshold,
        size_scale,
    }) = post.bloom.as_ref()
    {
        let mut m = serde_json::Map::new();
        insert_f32(&mut m, "intensity", *intensity);
        insert_f32(&mut m, "threshold", *threshold);
        insert_f32(&mut m, "sizeScale", *size_scale);
        if !m.is_empty() {
            post_map.insert(String::from("bloom"), serde_json::Value::Object(m));
        }
    }
    insert_f32(&mut post_map, "vignette", post.vignette);
    insert_f32(
        &mut post_map,
        "chromaticAberration",
        post.chromatic_aberration,
    );
    if let Some(LensFlare {
        intensity,
        threshold,
        ghost_dispersal,
        halo_radius,
        chroma_shift,
    }) = post.lens_flare
    {
        let mut m = serde_json::Map::new();
        insert_f32(&mut m, "intensity", intensity);
        insert_f32(&mut m, "threshold", threshold);
        insert_f32(&mut m, "ghostDispersal", ghost_dispersal);
        insert_f32(&mut m, "haloRadius", halo_radius);
        insert_f32(&mut m, "chromaShift", chroma_shift);
        if !m.is_empty() {
            post_map.insert(String::from("lensFlare"), serde_json::Value::Object(m));
        }
    }
    if let Some(shaders) = &post.shaders {
        let arr = shaders
            .iter()
            .map(|s| {
                let mut obj = serde_json::Map::new();
                obj.insert(
                    String::from("id"),
                    serde_json::Value::String(String::from(s.id)),
                );
                let params: Vec<serde_json::Value> =
                    s.params.iter().copied().filter_map(json_f32).collect();
                obj.insert(String::from("params"), serde_json::Value::Array(params));
                serde_json::Value::Object(obj)
            })
            .collect();
        post_map.insert(String::from("shaders"), serde_json::Value::Array(arr));
    }
    if post_map.is_empty() {
        return None;
    }
    let mut root = serde_json::Map::new();
    root.insert(String::from("post"), serde_json::Value::Object(post_map));
    Some(serde_json::Value::Object(root))
}

fn voxel_material_to_desc(entry: VoxelMaterial) -> desc::Material {
    let has_emissive = entry.emissive.iter().any(|&c| c > 0.0);
    desc::Material {
        name: String::from("bevy_threert_voxel"),
        color: entry.color.to_linear_rgb(),
        opacity: 1.0,
        metalness: entry.metallic.clamp(0.0, 1.0),
        roughness: entry.roughness.clamp(0.0, 1.0),
        emissive: entry.emissive,
        emissive_intensity: if has_emissive { 1.0 } else { 0.0 },
        map: None,
        normal_map: None,
        normal_scale: None,
        roughness_map: None,
        metalness_map: None,
        ao_map: None,
        emissive_map: None,
        specular_intensity: Some(1.0),
        clearcoat: None,
        clearcoat_roughness: None,
        transmission: None,
        transmission_map: None,
        ior: Some(1.5),
        double_sided: false,
        alpha_test: None,
        transparent: false,
        shader: None,
        vertex: None,
        unlit: false,
        vertex_colors: false,
        vertex_color_data: false,
        thin_walled: false,
        tone_mapped: true,
    }
}

fn voxel_part_to_geometry(part: MeshPart) -> rt_world::Geometry {
    let vertex_count = part.positions.len() / 3;
    rt_world::Geometry {
        positions: part.positions,
        normals: part.normals,
        uvs: vec![0.0; vertex_count * 2],
        indices: part.indices,
        groups: Vec::new(),
        colors: part.colors,
    }
}
fn to_vec3(v: Vec3) -> RtVec3 {
    RtVec3::new(v.x, v.y, v.z)
}

fn matrix_from_trs(position: Vec3, rotation: Quat, scale: Vec3) -> RtMat4 {
    RtMat4::from_scale_rotation_translation(
        to_vec3(scale),
        RtQuat::from_xyzw(rotation.x, rotation.y, rotation.z, rotation.w),
        to_vec3(position),
    )
}

fn matrix_look_at(position: Vec3, target: Vec3, up: Vec3) -> RtMat4 {
    let pos = to_vec3(position);
    let back = (pos - to_vec3(target)).normalize_or(RtVec3::Z);
    let right = to_vec3(up).cross(back).normalize_or_zero();
    let right = if right.length_squared() > 0.0 {
        right
    } else {
        back.any_orthonormal_vector()
    };
    let local_up = back.cross(right);
    RtMat4::from_cols(
        right.extend(0.0),
        local_up.extend(0.0),
        back.extend(0.0),
        pos.extend(1.0),
    )
}

fn build_material(mat: &Material, textures: &[u32]) -> desc::Material {
    let has_emissive = mat.emissive.iter().any(|&c| c > 0.0);
    let alpha_test = match mat.alpha {
        Alpha::Opaque => None,
        Alpha::Mask(threshold) => Some(threshold),
    };
    let mr_tex = mat.metallic_roughness_texture.map(|id| textures[id.0]);
    desc::Material {
        name: String::from(mat.name),
        color: mat.color.to_linear_rgb(),
        opacity: 1.0,
        metalness: mat.metalness,
        roughness: mat.roughness,
        emissive: mat.emissive,
        emissive_intensity: if has_emissive { 1.0 } else { 0.0 },
        map: mat.base_color_texture.map(|id| textures[id.0]),
        normal_map: None,
        normal_scale: None,
        roughness_map: mr_tex,
        metalness_map: mr_tex,
        ao_map: mat.occlusion_texture.map(|id| textures[id.0]),
        emissive_map: None,
        specular_intensity: Some((4.0 * mat.reflectance * mat.reflectance).clamp(0.0, 4.0)),
        clearcoat: (mat.clearcoat > 0.0).then_some(mat.clearcoat),
        clearcoat_roughness: (mat.clearcoat > 0.0).then_some(mat.clearcoat_roughness),
        transmission: (mat.transmission > 0.0).then_some(mat.transmission),
        transmission_map: None,
        ior: Some(mat.ior),
        double_sided: mat.double_sided,
        alpha_test,
        transparent: false,
        shader: mat.material_fn.as_ref().map(|mf| desc::ShaderRef {
            id: String::from(mf.name),
            params: mf.params.clone(),
            textures: Vec::new(),
        }),
        vertex: None,
        unlit: false,
        vertex_colors: false,
        vertex_color_data: false,
        thin_walled: false,
        tone_mapped: true,
    }
}

fn build_environment(
    sky: &Sky,
    fog: Option<Fog>,
    sun_id: Option<u32>,
    textures: &[u32],
) -> desc::Environment {
    let sky = match sky {
        Sky::Color { color, intensity } => desc::Sky::Color {
            color: color.to_linear_rgb(),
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
        } => desc::Sky::Atmosphere {
            sun: sun_id,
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
        } => desc::Sky::Gradient {
            zenith: zenith.to_linear_rgb(),
            horizon: horizon.to_linear_rgb(),
            ground: ground.to_linear_rgb(),
            intensity: *intensity,
            horizon_exponent: *horizon_exponent,
            glow: glow.map(
                |SkyGlow {
                     color,
                     intensity,
                     height,
                     width,
                     power,
                 }| desc::SkyGlow {
                    color: color.to_linear_rgb(),
                    intensity,
                    height,
                    width,
                    power,
                },
            ),
            clouds: clouds.as_ref().map(|c: &SkyClouds| desc::SkyClouds {
                coverage: c.coverage,
                color: c.color.to_linear_rgb(),
                scale: c.scale,
                seed: c.seed,
                map: c.map.map(|id| textures[id.0]),
                threshold: c.threshold,
                gain: c.gain,
                projection: c.projection,
                bias: c.bias,
                fade: c.fade,
            }),
            sky_light_intensity: 1.0,
        },
    };
    desc::Environment {
        sky,
        fog: fog.map(|f| desc::Fog {
            density: f.density,
            height_falloff: f.height_falloff,
            height: f.height,
            color: f.color.to_linear_rgb(),
            intensity: f.intensity,
            start_distance: f.start_distance,
            max_opacity: f.max_opacity,
            volumetric: f.volumetric.map(|v| desc::Volumetric {
                scattering: v.scattering,
                anisotropy: v.anisotropy,
                extinction_scale: v.extinction_scale,
                albedo: v.albedo.map(crate::scene::Rgb::to_linear_rgb),
                distance: v.distance,
            }),
        }),
        background: None,
        wetness: 0.0,
        rain: 0.0,
        cloud_cover: 0.0,
    }
}

/// Builds geometry matching `@threert/scene` (`packages/scene/src/geometry.ts`) with
/// `three.js` UV orientation (`v = 1` at top, `v = 0` at bottom).
fn build_geometry(shape: Shape) -> rt_world::Geometry {
    match shape {
        Shape::Box {
            width,
            height,
            depth,
        } => box_geometry(width, height, depth),
        Shape::GroundPlane { width, depth } => ground_plane_geometry(width, depth),
        Shape::Quad { width, height } => plane_geometry(width, height),
        Shape::Sphere {
            radius,
            sectors,
            stacks,
        } => sphere_geometry(radius, sectors, stacks),
        Shape::WaveGrid {
            width,
            depth,
            segs_x,
            segs_z,
            amplitude,
            phase,
        } => {
            let data = build_wave_grid_data(width, depth, segs_x, segs_z, amplitude, phase);
            let mut positions = Vec::with_capacity(data.positions.len() * 3);
            for p in data.positions {
                positions.extend_from_slice(&p);
            }
            let mut normals = Vec::with_capacity(data.normals.len() * 3);
            for n in data.normals {
                normals.extend_from_slice(&n);
            }
            let mut uvs = Vec::with_capacity(data.uvs.len() * 2);
            for uv in data.uvs {
                uvs.push(uv[0]);
                uvs.push(1.0 - uv[1]);
            }
            rt_world::Geometry {
                positions,
                normals,
                uvs,
                indices: data.indices,
                groups: Vec::new(),
                colors: Vec::new(),
            }
        }
    }
}

fn box_geometry(width: f32, height: f32, depth: f32) -> rt_world::Geometry {
    let mut positions = Vec::with_capacity(24 * 3);
    let mut normals = Vec::with_capacity(24 * 3);
    let mut uvs = Vec::with_capacity(24 * 2);
    let mut indices = Vec::with_capacity(36);

    let mut add_plane =
        |u: usize, v: usize, w: usize, udir: f32, vdir: f32, pw: f32, ph: f32, pd: f32| {
            let base = (positions.len() / 3) as u32;
            let (hw, hh, hd) = (pw * 0.5, ph * 0.5, pd * 0.5);
            for iy in 0..2 {
                let y = iy as f32 * ph - hh;
                for ix in 0..2 {
                    let x = ix as f32 * pw - hw;
                    let mut p = [0.0f32; 3];
                    p[u] = x * udir;
                    p[v] = y * vdir;
                    p[w] = hd;
                    positions.extend_from_slice(&p);
                    let mut n = [0.0f32; 3];
                    n[w] = if pd > 0.0 { 1.0 } else { -1.0 };
                    normals.extend_from_slice(&n);
                    uvs.extend_from_slice(&[ix as f32, 1.0 - iy as f32]);
                }
            }
            indices.extend_from_slice(&[base, base + 2, base + 1, base + 2, base + 3, base + 1]);
        };

    add_plane(2, 1, 0, -1.0, -1.0, depth, height, width); // +X
    add_plane(2, 1, 0, 1.0, -1.0, depth, height, -width); // -X
    add_plane(0, 2, 1, 1.0, 1.0, width, depth, height); // +Y
    add_plane(0, 2, 1, 1.0, -1.0, width, depth, -height); // -Y
    add_plane(0, 1, 2, 1.0, -1.0, width, height, depth); // +Z
    add_plane(0, 1, 2, -1.0, -1.0, width, height, -depth); // -Z

    rt_world::Geometry {
        positions,
        normals,
        uvs,
        indices,
        groups: Vec::new(),
        colors: Vec::new(),
    }
}

fn plane_geometry(width: f32, height: f32) -> rt_world::Geometry {
    let (hw, hh) = (width * 0.5, height * 0.5);
    rt_world::Geometry {
        positions: vec![
            -hw, hh, 0.0, // top-left
            hw, hh, 0.0, // top-right
            -hw, -hh, 0.0, // bottom-left
            hw, -hh, 0.0, // bottom-right
        ],
        normals: vec![0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0],
        // three.js convention: v = 1 at top, v = 0 at bottom.
        uvs: vec![0.0, 1.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.0],
        indices: vec![0, 2, 1, 2, 3, 1],
        groups: Vec::new(),
        colors: Vec::new(),
    }
}

fn ground_plane_geometry(width: f32, depth: f32) -> rt_world::Geometry {
    let mut geo = plane_geometry(width, depth);
    let rot = RtQuat::from_rotation_x(-FRAC_PI_2);
    for p in geo.positions.as_chunks_mut::<3>().0 {
        let v = rot * RtVec3::new(p[0], p[1], p[2]);
        p.copy_from_slice(&v.to_array());
    }
    for n in geo.normals.as_chunks_mut::<3>().0 {
        let v = rot * RtVec3::new(n[0], n[1], n[2]);
        n.copy_from_slice(&v.to_array());
    }
    geo
}

fn sphere_geometry(radius: f32, sectors: u32, stacks: u32) -> rt_world::Geometry {
    let ws = sectors.max(3) as usize;
    let hs = stacks.max(2) as usize;
    let mut positions = Vec::with_capacity((ws + 1) * (hs + 1) * 3);
    let mut normals = Vec::with_capacity((ws + 1) * (hs + 1) * 3);
    let mut uvs = Vec::with_capacity((ws + 1) * (hs + 1) * 2);
    let mut indices = Vec::with_capacity(ws * hs * 6);

    let mut grid = Vec::with_capacity(hs + 1);
    let mut idx = 0u32;
    for iy in 0..=hs {
        let v = iy as f32 / hs as f32;
        let u_offset = if iy == 0 {
            0.5 / ws as f32
        } else if iy == hs {
            -0.5 / ws as f32
        } else {
            0.0
        };
        let theta = v * PI;
        let mut row = Vec::with_capacity(ws + 1);
        for ix in 0..=ws {
            let u = ix as f32 / ws as f32;
            let phi = u * 2.0 * PI;
            let x = -radius * ops::cos(phi) * ops::sin(theta);
            let y = radius * ops::cos(theta);
            let z = radius * ops::sin(phi) * ops::sin(theta);
            positions.extend_from_slice(&[x, y, z]);
            let inv_len = 1.0 / (x * x + y * y + z * z).sqrt().max(1e-8);
            normals.extend_from_slice(&[x * inv_len, y * inv_len, z * inv_len]);
            uvs.extend_from_slice(&[u + u_offset, 1.0 - v]);
            row.push(idx);
            idx += 1;
        }
        grid.push(row);
    }

    for iy in 0..hs {
        for ix in 0..ws {
            let a = grid[iy][ix + 1];
            let b = grid[iy][ix];
            let c = grid[iy + 1][ix];
            let d = grid[iy + 1][ix + 1];
            if iy != 0 {
                indices.extend_from_slice(&[a, b, d]);
            }
            if iy != hs - 1 {
                indices.extend_from_slice(&[b, c, d]);
            }
        }
    }

    rt_world::Geometry {
        positions,
        normals,
        uvs,
        indices,
        groups: Vec::new(),
        colors: Vec::new(),
    }
}

fn save_bgra_png(path: &Path, bgra: &[u8], width: u32, height: u32) -> Result<()> {
    let expected = (width as usize) * (height as usize) * 4;
    if bgra.len() < expected {
        return Err(anyhow!(
            "BGRA buffer too small: {} bytes for {}x{}",
            bgra.len(),
            width,
            height
        ));
    }
    let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3);
    for px in bgra[..expected].as_chunks::<4>().0 {
        rgb.push(px[2]);
        rgb.push(px[1]);
        rgb.push(px[0]);
    }
    let img = image::RgbImage::from_raw(width, height, rgb)
        .ok_or_else(|| anyhow!("failed to construct {width}x{height} RgbImage"))?;
    img.save(path)
        .with_context(|| format!("failed to write {}", path.display()))
}

fn linear_to_srgb_u8(v: f32) -> u8 {
    let c = v.clamp(0.0, 1.0);
    let srgb = if c < 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * ops::powf(c, 1.0 / 2.4) - 0.055
    };
    (srgb.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn save_linear_hdr_png(
    path: &Path,
    hdr_rgb: &[f32],
    exposure: f32,
    width: u32,
    height: u32,
) -> Result<()> {
    let expected = (width as usize) * (height as usize) * 3;
    if hdr_rgb.len() < expected {
        return Err(anyhow!(
            "HDR RGB buffer too small: {} floats for {}x{}",
            hdr_rgb.len(),
            width,
            height
        ));
    }
    let mut rgb = Vec::with_capacity(expected);
    for &raw in &hdr_rgb[..expected] {
        let sanitized = if raw.is_finite() && raw.abs() < 1e30 {
            raw.max(0.0)
        } else {
            0.0
        };
        rgb.push(linear_to_srgb_u8(sanitized * exposure));
    }
    let img = image::RgbImage::from_raw(width, height, rgb)
        .ok_or_else(|| anyhow!("failed to construct {width}x{height} RgbImage"))?;
    img.save(path)
        .with_context(|| format!("failed to write {}", path.display()))
}
