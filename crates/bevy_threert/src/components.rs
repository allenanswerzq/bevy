//! Public ECS components and resources for configuring `ThreeRT` path tracing.

use alloc::{collections::BTreeMap, string::String, vec::Vec};
use bevy_asset::{AssetId, Handle};
use bevy_camera::{visibility::Visibility, Camera3d};
use bevy_color::Color;
use bevy_derive::{Deref, DerefMut};
use bevy_ecs::{
    component::Component,
    entity::Entity,
    reflect::{ReflectComponent, ReflectResource},
    resource::Resource,
};
use bevy_image::Image;
use bevy_math::{Mat4, Vec2, Vec3};
use bevy_mesh::Mesh;
use bevy_pbr::StandardMaterial;
use bevy_reflect::{std_traits::ReflectDefault, Reflect};
use bevy_render::view::Msaa;
use bevy_transform::components::Transform;
use std::path::PathBuf;
pub use threert_render::voxel_core::VoxelGrid;

/// Marks a 3D camera to be rendered by `ThreeRT`'s compute path tracer.
///
/// When [`Self::output_mode`] is [`ThreeRtOutputMode::Tonemapped`] (the default), `ThreeRT`
/// runs its own tone mapping, bloom, exposure, and depth-of-field post-processing chain and
/// `bevy_threert` disables Bevy's tonemapping pass on this camera to avoid double tone mapping.
/// Set [`Self::output_mode`] to [`ThreeRtOutputMode::LinearHdr`] to skip `ThreeRT`'s display
/// tone map and feed exposed linear HDR radiance directly into Bevy's own `Hdr` post-processing
/// and `Tonemapping` pipeline. Bevy UI and 2D overlays composite normally in both modes.
#[derive(Component, Reflect, Clone, Debug)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Camera3d, Msaa::Off)]
pub struct ThreeRtCamera {
    /// Samples per pixel traced each frame (clamped to `1..=16`).
    pub spp: u32,
    /// Maximum path-tracing bounce depth for real-time frames.
    pub bounces: u32,
    /// Render resolution scaling mode (native, fixed preset, dynamic, or custom scale).
    pub quality: ThreeRtQuality,
    /// Denoising and upscaling reconstruction backend requested for this camera.
    pub reconstruction: ThreeRtReconstruction,
    /// Whether `ThreeRT` outputs display-referred tonemapped pixels or pre-tonemap linear HDR.
    pub output_mode: ThreeRtOutputMode,
    /// Post-processing and path-tracer preset (`cinematic`, `preview`, or a custom name).
    pub preset: ThreeRtPreset,
    /// Per-camera post-processing overrides merged on top of [`Self::preset`].
    ///
    /// Untouched (`None`) fields keep the active preset's defaults.
    pub post: ThreeRtPostProcess,
    /// Camera exposure mode (automatic histogram adaptation or manual EV100).
    pub exposure: ThreeRtExposure,
    /// Optional physical thin-lens depth of field.
    pub dof: Option<ThreeRtDof>,
    /// Enables full path tracing when `true`, or primary-ray preview when `false`.
    pub rays: bool,
    /// Resets accumulated temporal history on the next rendered frame.
    ///
    /// Cleared automatically on the following frame.
    pub reset_history: bool,
}

impl Default for ThreeRtCamera {
    fn default() -> Self {
        Self {
            spp: 1,
            bounces: 4,
            quality: ThreeRtQuality::Native,
            reconstruction: ThreeRtReconstruction::Builtin,
            output_mode: ThreeRtOutputMode::Tonemapped,
            preset: ThreeRtPreset::Cinematic,
            post: ThreeRtPostProcess::default(),
            exposure: ThreeRtExposure::default(),
            dof: None,
            rays: true,
            reset_history: false,
        }
    }
}

/// Controls whether `ThreeRT` runs its own display tone map or blits linear HDR to Bevy.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtOutputMode {
    /// Run `ThreeRT`'s full display post-processing chain (bloom, exposure, filmic tone mapping)
    /// and disable Bevy's `Tonemapping` pass on this camera.
    #[default]
    Tonemapped,
    /// Skip `ThreeRT`'s display tone map and blit exposed pre-tonemap linear HDR radiance into
    /// Bevy's `ViewTarget` so Bevy's `Hdr` post-processing and `Tonemapping` pipeline can run.
    LinearHdr,
}

/// Denoising and upscaling reconstruction backend requested for a [`ThreeRtCamera`].
///
/// If a vendor backend is unavailable on the current platform or GPU, `ThreeRT` falls back
/// automatically to its built-in temporal denoiser and upscaler.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtReconstruction {
    /// Choose the best backend supported on the active device (joint denoiser, then upscaler, then built-in).
    Auto,
    /// `ThreeRT`'s built-in temporal denoiser and decoupled-guide output composer.
    #[default]
    Builtin,
    /// `ThreeRT`'s built-in temporal denoiser and temporal upscaler at render resolution.
    BuiltinUpscaler,
    /// Raw per-frame samples without temporal denoising or history.
    Off,
    /// `ThreeRT`'s built-in denoiser followed by `FidelityFX` Super Resolution 1.
    Fsr,
    /// `ThreeRT`'s built-in denoiser followed by Apple `MetalFX` temporal scaling (macOS/iOS).
    MetalFx,
    /// Apple `MetalFX` temporal denoised scaling (macOS 26+ / iOS 26+ on Apple silicon).
    MetalFxDenoised,
    /// `ThreeRT`'s built-in denoiser followed by NVIDIA DLSS Super Resolution / DLAA (Vulkan, `dlss` feature).
    Dlss,
    /// NVIDIA DLSS Ray Reconstruction joint denoising and upscaling (Vulkan, `dlss` feature).
    DlssRr,
}

/// Render resolution quality preset for a [`ThreeRtCamera`].
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtQuality {
    /// Dynamic resolution governed to stay within the target frame budget.
    Auto,
    /// Trace every output pixel (100% scale).
    #[default]
    Native,
    /// 2/3 of output resolution per axis.
    Quality,
    /// 58% of output resolution per axis.
    Balanced,
    /// 50% of output resolution per axis.
    Performance,
    /// 1/3 of output resolution per axis.
    UltraPerformance,
    /// Explicit scale factor in `0.25..=1.0`.
    Scale(f32),
}

/// Named `ThreeRT` render preset controlling post-processing and firefly clamping.
#[derive(Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtPreset {
    /// Built-in filmic preset with bloom and auto-exposure metering.
    #[default]
    Cinematic,
    /// Built-in fast preview preset.
    Preview,
    /// Custom preset name resolved from `presets/<name>.json`.
    Custom(String),
}

/// Display tone-mapping operator applied at the end of `ThreeRT`'s post-processing chain.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtToneOperator {
    /// `ThreeRT`'s ACES-structured filmic tone curve (preset default).
    #[default]
    UeFilmic,
    /// Linear pass-through clipped to display range.
    Linear,
    /// Reinhard tone curve.
    Reinhard,
    /// Cineon / Filmic curve.
    Cineon,
    /// ACES Filmic approximation (`THREE.ACESFilmicToneMapping`).
    AcesFilmic,
    /// `AgX` tone curve (`THREE.AgXToneMapping`).
    Agx,
    /// Khronos PBR Neutral tone curve (`THREE.NeutralToneMapping`).
    Neutral,
}

/// Scene-linear color-grading overrides applied before tone mapping.
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtColorGrading {
    /// Gamut expansion (`0.0` = none, `1.0` = preset filmic look).
    pub expand_gamut: Option<f32>,
    /// Blue-light artifact correction (`0.0..=1.0`).
    pub blue_correction: Option<f32>,
    /// White balance illuminant temperature in Kelvin (`6500.0` = D65).
    pub white_temp: Option<f32>,
    /// Green-magenta white balance tint.
    pub white_tint: Option<f32>,
    /// RGB saturation multipliers (`[1.0; 3]` = neutral).
    pub saturation: Option<[f32; 3]>,
    /// RGB contrast multipliers (`[1.0; 3]` = neutral).
    pub contrast: Option<[f32; 3]>,
    /// RGB shadow gain multipliers (`[1.0; 3]` = neutral).
    pub shadows_gain: Option<[f32; 3]>,
    /// RGB highlight gain multipliers (`[1.0; 3]` = neutral).
    pub highlights_gain: Option<[f32; 3]>,
}

impl ThreeRtColorGrading {
    /// Returns `true` when no color-grading fields are overridden.
    pub fn is_empty(&self) -> bool {
        self.expand_gamut.is_none()
            && self.blue_correction.is_none()
            && self.white_temp.is_none()
            && self.white_tint.is_none()
            && self.saturation.is_none()
            && self.contrast.is_none()
            && self.shadows_gain.is_none()
            && self.highlights_gain.is_none()
    }
}

/// Bloom pass overrides for [`ThreeRtPostProcess`].
#[derive(Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtBloom {
    /// Overall bloom glow multiplier (`0.0` disables bloom).
    pub intensity: Option<f32>,
    /// Exposed luminance threshold (`< 0.0` blooms all luminance).
    pub threshold: Option<f32>,
    /// Global multiplier on bloom stage kernel sizes.
    pub size_scale: Option<f32>,
    /// Per-stage kernel sizes as a percentage of viewport width (up to 6 stages).
    pub sizes: Option<Vec<f32>>,
    /// Per-stage weights (up to 6 stages).
    pub tints: Option<Vec<f32>>,
}

impl ThreeRtBloom {
    /// Returns `true` when no bloom fields are overridden.
    pub fn is_empty(&self) -> bool {
        self.intensity.is_none()
            && self.threshold.is_none()
            && self.size_scale.is_none()
            && self.sizes.is_none()
            && self.tints.is_none()
    }
}

/// Local exposure (large-scale contrast compression) overrides for [`ThreeRtPostProcess`].
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtLocalExposure {
    /// Highlight contrast multiplier (`< 1.0` compresses bright highlights).
    pub highlight_contrast: Option<f32>,
    /// Shadow contrast multiplier (`< 1.0` lifts dark shadows).
    pub shadow_contrast: Option<f32>,
    /// Local detail boost (`> 1.0` sharpens mid-frequency contrast).
    pub detail_strength: Option<f32>,
    /// Blend between edge-aware and wide plain luminance blur (`0.0..=1.0`).
    pub blurred_luminance_blend: Option<f32>,
    /// Wide luminance blur kernel size as a percentage of viewport width.
    pub blurred_luminance_kernel: Option<f32>,
}

impl ThreeRtLocalExposure {
    /// Returns `true` when no local-exposure fields are overridden.
    pub fn is_empty(&self) -> bool {
        self.highlight_contrast.is_none()
            && self.shadow_contrast.is_none()
            && self.detail_strength.is_none()
            && self.blurred_luminance_blend.is_none()
            && self.blurred_luminance_kernel.is_none()
    }
}

/// Camera and object motion-blur overrides for [`ThreeRtPostProcess`].
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtMotionBlur {
    /// Shutter fraction of frame time (`0.0` disables motion blur).
    pub amount: Option<f32>,
    /// Maximum blur length as a percentage of viewport width.
    pub max: Option<f32>,
    /// Target frame rate used to scale blur length (`0.0` uses actual frame delta).
    pub target_fps: Option<f32>,
}

impl ThreeRtMotionBlur {
    /// Returns `true` when no motion-blur fields are overridden.
    pub fn is_empty(&self) -> bool {
        self.amount.is_none() && self.max.is_none() && self.target_fps.is_none()
    }
}

/// Camera lens-flare overrides for [`ThreeRtPostProcess`].
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtLensFlare {
    /// Lens-flare intensity (`0.0` disables lens flare).
    pub intensity: Option<f32>,
    /// Exposed luminance threshold above which highlights cast flare ghosts and halo.
    pub threshold: Option<f32>,
    /// Spacing between symmetric ghosts along the screen-center axis.
    pub ghost_dispersal: Option<f32>,
    /// Circular optical halo radius as a fraction of viewport height.
    pub halo_radius: Option<f32>,
    /// Chromatic dispersion shift along the flare axis.
    pub chroma_shift: Option<f32>,
}

impl ThreeRtLensFlare {
    /// Returns `true` when no lens-flare fields are overridden.
    pub fn is_empty(&self) -> bool {
        self.intensity.is_none()
            && self.threshold.is_none()
            && self.ghost_dispersal.is_none()
            && self.halo_radius.is_none()
            && self.chroma_shift.is_none()
    }
}

/// Procedural bloom-illuminated lens-dirt overrides for [`ThreeRtPostProcess`].
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtLensDirt {
    /// Lens-dirt mask intensity (`0.0` disables lens dirt).
    pub intensity: Option<f32>,
    /// Linear RGB tint applied to the illuminated dirt mask.
    pub tint: Option<[f32; 3]>,
    /// UV tiling scale of the procedural dirt mask (`1.0` = full frame).
    pub scale: Option<f32>,
}

impl ThreeRtLensDirt {
    /// Returns `true` when no lens-dirt fields are overridden.
    pub fn is_empty(&self) -> bool {
        self.intensity.is_none() && self.tint.is_none() && self.scale.is_none()
    }
}

/// Reference to a custom HDR post-processing WGSL function registered in [`ThreeRtShaders::post_fns`].
#[derive(Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtPostShader {
    /// Name of the post-processing function (`post_<id>`) registered in [`ThreeRtShaders::post_fns`].
    pub id: String,
    /// Up to 32 `f32` parameter values packed into `p: array<vec4<f32>, 8>`.
    pub params: Vec<f32>,
}

impl ThreeRtPostShader {
    /// Creates a reference to post-processing function `id` with no parameters.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            params: Vec::new(),
        }
    }

    /// Sets the WGSL parameter floats (up to 32) passed to `post_<id>`.
    pub fn with_params(mut self, params: impl Into<Vec<f32>>) -> Self {
        self.params = params.into();
        self
    }
}

/// Per-camera post-processing overrides merged over [`ThreeRtCamera::preset`].
///
/// Any field left as `None` inherits its value from the active preset.
#[derive(Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtPostProcess {
    /// Display tone-mapping operator override.
    pub tonemapper: Option<ThreeRtToneOperator>,
    /// Color-grading overrides applied before tone mapping.
    pub color_grading: Option<ThreeRtColorGrading>,
    /// Bloom overrides.
    pub bloom: Option<ThreeRtBloom>,
    /// Vignette falloff strength (`0.0` = off).
    pub vignette: Option<f32>,
    /// Zero-mean luminance film grain (`0.0..=1.0`, `0.0` = off).
    pub film_grain: Option<f32>,
    /// Radial chromatic aberration (`0.0..=5.0`, `0.0` = off).
    pub chromatic_aberration: Option<f32>,
    /// Local exposure overrides.
    pub local_exposure: Option<ThreeRtLocalExposure>,
    /// Motion-blur overrides.
    pub motion_blur: Option<ThreeRtMotionBlur>,
    /// Lens-flare overrides.
    pub lens_flare: Option<ThreeRtLensFlare>,
    /// Lens-dirt overrides.
    pub lens_dirt: Option<ThreeRtLensDirt>,
    /// Ordered chain of custom HDR post-processing WGSL passes (`post_<id>`) run before tone mapping.
    pub shaders: Option<Vec<ThreeRtPostShader>>,
}

impl ThreeRtPostProcess {
    /// Returns `true` when no post-processing fields are overridden.
    pub fn is_empty(&self) -> bool {
        self.tonemapper.is_none()
            && self
                .color_grading
                .as_ref()
                .is_none_or(ThreeRtColorGrading::is_empty)
            && self.bloom.as_ref().is_none_or(ThreeRtBloom::is_empty)
            && self.vignette.is_none()
            && self.film_grain.is_none()
            && self.chromatic_aberration.is_none()
            && self
                .local_exposure
                .as_ref()
                .is_none_or(ThreeRtLocalExposure::is_empty)
            && self
                .motion_blur
                .as_ref()
                .is_none_or(ThreeRtMotionBlur::is_empty)
            && self
                .lens_flare
                .as_ref()
                .is_none_or(ThreeRtLensFlare::is_empty)
            && self
                .lens_dirt
                .as_ref()
                .is_none_or(ThreeRtLensDirt::is_empty)
            && self.shaders.is_none()
    }
}

/// Exposure control for a [`ThreeRtCamera`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtExposure {
    /// Fixed manual exposure in EV100.
    Manual {
        /// Manual EV100 value (`0.0` for neutral studio lighting, `12.0` to `15.0` for daylight).
        ev100: f32,
    },
    /// Automatic histogram-based exposure adaptation.
    Auto {
        /// Exposure compensation offset in EV stops.
        compensation: f32,
        /// Minimum EV100 clamp.
        min_ev100: f32,
        /// Maximum EV100 clamp.
        max_ev100: f32,
    },
}

impl Default for ThreeRtExposure {
    fn default() -> Self {
        Self::Auto {
            compensation: 0.0,
            min_ev100: -2.0,
            max_ev100: 14.0,
        }
    }
}

/// Physical thin-lens depth-of-field parameters for a [`ThreeRtCamera`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtDof {
    /// Distance from the camera to the plane of sharpest focus, in meters.
    pub focus_distance: f32,
    /// Aperture f-number (smaller values yield stronger blur).
    pub f_stop: f32,
    /// Sensor width in millimeters (`36.0` for full-frame 35mm).
    pub sensor_width: f32,
}

impl Default for ThreeRtDof {
    fn default() -> Self {
        Self {
            focus_distance: 5.0,
            f_stop: 2.8,
            sensor_width: 36.0,
        }
    }
}

/// Opt-in path-traced mesh component.
///
/// Pair with `MeshMaterial3d<StandardMaterial>` (and optionally [`ThreeRtMaterialFn`]).
/// Pure path-traced entities can omit `Mesh3d` so Bevy does not allocate duplicate
/// rasterization buffers for the same geometry.
#[derive(Component, Clone, Debug, Default, Deref, DerefMut, Reflect, PartialEq, Eq)]
#[reflect(Component, Default, Clone, PartialEq)]
#[require(Transform, Visibility)]
pub struct ThreeRtMesh3d(pub Handle<Mesh>);

impl From<Handle<Mesh>> for ThreeRtMesh3d {
    fn from(handle: Handle<Mesh>) -> Self {
        Self(handle)
    }
}

/// Controls whether a path-traced entity casts shadows (defaults to `true` when omitted).
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq, Eq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtCastShadow(pub bool);

impl Default for ThreeRtCastShadow {
    fn default() -> Self {
        Self(true)
    }
}

/// Marks a [`ThreeRtMesh3d`] whose [`Mesh`] asset is edited dynamically at runtime.
///
/// `ThreeRT` allocates a dedicated acceleration structure for this mesh so geometry updates
/// apply in place without rebuilding the entire scene.
#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtDynamicGeometry;

/// Scales the emissive output of a path-traced mesh or light in place (`1.0` by default).
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtPower(pub f32);

impl Default for ThreeRtPower {
    fn default() -> Self {
        Self(1.0)
    }
}

/// Per-instance custom `vec4<f32>` exposed to WGSL material functions as `i.custom`.
#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtCustomData(pub [f32; 4]);

/// Rigid wind sway leaning a mesh, procedural mesh, or each copy of a [`ThreeRtInstancedMesh`]
/// downwind about its pivot as scene time advances.
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtSway {
    /// Wind travel direction in the XZ ground plane in radians (`(cos, sin)`).
    pub direction: f32,
    /// Peak lean amplitude in radians before stiffness damping (`A = strength / (1 + stiffness)`).
    pub strength: f32,
    /// Base sway frequency in Hz.
    pub frequency: f32,
    /// Stiffness (`>= 0.0`); stiffer objects lean less and flutter faster.
    pub stiffness: f32,
    /// Optional explicit phase in radians (`None` hashes the object's world `(x, z)` position).
    pub phase: Option<f32>,
}

impl Default for ThreeRtSway {
    fn default() -> Self {
        Self {
            direction: 0.0,
            strength: 0.12,
            frequency: 0.6,
            stiffness: 0.5,
            phase: None,
        }
    }
}

/// Shared geometry backing a [`ThreeRtInstancedMesh`].
#[derive(Reflect, Clone, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtInstanceGeometry {
    /// Triangle mesh geometry drawn with a single `StandardMaterial` (and optional [`ThreeRtMaterialFn`]).
    Mesh {
        /// Shared triangle mesh asset.
        mesh: Handle<Mesh>,
        /// Material applied to every instance.
        material: Handle<StandardMaterial>,
    },
    /// Procedural geometry intersected by a WGSL `gf_<function>` shader.
    Procedural {
        /// Geometry function name registered in [`ThreeRtShaders::geometry_fns`].
        function: String,
        /// Inline local-space AABBs `[min_x, min_y, min_z, max_x, max_y, max_z]` (ignored when `asset` is `Some`).
        boxes: Vec<[f32; 6]>,
        /// Custom `u32` payload words read by `gf_<function>` (ignored when `asset` is `Some`).
        data: Vec<u32>,
        /// Optional procedural asset file URI resolved relative to [`ThreeRtAssetRoot`].
        asset: Option<String>,
        /// Materials indexed by the slot returned from `gf_<function>`.
        materials: Vec<Handle<StandardMaterial>>,
    },
}

impl Default for ThreeRtInstanceGeometry {
    fn default() -> Self {
        Self::Mesh {
            mesh: Handle::default(),
            material: Handle::default(),
        }
    }
}

/// Bulk GPU-instanced geometry sharing a single BLAS across up to [`Self::capacity`] copies.
///
/// Instance transforms, linear RGB color multipliers, and per-instance custom `vec4<f32>` payloads
/// update in place without rebuilding the scene (toggling [`Self::colors`] between `None` and
/// `Some` rebuilds once to enable or disable the per-instance color kernel feature).
///
/// Pair with optional [`ThreeRtMaterialFn`], [`ThreeRtCastShadow`], [`ThreeRtPower`],
/// [`ThreeRtCustomData`], and [`ThreeRtSway`] components.
#[derive(Component, Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ThreeRtInstancedMesh {
    /// Shared triangle mesh or procedural geometry.
    pub geometry: ThreeRtInstanceGeometry,
    /// Allocated instance slot count (`0` defaults to `matrices.len()`).
    pub capacity: u32,
    /// Number of active instances drawn (`None` draws `matrices.len().min(effective_capacity)`).
    pub count: Option<u32>,
    /// Local-space transforms relative to this entity's `GlobalTransform`.
    pub matrices: Vec<Mat4>,
    /// Optional per-instance linear RGB color multipliers.
    pub colors: Option<Vec<[f32; 3]>>,
    /// Optional per-instance custom `vec4<f32>` values exposed to WGSL material functions as `i.custom`.
    pub custom: Option<Vec<[f32; 4]>>,
}

impl ThreeRtInstancedMesh {
    /// Creates a triangle-mesh instanced group from local-space matrices.
    pub fn mesh(
        mesh: Handle<Mesh>,
        material: Handle<StandardMaterial>,
        matrices: Vec<Mat4>,
    ) -> Self {
        let capacity = matrices.len() as u32;
        Self {
            geometry: ThreeRtInstanceGeometry::Mesh { mesh, material },
            capacity,
            count: None,
            matrices,
            colors: None,
            custom: None,
        }
    }

    /// Creates a triangle-mesh instanced group from Bevy [`Transform`] values.
    pub fn from_transforms(
        mesh: Handle<Mesh>,
        material: Handle<StandardMaterial>,
        transforms: impl IntoIterator<Item = Transform>,
    ) -> Self {
        let matrices = transforms.into_iter().map(|t| t.to_matrix()).collect();
        Self::mesh(mesh, material, matrices)
    }

    /// Sets the allocated slot capacity (must be at least as large as the active count).
    pub fn with_capacity(mut self, capacity: u32) -> Self {
        self.capacity = capacity;
        self
    }

    /// Sets the active drawn instance count.
    pub fn with_count(mut self, count: u32) -> Self {
        self.count = Some(count);
        self
    }

    /// Attaches per-instance linear RGB color multipliers.
    pub fn with_colors(mut self, colors: Vec<[f32; 3]>) -> Self {
        self.colors = Some(colors);
        self
    }

    /// Attaches per-instance custom `vec4<f32>` shader payloads.
    pub fn with_custom(mut self, custom: Vec<[f32; 4]>) -> Self {
        self.custom = Some(custom);
        self
    }

    /// Returns the effective slot capacity synchronized into `ThreeRT`.
    pub fn effective_capacity(&self) -> u32 {
        let matrix_len = u32::try_from(self.matrices.len()).unwrap_or(u32::MAX);
        if self.capacity == 0 {
            matrix_len
        } else {
            self.capacity
        }
    }

    /// Returns the clamped active instance count synchronized into `ThreeRT`.
    pub fn effective_count(&self) -> u32 {
        let cap = self.effective_capacity();
        let desired = self
            .count
            .unwrap_or_else(|| u32::try_from(self.matrices.len()).unwrap_or(u32::MAX));
        desired.min(cap)
    }
}

/// Designates a `DirectionalLight` entity as the sun driving [`ThreeRtSky::Atmosphere`].
///
/// When no entity carries this component, the first visible `DirectionalLight` in the
/// scene is linked to the atmosphere sky automatically.
#[derive(Component, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtSun;

/// One-sided rectangular area light (luminance in nits).
///
/// Shines along the entity's local `-Z` direction, with width along local `X` and height
/// along local `Y`.
#[derive(Component, Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ThreeRtRectLight {
    /// Light tint color.
    pub color: Color,
    /// Surface luminance in nits (`cd/m²`).
    pub intensity: f32,
    /// Rectangle width along local `X`, in meters.
    pub width: f32,
    /// Rectangle height along local `Y`, in meters.
    pub height: f32,
    /// Maximum attenuation range in meters (`0.0` for physically unbounded inverse-square).
    pub range: f32,
    /// Barn-door opening angle in degrees (`0.0..=90.0`; `90.0` is fully open).
    pub barn_door_angle: f32,
    /// Whether the light casts shadows.
    pub cast_shadow: bool,
    /// Whether the emissive rectangle card is directly visible to camera and reflection rays.
    pub visible: bool,
    /// Multiplier on volumetric fog scattering contribution.
    pub volumetric_scattering: f32,
    /// Multiplier on specular reflection contribution.
    pub specular_scale: f32,
}

impl Default for ThreeRtRectLight {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            intensity: 1000.0,
            width: 1.0,
            height: 1.0,
            range: 0.0,
            barn_door_angle: 90.0,
            cast_shadow: true,
            visible: true,
            volumetric_scattering: 1.0,
            specular_scale: 1.0,
        }
    }
}

/// Scene-wide `ThreeRT` sky, fog, background, and weather environment settings.
///
/// Insert this resource to override the default physical sky.
#[derive(Resource, Reflect, Clone, Debug, PartialEq)]
#[reflect(Resource, Default, Clone, Debug)]
pub struct ThreeRtEnvironment {
    /// Sky dome and environment lighting model.
    pub sky: ThreeRtSky,
    /// Optional exponential height fog (with optional volumetric scattering).
    pub fog: Option<ThreeRtFog>,
    /// Optional camera-miss background color (linear radiance) that does not light the scene.
    pub background: Option<Color>,
    /// Global surface wetness (`0.0..=1.0`), readable by WGSL material functions via `i.wetness`.
    pub wetness: f32,
    /// Global rain intensity (`0.0..=1.0`), readable by WGSL material functions via `i.rain`.
    pub rain: f32,
    /// Overcast cloud cover (`0.0..=1.0`) for [`ThreeRtSky::Atmosphere`].
    pub cloud_cover: f32,
}

impl Default for ThreeRtEnvironment {
    fn default() -> Self {
        Self {
            sky: ThreeRtSky::default(),
            fog: None,
            background: None,
            wetness: 0.0,
            rain: 0.0,
            cloud_cover: 0.0,
        }
    }
}

/// Sky model for [`ThreeRtEnvironment`].
#[derive(Reflect, Clone, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtSky {
    /// Physical Rayleigh + Mie atmosphere sky, optionally driven by a `DirectionalLight`.
    Atmosphere {
        /// Linear RGB ground bounce albedo.
        ground_albedo: [f32; 3],
        /// Rayleigh scattering density scale (`1.0` = Earth sea level).
        rayleigh_scale: f32,
        /// Mie aerosol scattering density scale (`1.0` = clear day).
        mie_scale: f32,
        /// Henyey-Greenstein Mie forward-scattering anisotropy (`0.0..1.0`).
        mie_anisotropy: f32,
        /// Multiplier on indirect sky lighting.
        sky_light_intensity: f32,
        /// Re-bake the sky incrementally on a background thread when the sun rotates.
        dynamic: bool,
        /// Optional ambient night-sky radiance (nits) added above the horizon.
        glow: Option<[f32; 3]>,
        /// Optional horizon light-dome glow: `[r, g, b, height_rad]` where `rgb` is horizon
        /// radiance in nits and `height_rad` is the elevation (radians) at which it falls to `1/e`.
        horizon_glow: Option<[f32; 4]>,
        /// Aerial perspective haze multiplier on distant geometry (`0.0` = disabled).
        aerial: f32,
        /// Optional planetary viewer altitude in meters (`None` for a flat world).
        altitude: Option<f32>,
    },
    /// Uniform solid-color environment dome.
    Color {
        /// Sky tint color.
        color: Color,
        /// Environment radiance multiplier.
        intensity: f32,
        /// Indirect sky light multiplier.
        sky_light_intensity: f32,
    },
    /// Equirectangular HDRI environment map backed by a Bevy [`Image`] asset.
    Hdri {
        /// Equirectangular HDR or LDR texture handle.
        texture: Handle<Image>,
        /// Environment radiance multiplier.
        intensity: f32,
        /// Azimuthal rotation in radians.
        rotation: f32,
        /// Indirect sky light multiplier.
        sky_light_intensity: f32,
    },
    /// Analytic zenith-horizon-ground gradient sky dome.
    Gradient {
        /// Zenith color.
        zenith: Color,
        /// Horizon color.
        horizon: Color,
        /// Lower-hemisphere ground color.
        ground: Color,
        /// Environment radiance multiplier.
        intensity: f32,
        /// Optional exponent shaping the zenith-to-horizon transition.
        horizon_exponent: Option<f32>,
        /// Optional horizon light-pollution glow band.
        glow: Option<ThreeRtSkyGlow>,
        /// Optional procedural or textured overcast cloud layer.
        clouds: Option<ThreeRtSkyClouds>,
        /// Indirect sky light multiplier.
        sky_light_intensity: f32,
    },
}

impl Default for ThreeRtSky {
    fn default() -> Self {
        Self::Atmosphere {
            ground_albedo: [0.22, 0.20, 0.18],
            rayleigh_scale: 1.0,
            mie_scale: 1.0,
            mie_anisotropy: 0.76,
            sky_light_intensity: 1.0,
            dynamic: true,
            glow: None,
            horizon_glow: None,
            aerial: 0.0,
            altitude: None,
        }
    }
}

/// Horizon glow band for [`ThreeRtSky::Gradient`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtSkyGlow {
    /// Glow tint color.
    pub color: Color,
    /// Glow intensity relative to the gradient sky's `intensity`.
    pub intensity: f32,
    /// Exponential elevation falloff in radians to `1/e`.
    pub height: f32,
    /// Optional band width for `(1 - |sin e| * width)^power` shaping.
    pub width: Option<f32>,
    /// Optional exponent paired with [`Self::width`].
    pub power: Option<f32>,
}

impl Default for ThreeRtSkyGlow {
    fn default() -> Self {
        Self {
            color: Color::srgb(1.0, 0.72, 0.45),
            intensity: 0.35,
            height: 0.18,
            width: None,
            power: None,
        }
    }
}

/// Cloud layer settings for [`ThreeRtSky::Gradient`].
#[derive(Reflect, Clone, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtSkyClouds {
    /// Sky coverage fraction (`0.0..=1.0`).
    pub coverage: f32,
    /// Cloud base color (radiance relative to the gradient sky's `intensity`).
    pub color: Color,
    /// Angular feature scale (larger values create larger clouds).
    pub scale: f32,
    /// Procedural noise seed.
    pub seed: f32,
    /// Optional tileable cloud mask texture (red channel).
    pub map: Option<Handle<Image>>,
    /// Optional smoothstep `[low, high]` threshold applied to [`Self::map`].
    pub threshold: Option<[f32; 2]>,
    /// Optional sky radiance gain multiplier for textured clouds.
    pub gain: Option<f32>,
    /// Optional planar sky projection scale for textured clouds.
    pub projection: Option<f32>,
    /// Optional projection bias.
    pub bias: Option<f32>,
    /// Optional horizon fade elevation.
    pub fade: Option<f32>,
}

impl Default for ThreeRtSkyClouds {
    fn default() -> Self {
        Self {
            coverage: 0.5,
            color: Color::WHITE,
            scale: 1.0,
            seed: 0.0,
            map: None,
            threshold: None,
            gain: None,
            projection: None,
            bias: None,
            fade: None,
        }
    }
}

/// Exponential height fog parameters for [`ThreeRtEnvironment`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtFog {
    /// Base extinction density at [`Self::height`] (`1/m`).
    pub density: f32,
    /// Exponential height falloff rate (`1/m`).
    pub height_falloff: f32,
    /// Reference altitude in meters.
    pub height: f32,
    /// Ambient inscattering color.
    pub color: Color,
    /// Optional inscattering radiance multiplier (nits).
    pub intensity: Option<f32>,
    /// Distance from the camera where fog begins, in meters.
    pub start_distance: f32,
    /// Optional cap on fog opacity (`0.0..=1.0`).
    pub max_opacity: Option<f32>,
    /// Optional single-scattering volumetric fog parameters.
    pub volumetric: Option<ThreeRtVolumetricFog>,
}

impl Default for ThreeRtFog {
    fn default() -> Self {
        Self {
            density: 0.01,
            height_falloff: 0.2,
            height: 0.0,
            color: Color::srgb(0.65, 0.75, 0.9),
            intensity: Some(1.0),
            start_distance: 0.0,
            max_opacity: None,
            volumetric: None,
        }
    }
}

/// Single-scattering volumetric fog settings for [`ThreeRtFog`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtVolumetricFog {
    /// Scattering albedo (`0.0..=1.0`).
    pub scattering: f32,
    /// Henyey-Greenstein phase anisotropy (`-1.0..=1.0`).
    pub anisotropy: f32,
    /// Density multiplier within the volumetric range.
    pub extinction_scale: f32,
    /// Optional scattering tint color.
    pub albedo: Option<Color>,
    /// Maximum range from the camera in meters (`0.0` = unlimited).
    pub distance: f32,
}

impl Default for ThreeRtVolumetricFog {
    fn default() -> Self {
        Self {
            scattering: 0.8,
            anisotropy: 0.5,
            extinction_scale: 1.0,
            albedo: None,
            distance: 60.0,
        }
    }
}

/// WGSL function body and optional helper declarations registered in [`ThreeRtShaders`].
#[derive(Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtShaderSource {
    /// Main WGSL function source (for example `fn mf_<name>(...) -> MatOut { ... }`).
    pub code: String,
    /// Optional helper WGSL functions or constants shared by [`Self::code`].
    pub helpers: String,
}

impl ThreeRtShaderSource {
    /// Creates a shader source with only a main function declaration.
    pub fn new(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            helpers: String::new(),
        }
    }

    /// Attaches helper WGSL declarations to this shader source.
    pub fn with_helpers(mut self, helpers: impl Into<String>) -> Self {
        self.helpers = helpers.into();
        self
    }
}

/// WGSL emit and update functions for a stateful [`ThreeRtGpuParticles`] program.
#[derive(Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtParticleProgramSource {
    /// Emit function (`fn pe_<name>(i: EIn, p: array<vec4<f32>, 8>) -> PState { ... }`).
    pub emit: String,
    /// Per-frame update function (`fn pu_<name>(s_in: PState, i: UIn, p: array<vec4<f32>, 8>) -> PState { ... }`).
    pub update: String,
    /// Optional helper WGSL functions or constants shared by [`Self::emit`] and [`Self::update`].
    pub helpers: String,
}

impl ThreeRtParticleProgramSource {
    /// Creates a stateful particle program from emit and update WGSL function sources.
    pub fn new(emit: impl Into<String>, update: impl Into<String>) -> Self {
        Self {
            emit: emit.into(),
            update: update.into(),
            helpers: String::new(),
        }
    }

    /// Attaches helper WGSL declarations to this particle program.
    pub fn with_helpers(mut self, helpers: impl Into<String>) -> Self {
        self.helpers = helpers.into();
        self
    }
}

/// Registry of custom WGSL path-tracing functions synchronized into `ThreeRT`.
///
/// Register material (`mf_<name>`), vertex (`vf_<name>`), volume (`vf_<name>`),
/// density-grid simulation (`gp_<name>`), procedural geometry (`gf_<name>`),
/// stateless particle (`pf_<name>`), stateful particle program (`pe_<name>`/`pu_<name>`),
/// or post-processing (`post_<name>`) WGSL functions here and reference them by `<name>` from
/// components.
#[derive(Resource, Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Resource, Default, Clone, Debug)]
pub struct ThreeRtShaders {
    /// Material (`fn mf_<name>`) and vertex (`fn vf_<name>`) WGSL functions.
    pub material_fns: BTreeMap<String, ThreeRtShaderSource>,
    /// Participating-medium volume WGSL functions (`fn vf_<name>`).
    pub volume_fns: BTreeMap<String, ThreeRtShaderSource>,
    /// GPU cellular density-grid simulation WGSL programs (`fn gp_<name>`).
    pub grid_programs: BTreeMap<String, ThreeRtShaderSource>,
    /// Procedural ray-intersection WGSL functions (`fn gf_<name>`).
    pub geometry_fns: BTreeMap<String, ThreeRtShaderSource>,
    /// Stateless GPU particle placement WGSL functions (`fn pf_<name>`).
    pub particle_fns: BTreeMap<String, ThreeRtShaderSource>,
    /// Stateful GPU particle emit/update WGSL programs (`fn pe_<name>` / `fn pu_<name>`).
    pub particle_programs: BTreeMap<String, ThreeRtParticleProgramSource>,
    /// Custom HDR post-processing WGSL functions (`fn post_<name>`).
    pub post_fns: BTreeMap<String, ThreeRtShaderSource>,
}

impl ThreeRtShaders {
    /// Registers or replaces a material (`mf_<name>`) or vertex (`vf_<name>`) WGSL function.
    pub fn insert_material_fn(
        &mut self,
        name: impl Into<String>,
        source: ThreeRtShaderSource,
    ) -> &mut Self {
        self.material_fns.insert(name.into(), source);
        self
    }

    /// Registers or replaces a volume (`vf_<name>`) WGSL function.
    pub fn insert_volume_fn(
        &mut self,
        name: impl Into<String>,
        source: ThreeRtShaderSource,
    ) -> &mut Self {
        self.volume_fns.insert(name.into(), source);
        self
    }

    /// Registers or replaces a GPU density-grid simulation (`gp_<name>`) WGSL program.
    pub fn insert_grid_program(
        &mut self,
        name: impl Into<String>,
        source: ThreeRtShaderSource,
    ) -> &mut Self {
        self.grid_programs.insert(name.into(), source);
        self
    }

    /// Registers or replaces a procedural geometry (`gf_<name>`) WGSL function.
    pub fn insert_geometry_fn(
        &mut self,
        name: impl Into<String>,
        source: ThreeRtShaderSource,
    ) -> &mut Self {
        self.geometry_fns.insert(name.into(), source);
        self
    }

    /// Registers or replaces a particle (`pf_<name>`) WGSL function.
    pub fn insert_particle_fn(
        &mut self,
        name: impl Into<String>,
        source: ThreeRtShaderSource,
    ) -> &mut Self {
        self.particle_fns.insert(name.into(), source);
        self
    }

    /// Registers or replaces a stateful GPU particle program (`pe_<name>` and `pu_<name>`).
    pub fn insert_particle_program(
        &mut self,
        name: impl Into<String>,
        source: ThreeRtParticleProgramSource,
    ) -> &mut Self {
        self.particle_programs.insert(name.into(), source);
        self
    }

    /// Registers or replaces a post-processing (`post_<name>`) WGSL function.
    pub fn insert_post_fn(
        &mut self,
        name: impl Into<String>,
        source: ThreeRtShaderSource,
    ) -> &mut Self {
        self.post_fns.insert(name.into(), source);
        self
    }
}

/// Binds a custom WGSL material function (and optional vertex function) to a [`ThreeRtMesh3d`] entity.
///
/// The referenced function name must be registered in [`ThreeRtShaders::material_fns`].
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtMaterialFn {
    /// Name of the material function (`mf_<id>`) registered in [`ThreeRtShaders`].
    pub id: String,
    /// Up to 32 `f32` parameter values packed into 8 `vec4<f32>` slots (`m.mp[0..8]`).
    pub params: Vec<f32>,
    /// Up to 8 optional textures accessible inside the WGSL material function.
    pub textures: Vec<Option<Handle<Image>>>,
    /// Optional vertex displacement function name (`vf_<name>`) registered in [`ThreeRtShaders`].
    pub vertex_fn: Option<String>,
    /// Optional parameters (up to 32 `f32`) for [`Self::vertex_fn`].
    pub vertex_params: Vec<f32>,
    /// Enables thin-walled glass reflection without solid refraction bending.
    pub thin_walled: bool,
    /// When `false`, pre-divides emissive/unlit radiance by exposure so display brightness stays constant.
    pub tone_mapped: bool,
}

impl Default for ThreeRtMaterialFn {
    fn default() -> Self {
        Self {
            id: String::new(),
            params: Vec::new(),
            textures: Vec::new(),
            vertex_fn: None,
            vertex_params: Vec::new(),
            thin_walled: false,
            tone_mapped: true,
        }
    }
}

impl ThreeRtMaterialFn {
    /// Creates a binding to material function `id` with no extra parameters or textures.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            ..Self::default()
        }
    }

    /// Sets the custom WGSL parameter floats (up to 32).
    pub fn with_params(mut self, params: impl Into<Vec<f32>>) -> Self {
        self.params = params.into();
        self
    }
}

/// Bounding volume shape for [`ThreeRtVolume`].
#[derive(Reflect, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[reflect(Default, Clone, Debug)]
pub enum ThreeRtVolumeShape {
    /// Unit cube `[-0.5, 0.5]^3` under the entity's transform.
    #[default]
    Box,
    /// Unit sphere of radius `0.5` under the entity's transform.
    Sphere,
}

/// Bounded participating medium evaluated by a custom WGSL volume function (`vf_<function>`).
///
/// Optionally pair with [`ThreeRtDensityGrid`] on the same entity to back `vgrid(i, lp)` with
/// CPU-supplied or GPU-simulated 3D voxel fields.
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ThreeRtVolume {
    /// Volume function name registered in [`ThreeRtShaders::volume_fns`].
    pub function: String,
    /// Up to 32 `f32` parameter values passed to the volume function.
    pub params: Vec<f32>,
    /// Bounding shape in local space.
    pub shape: ThreeRtVolumeShape,
    /// Positive extinction majorant (`1/m`) used for delta tracking.
    pub majorant: f32,
    /// Henyey-Greenstein scattering anisotropy (`-1.0..=1.0`).
    pub anisotropy: f32,
    /// Optimization hint when the volume has constant coefficients in its first parameters.
    pub homogeneous: bool,
    /// Hint that the volume varies over time so temporal history stays responsive.
    pub animated: bool,
}

impl Default for ThreeRtVolume {
    fn default() -> Self {
        Self {
            function: String::new(),
            params: Vec::new(),
            shape: ThreeRtVolumeShape::Box,
            majorant: 1.0,
            anisotropy: 0.0,
            homogeneous: false,
            animated: false,
        }
    }
}
/// Spherical source injected into a GPU-simulated [`ThreeRtDensityGrid`] each frame.
///
/// Read inside a `gp_<name>` WGSL grid program via `source(k)`.
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtGridSource {
    /// World-space center of the spherical source, in meters.
    pub position: Vec3,
    /// World-space radius of the source, in meters.
    pub radius: f32,
    /// Four floats injected into field A (read by the volume function via `vgrid`).
    pub field_a: [f32; 4],
    /// Four floats injected into field B (the grid program's auxiliary state, e.g. velocity).
    pub field_b: [f32; 4],
}

impl Default for ThreeRtGridSource {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            radius: 0.25,
            field_a: [1.0, 0.0, 0.0, 0.0],
            field_b: [0.0; 4],
        }
    }
}

impl ThreeRtGridSource {
    /// Packs this source into the 12-float layout expected by `ThreeRT`'s `World::add_grid_sources`.
    #[inline]
    pub fn to_floats(self) -> [f32; 12] {
        [
            self.position.x,
            self.position.y,
            self.position.z,
            self.radius,
            self.field_a[0],
            self.field_a[1],
            self.field_a[2],
            self.field_a[3],
            self.field_b[0],
            self.field_b[1],
            self.field_b[2],
            self.field_b[3],
        ]
    }
}

/// 3D density grid attached to a [`ThreeRtVolume`] entity.
///
/// Cells are indexed `x` fastest, then `y`, then `z` across the volume's local `[-0.5, 0.5]^3` box
/// and sampled inside the volume's `vf_<name>` shader via `vgrid(i, lp)`.
///
/// Provide [`Self::data`] for static or CPU-updated fields (`1` or `4` floats per cell), and
/// optionally set [`Self::program`] (registered in [`ThreeRtShaders::grid_programs`]) to step
/// fields A and B on the GPU every frame. Updating [`Self::sources`] alone injects per-frame
/// sources without resetting the GPU-simulated grid state.
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtDensityGrid {
    /// Grid resolution `[nx, ny, nz]` (`1..=512` per axis, at most `2^23` cells total).
    pub dims: [u32; 3],
    /// Number of floats per cell in [`Self::data`] (`1` or `4`).
    pub channels: u32,
    /// Optional CPU field-A cell data (`dims[0] * dims[1] * dims[2] * channels` finite floats).
    pub data: Option<Vec<f32>>,
    /// Optional GPU grid program name (`gp_<name>`) registered in [`ThreeRtShaders::grid_programs`].
    pub program: Option<String>,
    /// Up to 32 `f32` parameter floats passed to [`Self::program`] as `p: array<vec4<f32>, 8>`.
    pub program_params: Vec<f32>,
    /// Per-frame spherical sources injected into [`Self::program`] (up to 64 per frame).
    pub sources: Vec<ThreeRtGridSource>,
}

impl Default for ThreeRtDensityGrid {
    fn default() -> Self {
        Self {
            dims: [16, 16, 16],
            channels: 1,
            data: None,
            program: None,
            program_params: Vec::new(),
            sources: Vec::new(),
        }
    }
}

impl ThreeRtDensityGrid {
    /// Creates a CPU-backed density grid with `dims` cells and `channels` (`1` or `4`) floats per cell.
    pub fn from_data(dims: [u32; 3], channels: u32, data: Vec<f32>) -> Self {
        Self {
            dims,
            channels,
            data: Some(data),
            program: None,
            program_params: Vec::new(),
            sources: Vec::new(),
        }
    }

    /// Creates a GPU-simulated density grid driven by `program` (`gp_<program>`).
    pub fn simulated(dims: [u32; 3], program: impl Into<String>) -> Self {
        Self {
            dims,
            channels: 4,
            data: None,
            program: Some(program.into()),
            program_params: Vec::new(),
            sources: Vec::new(),
        }
    }
}

/// Material definition for one entry in [`ThreeRtVoxels::palette`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtVoxelPaletteEntry {
    /// Base surface color.
    pub color: Color,
    /// Surface roughness (`0.0..=1.0`).
    pub roughness: f32,
    /// Metallic factor (`0.0..=1.0`).
    pub metallic: f32,
    /// Linear emissive radiance in nits (`[0.0; 3]` for non-emissive voxels).
    pub emissive: [f32; 3],
}

impl Default for ThreeRtVoxelPaletteEntry {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            roughness: 0.7,
            metallic: 0.0,
            emissive: [0.0; 3],
        }
    }
}

/// Sparse brick-based voxel object greedy-meshed into per-material `ThreeRT` meshes.
///
/// Solid voxel IDs are 1-based (`1..=255`) and index `palette[(id - 1) as usize]`; `0` is empty.
/// Each active material is uploaded with its own acceleration structure (`own_blas`) so live
/// voxel edits re-mesh and update geometry in place without rebuilding the entire scene.
#[derive(Component, Reflect, Clone, Debug, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ThreeRtVoxels {
    /// Side length of one voxel in meters.
    pub voxel_size: f32,
    /// Local-space corner of voxel `(0, 0, 0)`.
    pub origin: Vec3,
    /// Sparse 8x8x8 brick grid (`0` = empty, `1..=255` = 1-based palette ID).
    #[reflect(ignore)]
    pub grid: VoxelGrid,
    /// Palette entries referenced by 1-based voxel material IDs (`1..=255`).
    pub palette: Vec<ThreeRtVoxelPaletteEntry>,
}

impl Default for ThreeRtVoxels {
    fn default() -> Self {
        Self {
            voxel_size: 0.25,
            origin: Vec3::ZERO,
            grid: VoxelGrid::default(),
            palette: Vec::new(),
        }
    }
}

impl ThreeRtVoxels {
    /// Creates an empty voxel grid with the given `voxel_size` in meters.
    pub fn new(voxel_size: f32) -> Self {
        Self {
            voxel_size,
            ..Self::default()
        }
    }

    /// Appends a material to [`Self::palette`] and returns its 1-based voxel material ID (`1..=255`).
    ///
    /// Panics if the palette already has 255 entries.
    pub fn add_material(&mut self, entry: ThreeRtVoxelPaletteEntry) -> u8 {
        assert!(
            self.palette.len() < u8::MAX as usize,
            "ThreeRtVoxels palette supports at most 255 solid materials"
        );
        self.palette.push(entry);
        self.palette.len() as u8
    }

    /// Sets voxel `(x, y, z)` to `material` (`0` clears the voxel; `1..=255` selects a palette entry).
    pub fn set(&mut self, x: i32, y: i32, z: i32, material: u8) {
        if material == 0 {
            self.clear(x, y, z);
        } else {
            self.grid.set(x, y, z, material);
        }
    }

    /// Returns the material ID at voxel `(x, y, z)` (`0` when empty).
    pub fn get(&self, x: i32, y: i32, z: i32) -> u8 {
        self.grid.get(x, y, z)
    }

    /// Empties voxel `(x, y, z)` and prunes its brick if the brick becomes empty.
    pub fn clear(&mut self, x: i32, y: i32, z: i32) {
        self.grid.set(x, y, z, 0);
        self.grid.prune((x >> 3, y >> 3, z >> 3));
    }

    /// Returns the number of solid voxels in the grid.
    pub fn count(&self) -> usize {
        self.grid.count()
    }

    /// Returns `[lo, hi)` brick-aligned voxel bounds of non-empty bricks, or `None` when empty.
    pub fn bounds(&self) -> Option<([i32; 3], [i32; 3])> {
        self.grid.bounds()
    }
}

/// Procedural geometry intersected by a custom WGSL geometry function (`gf_<function>`).
///
/// Supply inline [`Self::boxes`] and [`Self::data`], or set [`Self::asset`] to a `.proc` asset
/// path resolved relative to [`ThreeRtAssetRoot`].
#[derive(Component, Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ThreeRtProceduralMesh {
    /// Geometry function name registered in [`ThreeRtShaders::geometry_fns`].
    pub function: String,
    /// Local-space axis-aligned bounding boxes `[min_x, min_y, min_z, max_x, max_y, max_z]`.
    pub boxes: Vec<[f32; 6]>,
    /// Custom `u32` payload words read by the geometry function.
    pub data: Vec<u32>,
    /// Optional procedural asset file URI resolved relative to [`ThreeRtAssetRoot`].
    ///
    /// When `Some`, `ThreeRT` loads the `.proc` blob from disk instead of [`Self::boxes`] / [`Self::data`].
    pub asset: Option<String>,
    /// Materials indexed by the material slot returned from the geometry function.
    pub materials: Vec<Handle<StandardMaterial>>,
}

/// Base directory used by `ThreeRT` to resolve external asset URIs (such as [`ThreeRtProceduralMesh::asset`]).
#[derive(Resource, Reflect, Clone, Debug, PartialEq, Eq, Deref, DerefMut)]
#[reflect(Resource, Default, Clone, Debug)]
pub struct ThreeRtAssetRoot(pub PathBuf);

impl Default for ThreeRtAssetRoot {
    fn default() -> Self {
        Self(PathBuf::from("."))
    }
}

/// Stateless GPU particle system placed each frame by a WGSL particle function (`pf_<emitter>`).
///
/// Pair with optional [`ThreeRtParticleData`], [`ThreeRtMaterialFn`], [`ThreeRtCustomData`],
/// [`ThreeRtPower`], or [`ThreeRtCastShadow`] components to pass per-particle CPU rows, customize
/// shading, per-node shader data, emissive scaling, and shadow casting (particles default to
/// `cast_shadow = false`).
///
/// `ThreeRT` evaluates the GPU particle pass on adapters with hardware ray tracing (`hwrt = true`)
/// so particle quads rebuild their BLAS each frame. On software BVH adapters (`hwrt = false`),
/// particle entities still sync cleanly into `World` but are not drawn.
#[derive(Component, Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ThreeRtParticles {
    /// Number of particle quads evaluated each frame.
    pub count: u32,
    /// Particle function name registered in [`ThreeRtShaders::particle_fns`].
    pub emitter: String,
    /// Up to 32 `f32` parameter values passed to the particle function.
    pub params: Vec<f32>,
    /// Material applied to each particle quad.
    pub material: Handle<StandardMaterial>,
    /// Nominal area (`m²`) used when light-sampling emissive particles (`0.0` disables).
    pub emitter_area: f32,
}

/// Per-particle CPU `vec4<f32>` data attached to a [`ThreeRtParticles`] entity.
///
/// Read inside `pf_<emitter>` via `pdata(i, row)` and inside material functions via
/// `particle_row(i, row)`. Updating values with the same [`Self::rows`] count uploads in place;
/// changing `rows` rebuilds the particle buffer layout.
#[derive(Component, Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
pub struct ThreeRtParticleData {
    /// Number of `vec4<f32>` rows per particle (`0..=8`; `0` clears particle data).
    pub rows: u32,
    /// Packed rows (`count * rows` entries, stored particle after particle).
    pub data: Vec<[f32; 4]>,
}

impl ThreeRtParticleData {
    /// Creates per-particle CPU data with `rows` (`0..=8`) `vec4<f32>` rows per particle.
    pub fn new(rows: u32, data: Vec<[f32; 4]>) -> Self {
        Self { rows, data }
    }
}

/// Collision behavior for [`ThreeRtGpuParticles`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtParticleCollide {
    /// Optional horizontal collision plane height `y` in meters.
    pub plane: Option<f32>,
    /// Collide against the occupancy grid built from visible [`ThreeRtVoxels`] entities.
    pub voxels: bool,
    /// Bounce restitution along the surface normal (`0.0..=1.0`).
    pub restitution: f32,
    /// Tangential velocity fraction lost on contact (`0.0..=1.0`).
    pub friction: f32,
}

impl Default for ThreeRtParticleCollide {
    fn default() -> Self {
        Self {
            plane: None,
            voxels: false,
            restitution: 0.3,
            friction: 0.2,
        }
    }
}

/// Explicit particle spawn event queued on [`ThreeRtGpuParticles::spawns`].
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Default, Clone, Debug)]
pub struct ThreeRtParticleSpawn {
    /// World-space spawn position, in meters (`i.at` in `pe_<program>`).
    pub position: Vec3,
    /// Free-form scalar tag passed as `i.tag` in `pe_<program>`.
    pub tag: f32,
    /// RGBA color passed as `i.color` in `pe_<program>`.
    pub color: [f32; 4],
}

impl Default for ThreeRtParticleSpawn {
    fn default() -> Self {
        Self {
            position: Vec3::ZERO,
            tag: 0.0,
            color: [1.0; 4],
        }
    }
}

impl ThreeRtParticleSpawn {
    /// Packs this spawn into the 8-float layout expected by `ThreeRT`'s `World::spawn_particles`.
    #[inline]
    pub fn to_floats(self) -> [f32; 8] {
        [
            self.position.x,
            self.position.y,
            self.position.z,
            self.tag,
            self.color[0],
            self.color[1],
            self.color[2],
            self.color[3],
        ]
    }
}

/// Stateful GPU particle system simulated across frames by a WGSL particle program.
///
/// Register the referenced [`Self::program`] in [`ThreeRtShaders::particle_programs`]. Queue
/// one-shot bursts in [`Self::spawns`]; queued spawns are extracted once and cleared automatically
/// at the start of the following frame.
///
/// `ThreeRT` evaluates GPU particle simulation on hardware ray tracing adapters (`hwrt = true`).
#[derive(Component, Reflect, Clone, Debug, Default, PartialEq)]
#[reflect(Component, Default, Clone, Debug)]
#[require(Transform, Visibility)]
pub struct ThreeRtGpuParticles {
    /// Maximum simultaneous live particles.
    pub capacity: u32,
    /// Particle program name registered in [`ThreeRtShaders::particle_programs`].
    pub program: String,
    /// Up to 32 `f32` parameter values passed to `pe_<program>` and `pu_<program>`.
    pub params: Vec<f32>,
    /// Material applied to each particle quad.
    pub material: Handle<StandardMaterial>,
    /// Nominal area (`m²`) used when light-sampling emissive particles (`0.0` disables).
    pub emitter_area: f32,
    /// Continuous emission rate in particles per second from the entity's transform.
    pub rate: f32,
    /// Plane and voxel occupancy collision behavior.
    pub collide: ThreeRtParticleCollide,
    /// One-shot particle spawns consumed on the next frame and cleared automatically.
    pub spawns: Vec<ThreeRtParticleSpawn>,
}

impl ThreeRtGpuParticles {
    /// Queues a one-shot particle spawn for the next frame.
    pub fn spawn(&mut self, spawn: ThreeRtParticleSpawn) {
        self.spawns.push(spawn);
    }
}

/// Registers Bevy [`Image`] assets as live streaming textures updated in place via `LiveCore::write_stream`.
///
/// Modifying a registered [`Image`] in `Assets<Image>` without changing its dimensions writes
/// new RGBA8 pixels directly into `ThreeRT`'s packed texture pages without repacking or
/// rebuilding the scene.
#[derive(Resource, Reflect, Clone, Debug, Default, PartialEq, Eq)]
#[reflect(Resource, Default, Clone, Debug)]
pub struct ThreeRtStreamTextures {
    #[reflect(ignore)]
    names: BTreeMap<AssetId<Image>, String>,
}

impl ThreeRtStreamTextures {
    /// Registers `handle` as a live streaming texture under `name`.
    ///
    /// Stream names must be 1..=64 bytes long and must not contain `'|'`.
    pub fn register(&mut self, handle: &Handle<Image>, name: impl Into<String>) -> &mut Self {
        let name = name.into();
        assert!(
            !name.is_empty() && name.len() <= 64 && !name.contains('|'),
            "ThreeRtStreamTextures name must be 1..=64 bytes without '|', got {name:?}"
        );
        self.names.insert(handle.id(), name);
        self
    }

    /// Removes `handle` from the streaming texture registry, reverting it to a static texture.
    pub fn unregister(&mut self, handle: &Handle<Image>) -> Option<String> {
        self.names.remove(&handle.id())
    }

    /// Returns the registered stream name for `id`, if any.
    pub fn get(&self, id: AssetId<Image>) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }

    /// Iterates over all registered `(AssetId<Image>, stream_name)` pairs.
    pub fn iter(&self) -> impl Iterator<Item = (AssetId<Image>, &str)> {
        self.names.iter().map(|(&id, name)| (id, name.as_str()))
    }
}

/// One-shot scene ray-pick request executed against `ThreeRT`'s `LiveCore::pick`.
#[derive(Reflect, Clone, Copy, Debug, PartialEq)]
#[reflect(Clone, Debug)]
pub struct ThreeRtPickRequest {
    /// Main-world camera entity carrying [`ThreeRtCamera`].
    pub camera: Entity,
    /// Normalized viewport coordinates (`(0.0, 0.0)` = top-left, `(1.0, 1.0)` = bottom-right).
    pub uv: Vec2,
}

/// Closest surface hit returned by `ThreeRT`'s `LiveCore::pick`.
#[derive(Reflect, Clone, Debug, PartialEq)]
#[reflect(Clone, Debug)]
pub struct ThreeRtPickHit {
    /// Main-world Bevy entity corresponding to [`Self::name`], when resolved.
    pub entity: Option<Entity>,
    /// `ThreeRT` object name of the hit surface.
    pub name: String,
    /// World-space intersection point, in meters.
    pub position: Vec3,
    /// Instance index when the hit surface belongs to a [`ThreeRtInstancedMesh`].
    pub instance_index: Option<u32>,
}

/// Completed result for a [`ThreeRtPickRequest`], delivered in [`ThreeRtPickResults`] on the next frame.
#[derive(Reflect, Clone, Debug, PartialEq)]
#[reflect(Clone, Debug)]
pub struct ThreeRtPickResult {
    /// Main-world camera entity that executed the pick.
    pub camera: Entity,
    /// Normalized viewport coordinates queried.
    pub uv: Vec2,
    /// Closest hit surface, or `None` if the ray missed scene geometry.
    pub hit: Option<ThreeRtPickHit>,
}

/// Queue of ray-pick requests evaluated on the next render frame and cleared automatically.
#[derive(Resource, Reflect, Clone, Debug, Default, PartialEq, Deref, DerefMut)]
#[reflect(Resource, Default, Clone, Debug)]
pub struct ThreeRtPickRequests(pub Vec<ThreeRtPickRequest>);

impl ThreeRtPickRequests {
    /// Enqueues a ray pick from `camera` at normalized viewport coordinates `uv`.
    pub fn request(&mut self, camera: Entity, uv: Vec2) {
        self.0.push(ThreeRtPickRequest { camera, uv });
    }
}

/// Ray-pick results produced during the previous render frame.
#[derive(Resource, Reflect, Clone, Debug, Default, PartialEq, Deref, DerefMut)]
#[reflect(Resource, Default, Clone, Debug)]
pub struct ThreeRtPickResults(pub Vec<ThreeRtPickResult>);
