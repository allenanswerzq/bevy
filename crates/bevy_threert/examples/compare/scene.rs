//! Declarative scene descriptions shared by the native `ThreeRT` and `bevy_threert` runners.
//!
//! Each scene is described once as pure data and translated independently into:
//! - a native `threert_render::world::World` using `ThreeRT`'s conventions
//!   (`three.js` UVs, candela local lights, `specular_intensity`, `desc::*`), and
//! - idiomatic Bevy ECS entities (`ThreeRtMesh3d`, `StandardMaterial`, Bevy lights,
//!   `ThreeRtEnvironment`, `ThreeRtCamera`, and `ThreeRT` extension components).

use bevy_color::{Color, LinearRgba};
use bevy_math::{ops, Mat4, Quat, Vec2, Vec3};

/// Index into [`Scene::textures`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextureId(pub usize);

/// Index into [`Scene::shapes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShapeId(pub usize);

/// Index into [`Scene::materials`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MaterialId(pub usize);

/// Index into [`Scene::objects`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ObjectId(pub usize);

/// Index into [`Scene::lights`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LightId(pub usize);

/// Index into [`Scene::volumes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VolumeId(pub usize);

/// Index into [`Scene::voxels`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VoxelId(pub usize);

/// Index into [`Scene::particles`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ParticleId(pub usize);

/// Index into [`Scene::instanced_meshes`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InstancedId(pub usize);

/// Index into [`Scene::skinned_morphs`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkinnedMorphId(pub usize);

/// Index into [`Scene::gpu_particles`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GpuParticleId(pub usize);

/// RGB color literal distinguishing linear Rec.709 values from 8-bit sRGB.
#[derive(Clone, Copy, Debug)]
pub enum Rgb {
    /// Linear Rec.709 RGB (matches `@threert/scene` `Color::setRGB` and `Color::linear_rgb`).
    Linear([f32; 3]),
    /// 8-bit sRGB (matches `@threert/scene` `new Color(0xRRGGBB)` and `Color::srgb_u8`).
    Srgb(u8, u8, u8),
}

impl Rgb {
    pub fn to_bevy(self) -> Color {
        match self {
            Self::Linear([r, g, b]) => Color::linear_rgb(r, g, b),
            Self::Srgb(r, g, b) => Color::srgb_u8(r, g, b),
        }
    }

    pub fn to_linear_rgb(self) -> [f32; 3] {
        let lin: LinearRgba = self.to_bevy().into();
        [lin.red, lin.green, lin.blue]
    }
}

/// Primitive mesh shape built with each engine's own primitive generator.
#[derive(Clone, Copy, Debug)]
pub enum Shape {
    /// Axis-aligned box (`BoxGeometry` in `ThreeRT`, `Cuboid` in Bevy).
    Box { width: f32, height: f32, depth: f32 },
    /// Horizontal ground plane in XZ (`PlaneGeometry` rotated `-PI/2` around X in `ThreeRT`,
    /// `Plane3d` in Bevy).
    GroundPlane { width: f32, depth: f32 },
    /// Vertical quad facing `+Z` (`PlaneGeometry` in `ThreeRT`, `Rectangle` in Bevy).
    Quad { width: f32, height: f32 },
    /// UV sphere (`SphereGeometry(r, sectors, stacks)` in `ThreeRT`, `Sphere::uv` in Bevy).
    Sphere {
        radius: f32,
        sectors: u32,
        stacks: u32,
    },
    /// Subdivided wavy heightfield in XZ used to test live dynamic mesh deformation.
    WaveGrid {
        width: f32,
        depth: f32,
        segs_x: u32,
        segs_z: u32,
        amplitude: f32,
        phase: f32,
    },
}

/// Raw triangle attributes for [`Shape::WaveGrid`] shared by both runners.
pub struct WaveGridMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Top-left UV origin (Bevy convention); native `ThreeRT` flips `v` to `1.0 - v`.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
}

/// Generates deterministic triangle data for [`Shape::WaveGrid`].
pub fn build_wave_grid_data(
    width: f32,
    depth: f32,
    segs_x: u32,
    segs_z: u32,
    amplitude: f32,
    phase: f32,
) -> WaveGridMesh {
    let sx = segs_x.max(2) as usize;
    let sz = segs_z.max(2) as usize;
    let cols = sx + 1;
    let rows = sz + 1;
    let freq = 2.4_f32;
    let mut positions = Vec::with_capacity(cols * rows);
    let mut normals = Vec::with_capacity(cols * rows);
    let mut uvs = Vec::with_capacity(cols * rows);
    let mut indices = Vec::with_capacity(sx * sz * 6);

    for iz in 0..rows {
        let v = iz as f32 / sz as f32;
        let z = (v - 0.5) * depth;
        for ix in 0..cols {
            let u = ix as f32 / sx as f32;
            let x = (u - 0.5) * width;
            let ax = x * freq + phase;
            let az = z * freq - phase * 0.5;
            let y = amplitude * ops::sin(ax) * ops::cos(az);
            let dydx = amplitude * freq * ops::cos(ax) * ops::cos(az);
            let dydz = -amplitude * freq * ops::sin(ax) * ops::sin(az);
            let n = Vec3::new(-dydx, 1.0, -dydz).normalize_or(Vec3::Y);
            positions.push([x, y, z]);
            normals.push(n.to_array());
            uvs.push([u, v]);
        }
    }

    for iz in 0..sz {
        for ix in 0..sx {
            let a = (iz * cols + ix) as u32;
            let b = a + 1;
            let c = a + cols as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }

    WaveGridMesh {
        positions,
        normals,
        uvs,
        indices,
    }
}

/// Rest-pose triangle mesh with 2-bone skinning attributes and 2 target-major morph targets.
pub struct SkinnedPillarMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    /// Top-left UV origin (Bevy convention); native `ThreeRT` flips `v` to `1.0 - v`.
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<u32>,
    pub joint_indices: Vec<[u16; 4]>,
    pub joint_weights: Vec<[f32; 4]>,
    /// Target-major morph deltas (`target_idx * vertex_count + vertex_idx`): `(pos_delta, normal_delta)`.
    pub morph_deltas: Vec<(Vec3, Vec3)>,
}

/// Generates a subdivided square pillar along `Y in [0, height]` with smooth 2-bone weights
/// and two morph targets (radial mid-height bulge and vertical stretch).
pub fn build_skinned_pillar_data(height: f32, half_width: f32, rings: u32) -> SkinnedPillarMesh {
    let rings = rings.max(2) as usize;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let mut joint_indices = Vec::new();
    let mut joint_weights = Vec::new();

    let mut push_vert = |p: [f32; 3], n: [f32; 3], uv: [f32; 2]| -> u32 {
        let idx = positions.len() as u32;
        let t = (p[1] / height).clamp(0.0, 1.0);
        let w1 = t * t * (3.0 - 2.0 * t);
        let w0 = 1.0 - w1;
        positions.push(p);
        normals.push(n);
        uvs.push(uv);
        joint_indices.push([0, 1, 0, 0]);
        joint_weights.push([w0, w1, 0.0, 0.0]);
        idx
    };

    // Four side faces, each subdivided into `rings` vertical segments.
    let faces: [([f32; 2], [f32; 2], [f32; 3]); 4] = [
        (
            [-half_width, half_width],
            [half_width, half_width],
            [0.0, 0.0, 1.0],
        ),
        (
            [half_width, half_width],
            [half_width, -half_width],
            [1.0, 0.0, 0.0],
        ),
        (
            [half_width, -half_width],
            [-half_width, -half_width],
            [0.0, 0.0, -1.0],
        ),
        (
            [-half_width, -half_width],
            [-half_width, half_width],
            [-1.0, 0.0, 0.0],
        ),
    ];
    for (c0, c1, normal) in faces {
        let mut base = 0u32;
        for r in 0..=rings {
            let v = r as f32 / rings as f32;
            let y = v * height;
            let idx0 = push_vert([c0[0], y, c0[1]], normal, [0.0, 1.0 - v]);
            if r == 0 {
                base = idx0;
            }
            push_vert([c1[0], y, c1[1]], normal, [1.0, 1.0 - v]);
        }
        for r in 0..rings {
            let a = base + (r * 2) as u32;
            let b = a + 1;
            let c = a + 2;
            let d = a + 3;
            indices.extend_from_slice(&[a, b, d, a, d, c]);
        }
    }

    // Top and bottom caps.
    let top_base = push_vert(
        [-half_width, height, half_width],
        [0.0, 1.0, 0.0],
        [0.0, 1.0],
    );
    push_vert(
        [half_width, height, half_width],
        [0.0, 1.0, 0.0],
        [1.0, 1.0],
    );
    push_vert(
        [half_width, height, -half_width],
        [0.0, 1.0, 0.0],
        [1.0, 0.0],
    );
    push_vert(
        [-half_width, height, -half_width],
        [0.0, 1.0, 0.0],
        [0.0, 0.0],
    );
    indices.extend_from_slice(&[
        top_base,
        top_base + 1,
        top_base + 2,
        top_base,
        top_base + 2,
        top_base + 3,
    ]);

    let bot_base = push_vert(
        [-half_width, 0.0, -half_width],
        [0.0, -1.0, 0.0],
        [0.0, 0.0],
    );
    push_vert([half_width, 0.0, -half_width], [0.0, -1.0, 0.0], [1.0, 0.0]);
    push_vert([half_width, 0.0, half_width], [0.0, -1.0, 0.0], [1.0, 1.0]);
    push_vert([-half_width, 0.0, half_width], [0.0, -1.0, 0.0], [0.0, 1.0]);
    indices.extend_from_slice(&[
        bot_base,
        bot_base + 1,
        bot_base + 2,
        bot_base,
        bot_base + 2,
        bot_base + 3,
    ]);

    // Two morph targets in target-major order.
    let vcount = positions.len();
    let mut morph_deltas = Vec::with_capacity(vcount * 2);
    // Target 0: radial bulge peaking at mid-height.
    for p in &positions {
        let t = (p[1] / height).clamp(0.0, 1.0);
        let bulge = 0.65 * ops::sin(core::f32::consts::PI * t);
        morph_deltas.push((Vec3::new(p[0] * bulge, 0.0, p[2] * bulge), Vec3::ZERO));
    }
    // Target 1: vertical stretch + slight X shear.
    for p in &positions {
        let t = (p[1] / height).clamp(0.0, 1.0);
        morph_deltas.push((Vec3::new(0.18 * t * t, 0.35 * t, 0.0), Vec3::ZERO));
    }

    SkinnedPillarMesh {
        positions,
        normals,
        uvs,
        indices,
        joint_indices,
        joint_weights,
        morph_deltas,
    }
}

/// Pixel storage format tested on the Bevy `Image` side.
///
/// Native `ThreeRT` always receives canonical RGBA8 pixels so this exercises Bevy's
/// format conversion paths in `bevy_threert::convert::image_to_texture`.
#[derive(Clone, Copy, Debug)]
pub enum PixelFormat {
    Rgba8Srgb,
    Bgra8Srgb,
    R8Unorm,
    Rg8Unorm,
}

impl PixelFormat {
    pub fn is_srgb(self) -> bool {
        matches!(self, Self::Rgba8Srgb | Self::Bgra8Srgb)
    }
}

/// Procedural CPU texture (row 0 = top of image).
#[derive(Clone, Debug)]
pub struct Texture {
    pub width: u32,
    pub height: u32,
    pub format: PixelFormat,
    pub wrap: bool,
    /// Canonical RGBA8 pixel data (row 0 = top). For `R8Unorm`/`Rg8Unorm` the Bevy
    /// builder packs only R or RG bytes; for `Bgra8Srgb` it swizzles to BGRA.
    pub rgba: Vec<u8>,
    /// When `Some`, registers this texture as a live streaming texture under this name.
    pub stream_name: Option<&'static str>,
}

/// Custom WGSL material function registered by name.
#[derive(Clone, Debug)]
pub struct ShaderFn {
    pub name: &'static str,
    pub code: &'static str,
    pub helpers: &'static str,
}

/// Stateful GPU particle program (`pe_<name>` emit + `pu_<name>` update).
#[derive(Clone, Debug)]
pub struct ParticleProgram {
    pub name: &'static str,
    pub emit: &'static str,
    pub update: &'static str,
    pub helpers: &'static str,
}

/// Wind-sway parameters matching `ThreeRtSway` and `world::Sway`.
#[derive(Clone, Copy, Debug)]
pub struct Sway {
    pub direction: f32,
    pub strength: f32,
    pub frequency: f32,
    pub stiffness: f32,
    pub phase: Option<f32>,
}

/// Alpha handling mode for a material.
#[derive(Clone, Copy, Debug, Default)]
pub enum Alpha {
    #[default]
    Opaque,
    Mask(f32),
}

/// Binding from a material to a registered custom WGSL material function.
#[derive(Clone, Debug)]
pub struct MaterialFn {
    pub name: &'static str,
    pub params: Vec<f32>,
}

/// Physically based material translated into both `desc::Material` and `StandardMaterial`.
#[derive(Clone, Debug)]
pub struct Material {
    pub name: &'static str,
    pub color: Rgb,
    pub roughness: f32,
    pub metalness: f32,
    /// Bevy PBR dielectric reflectance (`0.5` = default f0 0.04 -> `specular_intensity = 1.0`).
    pub reflectance: f32,
    pub clearcoat: f32,
    pub clearcoat_roughness: f32,
    pub transmission: f32,
    pub ior: f32,
    /// Linear emissive radiance in nits.
    pub emissive: [f32; 3],
    pub base_color_texture: Option<TextureId>,
    pub metallic_roughness_texture: Option<TextureId>,
    pub occlusion_texture: Option<TextureId>,
    pub alpha: Alpha,
    pub double_sided: bool,
    pub material_fn: Option<MaterialFn>,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            name: "default",
            color: Rgb::Linear([0.8, 0.8, 0.8]),
            roughness: 0.5,
            metalness: 0.0,
            reflectance: 0.5,
            clearcoat: 0.0,
            clearcoat_roughness: 0.1,
            transmission: 0.0,
            ior: 1.5,
            emissive: [0.0, 0.0, 0.0],
            base_color_texture: None,
            metallic_roughness_texture: None,
            occlusion_texture: None,
            alpha: Alpha::Opaque,
            double_sided: false,
            material_fn: None,
        }
    }
}

/// Placed mesh instance in a comparison scene.
#[derive(Clone, Debug)]
pub struct Object {
    pub name: &'static str,
    pub shape: ShapeId,
    pub material: MaterialId,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub cast_shadow: bool,
    pub visible: bool,
    pub power: f32,
    pub custom: [f32; 4],
    pub dynamic_geometry: bool,
    pub sway: Option<Sway>,
}

impl Object {
    pub fn new(name: &'static str, shape: ShapeId, material: MaterialId, position: Vec3) -> Self {
        Self {
            name,
            shape,
            material,
            position,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
            cast_shadow: true,
            visible: true,
            power: 1.0,
            custom: [0.0; 4],
            dynamic_geometry: false,
            sway: None,
        }
    }

    pub fn with_rotation(mut self, rotation: Quat) -> Self {
        self.rotation = rotation;
        self
    }

    pub fn with_cast_shadow(mut self, cast_shadow: bool) -> Self {
        self.cast_shadow = cast_shadow;
        self
    }

    pub fn with_power(mut self, power: f32) -> Self {
        self.power = power;
        self
    }

    pub fn with_custom(mut self, custom: [f32; 4]) -> Self {
        self.custom = custom;
        self
    }

    pub fn with_dynamic_geometry(mut self, dynamic_geometry: bool) -> Self {
        self.dynamic_geometry = dynamic_geometry;
        self
    }

    pub fn with_sway(mut self, sway: Sway) -> Self {
        self.sway = Some(sway);
        self
    }
}

/// Bulk GPU-instanced triangle mesh group.
#[derive(Clone, Debug)]
pub struct InstancedMesh {
    pub name: &'static str,
    pub shape: ShapeId,
    pub material: MaterialId,
    pub capacity: u32,
    pub count: Option<u32>,
    pub matrices: Vec<Mat4>,
    pub colors: Option<Vec<[f32; 3]>>,
    pub custom: Option<Vec<[f32; 4]>>,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub cast_shadow: bool,
    pub sway: Option<Sway>,
}

/// Skinned + morph-target animated pillar mesh.
#[derive(Clone, Debug)]
pub struct SkinnedMorphObject {
    pub name: &'static str,
    pub material: MaterialId,
    pub height: f32,
    pub half_width: f32,
    pub rings: u32,
    pub inverse_bindposes: Vec<Mat4>,
    pub joint_transforms: Vec<(Vec3, Quat, Vec3)>,
    pub morph_weights: Vec<f32>,
    pub cast_shadow: bool,
}

/// Light definition translated into both `desc::Light` and Bevy light components.
#[derive(Clone, Debug)]
pub enum Light {
    Directional {
        name: &'static str,
        color: Rgb,
        /// Illuminance in lux.
        illuminance: f32,
        position: Vec3,
        target: Vec3,
        cast_shadow: bool,
        is_sun: bool,
    },
    Point {
        name: &'static str,
        color: Rgb,
        /// Luminous intensity in candela (converted to lumens `* 4 * PI` for Bevy `PointLight`).
        candela: f32,
        radius: f32,
        range: f32,
        position: Vec3,
        cast_shadow: bool,
        power: f32,
    },
    Spot {
        name: &'static str,
        color: Rgb,
        /// Luminous intensity in candela (converted to lumens `* 4 * PI` for Bevy `SpotLight`).
        candela: f32,
        radius: f32,
        range: f32,
        inner_angle: f32,
        outer_angle: f32,
        position: Vec3,
        target: Vec3,
        cast_shadow: bool,
    },
    Rect {
        name: &'static str,
        color: Rgb,
        /// Surface luminance in nits.
        nits: f32,
        width: f32,
        height: f32,
        position: Vec3,
        rotation: Quat,
        cast_shadow: bool,
        visible: bool,
    },
}

/// Environment sky model.
#[derive(Clone, Debug)]
pub enum Sky {
    Color {
        color: Rgb,
        intensity: f32,
    },
    Atmosphere {
        ground_albedo: [f32; 3],
        rayleigh_scale: f32,
        mie_scale: f32,
        mie_anisotropy: f32,
        sky_light_intensity: f32,
        dynamic: bool,
        horizon_glow: Option<[f32; 4]>,
        aerial: f32,
    },
    Gradient {
        zenith: Rgb,
        horizon: Rgb,
        ground: Rgb,
        intensity: f32,
        horizon_exponent: Option<f32>,
        glow: Option<SkyGlow>,
        clouds: Option<SkyClouds>,
    },
}

/// Horizon glow band for [`Sky::Gradient`].
#[derive(Clone, Copy, Debug)]
pub struct SkyGlow {
    pub color: Rgb,
    pub intensity: f32,
    pub height: f32,
    pub width: Option<f32>,
    pub power: Option<f32>,
}

/// Cloud layer settings for [`Sky::Gradient`].
#[derive(Clone, Debug)]
pub struct SkyClouds {
    pub coverage: f32,
    pub color: Rgb,
    pub scale: f32,
    pub seed: f32,
    pub map: Option<TextureId>,
    pub threshold: Option<[f32; 2]>,
    pub gain: Option<f32>,
    pub projection: Option<f32>,
    pub bias: Option<f32>,
    pub fade: Option<f32>,
}

/// Single-scattering volumetric fog parameters.
#[derive(Clone, Copy, Debug)]
pub struct VolumetricFog {
    pub scattering: f32,
    pub anisotropy: f32,
    pub extinction_scale: f32,
    pub albedo: Option<Rgb>,
    pub distance: f32,
}

/// Exponential height fog parameters.
#[derive(Clone, Copy, Debug)]
pub struct Fog {
    pub density: f32,
    pub height_falloff: f32,
    pub height: f32,
    pub color: Rgb,
    pub intensity: Option<f32>,
    pub start_distance: f32,
    pub max_opacity: Option<f32>,
    pub volumetric: Option<VolumetricFog>,
}

/// Bounding volume shape for a participating medium.
#[derive(Clone, Copy, Debug)]
pub enum VolumeShape {
    Box,
    Sphere,
}

/// Spherical source injected into a GPU-simulated density grid each frame.
#[derive(Clone, Copy, Debug)]
pub struct GridSource {
    pub position: Vec3,
    pub radius: f32,
    pub field_a: [f32; 4],
    pub field_b: [f32; 4],
}

/// 3D density grid attached to a [`Volume`].
#[derive(Clone, Debug)]
pub struct DensityGrid {
    pub dims: [u32; 3],
    pub channels: u32,
    pub data: Option<Vec<f32>>,
    pub program: Option<&'static str>,
    pub program_params: Vec<f32>,
    pub sources: Vec<GridSource>,
}

/// Bounded participating medium evaluated by a custom WGSL volume function (`vf_<function>`).
#[derive(Clone, Debug)]
pub struct Volume {
    pub name: &'static str,
    pub function: &'static str,
    pub params: Vec<f32>,
    pub shape: VolumeShape,
    pub majorant: f32,
    pub anisotropy: f32,
    pub homogeneous: bool,
    pub animated: bool,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub custom: [f32; 4],
    pub grid: Option<DensityGrid>,
}

/// Procedural geometry intersected by a custom WGSL geometry function (`gf_<function>`).
#[derive(Clone, Debug)]
pub struct ProceduralMesh {
    pub name: &'static str,
    pub function: &'static str,
    pub boxes: Vec<[f32; 6]>,
    pub data: Vec<u32>,
    pub materials: Vec<MaterialId>,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub cast_shadow: bool,
    pub custom: [f32; 4],
}

/// Material entry in a [`VoxelObject`] palette.
#[derive(Clone, Copy, Debug)]
pub struct VoxelMaterial {
    pub color: Rgb,
    pub roughness: f32,
    pub metallic: f32,
    pub emissive: [f32; 3],
}

/// Single voxel placement or removal (`material = 0` clears).
#[derive(Clone, Copy, Debug)]
pub struct VoxelEdit {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub material: u8,
}

/// Sparse brick-based voxel object greedy-meshed into per-material meshes.
#[derive(Clone, Debug)]
pub struct VoxelObject {
    pub name: &'static str,
    pub voxel_size: f32,
    pub origin: Vec3,
    pub palette: Vec<VoxelMaterial>,
    pub voxels: Vec<VoxelEdit>,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub cast_shadow: bool,
}

/// Stateless GPU particle system placed each frame by a WGSL particle function (`pf_<emitter>`).
#[derive(Clone, Debug)]
pub struct ParticleSystem {
    pub name: &'static str,
    pub count: u32,
    pub emitter: &'static str,
    pub params: Vec<f32>,
    pub material: MaterialId,
    pub emitter_area: f32,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub cast_shadow: bool,
    pub power: f32,
    pub custom: [f32; 4],
    pub data_rows: u32,
    pub data: Vec<[f32; 4]>,
}

/// Collision behavior for [`GpuParticleSystem`].
#[derive(Clone, Copy, Debug)]
pub struct ParticleCollide {
    pub plane: Option<f32>,
    pub voxels: bool,
    pub restitution: f32,
    pub friction: f32,
}

/// Explicit spawn event for [`GpuParticleSystem`].
#[derive(Clone, Copy, Debug)]
pub struct ParticleSpawn {
    pub position: Vec3,
    pub tag: f32,
    pub color: [f32; 4],
}

/// Stateful GPU particle system simulated across frames.
#[derive(Clone, Debug)]
pub struct GpuParticleSystem {
    pub name: &'static str,
    pub capacity: u32,
    pub program: &'static str,
    pub params: Vec<f32>,
    pub material: MaterialId,
    pub emitter_area: f32,
    pub rate: f32,
    pub collide: ParticleCollide,
    pub position: Vec3,
    pub rotation: Quat,
    pub scale: Vec3,
    pub cast_shadow: bool,
    pub power: f32,
    pub custom: [f32; 4],
}

/// Render preset applied to a comparison camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preset {
    #[default]
    Cinematic,
    Preview,
}

impl Preset {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cinematic => "cinematic",
            Self::Preview => "preview",
        }
    }
}

/// Output mode for a comparison camera.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OutputMode {
    #[default]
    Tonemapped,
    LinearHdr,
}

/// Physical thin-lens depth-of-field parameters.
#[derive(Clone, Copy, Debug)]
pub struct Dof {
    pub focus_distance: f32,
    pub f_stop: f32,
    pub sensor_width: f32,
}

/// Display tone-mapping operator override.
#[expect(
    dead_code,
    reason = "mirrors every ThreeRtToneOperator variant for scene builders"
)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToneOperator {
    UeFilmic,
    Linear,
    Reinhard,
    Cineon,
    AcesFilmic,
    Agx,
    Neutral,
}

/// Color-grading overrides.
#[derive(Clone, Copy, Debug, Default)]
pub struct ColorGrading {
    pub expand_gamut: Option<f32>,
    pub blue_correction: Option<f32>,
    pub white_temp: Option<f32>,
    pub white_tint: Option<f32>,
    pub saturation: Option<[f32; 3]>,
    pub contrast: Option<[f32; 3]>,
    pub shadows_gain: Option<[f32; 3]>,
    pub highlights_gain: Option<[f32; 3]>,
}

/// Bloom overrides.
#[derive(Clone, Debug, Default)]
pub struct Bloom {
    pub intensity: Option<f32>,
    pub threshold: Option<f32>,
    pub size_scale: Option<f32>,
}

/// Lens-flare overrides.
#[derive(Clone, Copy, Debug, Default)]
pub struct LensFlare {
    pub intensity: Option<f32>,
    pub threshold: Option<f32>,
    pub ghost_dispersal: Option<f32>,
    pub halo_radius: Option<f32>,
    pub chroma_shift: Option<f32>,
}

/// Custom HDR post-processing shader pass reference.
#[derive(Clone, Debug)]
pub struct PostShader {
    pub id: &'static str,
    pub params: Vec<f32>,
}

/// Per-camera post-processing overrides.
#[derive(Clone, Debug, Default)]
pub struct PostProcess {
    pub tonemapper: Option<ToneOperator>,
    pub color_grading: Option<ColorGrading>,
    pub bloom: Option<Bloom>,
    pub vignette: Option<f32>,
    pub chromatic_aberration: Option<f32>,
    pub lens_flare: Option<LensFlare>,
    pub shaders: Option<Vec<PostShader>>,
}

/// Normalized viewport ray-pick query verified for parity between `ThreeRT` and `bevy_threert`.
#[derive(Clone, Copy, Debug)]
pub struct PickCheck {
    pub uv: Vec2,
    pub expect_name: Option<&'static str>,
    pub expect_instance: Option<u32>,
}

/// Observed ray-pick hit returned by a comparison runner.
#[derive(Clone, Debug)]
pub struct PickHitOutcome {
    pub name: String,
    pub position: Vec3,
    pub instance_index: Option<u32>,
    /// On `bevy_threert`, whether `ThreeRtPickHit::entity` resolved to `Some(entity)`.
    pub resolved_entity: bool,
}

/// Observed ray-pick result for one [`PickCheck`].
#[derive(Clone, Debug)]
pub struct PickOutcome {
    pub uv: Vec2,
    pub hit: Option<PickHitOutcome>,
}

/// Camera configuration.
#[derive(Clone, Debug)]
pub struct Camera {
    pub position: Vec3,
    pub target: Vec3,
    /// Vertical field of view in degrees.
    pub fov_deg: f32,
    pub near: f32,
    pub far: f32,
    /// Manual EV100 exposure (deterministic across frame timing).
    pub ev100: f32,
    /// Whether to attach Bevy's `Hdr` (`Rgba16Float`) component to the Bevy camera.
    pub hdr: bool,
    pub preset: Preset,
    pub post: PostProcess,
    pub dof: Option<Dof>,
    pub output_mode: OutputMode,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: Vec3::new(0.0, 1.5, 4.0),
            target: Vec3::ZERO,
            fov_deg: 45.0,
            near: 0.05,
            far: 100.0,
            ev100: 8.0,
            hdr: false,
            preset: Preset::Cinematic,
            post: PostProcess::default(),
            dof: None,
            output_mode: OutputMode::Tonemapped,
        }
    }
}

/// Incremental mutations applied before frame `after_frame` to test `LiveCore::commit`.
#[derive(Clone, Debug)]
pub struct FrameEdits {
    pub after_frame: u32,
    pub edits: Vec<Edit>,
}

/// Single in-place scene mutation.
#[derive(Clone, Debug)]
pub enum Edit {
    MoveObject {
        object: ObjectId,
        position: Vec3,
        rotation: Quat,
    },
    SetObjectVisible {
        object: ObjectId,
        visible: bool,
    },
    SetLightPower {
        light: LightId,
        power: f32,
    },
    SetMaterialColor {
        material: MaterialId,
        color: Rgb,
    },
    SetGridSources {
        volume: VolumeId,
        sources: Vec<GridSource>,
    },
    SetVoxels {
        voxels: VoxelId,
        edits: Vec<VoxelEdit>,
    },
    UpdateShape {
        shape: ShapeId,
        new_shape: Shape,
    },
    UpdateParticles {
        particles: ParticleId,
        params: Vec<f32>,
        position: Vec3,
        power: f32,
        custom: [f32; 4],
    },
    UpdateInstances {
        instanced: InstancedId,
        count: Option<u32>,
        matrices: Vec<Mat4>,
        colors: Option<Vec<[f32; 3]>>,
        custom: Option<Vec<[f32; 4]>>,
    },
    WriteStreamTexture {
        texture: TextureId,
        rgba: Vec<u8>,
    },
    SetCameraPost {
        post: PostProcess,
    },
    PoseSkinnedMorph {
        object: SkinnedMorphId,
        morph_weights: Vec<f32>,
        joint_transforms: Vec<(Vec3, Quat, Vec3)>,
    },
    UpdateParticleData {
        particles: ParticleId,
        rows: u32,
        data: Vec<[f32; 4]>,
    },
    SpawnGpuParticles {
        gpu_particles: GpuParticleId,
        spawns: Vec<ParticleSpawn>,
    },
}

/// Pass/fail perceptual and numerical image comparison thresholds.
#[derive(Clone, Copy, Debug)]
pub struct Thresholds {
    pub min_psnr_db: f64,
    pub min_ssim: f64,
    pub max_mean_delta_e: f64,
    pub max_p95_delta_e: f64,
    pub max_lum_ratio_err: f64,
}

impl Thresholds {
    /// Strict limits for scenes with matching planar geometry and deterministic PRNG sequence.
    pub const STRICT: Self = Self {
        min_psnr_db: 48.0,
        min_ssim: 0.999,
        max_mean_delta_e: 0.25,
        max_p95_delta_e: 0.80,
        max_lum_ratio_err: 0.005,
    };

    /// Limits for scenes whose curved primitives (`SphereGeometry` vs Bevy `Sphere::uv`)
    /// have minor tessellation seam differences while shading and lighting match.
    pub const CURVED: Self = Self {
        min_psnr_db: 38.0,
        min_ssim: 0.997,
        max_mean_delta_e: 0.50,
        max_p95_delta_e: 1.50,
        max_lum_ratio_err: 0.010,
    };
}

/// Complete declarative comparison scene.
#[derive(Clone, Debug)]
pub struct Scene {
    pub name: &'static str,
    pub description: &'static str,
    pub bounces: u32,
    /// Deterministic elapsed-time increment (seconds) applied per frame on both engines.
    pub frame_dt: f32,
    pub sky: Sky,
    pub fog: Option<Fog>,
    pub shaders: Vec<ShaderFn>,
    pub volume_fns: Vec<ShaderFn>,
    pub grid_programs: Vec<ShaderFn>,
    pub geometry_fns: Vec<ShaderFn>,
    pub particle_fns: Vec<ShaderFn>,
    pub particle_programs: Vec<ParticleProgram>,
    pub post_fns: Vec<ShaderFn>,
    pub textures: Vec<Texture>,
    pub shapes: Vec<Shape>,
    pub materials: Vec<Material>,
    pub objects: Vec<Object>,
    pub instanced_meshes: Vec<InstancedMesh>,
    pub skinned_morphs: Vec<SkinnedMorphObject>,
    pub lights: Vec<Light>,
    pub volumes: Vec<Volume>,
    pub procedural_meshes: Vec<ProceduralMesh>,
    pub voxels: Vec<VoxelObject>,
    pub particles: Vec<ParticleSystem>,
    pub gpu_particles: Vec<GpuParticleSystem>,
    pub camera: Camera,
    pub extra_cameras: Vec<(&'static str, Camera)>,
    pub edit_frames: Vec<FrameEdits>,
    pub pick_checks: Vec<PickCheck>,
    pub thresholds: Thresholds,
    /// Whether `ThreeRT` only evaluates the scene's primary feature on hardware RT adapters.
    pub requires_hwrt: bool,
}

impl Scene {
    pub fn new(name: &'static str, description: &'static str, sky: Sky, camera: Camera) -> Self {
        Self {
            name,
            description,
            bounces: 4,
            frame_dt: 0.0,
            sky,
            fog: None,
            shaders: Vec::new(),
            volume_fns: Vec::new(),
            grid_programs: Vec::new(),
            geometry_fns: Vec::new(),
            particle_fns: Vec::new(),
            particle_programs: Vec::new(),
            post_fns: Vec::new(),
            textures: Vec::new(),
            shapes: Vec::new(),
            materials: Vec::new(),
            objects: Vec::new(),
            instanced_meshes: Vec::new(),
            skinned_morphs: Vec::new(),
            lights: Vec::new(),
            volumes: Vec::new(),
            procedural_meshes: Vec::new(),
            voxels: Vec::new(),
            particles: Vec::new(),
            gpu_particles: Vec::new(),
            camera,
            extra_cameras: Vec::new(),
            edit_frames: Vec::new(),
            pick_checks: Vec::new(),
            thresholds: Thresholds::STRICT,
            requires_hwrt: false,
        }
    }

    pub fn with_thresholds(mut self, thresholds: Thresholds) -> Self {
        self.thresholds = thresholds;
        self
    }

    pub fn with_requires_hwrt(mut self, requires_hwrt: bool) -> Self {
        self.requires_hwrt = requires_hwrt;
        self
    }

    pub fn with_fog(mut self, fog: Fog) -> Self {
        self.fog = Some(fog);
        self
    }

    pub fn with_frame_dt(mut self, dt: f32) -> Self {
        self.frame_dt = dt;
        self
    }

    pub fn add_shader(&mut self, shader: ShaderFn) {
        self.shaders.push(shader);
    }

    pub fn add_volume_fn(&mut self, shader: ShaderFn) {
        self.volume_fns.push(shader);
    }

    pub fn add_grid_program(&mut self, shader: ShaderFn) {
        self.grid_programs.push(shader);
    }

    pub fn add_geometry_fn(&mut self, shader: ShaderFn) {
        self.geometry_fns.push(shader);
    }

    pub fn add_particle_fn(&mut self, shader: ShaderFn) {
        self.particle_fns.push(shader);
    }

    pub fn add_particle_program(&mut self, program: ParticleProgram) {
        self.particle_programs.push(program);
    }

    pub fn add_post_fn(&mut self, shader: ShaderFn) {
        self.post_fns.push(shader);
    }

    pub fn add_texture(&mut self, texture: Texture) -> TextureId {
        let id = TextureId(self.textures.len());
        self.textures.push(texture);
        id
    }

    pub fn add_shape(&mut self, shape: Shape) -> ShapeId {
        let id = ShapeId(self.shapes.len());
        self.shapes.push(shape);
        id
    }

    pub fn add_material(&mut self, material: Material) -> MaterialId {
        let id = MaterialId(self.materials.len());
        self.materials.push(material);
        id
    }

    pub fn add_object(&mut self, object: Object) -> ObjectId {
        let id = ObjectId(self.objects.len());
        self.objects.push(object);
        id
    }

    pub fn add_instanced(&mut self, instanced: InstancedMesh) -> InstancedId {
        let id = InstancedId(self.instanced_meshes.len());
        self.instanced_meshes.push(instanced);
        id
    }

    pub fn add_skinned_morph(&mut self, obj: SkinnedMorphObject) -> SkinnedMorphId {
        let id = SkinnedMorphId(self.skinned_morphs.len());
        self.skinned_morphs.push(obj);
        id
    }

    pub fn add_light(&mut self, light: Light) -> LightId {
        let id = LightId(self.lights.len());
        self.lights.push(light);
        id
    }

    pub fn add_volume(&mut self, volume: Volume) -> VolumeId {
        let id = VolumeId(self.volumes.len());
        self.volumes.push(volume);
        id
    }

    pub fn add_procedural_mesh(&mut self, proc_mesh: ProceduralMesh) {
        self.procedural_meshes.push(proc_mesh);
    }

    pub fn add_voxels(&mut self, voxels: VoxelObject) -> VoxelId {
        let id = VoxelId(self.voxels.len());
        self.voxels.push(voxels);
        id
    }

    pub fn add_particles(&mut self, particles: ParticleSystem) -> ParticleId {
        let id = ParticleId(self.particles.len());
        self.particles.push(particles);
        id
    }

    pub fn add_gpu_particles(&mut self, gp: GpuParticleSystem) -> GpuParticleId {
        let id = GpuParticleId(self.gpu_particles.len());
        self.gpu_particles.push(gp);
        id
    }

    pub fn add_extra_camera(&mut self, suffix: &'static str, camera: Camera) {
        self.extra_cameras.push((suffix, camera));
    }

    pub fn add_edits(&mut self, after_frame: u32, edits: Vec<Edit>) {
        self.edit_frames.push(FrameEdits { after_frame, edits });
    }

    pub fn add_pick_check(&mut self, check: PickCheck) {
        self.pick_checks.push(check);
    }

    /// Returns every camera view rendered and scored for this scene.
    ///
    /// Single-camera scenes return `[(scene.name, &scene.camera)]`.
    /// Multi-camera scenes return `[("<name>_a", &scene.camera), ("<name>_<suffix>", extra)...]`.
    pub fn camera_views(&self) -> Vec<(String, &Camera)> {
        if self.extra_cameras.is_empty() {
            vec![(String::from(self.name), &self.camera)]
        } else {
            let mut views = Vec::with_capacity(1 + self.extra_cameras.len());
            views.push((format!("{}_a", self.name), &self.camera));
            for (suffix, cam) in &self.extra_cameras {
                views.push((format!("{}_{suffix}", self.name), cam));
            }
            views
        }
    }
}
