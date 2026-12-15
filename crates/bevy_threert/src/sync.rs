//! Incremental ECS and asset synchronization from Bevy's main world into `threert_render::world::World`.

use alloc::{
    collections::{BTreeMap, BTreeSet},
    format,
    string::String,
    sync::Arc,
    vec::Vec,
};
use bevy_asset::{AssetEvent, AssetId, Assets, Handle};
use bevy_camera::{visibility::InheritedVisibility, Camera};
use bevy_ecs::{
    change_detection::{DetectChanges, Ref, Tick},
    component::Component,
    entity::Entity,
    message::MessageReader,
    name::Name,
    query::{Added, Changed, Has, Or},
    resource::Resource,
    system::{Commands, Query, Res, ResMut, SystemParam},
};
use bevy_image::Image;
use bevy_light::{DirectionalLight, PointLight, SpotLight};
use bevy_math::Mat4;
use bevy_mesh::{
    morph::{MeshMorphWeights, MorphWeights},
    skinning::{SkinnedMesh, SkinnedMeshInverseBindposes},
    Mesh,
};
use bevy_pbr::{MeshMaterial3d, StandardMaterial};
use bevy_platform::{
    collections::{HashMap, HashSet},
    sync::Mutex,
};
use bevy_render::{
    sync_world::RenderEntity,
    view::{DebandDither, Msaa, Tonemapping},
    Extract,
};
use bevy_time::Time;
use bevy_transform::components::GlobalTransform;
use std::{path::PathBuf, sync::RwLock};
use threert_render::{desc, glam::Mat4 as RtMat4, voxel_core, world};
use tracing::warn;

use crate::{
    components::{
        ThreeRtAssetRoot, ThreeRtCamera, ThreeRtCastShadow, ThreeRtCustomData, ThreeRtDensityGrid,
        ThreeRtDof, ThreeRtDynamicGeometry, ThreeRtEnvironment, ThreeRtExposure,
        ThreeRtGpuParticles, ThreeRtInstanceGeometry, ThreeRtInstancedMesh, ThreeRtMaterialFn,
        ThreeRtMesh3d, ThreeRtOutputMode, ThreeRtParticleCollide, ThreeRtParticleData,
        ThreeRtParticleProgramSource, ThreeRtParticles, ThreeRtPickRequest, ThreeRtPickRequests,
        ThreeRtPickResult, ThreeRtPickResults, ThreeRtPostProcess, ThreeRtPower, ThreeRtPreset,
        ThreeRtProceduralMesh, ThreeRtQuality, ThreeRtReconstruction, ThreeRtRectLight,
        ThreeRtShaderSource, ThreeRtShaders, ThreeRtStreamTextures, ThreeRtSun, ThreeRtSway,
        ThreeRtVolume, ThreeRtVolumeShape, ThreeRtVoxelPaletteEntry, ThreeRtVoxels,
    },
    convert::{
        build_voxel_occupancy, default_environment, deform_mesh_to_geometry, diff_occupancy_words,
        directional_light_to_desc, environment_to_desc, fallback_material,
        global_transform_to_threert_mat4, image_to_rgba8, image_to_stream_texture,
        image_to_texture, material_to_desc, mesh_to_geometry, particle_collide_to_threert,
        point_light_to_desc, rect_light_to_desc, spot_light_to_desc, sway_to_threert,
        voxel_mesh_part_to_geometry, voxel_palette_entry_to_desc,
    },
};

/// Reserved `ThreeRT` object ID for the active camera descriptor (`World::settings.camera`).
pub(crate) const CAMERA_OBJECT_ID: u32 = 1;

/// Reserved `ThreeRT` material ID for entities whose `StandardMaterial` is not loaded yet.
const FALLBACK_MATERIAL_ID: u32 = 2;

/// Shared thread-safe inbox passing completed ray-pick results from the render world back to
/// [`ThreeRtPickResults`] in the main world.
#[derive(Resource, Clone, Default)]
pub(crate) struct ThreeRtPickInbox(pub Arc<Mutex<Vec<ThreeRtPickResult>>>);

/// Render-world copy of a [`ThreeRtCamera`] attached to the corresponding camera `RenderEntity`.
#[derive(Component, Clone, Debug)]
pub(crate) struct ExtractedThreeRtCamera {
    pub main_entity: Entity,
    pub spp: u32,
    pub bounces: u32,
    pub quality: ThreeRtQuality,
    pub reconstruction: ThreeRtReconstruction,
    pub output_mode: ThreeRtOutputMode,
    pub preset: ThreeRtPreset,
    pub post: ThreeRtPostProcess,
    pub exposure: ThreeRtExposure,
    pub dof: Option<ThreeRtDof>,
    pub rays: bool,
    pub reset_history: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum CustomMaterialKind {
    Mesh,
    Instanced,
    Particles,
    GpuParticles,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum MaterialKey {
    Shared(AssetId<StandardMaterial>, bool),
    Custom(Entity, CustomMaterialKind),
}

struct SyncedStreamTexture {
    name: String,
    width: u32,
    height: u32,
    srgb: bool,
    wrap: bool,
}

struct SyncedMeshEntity {
    object_id: u32,
    name: String,
    geo_id: u32,
    deformed_geo: bool,
    mesh_asset_id: AssetId<Mesh>,
    mat_id: u32,
    own_blas: bool,
    cast_shadow: bool,
    matrix: RtMat4,
    visible: bool,
    power: f32,
    custom: [f32; 4],
    sway: Option<ThreeRtSway>,
    last_morph_weights: Vec<f32>,
    last_joint_matrices: Vec<Mat4>,
    seen_gen: u64,
}

type ProcGeoSpec = (String, Vec<[f32; 6]>, Vec<u32>, Option<String>);

struct SyncedInstancedEntity {
    object_id: u32,
    name: String,
    geo_id: u32,
    procedural: bool,
    proc_geo_spec: Option<ProcGeoSpec>,
    mat_ids: Vec<u32>,
    capacity: u32,
    cast_shadow: bool,
    matrix: RtMat4,
    visible: bool,
    power: f32,
    custom: [f32; 4],
    sway: Option<ThreeRtSway>,
    changed_tick: Tick,
    has_colors: bool,
    has_custom: bool,
    seen_gen: u64,
}

struct SyncedLightEntity {
    object_id: u32,
    desc: desc::Light,
    matrix: RtMat4,
    visible: bool,
    power: f32,
    seen_gen: u64,
}

type GridSignature = (
    [u32; 3],
    u32,
    Option<String>,
    Vec<f32>,
    Option<(usize, u64)>,
);

struct SyncedVolumeEntity {
    object_id: u32,
    spec: ThreeRtVolume,
    grid_id: Option<u32>,
    grid_changed_tick: Option<Tick>,
    grid_signature: Option<GridSignature>,
    matrix: RtMat4,
    visible: bool,
    custom: [f32; 4],
    seen_gen: u64,
}

struct SyncedVoxelPart {
    object_id: u32,
    name: String,
    geo_id: u32,
    mat_id: u32,
    palette_entry: ThreeRtVoxelPaletteEntry,
}

struct SyncedVoxelEntity {
    parts: BTreeMap<u8, SyncedVoxelPart>,
    changed_tick: Tick,
    cast_shadow: bool,
    matrix: RtMat4,
    visible: bool,
    power: f32,
    custom: [f32; 4],
    seen_gen: u64,
}

struct SyncedProcEntity {
    object_id: u32,
    name: String,
    geo_id: u32,
    spec: ThreeRtProceduralMesh,
    mat_ids: Vec<u32>,
    cast_shadow: bool,
    matrix: RtMat4,
    visible: bool,
    power: f32,
    custom: [f32; 4],
    sway: Option<ThreeRtSway>,
    seen_gen: u64,
}

struct SyncedParticleEntity {
    object_id: u32,
    name: String,
    spec: ThreeRtParticles,
    mat_id: u32,
    cast_shadow: bool,
    matrix: RtMat4,
    visible: bool,
    power: f32,
    custom: [f32; 4],
    data_rows: u32,
    data_changed_tick: Option<Tick>,
    seen_gen: u64,
}

struct SyncedGpuParticleEntity {
    object_id: u32,
    name: String,
    capacity: u32,
    program: String,
    params: Vec<f32>,
    mat_id: u32,
    emitter_area: f32,
    rate: f32,
    collide: ThreeRtParticleCollide,
    cast_shadow: bool,
    matrix: RtMat4,
    visible: bool,
    power: f32,
    custom: [f32; 4],
    seen_gen: u64,
}

/// Retained bridge between Bevy's ECS/asset handles and `ThreeRT`'s [`world::World`].
#[derive(Resource)]
pub(crate) struct ThreeRtWorldBridge {
    pub world: world::World,
    pub version: u64,
    pub frame_changes: world::Changes,
    pub frame_grid_dirty: BTreeSet<u32>,
    pub frame_grid_sources: BTreeMap<u32, Vec<f32>>,
    pub frame_particle_spawns: BTreeMap<u32, Vec<f32>>,
    pub frame_occupancy_dirty: Vec<(usize, usize)>,
    pub stream_gen: u64,
    pub frame_stream_writes: BTreeMap<String, (u32, u32, Arc<Vec<u8>>)>,
    pub latest_streams: BTreeMap<String, (u32, u32, Arc<Vec<u8>>)>,
    pub asset_root: PathBuf,
    pub pending_picks: Vec<ThreeRtPickRequest>,
    pub object_entities: HashMap<String, Entity>,
    pub elapsed_seconds: f32,
    pub delta_seconds: f32,
    pub applied_camera_settings: Option<(
        ThreeRtPreset,
        ThreeRtPostProcess,
        ThreeRtExposure,
        Option<ThreeRtDof>,
    )>,
    next_id: u32,
    seen_gen: u64,
    geometries: HashMap<AssetId<Mesh>, (u32, bool)>,
    textures: HashMap<AssetId<Image>, u32>,
    stream_textures: HashMap<AssetId<Image>, SyncedStreamTexture>,
    materials: HashMap<MaterialKey, u32>,
    pending_image_materials: HashMap<AssetId<Image>, HashSet<MaterialKey>>,
    custom_material_specs: HashMap<
        (Entity, CustomMaterialKind),
        (Option<AssetId<StandardMaterial>>, ThreeRtMaterialFn, bool),
    >,
    mesh_entities: HashMap<Entity, SyncedMeshEntity>,
    instanced_entities: HashMap<Entity, SyncedInstancedEntity>,
    light_entities: HashMap<Entity, SyncedLightEntity>,
    volume_entities: HashMap<Entity, SyncedVolumeEntity>,
    voxel_entities: HashMap<Entity, SyncedVoxelEntity>,
    voxel_occupancy_active: bool,
    proc_entities: HashMap<Entity, SyncedProcEntity>,
    particle_entities: HashMap<Entity, SyncedParticleEntity>,
    gpu_particle_entities: HashMap<Entity, SyncedGpuParticleEntity>,
    last_env: Option<desc::Environment>,
    synced_material_fns: BTreeMap<String, ThreeRtShaderSource>,
    synced_volume_fns: BTreeMap<String, ThreeRtShaderSource>,
    synced_grid_programs: BTreeMap<String, ThreeRtShaderSource>,
    synced_geometry_fns: BTreeMap<String, ThreeRtShaderSource>,
    synced_particle_fns: BTreeMap<String, ThreeRtShaderSource>,
    synced_particle_programs: BTreeMap<String, ThreeRtParticleProgramSource>,
    synced_post_fns: BTreeMap<String, ThreeRtShaderSource>,
}

impl Default for ThreeRtWorldBridge {
    fn default() -> Self {
        let mut world = world::World::default();
        let default_cam = desc::Camera {
            fov: 50.0,
            near: 0.1,
            far: 1000.0,
            exposure: desc::Exposure::Auto {
                compensation: 0.0,
                min_ev100: -2.0,
                max_ev100: 14.0,
            },
            dof: None,
        };
        if let Err(err) = world.set_object(
            CAMERA_OBJECT_ID,
            String::from("bevy_threert_camera"),
            None,
            world::Kind::Camera(default_cam),
            false,
            true,
        ) {
            warn!("bevy_threert: failed to initialize default camera object: {err}");
        }
        world.set_settings(world::Settings {
            name: String::from("bevy_threert"),
            camera: Some(CAMERA_OBJECT_ID),
            ..world::Settings::default()
        });
        world.set_material(FALLBACK_MATERIAL_ID, fallback_material());
        let _ = world.take_changes();

        Self {
            world,
            version: 0,
            frame_changes: world::Changes::default(),
            frame_grid_dirty: BTreeSet::new(),
            frame_grid_sources: BTreeMap::new(),
            frame_particle_spawns: BTreeMap::new(),
            frame_occupancy_dirty: Vec::new(),
            stream_gen: 0,
            frame_stream_writes: BTreeMap::new(),
            latest_streams: BTreeMap::new(),
            asset_root: PathBuf::from("."),
            pending_picks: Vec::new(),
            object_entities: HashMap::default(),
            elapsed_seconds: 0.0,
            delta_seconds: 0.0,
            applied_camera_settings: None,
            next_id: 3,
            seen_gen: 0,
            geometries: HashMap::default(),
            textures: HashMap::default(),
            stream_textures: HashMap::default(),
            materials: HashMap::default(),
            pending_image_materials: HashMap::default(),
            custom_material_specs: HashMap::default(),
            mesh_entities: HashMap::default(),
            instanced_entities: HashMap::default(),
            light_entities: HashMap::default(),
            volume_entities: HashMap::default(),
            voxel_entities: HashMap::default(),
            voxel_occupancy_active: false,
            proc_entities: HashMap::default(),
            particle_entities: HashMap::default(),
            gpu_particle_entities: HashMap::default(),
            last_env: None,
            synced_material_fns: BTreeMap::new(),
            synced_volume_fns: BTreeMap::new(),
            synced_grid_programs: BTreeMap::new(),
            synced_geometry_fns: BTreeMap::new(),
            synced_particle_fns: BTreeMap::new(),
            synced_particle_programs: BTreeMap::new(),
            synced_post_fns: BTreeMap::new(),
        }
    }
}

impl ThreeRtWorldBridge {
    fn alloc_id(&mut self) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.checked_add(1).expect("ThreeRT ID overflow");
        id
    }

    fn register_object_name(&mut self, name: &str, entity: Entity) {
        self.object_entities.insert(String::from(name), entity);
    }

    fn unregister_object_name(&mut self, name: &str, entity: Entity) {
        if self.object_entities.get(name) == Some(&entity) {
            self.object_entities.remove(name);
        }
    }

    fn update_object_name(
        &mut self,
        obj_id: u32,
        old_name: &mut String,
        new_name: String,
        entity: Entity,
    ) {
        if *old_name != new_name {
            self.unregister_object_name(old_name, entity);
            if let Some(obj) = self.world.objects.get_mut(&obj_id) {
                obj.name = new_name.clone();
            }
            self.register_object_name(&new_name, entity);
            *old_name = new_name;
        }
    }

    fn ensure_geometry(
        &mut self,
        handle: &Handle<Mesh>,
        meshes: &Assets<Mesh>,
    ) -> Option<(u32, bool)> {
        let asset_id = handle.id();
        if let Some(&entry) = self.geometries.get(&asset_id) {
            return Some(entry);
        }
        let mesh = meshes.get(asset_id)?;
        let geo = mesh_to_geometry(mesh)?;
        let has_colors = !geo.colors.is_empty();
        let id = self.alloc_id();
        if let Err(err) = self.world.set_geometry(id, geo) {
            warn!("bevy_threert: failed to sync mesh {asset_id:?}: {err}");
            return None;
        }
        self.geometries.insert(asset_id, (id, has_colors));
        Some((id, has_colors))
    }

    fn ensure_texture(
        &mut self,
        handle: &Handle<Image>,
        images: &Assets<Image>,
        streams: Option<&ThreeRtStreamTextures>,
    ) -> Option<u32> {
        let asset_id = handle.id();
        if let Some(&id) = self.textures.get(&asset_id) {
            return Some(id);
        }
        let image = images.get(asset_id)?;
        let id = self.alloc_id();
        if let Some(stream_name) = streams.and_then(|s| s.get(asset_id)) {
            let (tex, width, height, rgba) = image_to_stream_texture(image, stream_name)?;
            let srgb = tex.srgb;
            let wrap = tex.wrap;
            if let Err(err) = self.world.set_texture(id, tex) {
                warn!("bevy_threert: failed to sync stream image {asset_id:?}: {err}");
                return None;
            }
            self.textures.insert(asset_id, id);
            self.stream_textures.insert(
                asset_id,
                SyncedStreamTexture {
                    name: String::from(stream_name),
                    width,
                    height,
                    srgb,
                    wrap,
                },
            );
            self.latest_streams
                .insert(String::from(stream_name), (width, height, rgba));
            return Some(id);
        }
        let tex = image_to_texture(image)?;
        if let Err(err) = self.world.set_texture(id, tex) {
            warn!("bevy_threert: failed to sync image {asset_id:?}: {err}");
            return None;
        }
        self.textures.insert(asset_id, id);
        Some(id)
    }

    fn resolve_material_texture(
        &mut self,
        key: MaterialKey,
        handle: &Handle<Image>,
        images: &Assets<Image>,
        streams: Option<&ThreeRtStreamTextures>,
    ) -> Option<u32> {
        let tex = self.ensure_texture(handle, images, streams);
        if tex.is_none() {
            self.pending_image_materials
                .entry(handle.id())
                .or_default()
                .insert(key);
        }
        tex
    }

    fn ensure_shared_material(
        &mut self,
        handle: &Handle<StandardMaterial>,
        has_vertex_colors: bool,
        materials: &Assets<StandardMaterial>,
        images: &Assets<Image>,
        streams: Option<&ThreeRtStreamTextures>,
        dirty_materials: &HashSet<AssetId<StandardMaterial>>,
        dirty_material_keys: &HashSet<MaterialKey>,
    ) -> u32 {
        let asset_id = handle.id();
        let key = MaterialKey::Shared(asset_id, has_vertex_colors);
        let already_synced = self.materials.get(&key).copied();
        if let Some(id) = already_synced
            && !dirty_materials.contains(&asset_id)
            && !dirty_material_keys.contains(&key)
        {
            return id;
        }
        let Some(mat) = materials.get(asset_id) else {
            return already_synced.unwrap_or(FALLBACK_MATERIAL_ID);
        };
        let id = already_synced.unwrap_or_else(|| {
            let id = self.alloc_id();
            self.materials.insert(key, id);
            id
        });
        let desc = material_to_desc(format!("mat_{id}"), mat, None, has_vertex_colors, |img| {
            self.resolve_material_texture(key, img, images, streams)
        });
        self.world.set_material(id, desc);
        id
    }

    fn ensure_custom_material(
        &mut self,
        entity: Entity,
        kind: CustomMaterialKind,
        mat_handle: Option<&Handle<StandardMaterial>>,
        extra: &ThreeRtMaterialFn,
        has_vertex_colors: bool,
        materials: &Assets<StandardMaterial>,
        images: &Assets<Image>,
        streams: Option<&ThreeRtStreamTextures>,
        dirty_materials: &HashSet<AssetId<StandardMaterial>>,
        dirty_material_keys: &HashSet<MaterialKey>,
    ) -> u32 {
        let mat_asset_id = mat_handle.map(Handle::id);
        let key = MaterialKey::Custom(entity, kind);
        let existing_id = self.materials.get(&key).copied();
        let spec_unchanged = self.custom_material_specs.get(&(entity, kind)).is_some_and(
            |(old_mat, old_extra, old_vc)| {
                *old_mat == mat_asset_id && old_extra == extra && *old_vc == has_vertex_colors
            },
        );
        let mat_dirty = mat_asset_id.is_some_and(|id| dirty_materials.contains(&id))
            || dirty_material_keys.contains(&key);
        if let Some(id) = existing_id
            && spec_unchanged
            && !mat_dirty
        {
            return id;
        }

        let default_std = StandardMaterial::default();
        let std_mat = mat_asset_id
            .and_then(|id| materials.get(id))
            .unwrap_or(&default_std);
        let id = existing_id.unwrap_or_else(|| {
            let id = self.alloc_id();
            self.materials.insert(key, id);
            id
        });
        let desc = material_to_desc(
            format!("custom_mat_{id}"),
            std_mat,
            Some(extra),
            has_vertex_colors,
            |img| self.resolve_material_texture(key, img, images, streams),
        );
        self.world.set_material(id, desc);
        self.custom_material_specs.insert(
            (entity, kind),
            (mat_asset_id, extra.clone(), has_vertex_colors),
        );
        id
    }

    fn sync_shaders(&mut self, shaders: Option<&ThreeRtShaders>) {
        let Some(shaders) = shaders else {
            return;
        };
        for (name, src) in &shaders.material_fns {
            if self.synced_material_fns.get(name) != Some(src) {
                self.world
                    .set_shader(name, src.code.clone(), src.helpers.clone());
                self.synced_material_fns.insert(name.clone(), src.clone());
            }
        }
        for (name, src) in &shaders.volume_fns {
            if self.synced_volume_fns.get(name) != Some(src) {
                self.world
                    .set_volume_fn(name, src.code.clone(), src.helpers.clone());
                self.synced_volume_fns.insert(name.clone(), src.clone());
            }
        }
        for (name, src) in &shaders.grid_programs {
            if self.synced_grid_programs.get(name) != Some(src) {
                self.world
                    .set_grid_program(name, src.code.clone(), src.helpers.clone());
                self.synced_grid_programs.insert(name.clone(), src.clone());
            }
        }
        for (name, src) in &shaders.geometry_fns {
            if self.synced_geometry_fns.get(name) != Some(src) {
                self.world
                    .set_geometry_fn(name, src.code.clone(), src.helpers.clone());
                self.synced_geometry_fns.insert(name.clone(), src.clone());
            }
        }
        for (name, src) in &shaders.particle_fns {
            if self.synced_particle_fns.get(name) != Some(src) {
                self.world
                    .set_particle_fn(name, src.code.clone(), src.helpers.clone());
                self.synced_particle_fns.insert(name.clone(), src.clone());
            }
        }
        for (name, src) in &shaders.particle_programs {
            if self.synced_particle_programs.get(name) != Some(src) {
                self.world.set_particle_program(
                    name,
                    src.emit.clone(),
                    src.update.clone(),
                    src.helpers.clone(),
                );
                self.synced_particle_programs
                    .insert(name.clone(), src.clone());
            }
        }
        for (name, src) in &shaders.post_fns {
            if self.synced_post_fns.get(name) != Some(src) {
                self.world
                    .set_post_fn(name, src.code.clone(), src.helpers.clone());
                self.synced_post_fns.insert(name.clone(), src.clone());
            }
        }
    }

    fn sync_light_entity(
        &mut self,
        entity: Entity,
        name: String,
        desc: desc::Light,
        matrix: RtMat4,
        visible: bool,
        power: f32,
        epoch: u64,
    ) -> u32 {
        if let Some(existing) = self.light_entities.get_mut(&entity) {
            let id = existing.object_id;
            existing.seen_gen = epoch;
            if !light_eq(&existing.desc, &desc) {
                if let Err(err) = self.world.set_light(id, desc.clone()) {
                    warn!("bevy_threert: failed to update light {entity:?}: {err}");
                } else {
                    existing.desc = desc;
                }
            }
            if existing.matrix != matrix {
                if let Err(err) = self.world.set_matrix(id, matrix) {
                    warn!("bevy_threert: failed to move light {entity:?}: {err}");
                } else {
                    existing.matrix = matrix;
                }
            }
            if existing.visible != visible {
                if let Err(err) = self.world.set_visible(id, visible) {
                    warn!("bevy_threert: failed to toggle light {entity:?}: {err}");
                } else {
                    existing.visible = visible;
                }
            }
            if existing.power != power {
                if let Err(err) = self.world.set_power(id, power) {
                    warn!("bevy_threert: failed to scale light power {entity:?}: {err}");
                } else {
                    existing.power = power;
                }
            }
            return id;
        }

        let id = self.alloc_id();
        let cast_shadow = light_casts_shadow(&desc);
        if let Err(err) = self.world.set_object(
            id,
            name,
            None,
            world::Kind::Light(desc.clone()),
            cast_shadow,
            true,
        ) {
            warn!("bevy_threert: failed to add light {entity:?}: {err}");
            return id;
        }
        let _ = self.world.set_matrix(id, matrix);
        let _ = self.world.set_visible(id, visible);
        if power != 1.0 {
            let _ = self.world.set_power(id, power);
        }
        self.light_entities.insert(
            entity,
            SyncedLightEntity {
                object_id: id,
                desc,
                matrix,
                visible,
                power,
                seen_gen: epoch,
            },
        );
        id
    }
}

/// Grouped asset stores and change readers extracted during [`bevy_render::ExtractSchedule`].
#[derive(SystemParam)]
pub(crate) struct ExtractedThreeRtAssets<'w, 's> {
    meshes: Extract<'w, 's, Res<'static, Assets<Mesh>>>,
    images: Extract<'w, 's, Res<'static, Assets<Image>>>,
    materials: Extract<'w, 's, Res<'static, Assets<StandardMaterial>>>,
    mesh_events: Extract<'w, 's, MessageReader<'static, 'static, AssetEvent<Mesh>>>,
    image_events: Extract<'w, 's, MessageReader<'static, 'static, AssetEvent<Image>>>,
    material_events: Extract<'w, 's, MessageReader<'static, 'static, AssetEvent<StandardMaterial>>>,
    streams: Extract<'w, 's, Option<Res<'static, ThreeRtStreamTextures>>>,
    asset_root: Extract<'w, 's, Option<Res<'static, ThreeRtAssetRoot>>>,
    pick_requests: Extract<'w, 's, Option<Res<'static, ThreeRtPickRequests>>>,
}

/// Grouped deformation stores extracted for [`SkinnedMesh`] and [`MorphWeights`] meshes.
#[derive(SystemParam)]
pub(crate) struct ExtractedThreeRtDeform<'w, 's> {
    inverse_bindposes: Extract<'w, 's, Option<Res<'static, Assets<SkinnedMeshInverseBindposes>>>>,
    joint_transforms: Extract<'w, 's, Query<'static, 'static, &'static GlobalTransform>>,
    morph_refs: Extract<'w, 's, Query<'static, 'static, &'static MorphWeights>>,
}

/// Grouped light queries extracted during [`bevy_render::ExtractSchedule`].
#[derive(SystemParam)]
pub(crate) struct ExtractedThreeRtLights<'w, 's> {
    directional: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static DirectionalLight,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static ThreeRtPower>,
                Has<ThreeRtSun>,
                Option<&'static Name>,
            ),
        >,
    >,
    point: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static PointLight,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static ThreeRtPower>,
                Option<&'static Name>,
            ),
        >,
    >,
    spot: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static SpotLight,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static ThreeRtPower>,
                Option<&'static Name>,
            ),
        >,
    >,
    rect: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static ThreeRtRectLight,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static ThreeRtPower>,
                Option<&'static Name>,
            ),
        >,
    >,
}

/// Grouped `ThreeRT` extension queries extracted during [`bevy_render::ExtractSchedule`].
#[derive(SystemParam)]
pub(crate) struct ExtractedThreeRtExtras<'w, 's> {
    volumes: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static ThreeRtVolume,
                Option<Ref<'static, ThreeRtDensityGrid>>,
                Option<&'static ThreeRtCustomData>,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static Name>,
            ),
        >,
    >,
    voxels: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                Ref<'static, ThreeRtVoxels>,
                Option<&'static ThreeRtCastShadow>,
                Option<&'static ThreeRtPower>,
                Option<&'static ThreeRtCustomData>,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static Name>,
            ),
        >,
    >,
    procedural: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static ThreeRtProceduralMesh,
                Option<&'static ThreeRtCastShadow>,
                Option<&'static ThreeRtPower>,
                Option<&'static ThreeRtCustomData>,
                Option<&'static ThreeRtSway>,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static Name>,
            ),
        >,
    >,
    particles: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static ThreeRtParticles,
                Option<Ref<'static, ThreeRtParticleData>>,
                Option<&'static ThreeRtMaterialFn>,
                Option<&'static ThreeRtCastShadow>,
                Option<&'static ThreeRtPower>,
                Option<&'static ThreeRtCustomData>,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static Name>,
            ),
        >,
    >,
    gpu_particles: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                &'static ThreeRtGpuParticles,
                Option<&'static ThreeRtMaterialFn>,
                Option<&'static ThreeRtCastShadow>,
                Option<&'static ThreeRtPower>,
                Option<&'static ThreeRtCustomData>,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static Name>,
            ),
        >,
    >,
    instanced: Extract<
        'w,
        's,
        Query<
            'static,
            'static,
            (
                Entity,
                Ref<'static, ThreeRtInstancedMesh>,
                Option<&'static ThreeRtMaterialFn>,
                Option<&'static ThreeRtCastShadow>,
                Option<&'static ThreeRtPower>,
                Option<&'static ThreeRtCustomData>,
                Option<&'static ThreeRtSway>,
                &'static GlobalTransform,
                &'static InheritedVisibility,
                Option<&'static Name>,
            ),
        >,
    >,
}

/// Clears one-shot per-frame queues ([`ThreeRtCamera::reset_history`],
/// [`ThreeRtGpuParticles::spawns`], [`ThreeRtPickRequests`]) and publishes completed ray-pick
/// results into [`ThreeRtPickResults`] at the start of each main-world frame.
pub(crate) fn clear_threert_frame_buffers(
    mut cameras: Query<&mut ThreeRtCamera>,
    mut gpu_particles: Query<&mut ThreeRtGpuParticles>,
    pick_requests: Option<ResMut<ThreeRtPickRequests>>,
    pick_results: Option<ResMut<ThreeRtPickResults>>,
    pick_inbox: Option<Res<ThreeRtPickInbox>>,
) {
    for mut camera in &mut cameras {
        if camera.reset_history {
            camera.reset_history = false;
        }
    }
    for mut gp in &mut gpu_particles {
        if !gp.spawns.is_empty() {
            gp.spawns.clear();
        }
    }
    if let Some(mut requests) = pick_requests
        && !requests.0.is_empty()
    {
        requests.0.clear();
    }
    if let (Some(mut results), Some(inbox)) = (pick_results, pick_inbox) {
        let drained = {
            let mut guard = inbox
                .0
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            core::mem::take(&mut *guard)
        };
        if !drained.is_empty() || !results.0.is_empty() {
            results.0 = drained;
        }
    }
}

/// Synchronizes Bevy camera post-processing settings for [`ThreeRtCamera`] entities.
///
/// `Core3dPlugin` registers `Tonemapping` (`TonyMcMapface`) and `DebandDither::Enabled` as
/// required components on `Camera3d`. For [`ThreeRtOutputMode::Tonemapped`] cameras, this system
/// disables Bevy tonemapping, dithering, and MSAA so `ThreeRT`'s display-referred output is not
/// double-tonemapped. For [`ThreeRtOutputMode::LinearHdr`] cameras, it only disables MSAA and
/// preserves Bevy's tonemapping and dithering settings.
pub(crate) fn configure_threert_cameras(
    mut commands: Commands,
    cameras: Query<
        (
            Entity,
            &ThreeRtCamera,
            Option<&Tonemapping>,
            Option<&DebandDither>,
            Option<&Msaa>,
        ),
        Or<(Added<ThreeRtCamera>, Changed<ThreeRtCamera>)>,
    >,
) {
    for (entity, cam, tonemapping, dither, msaa) in &cameras {
        match cam.output_mode {
            ThreeRtOutputMode::Tonemapped => {
                if tonemapping != Some(&Tonemapping::None)
                    || dither != Some(&DebandDither::Disabled)
                    || msaa != Some(&Msaa::Off)
                {
                    commands.entity(entity).insert((
                        Tonemapping::None,
                        DebandDither::Disabled,
                        Msaa::Off,
                    ));
                }
            }
            ThreeRtOutputMode::LinearHdr => {
                if msaa != Some(&Msaa::Off) {
                    commands.entity(entity).insert(Msaa::Off);
                }
            }
        }
    }
}

/// Extracts [`ThreeRtCamera`] settings onto each active camera's render entity.
pub(crate) fn extract_threert_cameras(
    cameras: Extract<Query<(Entity, RenderEntity, &Camera, Option<&ThreeRtCamera>)>>,
    mut commands: Commands,
) {
    for (main_entity, render_entity, camera, threert_camera) in &cameras {
        let Ok(mut entity_commands) = commands.get_entity(render_entity) else {
            continue;
        };
        if let Some(cam) = threert_camera
            && camera.is_active
        {
            entity_commands.insert(ExtractedThreeRtCamera {
                main_entity,
                spp: cam.spp,
                bounces: cam.bounces,
                quality: cam.quality,
                reconstruction: cam.reconstruction,
                output_mode: cam.output_mode,
                preset: cam.preset.clone(),
                post: cam.post.clone(),
                exposure: cam.exposure,
                dof: cam.dof,
                rays: cam.rays,
                reset_history: cam.reset_history,
            });
        } else {
            entity_commands.remove::<ExtractedThreeRtCamera>();
        }
    }
}

/// Incrementally synchronizes Bevy meshes, materials, images, lights, shaders, and
/// `ThreeRT` extension components into [`ThreeRtWorldBridge`].
pub(crate) fn extract_threert_world(
    mut bridge: ResMut<ThreeRtWorldBridge>,
    time: Extract<Res<Time>>,
    shaders: Extract<Option<Res<ThreeRtShaders>>>,
    environment: Extract<Option<Res<ThreeRtEnvironment>>>,
    mut assets: ExtractedThreeRtAssets,
    deform: ExtractedThreeRtDeform,
    mesh_entities: Extract<
        Query<(
            Entity,
            &ThreeRtMesh3d,
            Option<&MeshMaterial3d<StandardMaterial>>,
            Option<&ThreeRtMaterialFn>,
            Option<&ThreeRtCastShadow>,
            Option<&ThreeRtPower>,
            Option<&ThreeRtCustomData>,
            Option<&ThreeRtSway>,
            Option<&SkinnedMesh>,
            Option<&MorphWeights>,
            Option<&MeshMorphWeights>,
            Has<ThreeRtDynamicGeometry>,
            &GlobalTransform,
            &InheritedVisibility,
            Option<&Name>,
        )>,
    >,
    lights: ExtractedThreeRtLights,
    extras: ExtractedThreeRtExtras,
) {
    let bridge = &mut *bridge;
    bridge.elapsed_seconds = time.elapsed_secs();
    bridge.delta_seconds = time.delta_secs();
    bridge.seen_gen = bridge.seen_gen.wrapping_add(1);
    let epoch = bridge.seen_gen;
    bridge.frame_stream_writes.clear();
    bridge.asset_root = assets
        .asset_root
        .as_deref()
        .map_or_else(|| PathBuf::from("."), |r| r.0.clone());
    bridge.pending_picks = assets
        .pick_requests
        .as_deref()
        .map_or_else(Vec::new, |r| r.0.clone());
    let streams = assets.streams.as_deref();

    // 1. Sync WGSL shader registrations before materials/volumes reference them.
    bridge.sync_shaders(shaders.as_deref());

    // 2. Process asset modification events.
    let mut dirty_meshes: HashSet<AssetId<Mesh>> = HashSet::default();
    for ev in assets.mesh_events.read() {
        match *ev {
            AssetEvent::Modified { id } | AssetEvent::LoadedWithDependencies { id } => {
                dirty_meshes.insert(id);
                if let Some(&(geo_id, _)) = bridge.geometries.get(&id)
                    && let Some(mesh) = assets.meshes.get(id)
                    && let Some(geo) = mesh_to_geometry(mesh)
                {
                    let has_colors = !geo.colors.is_empty();
                    if let Err(err) = bridge.world.set_geometry(geo_id, geo) {
                        warn!("bevy_threert: failed to update mesh {id:?}: {err}");
                    } else {
                        bridge.geometries.insert(id, (geo_id, has_colors));
                    }
                }
            }
            AssetEvent::Removed { id } => {
                dirty_meshes.insert(id);
                if let Some((geo_id, _)) = bridge.geometries.remove(&id) {
                    bridge.world.drop_geometry(geo_id);
                }
            }
            _ => {}
        }
    }

    // Reconcile stream registrations for already-synced textures (register/unregister/rename).
    let mut stream_transitioned: HashSet<AssetId<Image>> = HashSet::default();
    let existing_tex_ids: Vec<(AssetId<Image>, u32)> = bridge
        .textures
        .iter()
        .map(|(&id, &tid)| (id, tid))
        .collect();
    for (asset_id, tex_id) in existing_tex_ids {
        let desired_name = streams.and_then(|s| s.get(asset_id));
        let current_name = bridge
            .stream_textures
            .get(&asset_id)
            .map(|s| s.name.as_str());
        if desired_name == current_name {
            continue;
        }
        let Some(image) = assets.images.get(asset_id) else {
            continue;
        };
        if let Some(old) = bridge.stream_textures.remove(&asset_id) {
            bridge.latest_streams.remove(&old.name);
        }
        if let Some(stream_name) = desired_name {
            if let Some((tex, width, height, rgba)) = image_to_stream_texture(image, stream_name) {
                let srgb = tex.srgb;
                let wrap = tex.wrap;
                if let Err(err) = bridge.world.set_texture(tex_id, tex) {
                    warn!("bevy_threert: failed to promote image {asset_id:?} to stream: {err}");
                } else {
                    bridge.stream_textures.insert(
                        asset_id,
                        SyncedStreamTexture {
                            name: String::from(stream_name),
                            width,
                            height,
                            srgb,
                            wrap,
                        },
                    );
                    bridge.latest_streams.insert(
                        String::from(stream_name),
                        (width, height, Arc::clone(&rgba)),
                    );
                    bridge
                        .frame_stream_writes
                        .insert(String::from(stream_name), (width, height, rgba));
                    bridge.stream_gen = bridge.stream_gen.wrapping_add(1);
                    stream_transitioned.insert(asset_id);
                }
            }
        } else if let Some(tex) = image_to_texture(image) {
            if let Err(err) = bridge.world.set_texture(tex_id, tex) {
                warn!("bevy_threert: failed to revert stream image {asset_id:?}: {err}");
            } else {
                stream_transitioned.insert(asset_id);
            }
        }
    }

    let mut dirty_material_keys = HashSet::default();
    for ev in assets.image_events.read() {
        match *ev {
            AssetEvent::Added { id }
            | AssetEvent::Modified { id }
            | AssetEvent::LoadedWithDependencies { id } => {
                if !stream_transitioned.contains(&id)
                    && let Some(&tex_id) = bridge.textures.get(&id)
                    && let Some(image) = assets.images.get(id)
                {
                    if let Some(synced_stream) = bridge.stream_textures.get_mut(&id) {
                        if let Some((width, height, rgba, srgb, wrap)) = image_to_rgba8(image) {
                            if synced_stream.width == width
                                && synced_stream.height == height
                                && synced_stream.srgb == srgb
                                && synced_stream.wrap == wrap
                            {
                                let rgba = Arc::new(rgba);
                                if let Some(tex) = bridge.world.textures.get_mut(&tex_id)
                                    && let world::TextureSource::Stream { rgba: stored, .. } =
                                        &mut tex.source
                                {
                                    *stored = Arc::clone(&rgba);
                                }
                                let name = synced_stream.name.clone();
                                bridge
                                    .frame_stream_writes
                                    .insert(name.clone(), (width, height, Arc::clone(&rgba)));
                                bridge.latest_streams.insert(name, (width, height, rgba));
                                bridge.stream_gen = bridge.stream_gen.wrapping_add(1);
                            } else {
                                let name = synced_stream.name.clone();
                                let rgba = Arc::new(rgba);
                                let tex = world::Texture {
                                    source: world::TextureSource::Stream {
                                        name: name.clone(),
                                        width,
                                        height,
                                        rgba: Arc::clone(&rgba),
                                    },
                                    srgb,
                                    wrap,
                                    repeat: [1.0, 1.0],
                                    offset: [0.0, 0.0],
                                };
                                if let Err(err) = bridge.world.set_texture(tex_id, tex) {
                                    warn!(
                                        "bevy_threert: failed to resize stream image {id:?}: {err}"
                                    );
                                } else {
                                    synced_stream.width = width;
                                    synced_stream.height = height;
                                    synced_stream.srgb = srgb;
                                    synced_stream.wrap = wrap;
                                    bridge
                                        .frame_stream_writes
                                        .insert(name.clone(), (width, height, Arc::clone(&rgba)));
                                    bridge.latest_streams.insert(name, (width, height, rgba));
                                    bridge.stream_gen = bridge.stream_gen.wrapping_add(1);
                                }
                            }
                        }
                    } else if let Some(tex) = image_to_texture(image)
                        && let Err(err) = bridge.world.set_texture(tex_id, tex)
                    {
                        warn!("bevy_threert: failed to update image {id:?}: {err}");
                    }
                }
                if let Some(waiting) = bridge.pending_image_materials.remove(&id) {
                    dirty_material_keys.extend(waiting);
                }
            }
            AssetEvent::Removed { id } => {
                bridge.textures.remove(&id);
                if let Some(old) = bridge.stream_textures.remove(&id) {
                    bridge.latest_streams.remove(&old.name);
                }
                bridge.pending_image_materials.remove(&id);
            }
            _ => {}
        }
    }

    let mut dirty_materials = HashSet::default();
    for ev in assets.material_events.read() {
        match *ev {
            AssetEvent::Added { id }
            | AssetEvent::Modified { id }
            | AssetEvent::LoadedWithDependencies { id } => {
                dirty_materials.insert(id);
            }
            AssetEvent::Removed { id } => {
                bridge.materials.remove(&MaterialKey::Shared(id, false));
                bridge.materials.remove(&MaterialKey::Shared(id, true));
                dirty_materials.insert(id);
            }
            _ => {}
        }
    }

    // 3. Sync path-traced mesh entities.
    for (
        entity,
        mesh_handle,
        mat_component,
        mat_fn,
        cast_shadow,
        power,
        custom,
        sway,
        skinned_mesh,
        morph_weights_comp,
        mesh_morph_weights,
        own_blas,
        global_transform,
        inherited_visibility,
        name,
    ) in &mesh_entities
    {
        let mesh_asset_id = mesh_handle.0.id();
        let Some(mesh_asset) = assets.meshes.get(mesh_asset_id) else {
            continue;
        };

        let morph_slice: Option<&[f32]> = match mesh_morph_weights {
            Some(MeshMorphWeights::Value { weights }) => Some(weights.as_slice()),
            Some(MeshMorphWeights::Reference(target)) => deform
                .morph_refs
                .get(*target)
                .ok()
                .map(MorphWeights::weights),
            None => morph_weights_comp.map(MorphWeights::weights),
        }
        .filter(|w| !w.is_empty() && mesh_asset.has_morph_targets());

        let joint_matrices: Option<Vec<Mat4>> = skinned_mesh.and_then(|skin| {
            if mesh_asset.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT).is_none()
                || mesh_asset.attribute(Mesh::ATTRIBUTE_JOINT_INDEX).is_none()
            {
                return None;
            }
            let ibps = deform
                .inverse_bindposes
                .as_deref()
                .and_then(|store| store.get(&skin.inverse_bindposes))?;
            let count = skin.joints.len().min(ibps.len());
            if count == 0 {
                return None;
            }
            let mut mats = Vec::with_capacity(count);
            for (&joint_entity, &ibp) in skin.joints.iter().zip(ibps.iter()) {
                let world_from_joint = deform
                    .joint_transforms
                    .get(joint_entity)
                    .map_or(Mat4::IDENTITY, GlobalTransform::to_matrix);
                mats.push(world_from_joint * ibp);
            }
            Some(mats)
        });

        let is_skinned = joint_matrices.is_some();
        let is_deformed = morph_slice.is_some() || is_skinned;
        let (geo_id, has_vertex_colors) = if is_deformed {
            let has_colors = mesh_asset.attribute(Mesh::ATTRIBUTE_COLOR).is_some();
            let prev = bridge.mesh_entities.get(&entity);
            let (geo_id, needs_repose) = match prev {
                Some(e) if e.deformed_geo => {
                    let morph_changed =
                        morph_slice.unwrap_or(&[]) != e.last_morph_weights.as_slice();
                    let joints_changed = joint_matrices.as_deref().unwrap_or(&[])
                        != e.last_joint_matrices.as_slice();
                    let changed = e.mesh_asset_id != mesh_asset_id
                        || dirty_meshes.contains(&mesh_asset_id)
                        || morph_changed
                        || joints_changed;
                    (e.geo_id, changed)
                }
                _ => (bridge.alloc_id(), true),
            };
            if needs_repose {
                let Some(geo) =
                    deform_mesh_to_geometry(mesh_asset, morph_slice, joint_matrices.as_deref())
                else {
                    continue;
                };
                if let Err(err) = bridge.world.set_geometry(geo_id, geo) {
                    warn!("bevy_threert: failed to sync deformed mesh {entity:?}: {err}");
                    continue;
                }
            }
            (geo_id, has_colors)
        } else {
            if let Some(old_geo_id) = bridge
                .mesh_entities
                .get(&entity)
                .filter(|e| e.deformed_geo)
                .map(|e| e.geo_id)
            {
                bridge.world.drop_geometry(old_geo_id);
            }
            let Some(pair) = bridge.ensure_geometry(&mesh_handle.0, &assets.meshes) else {
                continue;
            };
            pair
        };
        let effective_own_blas = own_blas || is_deformed;
        let mat_handle = mat_component.map(|m| &m.0);
        let mat_id = match mat_fn {
            Some(extra) => bridge.ensure_custom_material(
                entity,
                CustomMaterialKind::Mesh,
                mat_handle,
                extra,
                has_vertex_colors,
                &assets.materials,
                &assets.images,
                streams,
                &dirty_materials,
                &dirty_material_keys,
            ),
            None => {
                bridge
                    .materials
                    .remove(&MaterialKey::Custom(entity, CustomMaterialKind::Mesh));
                bridge
                    .custom_material_specs
                    .remove(&(entity, CustomMaterialKind::Mesh));
                match mat_handle {
                    Some(handle) => bridge.ensure_shared_material(
                        handle,
                        has_vertex_colors,
                        &assets.materials,
                        &assets.images,
                        streams,
                        &dirty_materials,
                        &dirty_material_keys,
                    ),
                    None => FALLBACK_MATERIAL_ID,
                }
            }
        };

        let cast_shadow = cast_shadow.is_none_or(|c| c.0);
        let matrix = if is_skinned {
            RtMat4::IDENTITY
        } else {
            global_transform_to_threert_mat4(global_transform)
        };
        let visible = inherited_visibility.get();
        let power = power.map_or(1.0, |p| p.0);
        let custom = custom.map_or([0.0; 4], |c| c.0);
        let sway = sway.copied();
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("mesh_{}", entity.index()));

        let needs_set_object = match bridge.mesh_entities.get(&entity) {
            Some(existing) => {
                existing.geo_id != geo_id
                    || existing.mat_id != mat_id
                    || existing.own_blas != effective_own_blas
                    || existing.cast_shadow != cast_shadow
            }
            None => true,
        };

        if needs_set_object {
            if let Some(old_name) = bridge.mesh_entities.get(&entity).map(|e| e.name.clone()) {
                bridge.unregister_object_name(&old_name, entity);
            }
            let existing_id = bridge.mesh_entities.get(&entity).map(|e| e.object_id);
            let obj_id = existing_id.unwrap_or_else(|| bridge.alloc_id());
            if let Err(err) = bridge.world.set_object(
                obj_id,
                obj_name.clone(),
                None,
                world::Kind::Mesh {
                    geometry: geo_id,
                    material: mat_id,
                    own_blas: effective_own_blas,
                    materials: Vec::new(),
                },
                cast_shadow,
                true,
            ) {
                warn!("bevy_threert: failed to sync mesh entity {entity:?}: {err}");
                continue;
            }
            let _ = bridge.world.set_matrix(obj_id, matrix);
            let _ = bridge.world.set_visible(obj_id, visible);
            let _ = bridge.world.set_power(obj_id, power);
            let _ = bridge.world.set_custom(obj_id, custom);
            let _ = bridge.world.set_sway(obj_id, sway.map(sway_to_threert));
            bridge.register_object_name(&obj_name, entity);
            bridge.mesh_entities.insert(
                entity,
                SyncedMeshEntity {
                    object_id: obj_id,
                    name: obj_name,
                    geo_id,
                    deformed_geo: is_deformed,
                    mesh_asset_id,
                    mat_id,
                    own_blas: effective_own_blas,
                    cast_shadow,
                    matrix,
                    visible,
                    power,
                    custom,
                    sway,
                    last_morph_weights: morph_slice.map_or_else(Vec::new, <[f32]>::to_vec),
                    last_joint_matrices: joint_matrices.unwrap_or_default(),
                    seen_gen: epoch,
                },
            );
        } else if let Some(existing) = bridge.mesh_entities.get_mut(&entity) {
            let obj_id = existing.object_id;
            let mut old_name = core::mem::take(&mut existing.name);
            existing.seen_gen = epoch;
            existing.deformed_geo = is_deformed;
            existing.mesh_asset_id = mesh_asset_id;
            existing.last_morph_weights = morph_slice.map_or_else(Vec::new, <[f32]>::to_vec);
            existing.last_joint_matrices = joint_matrices.unwrap_or_default();
            if existing.matrix != matrix && bridge.world.set_matrix(obj_id, matrix).is_ok() {
                existing.matrix = matrix;
            }
            if existing.visible != visible && bridge.world.set_visible(obj_id, visible).is_ok() {
                existing.visible = visible;
            }
            if existing.power != power && bridge.world.set_power(obj_id, power).is_ok() {
                existing.power = power;
            }
            if existing.custom != custom && bridge.world.set_custom(obj_id, custom).is_ok() {
                existing.custom = custom;
            }
            if existing.sway != sway
                && bridge
                    .world
                    .set_sway(obj_id, sway.map(sway_to_threert))
                    .is_ok()
            {
                existing.sway = sway;
            }
            bridge.update_object_name(obj_id, &mut old_name, obj_name, entity);
            bridge.mesh_entities.get_mut(&entity).unwrap().name = old_name;
        }
    }

    // Prune despawned or un-tagged mesh entities.
    let removed_meshes: Vec<(Entity, u32, String, u32, bool)> = bridge
        .mesh_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, e)| {
            (
                entity,
                e.object_id,
                e.name.clone(),
                e.geo_id,
                e.deformed_geo,
            )
        })
        .collect();
    for (entity, obj_id, name, geo_id, deformed_geo) in removed_meshes {
        bridge.mesh_entities.remove(&entity);
        bridge.unregister_object_name(&name, entity);
        bridge
            .materials
            .remove(&MaterialKey::Custom(entity, CustomMaterialKind::Mesh));
        bridge
            .custom_material_specs
            .remove(&(entity, CustomMaterialKind::Mesh));
        bridge.world.remove(obj_id);
        if deformed_geo || !bridge.geometries.values().any(|&(id, _)| id == geo_id) {
            bridge.world.drop_geometry(geo_id);
        }
    }

    // 3b. Sync bulk GPU-instanced meshes.
    for (
        entity,
        inst,
        mat_fn,
        cast_shadow,
        power,
        custom,
        sway,
        global_transform,
        inherited_visibility,
        name,
    ) in &extras.instanced
    {
        let capacity = inst.effective_capacity();
        if capacity == 0 {
            continue;
        }
        let (geo_id, procedural, proc_geo_spec, mat_ids) = match &inst.geometry {
            ThreeRtInstanceGeometry::Mesh { mesh, material } => {
                let Some((geo_id, has_vertex_colors)) =
                    bridge.ensure_geometry(mesh, &assets.meshes)
                else {
                    continue;
                };
                if let Some(old_proc_geo) = bridge
                    .instanced_entities
                    .get(&entity)
                    .filter(|e| e.procedural)
                    .map(|e| e.geo_id)
                {
                    bridge.world.drop_geometry(old_proc_geo);
                }
                let mat_id = match mat_fn {
                    Some(extra) => bridge.ensure_custom_material(
                        entity,
                        CustomMaterialKind::Instanced,
                        Some(material),
                        extra,
                        has_vertex_colors,
                        &assets.materials,
                        &assets.images,
                        streams,
                        &dirty_materials,
                        &dirty_material_keys,
                    ),
                    None => {
                        bridge
                            .materials
                            .remove(&MaterialKey::Custom(entity, CustomMaterialKind::Instanced));
                        bridge
                            .custom_material_specs
                            .remove(&(entity, CustomMaterialKind::Instanced));
                        bridge.ensure_shared_material(
                            material,
                            has_vertex_colors,
                            &assets.materials,
                            &assets.images,
                            streams,
                            &dirty_materials,
                            &dirty_material_keys,
                        )
                    }
                };
                (geo_id, false, None, alloc::vec![mat_id])
            }
            ThreeRtInstanceGeometry::Procedural {
                function,
                boxes,
                data,
                asset,
                materials,
            } => {
                let mat_ids: Vec<u32> = if materials.is_empty() {
                    alloc::vec![FALLBACK_MATERIAL_ID]
                } else {
                    materials
                        .iter()
                        .map(|h| {
                            bridge.ensure_shared_material(
                                h,
                                false,
                                &assets.materials,
                                &assets.images,
                                streams,
                                &dirty_materials,
                                &dirty_material_keys,
                            )
                        })
                        .collect()
                };
                let spec: ProcGeoSpec =
                    (function.clone(), boxes.clone(), data.clone(), asset.clone());
                let prev = bridge.instanced_entities.get(&entity);
                let (geo_id, geo_dirty) = match prev {
                    Some(e) if e.procedural => (e.geo_id, e.proc_geo_spec.as_ref() != Some(&spec)),
                    _ => (bridge.alloc_id(), true),
                };
                if geo_dirty {
                    let res = if let Some(uri) = asset {
                        bridge
                            .world
                            .set_proc_asset(geo_id, function.clone(), uri.clone())
                    } else {
                        let flat_boxes: Vec<f32> = boxes.iter().flatten().copied().collect();
                        bridge.world.set_proc_geometry(
                            geo_id,
                            function.clone(),
                            flat_boxes,
                            data.clone(),
                        )
                    };
                    if let Err(err) = res {
                        warn!("bevy_threert: failed to sync instanced procedural geometry {entity:?}: {err}");
                        continue;
                    }
                }
                (geo_id, true, Some(spec), mat_ids)
            }
        };

        let cast_shadow = cast_shadow.is_none_or(|c| c.0);
        let matrix = global_transform_to_threert_mat4(global_transform);
        let visible = inherited_visibility.get();
        let power = power.map_or(1.0, |p| p.0);
        let custom = custom.map_or([0.0; 4], |c| c.0);
        let sway = sway.copied();
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("instanced_{}", entity.index()));
        let changed_tick = inst.last_changed();

        let needs_set_object = bridge.instanced_entities.get(&entity).is_none_or(|e| {
            e.geo_id != geo_id
                || e.procedural != procedural
                || e.mat_ids != mat_ids
                || e.capacity != capacity
                || e.cast_shadow != cast_shadow
        });
        let (obj_id, prev_has_colors, prev_has_custom, table_dirty) = if needs_set_object {
            let prev_info = bridge
                .instanced_entities
                .get(&entity)
                .map(|e| (e.object_id, e.name.clone(), e.has_colors, e.has_custom));
            if let Some((_, old_name, _, _)) = &prev_info {
                bridge.unregister_object_name(old_name, entity);
            }
            let obj_id = prev_info
                .as_ref()
                .map_or_else(|| bridge.alloc_id(), |(id, ..)| *id);
            if let Err(err) = bridge.world.set_object(
                obj_id,
                obj_name.clone(),
                None,
                world::Kind::Instanced {
                    geometry: geo_id,
                    procedural,
                    materials: mat_ids.clone(),
                    capacity,
                },
                cast_shadow,
                false,
            ) {
                warn!("bevy_threert: failed to sync instanced mesh {entity:?}: {err}");
                continue;
            }
            let _ = bridge.world.set_matrix(obj_id, matrix);
            let _ = bridge.world.set_visible(obj_id, visible);
            let _ = bridge.world.set_power(obj_id, power);
            let _ = bridge.world.set_custom(obj_id, custom);
            let _ = bridge.world.set_sway(obj_id, sway.map(sway_to_threert));
            bridge.register_object_name(&obj_name, entity);
            let (phc, phcu) = prev_info.map_or((false, false), |(_, _, c, cu)| (c, cu));
            bridge.instanced_entities.insert(
                entity,
                SyncedInstancedEntity {
                    object_id: obj_id,
                    name: obj_name,
                    geo_id,
                    procedural,
                    proc_geo_spec,
                    mat_ids,
                    capacity,
                    cast_shadow,
                    matrix,
                    visible,
                    power,
                    custom,
                    sway,
                    changed_tick,
                    has_colors: inst.colors.is_some(),
                    has_custom: inst.custom.is_some(),
                    seen_gen: epoch,
                },
            );
            (obj_id, phc, phcu, true)
        } else {
            let existing = bridge
                .instanced_entities
                .get_mut(&entity)
                .expect("existing instanced entity");
            let obj_id = existing.object_id;
            let table_dirty = existing.changed_tick != changed_tick;
            let phc = existing.has_colors;
            let phcu = existing.has_custom;
            let mut old_name = core::mem::take(&mut existing.name);
            existing.seen_gen = epoch;
            existing.proc_geo_spec = proc_geo_spec;
            existing.changed_tick = changed_tick;
            existing.has_colors = inst.colors.is_some();
            existing.has_custom = inst.custom.is_some();
            if existing.matrix != matrix && bridge.world.set_matrix(obj_id, matrix).is_ok() {
                existing.matrix = matrix;
            }
            if existing.visible != visible && bridge.world.set_visible(obj_id, visible).is_ok() {
                existing.visible = visible;
            }
            if existing.power != power && bridge.world.set_power(obj_id, power).is_ok() {
                existing.power = power;
            }
            if existing.custom != custom && bridge.world.set_custom(obj_id, custom).is_ok() {
                existing.custom = custom;
            }
            if existing.sway != sway
                && bridge
                    .world
                    .set_sway(obj_id, sway.map(sway_to_threert))
                    .is_ok()
            {
                existing.sway = sway;
            }
            bridge.update_object_name(obj_id, &mut old_name, obj_name, entity);
            bridge.instanced_entities.get_mut(&entity).unwrap().name = old_name;
            (obj_id, phc, phcu, table_dirty)
        };

        if table_dirty {
            let cap = capacity as usize;
            let count = inst.effective_count();
            let mut flat_matrices = Vec::with_capacity(cap * 16);
            for i in 0..cap {
                let m = inst.matrices.get(i).copied().unwrap_or(Mat4::IDENTITY);
                flat_matrices.extend_from_slice(&m.to_cols_array());
            }
            let flat_colors = inst.colors.as_ref().map(|cols| {
                let mut out = Vec::with_capacity(cap * 3);
                for i in 0..cap {
                    out.extend_from_slice(&cols.get(i).copied().unwrap_or([1.0, 1.0, 1.0]));
                }
                out
            });
            let flat_custom = inst.custom.as_ref().map(|cust| {
                let mut out = Vec::with_capacity(cap * 4);
                for i in 0..cap {
                    out.extend_from_slice(&cust.get(i).copied().unwrap_or([0.0; 4]));
                }
                out
            });
            if let Err(err) = bridge.world.set_instances(
                obj_id,
                count,
                Some(flat_matrices),
                flat_colors,
                flat_custom,
            ) {
                warn!("bevy_threert: failed to sync instances for {entity:?}: {err}");
            }
            if prev_has_colors && inst.colors.is_none() {
                if let Some(table) = bridge.world.instanced.get_mut(&obj_id) {
                    table.colors = None;
                }
                bridge.world.changes.structural = true;
            }
            if prev_has_custom && inst.custom.is_none() {
                if let Some(table) = bridge.world.instanced.get_mut(&obj_id) {
                    table.custom = None;
                }
                if !bridge.world.changes.created.contains(&obj_id) {
                    bridge.world.changes.instanced.insert(obj_id);
                }
            }
        }
    }

    let removed_instanced: Vec<(Entity, u32, String, u32, bool)> = bridge
        .instanced_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, e)| (entity, e.object_id, e.name.clone(), e.geo_id, e.procedural))
        .collect();
    for (entity, obj_id, name, geo_id, procedural) in removed_instanced {
        bridge.instanced_entities.remove(&entity);
        bridge.unregister_object_name(&name, entity);
        bridge
            .materials
            .remove(&MaterialKey::Custom(entity, CustomMaterialKind::Instanced));
        bridge
            .custom_material_specs
            .remove(&(entity, CustomMaterialKind::Instanced));
        bridge.world.remove(obj_id);
        if procedural || !bridge.geometries.values().any(|&(id, _)| id == geo_id) {
            bridge.world.drop_geometry(geo_id);
        }
    }

    // 4. Sync lights (Directional, Point, Spot, Rect) and determine atmosphere sun.
    let mut explicit_sun: Option<u32> = None;
    let mut fallback_sun: Option<u32> = None;
    for (entity, light, gt, vis, power, is_sun, name) in &lights.directional {
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("dir_light_{}", entity.index()));
        let visible = vis.get();
        let id = bridge.sync_light_entity(
            entity,
            obj_name,
            directional_light_to_desc(light),
            global_transform_to_threert_mat4(gt),
            visible,
            power.map_or(1.0, |p| p.0),
            epoch,
        );
        if visible {
            if is_sun && explicit_sun.is_none() {
                explicit_sun = Some(id);
            }
            if fallback_sun.is_none() {
                fallback_sun = Some(id);
            }
        }
    }
    for (entity, light, gt, vis, power, name) in &lights.point {
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("point_light_{}", entity.index()));
        bridge.sync_light_entity(
            entity,
            obj_name,
            point_light_to_desc(light),
            global_transform_to_threert_mat4(gt),
            vis.get(),
            power.map_or(1.0, |p| p.0),
            epoch,
        );
    }
    for (entity, light, gt, vis, power, name) in &lights.spot {
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("spot_light_{}", entity.index()));
        bridge.sync_light_entity(
            entity,
            obj_name,
            spot_light_to_desc(light),
            global_transform_to_threert_mat4(gt),
            vis.get(),
            power.map_or(1.0, |p| p.0),
            epoch,
        );
    }
    for (entity, light, gt, vis, power, name) in &lights.rect {
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("rect_light_{}", entity.index()));
        bridge.sync_light_entity(
            entity,
            obj_name,
            rect_light_to_desc(light),
            global_transform_to_threert_mat4(gt),
            vis.get(),
            power.map_or(1.0, |p| p.0),
            epoch,
        );
    }
    let removed_lights: Vec<(Entity, u32)> = bridge
        .light_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, e)| (entity, e.object_id))
        .collect();
    for (entity, obj_id) in removed_lights {
        bridge.light_entities.remove(&entity);
        bridge.world.remove(obj_id);
    }

    // 5. Sync volumes (with optional density grids), voxels, procedural meshes, and particles.
    for (entity, vol, grid_opt, custom, gt, vis, name) in &extras.volumes {
        let matrix = global_transform_to_threert_mat4(gt);
        let visible = vis.get();
        let custom = custom.map_or([0.0; 4], |c| c.0);
        let (prev_grid_id, prev_grid_tick, prev_grid_sig) = bridge
            .volume_entities
            .get(&entity)
            .map(|e| (e.grid_id, e.grid_changed_tick, e.grid_signature.clone()))
            .unwrap_or((None, None, None));
        let (target_grid_id, target_grid_tick, target_grid_sig) = if let Some(grid) = &grid_opt {
            let tick = grid.last_changed();
            if prev_grid_id.is_none() || prev_grid_tick != Some(tick) {
                let sig = grid_signature(grid);
                if prev_grid_id.is_none() || prev_grid_sig.as_ref() != Some(&sig) {
                    let gid = prev_grid_id.unwrap_or_else(|| bridge.alloc_id());
                    let program = grid
                        .program
                        .as_ref()
                        .map(|p| (p.clone(), grid.program_params.clone()));
                    match bridge.world.set_grid(
                        gid,
                        grid.dims,
                        grid.channels,
                        grid.data.as_deref(),
                        program,
                    ) {
                        Ok(()) => (Some(gid), Some(tick), Some(sig)),
                        Err(err) => {
                            warn!("bevy_threert: failed to sync density grid {entity:?}: {err}");
                            (prev_grid_id, Some(tick), prev_grid_sig)
                        }
                    }
                } else {
                    // Only `sources` changed: leave the grid untouched so GPU simulation state persists.
                    (prev_grid_id, Some(tick), prev_grid_sig)
                }
            } else {
                (prev_grid_id, prev_grid_tick, prev_grid_sig)
            }
        } else {
            (None, None, None)
        };

        let needs_rebuild = bridge
            .volume_entities
            .get(&entity)
            .is_none_or(|e| e.spec != *vol || e.grid_id != target_grid_id);
        let obj_id = if needs_rebuild {
            let existing_id = bridge.volume_entities.get(&entity).map(|e| e.object_id);
            let obj_id = existing_id.unwrap_or_else(|| bridge.alloc_id());
            let obj_name = name
                .map(|n| String::from(n.as_str()))
                .unwrap_or_else(|| format!("volume_{}", entity.index()));
            let shape = match vol.shape {
                ThreeRtVolumeShape::Box => 0,
                ThreeRtVolumeShape::Sphere => 1,
            };
            if let Err(err) = bridge.world.set_object(
                obj_id,
                obj_name,
                None,
                world::Kind::Volume {
                    function: vol.function.clone(),
                    params: vol.params.clone(),
                    shape,
                    majorant: vol.majorant,
                    g: vol.anisotropy,
                    homogeneous: vol.homogeneous,
                    animated: vol.animated,
                    grid: target_grid_id,
                },
                false,
                true,
            ) {
                warn!("bevy_threert: failed to sync volume {entity:?}: {err}");
                continue;
            }
            let _ = bridge.world.set_matrix(obj_id, matrix);
            let _ = bridge.world.set_visible(obj_id, visible);
            let _ = bridge.world.set_custom(obj_id, custom);
            bridge.volume_entities.insert(
                entity,
                SyncedVolumeEntity {
                    object_id: obj_id,
                    spec: vol.clone(),
                    grid_id: target_grid_id,
                    grid_changed_tick: target_grid_tick,
                    grid_signature: target_grid_sig,
                    matrix,
                    visible,
                    custom,
                    seen_gen: epoch,
                },
            );
            obj_id
        } else {
            let existing = bridge
                .volume_entities
                .get_mut(&entity)
                .expect("existing volume entity");
            let obj_id = existing.object_id;
            existing.seen_gen = epoch;
            existing.grid_changed_tick = target_grid_tick;
            existing.grid_signature = target_grid_sig;
            if existing.matrix != matrix && bridge.world.set_matrix(obj_id, matrix).is_ok() {
                existing.matrix = matrix;
            }
            if existing.visible != visible && bridge.world.set_visible(obj_id, visible).is_ok() {
                existing.visible = visible;
            }
            if existing.custom != custom && bridge.world.set_custom(obj_id, custom).is_ok() {
                existing.custom = custom;
            }
            obj_id
        };
        if let Some(grid) = &grid_opt
            && target_grid_id.is_some()
            && !grid.sources.is_empty()
        {
            let mut packed = Vec::with_capacity(grid.sources.len() * 12);
            for src in &grid.sources {
                packed.extend_from_slice(&src.to_floats());
            }
            if let Err(err) = bridge.world.add_grid_sources(obj_id, &packed) {
                warn!("bevy_threert: failed to add grid sources for {entity:?}: {err}");
            }
        }
    }
    let removed_volumes: Vec<(Entity, u32)> = bridge
        .volume_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, e)| (entity, e.object_id))
        .collect();
    for (entity, obj_id) in removed_volumes {
        bridge.volume_entities.remove(&entity);
        bridge.world.remove(obj_id);
    }

    let mut voxels_changed = false;
    for (entity, voxels, cast_shadow, power, custom, gt, vis, name) in &extras.voxels {
        let cast_shadow = cast_shadow.is_none_or(|c| c.0);
        let matrix = global_transform_to_threert_mat4(gt);
        let visible = vis.get();
        let power = power.map_or(1.0, |p| p.0);
        let custom = custom.map_or([0.0; 4], |c| c.0);
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("voxels_{}", entity.index()));
        let changed_tick = voxels.last_changed();
        let needs_remesh = bridge
            .voxel_entities
            .get(&entity)
            .is_none_or(|e| e.changed_tick != changed_tick);

        if needs_remesh {
            voxels_changed = true;
            let meshed = voxel_core::greedy_mesh(
                &voxels.grid,
                voxels.origin.to_array(),
                voxels.voxel_size.max(1e-4),
                &mut |_, _, _| false,
            );
            let mut prev_parts = bridge.voxel_entities.remove(&entity).map(|e| {
                (
                    e.parts,
                    e.cast_shadow,
                    e.matrix,
                    e.visible,
                    e.power,
                    e.custom,
                )
            });
            let mut new_parts = BTreeMap::new();

            for part in meshed.parts {
                let mat_idx = part.material;
                let palette_entry = voxels
                    .palette
                    .get((mat_idx as usize).saturating_sub(1))
                    .copied()
                    .unwrap_or_default();
                let geo = voxel_mesh_part_to_geometry(part);

                if let Some((old_parts, old_cast, old_mat, old_vis, old_pow, old_cust)) =
                    prev_parts.as_mut()
                    && let Some(mut existing_part) = old_parts.remove(&mat_idx)
                {
                    let part_name = format!("{obj_name}#{mat_idx}");
                    bridge.update_object_name(
                        existing_part.object_id,
                        &mut existing_part.name,
                        part_name.clone(),
                        entity,
                    );
                    if let Err(err) = bridge.world.set_geometry(existing_part.geo_id, geo) {
                        warn!("bevy_threert: failed to update voxel geometry {entity:?}#{mat_idx}: {err}");
                        new_parts.insert(mat_idx, existing_part);
                        continue;
                    }
                    if existing_part.palette_entry != palette_entry {
                        bridge.world.set_material(
                            existing_part.mat_id,
                            voxel_palette_entry_to_desc(palette_entry),
                        );
                        existing_part.palette_entry = palette_entry;
                    }
                    if *old_cast != cast_shadow {
                        let _ = bridge.world.set_object(
                            existing_part.object_id,
                            part_name,
                            None,
                            world::Kind::Mesh {
                                geometry: existing_part.geo_id,
                                material: existing_part.mat_id,
                                own_blas: true,
                                materials: Vec::new(),
                            },
                            cast_shadow,
                            true,
                        );
                        let _ = bridge.world.set_matrix(existing_part.object_id, matrix);
                        let _ = bridge.world.set_visible(existing_part.object_id, visible);
                        let _ = bridge.world.set_power(existing_part.object_id, power);
                        let _ = bridge.world.set_custom(existing_part.object_id, custom);
                    } else {
                        if *old_mat != matrix {
                            let _ = bridge.world.set_matrix(existing_part.object_id, matrix);
                        }
                        if *old_vis != visible {
                            let _ = bridge.world.set_visible(existing_part.object_id, visible);
                        }
                        if *old_pow != power {
                            let _ = bridge.world.set_power(existing_part.object_id, power);
                        }
                        if *old_cust != custom {
                            let _ = bridge.world.set_custom(existing_part.object_id, custom);
                        }
                    }
                    new_parts.insert(mat_idx, existing_part);
                } else {
                    let object_id = bridge.alloc_id();
                    let geo_id = bridge.alloc_id();
                    let mat_id = bridge.alloc_id();
                    let part_name = format!("{obj_name}#{mat_idx}");
                    bridge
                        .world
                        .set_material(mat_id, voxel_palette_entry_to_desc(palette_entry));
                    if let Err(err) = bridge.world.set_geometry(geo_id, geo) {
                        warn!("bevy_threert: failed to add voxel geometry {entity:?}#{mat_idx}: {err}");
                        continue;
                    }
                    if let Err(err) = bridge.world.set_object(
                        object_id,
                        part_name.clone(),
                        None,
                        world::Kind::Mesh {
                            geometry: geo_id,
                            material: mat_id,
                            own_blas: true,
                            materials: Vec::new(),
                        },
                        cast_shadow,
                        true,
                    ) {
                        warn!("bevy_threert: failed to add voxel part {entity:?}#{mat_idx}: {err}");
                        bridge.world.drop_geometry(geo_id);
                        continue;
                    }
                    let _ = bridge.world.set_matrix(object_id, matrix);
                    let _ = bridge.world.set_visible(object_id, visible);
                    let _ = bridge.world.set_power(object_id, power);
                    let _ = bridge.world.set_custom(object_id, custom);
                    bridge.register_object_name(&part_name, entity);
                    new_parts.insert(
                        mat_idx,
                        SyncedVoxelPart {
                            object_id,
                            name: part_name,
                            geo_id,
                            mat_id,
                            palette_entry,
                        },
                    );
                }
            }

            if let Some((stale_parts, ..)) = prev_parts {
                for stale in stale_parts.into_values() {
                    bridge.unregister_object_name(&stale.name, entity);
                    bridge.world.remove(stale.object_id);
                    bridge.world.drop_geometry(stale.geo_id);
                }
            }

            bridge.voxel_entities.insert(
                entity,
                SyncedVoxelEntity {
                    parts: new_parts,
                    changed_tick,
                    cast_shadow,
                    matrix,
                    visible,
                    power,
                    custom,
                    seen_gen: epoch,
                },
            );
        } else if let Some(existing) = bridge.voxel_entities.get_mut(&entity) {
            existing.seen_gen = epoch;
            let cast_changed = existing.cast_shadow != cast_shadow;
            let mat_changed = existing.matrix != matrix;
            let vis_changed = existing.visible != visible;
            let pow_changed = existing.power != power;
            let cust_changed = existing.custom != custom;
            if mat_changed || vis_changed {
                voxels_changed = true;
            }
            if cast_changed || mat_changed || vis_changed || pow_changed || cust_changed {
                for (&mat_idx, part) in &existing.parts {
                    if cast_changed {
                        let _ = bridge.world.set_object(
                            part.object_id,
                            format!("{obj_name}#{mat_idx}"),
                            None,
                            world::Kind::Mesh {
                                geometry: part.geo_id,
                                material: part.mat_id,
                                own_blas: true,
                                materials: Vec::new(),
                            },
                            cast_shadow,
                            true,
                        );
                        let _ = bridge.world.set_matrix(part.object_id, matrix);
                        let _ = bridge.world.set_visible(part.object_id, visible);
                        let _ = bridge.world.set_power(part.object_id, power);
                        let _ = bridge.world.set_custom(part.object_id, custom);
                    } else {
                        if mat_changed {
                            let _ = bridge.world.set_matrix(part.object_id, matrix);
                        }
                        if vis_changed {
                            let _ = bridge.world.set_visible(part.object_id, visible);
                        }
                        if pow_changed {
                            let _ = bridge.world.set_power(part.object_id, power);
                        }
                        if cust_changed {
                            let _ = bridge.world.set_custom(part.object_id, custom);
                        }
                    }
                }
                existing.cast_shadow = cast_shadow;
                existing.matrix = matrix;
                existing.visible = visible;
                existing.power = power;
                existing.custom = custom;
            }
        }
    }
    let removed_voxels: Vec<Entity> = bridge
        .voxel_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, _)| entity)
        .collect();
    for entity in removed_voxels {
        if let Some(removed) = bridge.voxel_entities.remove(&entity) {
            voxels_changed = true;
            for part in removed.parts.into_values() {
                bridge.unregister_object_name(&part.name, entity);
                bridge.world.remove(part.object_id);
                bridge.world.drop_geometry(part.geo_id);
            }
        }
    }

    for (entity, proc_mesh, cast_shadow, power, custom, sway, gt, vis, name) in &extras.procedural {
        let mat_ids: Vec<u32> = if proc_mesh.materials.is_empty() {
            alloc::vec![FALLBACK_MATERIAL_ID]
        } else {
            proc_mesh
                .materials
                .iter()
                .map(|h| {
                    bridge.ensure_shared_material(
                        h,
                        false,
                        &assets.materials,
                        &assets.images,
                        streams,
                        &dirty_materials,
                        &dirty_material_keys,
                    )
                })
                .collect()
        };
        let cast_shadow = cast_shadow.is_none_or(|c| c.0);
        let matrix = global_transform_to_threert_mat4(gt);
        let visible = vis.get();
        let power = power.map_or(1.0, |p| p.0);
        let custom = custom.map_or([0.0; 4], |c| c.0);
        let sway = sway.copied();
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("proc_{}", entity.index()));
        let needs_rebuild = bridge.proc_entities.get(&entity).is_none_or(|e| {
            e.spec != *proc_mesh || e.mat_ids != mat_ids || e.cast_shadow != cast_shadow
        });
        if needs_rebuild {
            if let Some(old_name) = bridge.proc_entities.get(&entity).map(|e| e.name.clone()) {
                bridge.unregister_object_name(&old_name, entity);
            }
            let existing_ids = bridge
                .proc_entities
                .get(&entity)
                .map(|e| (e.object_id, e.geo_id));
            let (obj_id, geo_id) =
                existing_ids.unwrap_or_else(|| (bridge.alloc_id(), bridge.alloc_id()));
            let geo_res = if let Some(uri) = &proc_mesh.asset {
                bridge
                    .world
                    .set_proc_asset(geo_id, proc_mesh.function.clone(), uri.clone())
            } else {
                let flat_boxes: Vec<f32> = proc_mesh.boxes.iter().flatten().copied().collect();
                bridge.world.set_proc_geometry(
                    geo_id,
                    proc_mesh.function.clone(),
                    flat_boxes,
                    proc_mesh.data.clone(),
                )
            };
            if let Err(err) = geo_res {
                warn!("bevy_threert: failed to sync procedural geometry {entity:?}: {err}");
                continue;
            }
            if let Err(err) = bridge.world.set_object(
                obj_id,
                obj_name.clone(),
                None,
                world::Kind::Procedural {
                    geometry: geo_id,
                    materials: mat_ids.clone(),
                },
                cast_shadow,
                false,
            ) {
                warn!("bevy_threert: failed to sync procedural mesh {entity:?}: {err}");
                if existing_ids.is_none() {
                    bridge.world.drop_geometry(geo_id);
                }
                continue;
            }
            let _ = bridge.world.set_matrix(obj_id, matrix);
            let _ = bridge.world.set_visible(obj_id, visible);
            let _ = bridge.world.set_power(obj_id, power);
            let _ = bridge.world.set_custom(obj_id, custom);
            let _ = bridge.world.set_sway(obj_id, sway.map(sway_to_threert));
            bridge.register_object_name(&obj_name, entity);
            bridge.proc_entities.insert(
                entity,
                SyncedProcEntity {
                    object_id: obj_id,
                    name: obj_name,
                    geo_id,
                    spec: proc_mesh.clone(),
                    mat_ids,
                    cast_shadow,
                    matrix,
                    visible,
                    power,
                    custom,
                    sway,
                    seen_gen: epoch,
                },
            );
        } else if let Some(existing) = bridge.proc_entities.get_mut(&entity) {
            let obj_id = existing.object_id;
            let mut old_name = core::mem::take(&mut existing.name);
            existing.seen_gen = epoch;
            if existing.matrix != matrix && bridge.world.set_matrix(obj_id, matrix).is_ok() {
                existing.matrix = matrix;
            }
            if existing.visible != visible && bridge.world.set_visible(obj_id, visible).is_ok() {
                existing.visible = visible;
            }
            if existing.power != power && bridge.world.set_power(obj_id, power).is_ok() {
                existing.power = power;
            }
            if existing.custom != custom && bridge.world.set_custom(obj_id, custom).is_ok() {
                existing.custom = custom;
            }
            if existing.sway != sway
                && bridge
                    .world
                    .set_sway(obj_id, sway.map(sway_to_threert))
                    .is_ok()
            {
                existing.sway = sway;
            }
            bridge.update_object_name(obj_id, &mut old_name, obj_name, entity);
            bridge.proc_entities.get_mut(&entity).unwrap().name = old_name;
        }
    }
    let removed_procs: Vec<(Entity, u32, String, u32)> = bridge
        .proc_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, e)| (entity, e.object_id, e.name.clone(), e.geo_id))
        .collect();
    for (entity, obj_id, name, geo_id) in removed_procs {
        bridge.proc_entities.remove(&entity);
        bridge.unregister_object_name(&name, entity);
        bridge.world.remove(obj_id);
        bridge.world.drop_geometry(geo_id);
    }

    for (entity, part, pdata_opt, mat_fn, cast_shadow, power, custom, gt, vis, name) in
        &extras.particles
    {
        let mat_id = match mat_fn {
            Some(extra) => bridge.ensure_custom_material(
                entity,
                CustomMaterialKind::Particles,
                Some(&part.material),
                extra,
                false,
                &assets.materials,
                &assets.images,
                streams,
                &dirty_materials,
                &dirty_material_keys,
            ),
            None => {
                bridge
                    .materials
                    .remove(&MaterialKey::Custom(entity, CustomMaterialKind::Particles));
                bridge
                    .custom_material_specs
                    .remove(&(entity, CustomMaterialKind::Particles));
                bridge.ensure_shared_material(
                    &part.material,
                    false,
                    &assets.materials,
                    &assets.images,
                    streams,
                    &dirty_materials,
                    &dirty_material_keys,
                )
            }
        };
        let matrix = global_transform_to_threert_mat4(gt);
        let visible = vis.get();
        let cast_shadow = cast_shadow.is_some_and(|c| c.0);
        let power = power.map_or(1.0, |p| p.0);
        let custom = custom.map_or([0.0; 4], |c| c.0);
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("particles_{}", entity.index()));
        let data_tick = pdata_opt.as_ref().map(DetectChanges::last_changed);
        let needs_rebuild = bridge
            .particle_entities
            .get(&entity)
            .is_none_or(|e| e.spec != *part || e.mat_id != mat_id || e.cast_shadow != cast_shadow);
        let (obj_id, prev_rows, data_dirty) = if needs_rebuild {
            let prev_info = bridge
                .particle_entities
                .get(&entity)
                .map(|e| (e.object_id, e.name.clone(), e.data_rows));
            if let Some((_, old_name, _)) = &prev_info {
                bridge.unregister_object_name(old_name, entity);
            }
            let obj_id = prev_info
                .as_ref()
                .map_or_else(|| bridge.alloc_id(), |(id, ..)| *id);
            if let Err(err) = bridge.world.set_object(
                obj_id,
                obj_name.clone(),
                None,
                world::Kind::Particles {
                    count: part.count,
                    emitter: part.emitter.clone(),
                    params: part.params.clone(),
                    material: mat_id,
                    emitter_area: part.emitter_area,
                },
                cast_shadow,
                true,
            ) {
                warn!("bevy_threert: failed to sync particles {entity:?}: {err}");
                continue;
            }
            let _ = bridge.world.set_matrix(obj_id, matrix);
            let _ = bridge.world.set_visible(obj_id, visible);
            let _ = bridge.world.set_power(obj_id, power);
            let _ = bridge.world.set_custom(obj_id, custom);
            bridge.register_object_name(&obj_name, entity);
            let prev_rows = prev_info.map_or(0, |(_, _, r)| r);
            bridge.particle_entities.insert(
                entity,
                SyncedParticleEntity {
                    object_id: obj_id,
                    name: obj_name,
                    spec: part.clone(),
                    mat_id,
                    cast_shadow,
                    matrix,
                    visible,
                    power,
                    custom,
                    data_rows: 0,
                    data_changed_tick: data_tick,
                    seen_gen: epoch,
                },
            );
            (obj_id, prev_rows, true)
        } else {
            let existing = bridge
                .particle_entities
                .get_mut(&entity)
                .expect("existing particle entity");
            let obj_id = existing.object_id;
            let prev_rows = existing.data_rows;
            let data_dirty = existing.data_changed_tick != data_tick;
            let mut old_name = core::mem::take(&mut existing.name);
            existing.seen_gen = epoch;
            existing.data_changed_tick = data_tick;
            if existing.matrix != matrix && bridge.world.set_matrix(obj_id, matrix).is_ok() {
                existing.matrix = matrix;
            }
            if existing.visible != visible && bridge.world.set_visible(obj_id, visible).is_ok() {
                existing.visible = visible;
            }
            if existing.power != power && bridge.world.set_power(obj_id, power).is_ok() {
                existing.power = power;
            }
            if existing.custom != custom && bridge.world.set_custom(obj_id, custom).is_ok() {
                existing.custom = custom;
            }
            bridge.update_object_name(obj_id, &mut old_name, obj_name, entity);
            bridge.particle_entities.get_mut(&entity).unwrap().name = old_name;
            (obj_id, prev_rows, data_dirty)
        };

        if data_dirty {
            let desired_rows = pdata_opt
                .as_ref()
                .map_or(0, |d| d.rows.min(world::MAX_PARTICLE_ROWS));
            if desired_rows > 0 {
                let pdata = pdata_opt.as_ref().unwrap();
                let total_rows = part.count as usize * desired_rows as usize;
                let mut flat = Vec::with_capacity(total_rows * 4);
                for i in 0..total_rows {
                    flat.extend_from_slice(&pdata.data.get(i).copied().unwrap_or([0.0; 4]));
                }
                if let Err(err) = bridge.world.set_particle_data(obj_id, desired_rows, &flat) {
                    warn!("bevy_threert: failed to sync particle data for {entity:?}: {err}");
                } else if let Some(entry) = bridge.particle_entities.get_mut(&entity) {
                    entry.data_rows = desired_rows;
                }
            } else if prev_rows > 0 || bridge.world.particle_data.contains_key(&obj_id) {
                let _ = bridge.world.set_particle_data(obj_id, 0, &[]);
                if let Some(entry) = bridge.particle_entities.get_mut(&entity) {
                    entry.data_rows = 0;
                }
            }
        }
    }
    let removed_particles: Vec<(Entity, u32, String)> = bridge
        .particle_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, e)| (entity, e.object_id, e.name.clone()))
        .collect();
    for (entity, obj_id, name) in removed_particles {
        bridge.particle_entities.remove(&entity);
        bridge.unregister_object_name(&name, entity);
        bridge
            .materials
            .remove(&MaterialKey::Custom(entity, CustomMaterialKind::Particles));
        bridge
            .custom_material_specs
            .remove(&(entity, CustomMaterialKind::Particles));
        bridge.world.remove(obj_id);
    }

    // 5b. Sync stateful GPU particles and voxel collision occupancy.
    let mut any_voxel_collide = false;
    for (entity, gp, mat_fn, cast_shadow, power, custom, gt, vis, name) in &extras.gpu_particles {
        any_voxel_collide |= gp.collide.voxels;
        let mat_id = match mat_fn {
            Some(extra) => bridge.ensure_custom_material(
                entity,
                CustomMaterialKind::GpuParticles,
                Some(&gp.material),
                extra,
                false,
                &assets.materials,
                &assets.images,
                streams,
                &dirty_materials,
                &dirty_material_keys,
            ),
            None => {
                bridge.materials.remove(&MaterialKey::Custom(
                    entity,
                    CustomMaterialKind::GpuParticles,
                ));
                bridge
                    .custom_material_specs
                    .remove(&(entity, CustomMaterialKind::GpuParticles));
                bridge.ensure_shared_material(
                    &gp.material,
                    false,
                    &assets.materials,
                    &assets.images,
                    streams,
                    &dirty_materials,
                    &dirty_material_keys,
                )
            }
        };
        let matrix = global_transform_to_threert_mat4(gt);
        let visible = vis.get();
        let cast_shadow = cast_shadow.is_some_and(|c| c.0);
        let power = power.map_or(1.0, |p| p.0);
        let custom = custom.map_or([0.0; 4], |c| c.0);
        let obj_name = name
            .map(|n| String::from(n.as_str()))
            .unwrap_or_else(|| format!("gpu_particles_{}", entity.index()));
        let needs_rebuild = bridge.gpu_particle_entities.get(&entity).is_none_or(|e| {
            e.capacity != gp.capacity
                || e.program != gp.program
                || e.params != gp.params
                || e.mat_id != mat_id
                || e.emitter_area != gp.emitter_area
                || e.rate != gp.rate
                || e.collide != gp.collide
                || e.cast_shadow != cast_shadow
        });
        let obj_id = if needs_rebuild {
            if let Some(old_name) = bridge
                .gpu_particle_entities
                .get(&entity)
                .map(|e| e.name.clone())
            {
                bridge.unregister_object_name(&old_name, entity);
            }
            let existing_id = bridge
                .gpu_particle_entities
                .get(&entity)
                .map(|e| e.object_id);
            let obj_id = existing_id.unwrap_or_else(|| bridge.alloc_id());
            if let Err(err) = bridge.world.set_object(
                obj_id,
                obj_name.clone(),
                None,
                world::Kind::GpuParticles {
                    capacity: gp.capacity,
                    program: gp.program.clone(),
                    params: gp.params.clone(),
                    material: mat_id,
                    emitter_area: gp.emitter_area,
                    rate: gp.rate,
                    collide: particle_collide_to_threert(gp.collide),
                },
                cast_shadow,
                true,
            ) {
                warn!("bevy_threert: failed to sync GPU particles {entity:?}: {err}");
                continue;
            }
            let _ = bridge.world.set_matrix(obj_id, matrix);
            let _ = bridge.world.set_visible(obj_id, visible);
            let _ = bridge.world.set_power(obj_id, power);
            let _ = bridge.world.set_custom(obj_id, custom);
            bridge.register_object_name(&obj_name, entity);
            bridge.gpu_particle_entities.insert(
                entity,
                SyncedGpuParticleEntity {
                    object_id: obj_id,
                    name: obj_name,
                    capacity: gp.capacity,
                    program: gp.program.clone(),
                    params: gp.params.clone(),
                    mat_id,
                    emitter_area: gp.emitter_area,
                    rate: gp.rate,
                    collide: gp.collide,
                    cast_shadow,
                    matrix,
                    visible,
                    power,
                    custom,
                    seen_gen: epoch,
                },
            );
            obj_id
        } else {
            let existing = bridge
                .gpu_particle_entities
                .get_mut(&entity)
                .expect("existing gpu particle entity");
            let obj_id = existing.object_id;
            let mut old_name = core::mem::take(&mut existing.name);
            existing.seen_gen = epoch;
            if existing.matrix != matrix && bridge.world.set_matrix(obj_id, matrix).is_ok() {
                existing.matrix = matrix;
            }
            if existing.visible != visible && bridge.world.set_visible(obj_id, visible).is_ok() {
                existing.visible = visible;
            }
            if existing.power != power && bridge.world.set_power(obj_id, power).is_ok() {
                existing.power = power;
            }
            if existing.custom != custom && bridge.world.set_custom(obj_id, custom).is_ok() {
                existing.custom = custom;
            }
            bridge.update_object_name(obj_id, &mut old_name, obj_name, entity);
            bridge.gpu_particle_entities.get_mut(&entity).unwrap().name = old_name;
            obj_id
        };
        if !gp.spawns.is_empty() {
            let mut packed = Vec::with_capacity(gp.spawns.len() * 8);
            for spawn in &gp.spawns {
                packed.extend_from_slice(&spawn.to_floats());
            }
            if let Err(err) = bridge.world.spawn_particles(obj_id, &packed) {
                warn!("bevy_threert: failed to queue GPU particle spawns for {entity:?}: {err}");
            }
        }
    }
    let removed_gpu_particles: Vec<(Entity, u32, String)> = bridge
        .gpu_particle_entities
        .iter()
        .filter(|(_, e)| e.seen_gen != epoch)
        .map(|(&entity, e)| (entity, e.object_id, e.name.clone()))
        .collect();
    for (entity, obj_id, name) in removed_gpu_particles {
        bridge.gpu_particle_entities.remove(&entity);
        bridge.unregister_object_name(&name, entity);
        bridge.materials.remove(&MaterialKey::Custom(
            entity,
            CustomMaterialKind::GpuParticles,
        ));
        bridge
            .custom_material_specs
            .remove(&(entity, CustomMaterialKind::GpuParticles));
        bridge.world.remove(obj_id);
    }

    if any_voxel_collide {
        if voxels_changed || !bridge.voxel_occupancy_active {
            let visible_voxels: Vec<(&ThreeRtVoxels, &GlobalTransform)> = extras
                .voxels
                .iter()
                .filter(|(_, _, _, _, _, _, vis, _)| vis.get())
                .map(|(_, vox, _, _, _, gt, _, _)| (vox.into_inner(), gt))
                .collect();
            match build_voxel_occupancy(visible_voxels.into_iter()) {
                Some(new_occ) => {
                    let mut replace_with = Some(new_occ);
                    if let Some(existing_arc) = &bridge.world.voxel_occupancy {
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
                        bridge.world.voxel_occupancy = Some(Arc::new(RwLock::new(new_occ)));
                        bridge.world.changes.structural = true;
                    }
                }
                None => {
                    if bridge.world.voxel_occupancy.take().is_some() {
                        bridge.world.changes.structural = true;
                    }
                }
            }
        }
        bridge.voxel_occupancy_active = true;
    } else if bridge.voxel_occupancy_active {
        bridge.world.voxel_occupancy = None;
        bridge.voxel_occupancy_active = false;
    }

    // 6. Sync sky / fog / weather environment.
    let sun_id = explicit_sun.or(fallback_sun);
    let env_desc = match environment.as_deref() {
        Some(env) => environment_to_desc(env, sun_id, |img| {
            bridge.ensure_texture(img, &assets.images, streams)
        }),
        None => default_environment(sun_id),
    };
    if !bridge
        .last_env
        .as_ref()
        .is_some_and(|old| env_eq(old, &env_desc))
    {
        bridge.world.set_environment(env_desc.clone());
        bridge.last_env = Some(env_desc);
    }

    // 7. Snapshot incremental changes for every active ThreeRT camera view this frame.
    bridge.world.apply_sway(bridge.elapsed_seconds);
    let changes = bridge.world.take_changes();
    let grid_dirty = core::mem::take(&mut bridge.world.grid_dirty);
    let grid_sources = core::mem::take(&mut bridge.world.grid_sources);
    let particle_spawns = core::mem::take(&mut bridge.world.particle_spawns);
    let occupancy_dirty = bridge
        .world
        .voxel_occupancy
        .as_ref()
        .map(|o| {
            let mut guard = o.write().unwrap_or_else(std::sync::PoisonError::into_inner);
            core::mem::take(&mut guard.dirty)
        })
        .unwrap_or_default();
    if changes.any()
        || !grid_dirty.is_empty()
        || !grid_sources.is_empty()
        || !particle_spawns.is_empty()
        || !occupancy_dirty.is_empty()
    {
        bridge.version = bridge.version.wrapping_add(1);
        bridge.frame_changes = changes;
        bridge.frame_grid_dirty = grid_dirty;
        bridge.frame_grid_sources = grid_sources;
        bridge.frame_particle_spawns = particle_spawns;
        bridge.frame_occupancy_dirty = occupancy_dirty;
    } else {
        bridge.frame_changes = world::Changes::default();
        bridge.frame_grid_dirty.clear();
        bridge.frame_grid_sources.clear();
        bridge.frame_particle_spawns.clear();
        bridge.frame_occupancy_dirty.clear();
    }
}

fn hash_f32_slice(data: &[f32]) -> (usize, u64) {
    const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
    let mut hash = FNV_OFFSET;
    for &value in data {
        for byte in value.to_bits().to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(FNV_PRIME);
        }
    }
    (data.len(), hash)
}

fn grid_signature(grid: &ThreeRtDensityGrid) -> GridSignature {
    (
        grid.dims,
        grid.channels,
        grid.program.clone(),
        grid.program_params.clone(),
        grid.data.as_deref().map(hash_f32_slice),
    )
}

fn light_casts_shadow(light: &desc::Light) -> bool {
    match light {
        desc::Light::Directional { cast_shadow, .. }
        | desc::Light::Point { cast_shadow, .. }
        | desc::Light::Spot { cast_shadow, .. }
        | desc::Light::Rect { cast_shadow, .. } => *cast_shadow,
    }
}

fn light_eq(a: &desc::Light, b: &desc::Light) -> bool {
    match (a, b) {
        (
            desc::Light::Directional {
                color: c1,
                cast_shadow: s1,
                intensity: i1,
                angular_diameter: a1,
                volumetric_scattering: v1,
                specular_scale: sp1,
            },
            desc::Light::Directional {
                color: c2,
                cast_shadow: s2,
                intensity: i2,
                angular_diameter: a2,
                volumetric_scattering: v2,
                specular_scale: sp2,
            },
        ) => c1 == c2 && s1 == s2 && i1 == i2 && a1 == a2 && v1 == v2 && sp1 == sp2,
        (
            desc::Light::Point {
                color: c1,
                cast_shadow: s1,
                intensity: i1,
                radius: r1,
                range: ra1,
                volumetric_scattering: v1,
                specular_scale: sp1,
            },
            desc::Light::Point {
                color: c2,
                cast_shadow: s2,
                intensity: i2,
                radius: r2,
                range: ra2,
                volumetric_scattering: v2,
                specular_scale: sp2,
            },
        ) => c1 == c2 && s1 == s2 && i1 == i2 && r1 == r2 && ra1 == ra2 && v1 == v2 && sp1 == sp2,
        (
            desc::Light::Spot {
                color: c1,
                cast_shadow: s1,
                intensity: i1,
                radius: r1,
                range: ra1,
                angle: an1,
                penumbra: p1,
                volumetric_scattering: v1,
                specular_scale: sp1,
            },
            desc::Light::Spot {
                color: c2,
                cast_shadow: s2,
                intensity: i2,
                radius: r2,
                range: ra2,
                angle: an2,
                penumbra: p2,
                volumetric_scattering: v2,
                specular_scale: sp2,
            },
        ) => {
            c1 == c2
                && s1 == s2
                && i1 == i2
                && r1 == r2
                && ra1 == ra2
                && an1 == an2
                && p1 == p2
                && v1 == v2
                && sp1 == sp2
        }
        (
            desc::Light::Rect {
                color: c1,
                cast_shadow: s1,
                intensity: i1,
                width: w1,
                height: h1,
                range: ra1,
                barn_door_angle: b1,
                volumetric_scattering: v1,
                specular_scale: sp1,
                visible: vi1,
            },
            desc::Light::Rect {
                color: c2,
                cast_shadow: s2,
                intensity: i2,
                width: w2,
                height: h2,
                range: ra2,
                barn_door_angle: b2,
                volumetric_scattering: v2,
                specular_scale: sp2,
                visible: vi2,
            },
        ) => {
            c1 == c2
                && s1 == s2
                && i1 == i2
                && w1 == w2
                && h1 == h2
                && ra1 == ra2
                && b1 == b2
                && v1 == v2
                && sp1 == sp2
                && vi1 == vi2
        }
        _ => false,
    }
}

fn fog_eq(a: &Option<desc::Fog>, b: &Option<desc::Fog>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(f1), Some(f2)) => {
            let vol_eq = match (&f1.volumetric, &f2.volumetric) {
                (None, None) => true,
                (Some(v1), Some(v2)) => {
                    v1.scattering == v2.scattering
                        && v1.anisotropy == v2.anisotropy
                        && v1.extinction_scale == v2.extinction_scale
                        && v1.albedo == v2.albedo
                        && v1.distance == v2.distance
                }
                _ => false,
            };
            f1.density == f2.density
                && f1.height_falloff == f2.height_falloff
                && f1.height == f2.height
                && f1.color == f2.color
                && f1.intensity == f2.intensity
                && f1.start_distance == f2.start_distance
                && f1.max_opacity == f2.max_opacity
                && vol_eq
        }
        _ => false,
    }
}

fn env_eq(a: &desc::Environment, b: &desc::Environment) -> bool {
    a.sky == b.sky
        && fog_eq(&a.fog, &b.fog)
        && a.background == b.background
        && a.wetness == b.wetness
        && a.rain == b.rain
        && a.cloud_cover == b.cloud_cover
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ThreeRtPlugin;
    use bevy_app::App;
    use bevy_asset::RenderAssetUsages;
    use wgpu::{Extent3d, TextureDimension, TextureFormat};

    #[test]
    fn pending_image_resolves_waiting_material() {
        let mut bridge = ThreeRtWorldBridge::default();
        let mut images = Assets::<Image>::default();
        let mut materials = Assets::<StandardMaterial>::default();
        let pending_image_handle = images.reserve_handle();
        let pending_image_id = pending_image_handle.id();
        let mat_handle = materials.add(StandardMaterial {
            base_color_texture: Some(pending_image_handle.clone()),
            ..StandardMaterial::default()
        });

        let empty_dirty_mats = HashSet::default();
        let empty_dirty_keys = HashSet::default();
        let mat_id = bridge.ensure_shared_material(
            &mat_handle,
            false,
            &materials,
            &images,
            None,
            &empty_dirty_mats,
            &empty_dirty_keys,
        );
        assert!(bridge.world.materials[&mat_id].map.is_none());
        assert!(bridge
            .pending_image_materials
            .get(&pending_image_id)
            .is_some_and(|keys| keys.contains(&MaterialKey::Shared(mat_handle.id(), false))));

        let _ = images.insert(
            pending_image_id,
            Image::new(
                Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                TextureDimension::D2,
                vec![255, 128, 64, 255],
                TextureFormat::Rgba8UnormSrgb,
                RenderAssetUsages::default(),
            ),
        );

        let mut dirty_keys = HashSet::default();
        if let Some(waiting) = bridge.pending_image_materials.remove(&pending_image_id) {
            dirty_keys.extend(waiting);
        }
        let mat_id_after = bridge.ensure_shared_material(
            &mat_handle,
            false,
            &materials,
            &images,
            None,
            &empty_dirty_mats,
            &dirty_keys,
        );
        assert_eq!(mat_id_after, mat_id);
        let tex_id = bridge.world.materials[&mat_id]
            .map
            .expect("texture resolved");
        assert!(bridge.world.textures.contains_key(&tex_id));
        assert!(bridge.pending_image_materials.is_empty());
    }

    #[test]
    fn configure_threert_cameras_overrides_camera3d_defaults() {
        use bevy_camera::Camera3d;

        let mut app = App::new();
        // Mirror Core3dPlugin's required components on Camera3d, which would otherwise override
        // ThreeRtCamera's defaults when users spawn (Camera3d::default(), ThreeRtCamera::default()).
        app.register_required_components_with::<Camera3d, DebandDither>(|| DebandDither::Enabled)
            .register_required_components::<Camera3d, Tonemapping>()
            .register_required_components_with::<Camera3d, Msaa>(|| Msaa::Sample4)
            .add_plugins(ThreeRtPlugin);

        let combined = app
            .world_mut()
            .spawn((Camera3d::default(), ThreeRtCamera::default()))
            .id();
        let standalone = app.world_mut().spawn(ThreeRtCamera::default()).id();

        app.update();

        for entity in [combined, standalone] {
            let world = app.world();
            assert_eq!(world.get::<Tonemapping>(entity), Some(&Tonemapping::None));
            assert_eq!(
                world.get::<DebandDither>(entity),
                Some(&DebandDither::Disabled)
            );
            assert_eq!(world.get::<Msaa>(entity), Some(&Msaa::Off));
        }
    }

    #[test]
    fn configure_threert_cameras_preserves_tonemapping_for_linear_hdr() {
        use bevy_camera::Camera3d;

        let mut app = App::new();
        app.register_required_components_with::<Camera3d, DebandDither>(|| DebandDither::Enabled)
            .register_required_components::<Camera3d, Tonemapping>()
            .register_required_components_with::<Camera3d, Msaa>(|| Msaa::Sample4)
            .add_plugins(ThreeRtPlugin);

        let entity = app
            .world_mut()
            .spawn((
                Camera3d::default(),
                Tonemapping::Reinhard,
                ThreeRtCamera {
                    output_mode: ThreeRtOutputMode::LinearHdr,
                    ..ThreeRtCamera::default()
                },
            ))
            .id();

        app.update();
        assert_eq!(
            app.world().get::<Tonemapping>(entity),
            Some(&Tonemapping::Reinhard)
        );
        assert_eq!(
            app.world().get::<DebandDither>(entity),
            Some(&DebandDither::Enabled)
        );
        assert_eq!(app.world().get::<Msaa>(entity), Some(&Msaa::Off));

        // Switching back to Tonemapped disables Bevy tonemapping and dithering.
        app.world_mut()
            .get_mut::<ThreeRtCamera>(entity)
            .unwrap()
            .output_mode = ThreeRtOutputMode::Tonemapped;
        app.update();
        assert_eq!(
            app.world().get::<Tonemapping>(entity),
            Some(&Tonemapping::None)
        );
        assert_eq!(
            app.world().get::<DebandDither>(entity),
            Some(&DebandDither::Disabled)
        );
    }

    #[test]
    fn density_grid_and_voxels_and_particles_sync_incrementally() {
        use crate::components::ThreeRtGridSource;
        use bevy_app::{SubApp, Update};
        use bevy_color::Color;
        use bevy_math::Vec3;
        use bevy_render::MainWorld;
        use bevy_transform::components::Transform;

        let mut main_app = App::new();
        main_app
            .init_resource::<Time>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<ThreeRtShaders>()
            .add_message::<AssetEvent<Mesh>>()
            .add_message::<AssetEvent<Image>>()
            .add_message::<AssetEvent<StandardMaterial>>();

        main_app
            .world_mut()
            .resource_mut::<ThreeRtShaders>()
            .insert_volume_fn("smoke", ThreeRtShaderSource::new("fn vf_smoke() {}"))
            .insert_grid_program("advect", ThreeRtShaderSource::new("fn gp_advect() {}"))
            .insert_particle_fn("sparks", ThreeRtShaderSource::new("fn pf_sparks() {}"));

        let mut grid = ThreeRtDensityGrid::simulated([4, 4, 4], "advect");
        grid.sources.push(ThreeRtGridSource {
            position: Vec3::new(0.0, 0.5, 0.0),
            radius: 0.3,
            field_a: [1.0, 0.0, 0.0, 0.0],
            field_b: [0.0, 1.0, 0.0, 0.0],
        });
        let vol_entity = main_app
            .world_mut()
            .spawn((
                ThreeRtVolume {
                    function: String::from("smoke"),
                    majorant: 2.0,
                    ..ThreeRtVolume::default()
                },
                grid,
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        let mut vox = ThreeRtVoxels::new(0.5);
        let stone = vox.add_material(ThreeRtVoxelPaletteEntry {
            color: Color::linear_rgb(0.4, 0.4, 0.4),
            ..ThreeRtVoxelPaletteEntry::default()
        });
        let glow = vox.add_material(ThreeRtVoxelPaletteEntry {
            color: Color::linear_rgb(1.0, 0.6, 0.2),
            emissive: [10.0, 5.0, 1.0],
            ..ThreeRtVoxelPaletteEntry::default()
        });
        vox.set(0, 0, 0, stone);
        vox.set(1, 0, 0, glow);
        let vox_entity = main_app
            .world_mut()
            .spawn((
                vox,
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        let part_mat = main_app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());
        let part_entity = main_app
            .world_mut()
            .spawn((
                ThreeRtParticles {
                    count: 32,
                    emitter: String::from("sparks"),
                    params: alloc::vec![1.0, 2.0],
                    material: part_mat,
                    emitter_area: 0.01,
                },
                ThreeRtCastShadow(true),
                ThreeRtCustomData([0.25, 0.5, 0.75, 1.0]),
                ThreeRtMaterialFn::new("spark_mat"),
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        let mut render_sub = SubApp::new();
        render_sub
            .init_resource::<ThreeRtWorldBridge>()
            .add_systems(Update, extract_threert_world);
        let run_extract = |main: &mut App, render: &mut SubApp| {
            let mut mw = MainWorld::default();
            core::mem::swap(&mut *mw, main.world_mut());
            render.world_mut().insert_resource(mw);
            render.world_mut().run_schedule(Update);
            let mut back = render.world_mut().remove_resource::<MainWorld>().unwrap();
            core::mem::swap(&mut *back, main.world_mut());
        };

        // Initial extraction registers grid program, volume+grid+sources, 2 voxel parts, and particles.
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(bridge.world.grid_programs.contains_key("advect"));
            assert!(bridge.world.particle_fns.contains_key("sparks"));
            let synced_vol = &bridge.volume_entities[&vol_entity];
            let gid = synced_vol.grid_id.expect("grid linked");
            assert!(bridge.world.grids.contains_key(&gid));
            assert_eq!(
                bridge
                    .frame_grid_sources
                    .get(&synced_vol.object_id)
                    .map(Vec::len),
                Some(12)
            );
            assert_eq!(bridge.voxel_entities[&vox_entity].parts.len(), 2);
            let synced_part = &bridge.particle_entities[&part_entity];
            assert!(synced_part.cast_shadow);
            assert_eq!(synced_part.custom, [0.25, 0.5, 0.75, 1.0]);
            assert!(bridge
                .custom_material_specs
                .contains_key(&(part_entity, CustomMaterialKind::Particles)));
        }

        // Mutating only `sources` emits new grid sources without resetting or re-uploading the grid.
        main_app
            .world_mut()
            .get_mut::<ThreeRtDensityGrid>(vol_entity)
            .unwrap()
            .sources[0]
            .position = Vec3::new(0.25, 0.5, 0.0);
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(!bridge.frame_changes.media);
            assert!(bridge.frame_grid_dirty.is_empty());
            let obj_id = bridge.volume_entities[&vol_entity].object_id;
            assert_eq!(bridge.frame_grid_sources[&obj_id][0], 0.25);
        }

        // Live voxel edit: add a stone voxel and remove the sole glow voxel.
        {
            let mut v = main_app
                .world_mut()
                .get_mut::<ThreeRtVoxels>(vox_entity)
                .unwrap();
            v.set(0, 1, 0, stone);
            v.clear(1, 0, 0);
        }
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            let synced_vox = &bridge.voxel_entities[&vox_entity];
            assert_eq!(synced_vox.parts.len(), 1);
            let stone_part = &synced_vox.parts[&stone];
            assert!(bridge.frame_changes.geometries.contains(&stone_part.geo_id));
            assert!(!bridge.frame_changes.removed.is_empty());
        }

        // Despawning voxels and particles cleans up all ThreeRT objects and geometries.
        main_app.world_mut().despawn(vox_entity);
        main_app.world_mut().despawn(part_entity);
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(bridge.voxel_entities.is_empty());
            assert!(bridge.particle_entities.is_empty());
            assert!(!bridge
                .custom_material_specs
                .contains_key(&(part_entity, CustomMaterialKind::Particles)));
            assert!(bridge.world.geometries.is_empty());
        }
    }

    #[test]
    fn instanced_sway_stream_and_procedural_asset_sync_incrementally() {
        use bevy_app::{SubApp, Update};
        use bevy_asset::RenderAssetUsages;
        use bevy_image::Image;
        use bevy_math::Vec3;
        use bevy_mesh::{Indices, PrimitiveTopology};
        use bevy_render::MainWorld;
        use bevy_transform::components::Transform;
        use core::time::Duration;
        use wgpu::{Extent3d, TextureDimension, TextureFormat};

        let mut main_app = App::new();
        main_app
            .init_resource::<Time>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<ThreeRtShaders>()
            .init_resource::<ThreeRtStreamTextures>()
            .insert_resource(ThreeRtAssetRoot(PathBuf::from("/tmp/threert_assets")))
            .add_message::<AssetEvent<Mesh>>()
            .add_message::<AssetEvent<Image>>()
            .add_message::<AssetEvent<StandardMaterial>>();

        main_app
            .world_mut()
            .resource_mut::<ThreeRtShaders>()
            .insert_geometry_fn("kit", ThreeRtShaderSource::new("fn gf_kit() {}"));

        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        );
        mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
        let mesh_handle = main_app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(mesh);

        let img = Image::new(
            Extent3d {
                width: 2,
                height: 1,
                depth_or_array_layers: 1,
            },
            TextureDimension::D2,
            vec![10, 20, 30, 255, 40, 50, 60, 255],
            TextureFormat::Rgba8UnormSrgb,
            RenderAssetUsages::default(),
        );
        let img_handle = main_app
            .world_mut()
            .resource_mut::<Assets<Image>>()
            .add(img);
        main_app
            .world_mut()
            .resource_mut::<ThreeRtStreamTextures>()
            .register(&img_handle, "display");
        let mat_handle = main_app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial {
                base_color_texture: Some(img_handle.clone()),
                ..StandardMaterial::default()
            });

        let inst_entity = main_app
            .world_mut()
            .spawn((
                Name::new("grove"),
                ThreeRtInstancedMesh::mesh(
                    mesh_handle,
                    mat_handle.clone(),
                    vec![
                        Mat4::from_translation(Vec3::new(0.0, 0.0, 0.0)),
                        Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0)),
                    ],
                )
                .with_capacity(4)
                .with_colors(vec![[1.0, 0.2, 0.2], [0.2, 1.0, 0.2]])
                .with_custom(vec![[0.1, 0.2, 0.3, 0.4], [0.5, 0.6, 0.7, 0.8]]),
                ThreeRtSway {
                    strength: 0.25,
                    frequency: 1.0,
                    phase: Some(0.0),
                    ..ThreeRtSway::default()
                },
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        let proc_entity = main_app
            .world_mut()
            .spawn((
                Name::new("asset_proc"),
                ThreeRtProceduralMesh {
                    function: String::from("kit"),
                    asset: Some(String::from("meshes/building.proc")),
                    materials: vec![mat_handle],
                    ..ThreeRtProceduralMesh::default()
                },
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        let mut render_sub = SubApp::new();
        render_sub
            .init_resource::<ThreeRtWorldBridge>()
            .add_systems(Update, extract_threert_world);
        let run_extract = |main: &mut App, render: &mut SubApp| {
            let mut mw = MainWorld::default();
            core::mem::swap(&mut *mw, main.world_mut());
            render.world_mut().insert_resource(mw);
            render.world_mut().run_schedule(Update);
            let mut back = render.world_mut().remove_resource::<MainWorld>().unwrap();
            core::mem::swap(&mut *back, main.world_mut());
        };

        run_extract(&mut main_app, &mut render_sub);
        let inst_obj_id = {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert_eq!(bridge.asset_root, PathBuf::from("/tmp/threert_assets"));
            assert_eq!(bridge.object_entities.get("grove"), Some(&inst_entity));
            assert_eq!(bridge.object_entities.get("asset_proc"), Some(&proc_entity));
            let synced = &bridge.instanced_entities[&inst_entity];
            assert!(!bridge.world.objects[&synced.object_id].movable);
            let table = &bridge.world.instanced[&synced.object_id];
            assert_eq!(table.count, 2);
            assert!(table.colors.is_some());
            assert!(table.custom.is_some());
            let proc_geo_id = bridge.proc_entities[&proc_entity].geo_id;
            assert!(matches!(
                bridge.world.proc_geometries.get(&proc_geo_id).map(Arc::as_ref),
                Some(world::ProcGeometry { function, source: world::ProcSource::Asset(uri) })
                    if function == "kit" && uri == "meshes/building.proc"
            ));
            let tex_id = bridge.textures[&img_handle.id()];
            assert!(matches!(
                bridge.world.textures.get(&tex_id).map(|t| &t.source),
                Some(world::TextureSource::Stream { name, width: 2, height: 1, .. }) if name == "display"
            ));
            synced.object_id
        };

        // Advancing Time applies sway to the instanced object in place without structural rebuild.
        main_app
            .world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_millis(250));
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(!bridge.frame_changes.structural);
            assert!(bridge.frame_changes.instanced.contains(&inst_obj_id));
        }

        // Updating matrices/count and clearing `custom` stays in place (`changes.instanced`).
        {
            let mut inst = main_app
                .world_mut()
                .get_mut::<ThreeRtInstancedMesh>(inst_entity)
                .unwrap();
            inst.matrices
                .push(Mat4::from_translation(Vec3::new(4.0, 0.0, 0.0)));
            inst.custom = None;
        }
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(!bridge.frame_changes.structural);
            assert!(bridge.frame_changes.instanced.contains(&inst_obj_id));
            let table = &bridge.world.instanced[&inst_obj_id];
            assert_eq!(table.count, 3);
            assert!(table.custom.is_none());
            assert!(table.colors.is_some());
        }

        // Clearing `colors` triggers a structural rebuild so the kernel flag updates.
        main_app
            .world_mut()
            .get_mut::<ThreeRtInstancedMesh>(inst_entity)
            .unwrap()
            .colors = None;
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(bridge.frame_changes.structural);
            assert!(bridge.world.instanced[&inst_obj_id].colors.is_none());
        }

        // Same-size edit on a registered streaming Image writes in place without touching `changes.textures`.
        let prev_stream_gen = render_sub
            .world()
            .resource::<ThreeRtWorldBridge>()
            .stream_gen;
        {
            let mut images = main_app.world_mut().resource_mut::<Assets<Image>>();
            let mut img = images.get_mut(&img_handle).unwrap();
            img.data = Some(vec![200, 100, 50, 255, 10, 20, 30, 255]);
        }
        main_app.world_mut().write_message(AssetEvent::Modified {
            id: img_handle.id(),
        });
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert_eq!(bridge.stream_gen, prev_stream_gen + 1);
            assert!(bridge.frame_changes.textures.is_empty());
            let (w, h, bytes) = &bridge.frame_stream_writes["display"];
            assert_eq!((*w, *h), (2, 1));
            assert_eq!(bytes.as_slice(), &[200, 100, 50, 255, 10, 20, 30, 255]);
        }
    }

    #[test]
    fn gpu_particles_particle_data_skinning_morph_and_picks_sync_incrementally() {
        use crate::components::{
            ThreeRtParticleSpawn, ThreeRtPickHit, ThreeRtPickRequest, ThreeRtPickResult,
        };
        use bevy_app::{SubApp, Update};
        use bevy_asset::RenderAssetUsages;
        use bevy_color::Color;
        use bevy_math::{Vec2, Vec3};
        use bevy_mesh::{
            morph::MorphAttributes, Indices, PrimitiveTopology, VertexAttributeValues,
        };
        use bevy_render::MainWorld;
        use bevy_transform::components::Transform;

        let mut main_app = App::new();
        main_app
            .init_resource::<Time>()
            .init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<Image>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<Assets<SkinnedMeshInverseBindposes>>()
            .init_resource::<ThreeRtShaders>()
            .init_resource::<ThreeRtPickRequests>()
            .init_resource::<ThreeRtPickResults>()
            .init_resource::<ThreeRtPickInbox>()
            .add_message::<AssetEvent<Mesh>>()
            .add_message::<AssetEvent<Image>>()
            .add_message::<AssetEvent<StandardMaterial>>();

        main_app
            .world_mut()
            .resource_mut::<ThreeRtShaders>()
            .insert_particle_fn("rows", ThreeRtShaderSource::new("fn pf_rows() {}"))
            .insert_particle_program(
                "rain",
                ThreeRtParticleProgramSource::new("fn pe_rain() {}", "fn pu_rain() {}"),
            );

        let mat = main_app
            .world_mut()
            .resource_mut::<Assets<StandardMaterial>>()
            .add(StandardMaterial::default());

        // Stateless particles with CPU per-particle rows.
        let part_entity = main_app
            .world_mut()
            .spawn((
                ThreeRtParticles {
                    count: 2,
                    emitter: String::from("rows"),
                    params: Vec::new(),
                    material: mat.clone(),
                    emitter_area: 0.0,
                },
                ThreeRtParticleData::new(1, vec![[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0]]),
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        // Voxels + stateful GPU particles colliding with voxels.
        let mut vox = ThreeRtVoxels::new(1.0);
        let stone = vox.add_material(ThreeRtVoxelPaletteEntry {
            color: Color::linear_rgb(0.5, 0.5, 0.5),
            ..ThreeRtVoxelPaletteEntry::default()
        });
        vox.set(0, 0, 0, stone);
        vox.set(2, 0, 0, stone);
        let vox_entity = main_app
            .world_mut()
            .spawn((
                vox,
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        let gp_entity = main_app
            .world_mut()
            .spawn((
                ThreeRtGpuParticles {
                    capacity: 64,
                    program: String::from("rain"),
                    params: vec![1.0],
                    material: mat.clone(),
                    emitter_area: 0.0,
                    rate: 10.0,
                    collide: ThreeRtParticleCollide {
                        plane: Some(0.0),
                        voxels: true,
                        ..ThreeRtParticleCollide::default()
                    },
                    spawns: vec![ThreeRtParticleSpawn {
                        position: Vec3::new(1.0, 2.0, 3.0),
                        tag: 7.0,
                        color: [1.0, 0.5, 0.25, 1.0],
                    }],
                },
                Transform::default(),
                GlobalTransform::default(),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        // Skinned + morph-target mesh.
        let mut skin_mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        skin_mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        );
        skin_mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
        skin_mesh = skin_mesh.with_morph_targets(vec![
            MorphAttributes::new(Vec3::new(0.0, 0.5, 0.0), Vec3::ZERO, Vec3::ZERO),
            MorphAttributes::new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO),
            MorphAttributes::new(Vec3::ZERO, Vec3::ZERO, Vec3::ZERO),
        ]);
        skin_mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(vec![[0, 0, 0, 0]; 3]),
        );
        skin_mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[1.0, 0.0, 0.0, 0.0]; 3]);
        let skin_mesh_handle = main_app
            .world_mut()
            .resource_mut::<Assets<Mesh>>()
            .add(skin_mesh);
        let ibp = main_app
            .world_mut()
            .resource_mut::<Assets<SkinnedMeshInverseBindposes>>()
            .add(SkinnedMeshInverseBindposes::from(vec![Mat4::IDENTITY]));
        let joint_entity = main_app
            .world_mut()
            .spawn(GlobalTransform::from(Transform::from_xyz(0.0, 2.0, 0.0)))
            .id();
        let morph_weights = MorphWeights::new(vec![1.0], Some(skin_mesh_handle.clone())).unwrap();
        let skinned_entity = main_app
            .world_mut()
            .spawn((
                Name::new("rig"),
                ThreeRtMesh3d(skin_mesh_handle),
                MeshMaterial3d(mat),
                SkinnedMesh {
                    inverse_bindposes: ibp,
                    joints: vec![joint_entity],
                },
                morph_weights,
                Transform::from_xyz(99.0, 99.0, 99.0),
                GlobalTransform::from(Transform::from_xyz(99.0, 99.0, 99.0)),
                InheritedVisibility::VISIBLE,
            ))
            .id();

        let cam_entity = main_app
            .world_mut()
            .spawn(ThreeRtCamera {
                reset_history: true,
                ..ThreeRtCamera::default()
            })
            .id();
        main_app
            .world_mut()
            .resource_mut::<ThreeRtPickRequests>()
            .request(cam_entity, Vec2::new(0.5, 0.5));

        let mut render_sub = SubApp::new();
        render_sub
            .init_resource::<ThreeRtWorldBridge>()
            .add_systems(Update, extract_threert_world);
        let run_extract = |main: &mut App, render: &mut SubApp| {
            let mut mw = MainWorld::default();
            core::mem::swap(&mut *mw, main.world_mut());
            render.world_mut().insert_resource(mw);
            render.world_mut().run_schedule(Update);
            let mut back = render.world_mut().remove_resource::<MainWorld>().unwrap();
            core::mem::swap(&mut *back, main.world_mut());
        };

        run_extract(&mut main_app, &mut render_sub);
        let (part_obj_id, gp_obj_id, skinned_geo_id) = {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(bridge.world.particle_programs.contains_key("rain"));
            let part_obj_id = bridge.particle_entities[&part_entity].object_id;
            assert_eq!(bridge.world.particle_data[&part_obj_id].rows, 1);
            let gp_obj_id = bridge.gpu_particle_entities[&gp_entity].object_id;
            assert_eq!(
                bridge.frame_particle_spawns.get(&gp_obj_id).map(Vec::len),
                Some(8)
            );
            assert!(bridge.world.voxel_occupancy.is_some());
            assert_eq!(
                bridge.pending_picks,
                vec![ThreeRtPickRequest {
                    camera: cam_entity,
                    uv: Vec2::new(0.5, 0.5),
                }]
            );

            let synced_skin = &bridge.mesh_entities[&skinned_entity];
            assert!(synced_skin.deformed_geo);
            assert!(synced_skin.own_blas);
            // Skinned vertices are already in world space, so object matrix is identity.
            assert_eq!(synced_skin.matrix, RtMat4::IDENTITY);
            let geo = &bridge.world.geometries[&synced_skin.geo_id];
            // Vertex 0: (0,0,0) + 1.0*(0,0.5,0) + joint(0,2,0) = (0, 2.5, 0).
            assert!((geo.positions[1] - 2.5).abs() < 1e-5);
            (part_obj_id, gp_obj_id, synced_skin.geo_id)
        };

        // Updating particle data with the same row count, editing a voxel inside the existing
        // occupancy bounds, and moving the joint/morph all update in place.
        main_app
            .world_mut()
            .get_mut::<ThreeRtParticleData>(part_entity)
            .unwrap()
            .data[0] = [9.0, 8.0, 7.0, 6.0];
        main_app
            .world_mut()
            .get_mut::<ThreeRtVoxels>(vox_entity)
            .unwrap()
            .set(1, 0, 0, stone);
        *main_app
            .world_mut()
            .get_mut::<GlobalTransform>(joint_entity)
            .unwrap() = GlobalTransform::from(Transform::from_xyz(0.0, 4.0, 0.0));
        main_app
            .world_mut()
            .get_mut::<MorphWeights>(skinned_entity)
            .unwrap()
            .weights_mut()[0] = 0.0;
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(!bridge.frame_changes.structural);
            assert!(bridge.frame_changes.particle_data.contains(&part_obj_id));
            assert!(!bridge.frame_occupancy_dirty.is_empty());
            assert!(bridge.frame_changes.geometries.contains(&skinned_geo_id));
            let geo = &bridge.world.geometries[&skinned_geo_id];
            assert!((geo.positions[1] - 4.0).abs() < 1e-5);
        }

        // Setting particle data rows = 0 clears particle_data structurally.
        main_app
            .world_mut()
            .get_mut::<ThreeRtParticleData>(part_entity)
            .unwrap()
            .rows = 0;
        run_extract(&mut main_app, &mut render_sub);
        {
            let bridge = render_sub.world().resource::<ThreeRtWorldBridge>();
            assert!(!bridge.world.particle_data.contains_key(&part_obj_id));
            assert!(bridge.frame_changes.structural);
        }

        // `clear_threert_frame_buffers` clears one-shot queues and drains ThreeRtPickInbox.
        main_app
            .world_mut()
            .resource::<ThreeRtPickInbox>()
            .0
            .lock()
            .unwrap()
            .push(ThreeRtPickResult {
                camera: cam_entity,
                uv: Vec2::new(0.5, 0.5),
                hit: Some(ThreeRtPickHit {
                    entity: Some(skinned_entity),
                    name: String::from("rig"),
                    position: Vec3::new(0.0, 4.0, 0.0),
                    instance_index: None,
                }),
            });
        main_app.add_systems(Update, clear_threert_frame_buffers);
        main_app.world_mut().run_schedule(Update);
        assert!(
            !main_app
                .world()
                .get::<ThreeRtCamera>(cam_entity)
                .unwrap()
                .reset_history
        );
        assert!(main_app
            .world()
            .get::<ThreeRtGpuParticles>(gp_entity)
            .unwrap()
            .spawns
            .is_empty());
        assert!(main_app
            .world()
            .resource::<ThreeRtPickRequests>()
            .0
            .is_empty());
        let results = &main_app.world().resource::<ThreeRtPickResults>().0;
        assert_eq!(results.len(), 1);
        assert_eq!(
            results[0].hit.as_ref().unwrap().entity,
            Some(skinned_entity)
        );
        let _ = gp_obj_id;
    }
}
