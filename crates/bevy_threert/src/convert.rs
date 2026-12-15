//! Pure conversions between Bevy assets/components and `threert-render` scene descriptors.

use alloc::{string::String, sync::Arc, vec, vec::Vec};
use bevy_asset::Handle;
use bevy_color::{Color, ColorToComponents, LinearRgba, Srgba};
use bevy_image::{Image, ImageAddressMode, ImageSampler};
use bevy_light::{DirectionalLight, PointLight, SpotLight};
use bevy_material::AlphaMode;
use bevy_math::{ops, Mat3, Mat4, Vec3};
use bevy_mesh::{Indices, Mesh, PrimitiveTopology, VertexAttributeValues};
use bevy_pbr::StandardMaterial;
use bevy_transform::components::GlobalTransform;
use core::f32::consts::PI;
use threert_render::{
    desc,
    glam::{Mat4 as RtMat4, Vec3 as RtVec3},
    live::{
        Camera as RtCamera, Method as RtMethod, Quality as RtQuality,
        Reconstruction as RtReconstruction,
    },
    voxel_core::MeshPart,
    world,
};
use wgpu::TextureFormat;

use crate::components::{
    ThreeRtBloom, ThreeRtColorGrading, ThreeRtDof, ThreeRtEnvironment, ThreeRtExposure, ThreeRtFog,
    ThreeRtLensDirt, ThreeRtLensFlare, ThreeRtLocalExposure, ThreeRtMaterialFn, ThreeRtMotionBlur,
    ThreeRtParticleCollide, ThreeRtPostProcess, ThreeRtPreset, ThreeRtQuality,
    ThreeRtReconstruction, ThreeRtRectLight, ThreeRtSky, ThreeRtSkyClouds, ThreeRtSkyGlow,
    ThreeRtSway, ThreeRtToneOperator, ThreeRtVolumetricFog, ThreeRtVoxelPaletteEntry,
    ThreeRtVoxels,
};

/// Converts a Bevy [`Color`] to linear RGB `[r, g, b]`.
#[inline]
pub(crate) fn color_to_linear_rgb(color: Color) -> [f32; 3] {
    let c: LinearRgba = color.into();
    [c.red, c.green, c.blue]
}

/// Converts a Bevy [`Vec3`] into `ThreeRT`'s `glam::Vec3`.
#[inline]
pub(crate) fn vec3_to_threert(v: Vec3) -> RtVec3 {
    RtVec3::from_array(v.to_array())
}

/// Converts a Bevy [`GlobalTransform`] into `ThreeRT`'s column-major 4x4 matrix.
#[inline]
pub(crate) fn global_transform_to_threert_mat4(transform: &GlobalTransform) -> RtMat4 {
    RtMat4::from_cols_array(&transform.to_matrix().to_cols_array())
}

/// Converts Bevy's extracted view transform and projection into a `ThreeRT` [`RtCamera`].
pub(crate) fn camera_from_view(
    world_from_view: &GlobalTransform,
    clip_from_view: Mat4,
) -> RtCamera {
    let pos = vec3_to_threert(world_from_view.translation());
    let fwd = vec3_to_threert(world_from_view.forward().as_vec3()).normalize_or_zero();
    let up = vec3_to_threert(world_from_view.up().as_vec3()).normalize_or_zero();
    let right = vec3_to_threert(world_from_view.right().as_vec3()).normalize_or_zero();
    // In Bevy's perspective projection, `clip_from_view.y_axis.y == 1.0 / tan(fov_y / 2)`.
    let fy = clip_from_view.y_axis.y.abs();
    let tan_half_fov = if fy > 1e-5 {
        (1.0 / fy).clamp(1e-4, 100.0)
    } else {
        ops::tan(50.0_f32.to_radians() * 0.5)
    };
    RtCamera {
        pos,
        fwd,
        up,
        right,
        tan_half_fov,
    }
}

/// Converts a [`ThreeRtQuality`] setting to `ThreeRT`'s [`RtQuality`].
pub(crate) fn quality_to_threert(quality: ThreeRtQuality) -> RtQuality {
    match quality {
        ThreeRtQuality::Auto => RtQuality::Auto,
        ThreeRtQuality::Native => RtQuality::Native,
        ThreeRtQuality::Quality => RtQuality::Quality,
        ThreeRtQuality::Balanced => RtQuality::Balanced,
        ThreeRtQuality::Performance => RtQuality::Performance,
        ThreeRtQuality::UltraPerformance => RtQuality::UltraPerformance,
        ThreeRtQuality::Scale(s) => RtQuality::Scale(s.clamp(0.25, 1.0)),
    }
}

/// Converts a [`ThreeRtReconstruction`] setting to `ThreeRT`'s [`RtReconstruction`].
pub(crate) fn reconstruction_to_threert(rec: ThreeRtReconstruction) -> RtReconstruction {
    match rec {
        ThreeRtReconstruction::Auto => RtReconstruction::Auto,
        ThreeRtReconstruction::Builtin => RtReconstruction::from(RtMethod::Builtin),
        ThreeRtReconstruction::BuiltinUpscaler => RtReconstruction::from(RtMethod::BuiltinUpscaler),
        ThreeRtReconstruction::Off => RtReconstruction::from(RtMethod::Off),
        ThreeRtReconstruction::Fsr => RtReconstruction::from(RtMethod::Fsr),
        ThreeRtReconstruction::MetalFx => RtReconstruction::from(RtMethod::MetalFx),
        ThreeRtReconstruction::MetalFxDenoised => RtReconstruction::from(RtMethod::MetalFxDenoised),
        ThreeRtReconstruction::Dlss => RtReconstruction::from(RtMethod::Dlss),
        ThreeRtReconstruction::DlssRr => RtReconstruction::from(RtMethod::DlssRr),
    }
}

/// Returns the `ThreeRT` preset name string for [`ThreeRtPreset`].
pub(crate) fn preset_name(preset: &ThreeRtPreset) -> &str {
    match preset {
        ThreeRtPreset::Cinematic => "cinematic",
        ThreeRtPreset::Preview => "preview",
        ThreeRtPreset::Custom(name) => name.as_str(),
    }
}

/// Converts [`ThreeRtExposure`] into `ThreeRT`'s [`desc::Exposure`].
pub(crate) fn exposure_to_desc(exposure: ThreeRtExposure) -> desc::Exposure {
    match exposure {
        ThreeRtExposure::Manual { ev100 } => desc::Exposure::Manual { ev100 },
        ThreeRtExposure::Auto {
            compensation,
            min_ev100,
            max_ev100,
        } => desc::Exposure::Auto {
            compensation,
            min_ev100,
            max_ev100,
        },
    }
}

/// Converts [`ThreeRtDof`] into `ThreeRT`'s [`desc::Dof`].
pub(crate) fn dof_to_desc(dof: ThreeRtDof) -> desc::Dof {
    desc::Dof {
        focus_distance: dof.focus_distance,
        f_stop: dof.f_stop,
        sensor_width: dof.sensor_width,
    }
}

/// Converts [`ThreeRtSway`] into `ThreeRT`'s [`world::Sway`].
pub(crate) fn sway_to_threert(sway: ThreeRtSway) -> world::Sway {
    world::Sway {
        direction: sway.direction,
        strength: sway.strength,
        frequency: sway.frequency,
        stiffness: sway.stiffness.max(0.0),
        phase: sway.phase,
    }
}

/// Converts [`ThreeRtParticleCollide`] into `ThreeRT`'s [`world::ParticleCollide`].
pub(crate) fn particle_collide_to_threert(
    collide: ThreeRtParticleCollide,
) -> world::ParticleCollide {
    world::ParticleCollide {
        plane: collide.plane,
        voxels: collide.voxels,
        restitution: collide.restitution.clamp(0.0, 1.0),
        friction: collide.friction.clamp(0.0, 1.0),
    }
}

fn tone_operator_name(op: ThreeRtToneOperator) -> &'static str {
    match op {
        ThreeRtToneOperator::UeFilmic => "ue-filmic",
        ThreeRtToneOperator::Linear => "linear",
        ThreeRtToneOperator::Reinhard => "reinhard",
        ThreeRtToneOperator::Cineon => "cineon",
        ThreeRtToneOperator::AcesFilmic => "aces-filmic",
        ThreeRtToneOperator::Agx => "agx",
        ThreeRtToneOperator::Neutral => "neutral",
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

fn insert_f32_vec(
    map: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    v: Option<&[f32]>,
) {
    let Some(slice) = v else {
        return;
    };
    let values: Vec<serde_json::Value> = slice.iter().filter_map(|&x| json_f32(x)).collect();
    map.insert(String::from(key), serde_json::Value::Array(values));
}

fn color_grading_to_json(cg: &ThreeRtColorGrading) -> Option<serde_json::Value> {
    let mut m = serde_json::Map::new();
    insert_f32(&mut m, "expandGamut", cg.expand_gamut);
    insert_f32(&mut m, "blueCorrection", cg.blue_correction);
    insert_f32(&mut m, "whiteTemp", cg.white_temp);
    insert_f32(&mut m, "whiteTint", cg.white_tint);
    insert_rgb(&mut m, "saturation", cg.saturation);
    insert_rgb(&mut m, "contrast", cg.contrast);
    insert_rgb(&mut m, "shadowsGain", cg.shadows_gain);
    insert_rgb(&mut m, "highlightsGain", cg.highlights_gain);
    (!m.is_empty()).then_some(serde_json::Value::Object(m))
}

fn bloom_to_json(bloom: &ThreeRtBloom) -> Option<serde_json::Value> {
    let mut m = serde_json::Map::new();
    insert_f32(&mut m, "intensity", bloom.intensity);
    insert_f32(&mut m, "threshold", bloom.threshold);
    insert_f32(&mut m, "sizeScale", bloom.size_scale);
    insert_f32_vec(&mut m, "sizes", bloom.sizes.as_deref());
    insert_f32_vec(&mut m, "tints", bloom.tints.as_deref());
    (!m.is_empty()).then_some(serde_json::Value::Object(m))
}

fn local_exposure_to_json(le: &ThreeRtLocalExposure) -> Option<serde_json::Value> {
    let mut m = serde_json::Map::new();
    insert_f32(&mut m, "highlightContrast", le.highlight_contrast);
    insert_f32(&mut m, "shadowContrast", le.shadow_contrast);
    insert_f32(&mut m, "detailStrength", le.detail_strength);
    insert_f32(&mut m, "blurredLuminanceBlend", le.blurred_luminance_blend);
    insert_f32(
        &mut m,
        "blurredLuminanceKernel",
        le.blurred_luminance_kernel,
    );
    (!m.is_empty()).then_some(serde_json::Value::Object(m))
}

fn motion_blur_to_json(mb: &ThreeRtMotionBlur) -> Option<serde_json::Value> {
    let mut m = serde_json::Map::new();
    insert_f32(&mut m, "amount", mb.amount);
    insert_f32(&mut m, "max", mb.max);
    insert_f32(&mut m, "targetFps", mb.target_fps);
    (!m.is_empty()).then_some(serde_json::Value::Object(m))
}

fn lens_flare_to_json(lf: &ThreeRtLensFlare) -> Option<serde_json::Value> {
    let mut m = serde_json::Map::new();
    insert_f32(&mut m, "intensity", lf.intensity);
    insert_f32(&mut m, "threshold", lf.threshold);
    insert_f32(&mut m, "ghostDispersal", lf.ghost_dispersal);
    insert_f32(&mut m, "haloRadius", lf.halo_radius);
    insert_f32(&mut m, "chromaShift", lf.chroma_shift);
    (!m.is_empty()).then_some(serde_json::Value::Object(m))
}

fn lens_dirt_to_json(ld: &ThreeRtLensDirt) -> Option<serde_json::Value> {
    let mut m = serde_json::Map::new();
    insert_f32(&mut m, "intensity", ld.intensity);
    insert_rgb(&mut m, "tint", ld.tint);
    insert_f32(&mut m, "scale", ld.scale);
    (!m.is_empty()).then_some(serde_json::Value::Object(m))
}

/// Serializes non-empty [`ThreeRtPostProcess`] fields into a `ThreeRT` preset override JSON object.
pub(crate) fn post_process_to_overrides(post: &ThreeRtPostProcess) -> Option<serde_json::Value> {
    if post.is_empty() {
        return None;
    }
    let mut post_map = serde_json::Map::new();
    if let Some(op) = post.tonemapper {
        let mut tm = serde_json::Map::new();
        tm.insert(
            String::from("type"),
            serde_json::Value::String(String::from(tone_operator_name(op))),
        );
        post_map.insert(String::from("tonemapper"), serde_json::Value::Object(tm));
    }
    if let Some(cg) = post.color_grading.as_ref().and_then(color_grading_to_json) {
        post_map.insert(String::from("colorGrading"), cg);
    }
    if let Some(bloom) = post.bloom.as_ref().and_then(bloom_to_json) {
        post_map.insert(String::from("bloom"), bloom);
    }
    insert_f32(&mut post_map, "vignette", post.vignette);
    insert_f32(&mut post_map, "filmGrain", post.film_grain);
    insert_f32(
        &mut post_map,
        "chromaticAberration",
        post.chromatic_aberration,
    );
    if let Some(le) = post
        .local_exposure
        .as_ref()
        .and_then(local_exposure_to_json)
    {
        post_map.insert(String::from("localExposure"), le);
    }
    if let Some(mb) = post.motion_blur.as_ref().and_then(motion_blur_to_json) {
        post_map.insert(String::from("motionBlur"), mb);
    }
    if let Some(lf) = post.lens_flare.as_ref().and_then(lens_flare_to_json) {
        post_map.insert(String::from("lensFlare"), lf);
    }
    if let Some(ld) = post.lens_dirt.as_ref().and_then(lens_dirt_to_json) {
        post_map.insert(String::from("lensDirt"), ld);
    }
    if let Some(shaders) = &post.shaders {
        let arr = shaders
            .iter()
            .map(|s| {
                let mut obj = serde_json::Map::new();
                obj.insert(String::from("id"), serde_json::Value::String(s.id.clone()));
                insert_f32_vec(&mut obj, "params", Some(&s.params));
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

/// Converts a Bevy [`Mesh`] into a `ThreeRT` [`world::Geometry`].
///
/// Flips UV `v` (`1.0 - v`) so Bevy's top-left texture origin matches `ThreeRT`'s
/// `three.js`-compatible UV convention. Generates flat normals if the mesh omits
/// `ATTRIBUTE_NORMAL`.
pub(crate) fn mesh_to_geometry(mesh: &Mesh) -> Option<world::Geometry> {
    deform_mesh_to_geometry(mesh, None, None)
}

/// Converts a Bevy [`Mesh`] into a `ThreeRT` [`world::Geometry`], optionally applying morph-target
/// displacements followed by 4-bone linear blend skinning.
///
/// When `joint_matrices` is `Some`, each joint matrix is expected to be
/// `joint_world_transform * inverse_bindpose`, matching Bevy's own skinning shader, so the
/// resulting vertex positions and normals are already in world space.
pub(crate) fn deform_mesh_to_geometry(
    mesh: &Mesh,
    morph_weights: Option<&[f32]>,
    joint_matrices: Option<&[Mat4]>,
) -> Option<world::Geometry> {
    let VertexAttributeValues::Float32x3(raw_positions) =
        mesh.attribute(Mesh::ATTRIBUTE_POSITION)?
    else {
        return None;
    };
    let vertex_count = raw_positions.len();
    if vertex_count == 0 {
        return None;
    }

    let mut posed_positions = Vec::with_capacity(vertex_count);
    for &p in raw_positions {
        if !p[0].is_finite() || !p[1].is_finite() || !p[2].is_finite() {
            return None;
        }
        posed_positions.push(Vec3::from_array(p));
    }

    let raw_indices: Vec<u32> = match mesh.indices() {
        Some(Indices::U32(idx)) => idx.clone(),
        Some(Indices::U16(idx)) => idx.iter().map(|&i| i as u32).collect(),
        None => (0..vertex_count as u32).collect(),
    };

    let indices = match mesh.primitive_topology() {
        PrimitiveTopology::TriangleList => {
            let usable = raw_indices.len() - (raw_indices.len() % 3);
            raw_indices[..usable].to_vec()
        }
        PrimitiveTopology::TriangleStrip => {
            if raw_indices.len() < 3 {
                return None;
            }
            let mut tris = Vec::with_capacity((raw_indices.len() - 2) * 3);
            for i in 0..(raw_indices.len() - 2) {
                let (a, b, c) = if i % 2 == 0 {
                    (raw_indices[i], raw_indices[i + 1], raw_indices[i + 2])
                } else {
                    (raw_indices[i], raw_indices[i + 2], raw_indices[i + 1])
                };
                if a != b && b != c && a != c {
                    tris.extend_from_slice(&[a, b, c]);
                }
            }
            tris
        }
        _ => return None,
    };

    if indices.is_empty() || indices.iter().any(|&i| i as usize >= vertex_count) {
        return None;
    }

    let mut posed_normals = match mesh.attribute(Mesh::ATTRIBUTE_NORMAL) {
        Some(VertexAttributeValues::Float32x3(n)) if n.len() == vertex_count => {
            let mut out = Vec::with_capacity(vertex_count);
            for normal in n {
                if normal[0].is_finite() && normal[1].is_finite() && normal[2].is_finite() {
                    out.push(Vec3::from_array(*normal));
                } else {
                    out.push(Vec3::Y);
                }
            }
            Some(out)
        }
        _ => None,
    };

    // Apply morph target deltas in target-major order (`targets[target * vertex_count + vertex]`).
    if let Some(weights) = morph_weights
        && let Ok(targets) = mesh.try_morph_targets()
        && !targets.is_empty()
    {
        let target_count = targets.len() / vertex_count;
        for (target_idx, &weight) in weights.iter().take(target_count).enumerate() {
            if weight == 0.0 || !weight.is_finite() {
                continue;
            }
            let base = target_idx * vertex_count;
            for v in 0..vertex_count {
                let delta = targets[base + v];
                posed_positions[v] += delta.position * weight;
                if let Some(normals) = posed_normals.as_mut() {
                    normals[v] += delta.normal * weight;
                }
            }
        }
        if let Some(normals) = posed_normals.as_mut() {
            for n in normals {
                *n = n.normalize_or(Vec3::Y);
            }
        }
    }

    // Apply 4-bone linear blend skinning after morphing.
    if let Some(joints) = joint_matrices
        && !joints.is_empty()
        && let Some(VertexAttributeValues::Float32x4(weights)) =
            mesh.attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT)
        && weights.len() == vertex_count
    {
        let joint_indices: Option<Vec<[usize; 4]>> =
            match mesh.attribute(Mesh::ATTRIBUTE_JOINT_INDEX) {
                Some(VertexAttributeValues::Uint16x4(idx)) if idx.len() == vertex_count => Some(
                    idx.iter()
                        .map(|j| [j[0] as usize, j[1] as usize, j[2] as usize, j[3] as usize])
                        .collect(),
                ),
                Some(VertexAttributeValues::Uint8x4(idx)) if idx.len() == vertex_count => Some(
                    idx.iter()
                        .map(|j| [j[0] as usize, j[1] as usize, j[2] as usize, j[3] as usize])
                        .collect(),
                ),
                _ => None,
            };
        if let Some(joint_indices) = joint_indices {
            for v in 0..vertex_count {
                let idx = joint_indices[v];
                let w = weights[v];
                let mut skin = Mat4::ZERO;
                let mut weight_sum = 0.0f32;
                for k in 0..4 {
                    let wk = w[k];
                    if wk != 0.0 && wk.is_finite() && idx[k] < joints.len() {
                        skin += joints[idx[k]] * wk;
                        weight_sum += wk;
                    }
                }
                if weight_sum.abs() <= 1e-6 {
                    skin = Mat4::IDENTITY;
                }
                posed_positions[v] = skin.transform_point3(posed_positions[v]);
                if let Some(normals) = posed_normals.as_mut() {
                    let upper = Mat3::from_mat4(skin);
                    let normal_mat = if upper.determinant().abs() > 1e-12 {
                        upper.inverse().transpose()
                    } else {
                        upper
                    };
                    normals[v] = (normal_mat * normals[v]).normalize_or(Vec3::Y);
                }
            }
        }
    }

    let positions_arr: Vec<[f32; 3]> = posed_positions.iter().map(Vec3::to_array).collect();
    let mut positions = Vec::with_capacity(vertex_count * 3);
    for p in &positions_arr {
        positions.extend_from_slice(p);
    }
    let normals = match posed_normals {
        Some(normals) => {
            let mut out = Vec::with_capacity(vertex_count * 3);
            for n in normals {
                out.extend_from_slice(&n.to_array());
            }
            out
        }
        None => compute_vertex_normals(&positions_arr, &indices),
    };

    let uvs = match mesh.attribute(Mesh::ATTRIBUTE_UV_0) {
        Some(VertexAttributeValues::Float32x2(u)) if u.len() == vertex_count => {
            let mut out = Vec::with_capacity(vertex_count * 2);
            for uv in u {
                let u_coord = if uv[0].is_finite() { uv[0] } else { 0.0 };
                let v_coord = if uv[1].is_finite() { 1.0 - uv[1] } else { 0.0 };
                out.push(u_coord);
                out.push(v_coord);
            }
            out
        }
        _ => vec![0.0; vertex_count * 2],
    };

    let colors = match mesh.attribute(Mesh::ATTRIBUTE_COLOR) {
        Some(VertexAttributeValues::Float32x4(c)) if c.len() == vertex_count => {
            let mut out = Vec::with_capacity(vertex_count * 3);
            for rgba in c {
                out.extend_from_slice(&[rgba[0], rgba[1], rgba[2]]);
            }
            out
        }
        Some(VertexAttributeValues::Float32x3(c)) if c.len() == vertex_count => {
            let mut out = Vec::with_capacity(vertex_count * 3);
            for rgb in c {
                out.extend_from_slice(rgb);
            }
            out
        }
        Some(VertexAttributeValues::Unorm8x4(c)) if c.len() == vertex_count => {
            let mut out = Vec::with_capacity(vertex_count * 3);
            for rgba in c {
                let lin: LinearRgba = Color::srgba_u8(rgba[0], rgba[1], rgba[2], rgba[3]).into();
                out.extend_from_slice(&[lin.red, lin.green, lin.blue]);
            }
            out
        }
        _ => Vec::new(),
    };

    Some(world::Geometry {
        positions,
        normals,
        uvs,
        indices,
        groups: Vec::new(),
        colors,
    })
}

fn compute_vertex_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<f32> {
    let mut accum = vec![Vec3::ZERO; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        let a = Vec3::from_array(positions[tri[0] as usize]);
        let b = Vec3::from_array(positions[tri[1] as usize]);
        let c = Vec3::from_array(positions[tri[2] as usize]);
        let n = (b - a).cross(c - a);
        if n.length_squared() > 0.0 {
            accum[tri[0] as usize] += n;
            accum[tri[1] as usize] += n;
            accum[tri[2] as usize] += n;
        }
    }
    let mut out = Vec::with_capacity(positions.len() * 3);
    for n in accum {
        let unit = n.normalize_or(Vec3::Y);
        out.extend_from_slice(&unit.to_array());
    }
    out
}

fn image_wrap(image: &Image) -> bool {
    match &image.sampler {
        ImageSampler::Default => true,
        ImageSampler::Descriptor(desc) => {
            matches!(
                desc.address_mode_u,
                ImageAddressMode::Repeat | ImageAddressMode::MirrorRepeat
            ) || matches!(
                desc.address_mode_v,
                ImageAddressMode::Repeat | ImageAddressMode::MirrorRepeat
            )
        }
    }
}

/// Converts a CPU-resident Bevy [`Image`] into tightly packed RGBA8 pixels `(w, h, rgba, srgb, wrap)`.
pub(crate) fn image_to_rgba8(image: &Image) -> Option<(u32, u32, Vec<u8>, bool, bool)> {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return None;
    }
    let data = image.data.as_ref()?;
    let format = image.texture_descriptor.format;
    let srgb = format.is_srgb();
    let wrap = image_wrap(image);

    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let rgba = match format {
        TextureFormat::Rgba8UnormSrgb | TextureFormat::Rgba8Unorm => {
            let byte_len = pixel_count.checked_mul(4)?;
            let slice = data.get(..byte_len)?;
            slice.to_vec()
        }
        TextureFormat::Bgra8UnormSrgb | TextureFormat::Bgra8Unorm => {
            let byte_len = pixel_count.checked_mul(4)?;
            let slice = data.get(..byte_len)?;
            let mut rgba = Vec::with_capacity(byte_len);
            for px in slice.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
            rgba
        }
        TextureFormat::R8Unorm => {
            let slice = data.get(..pixel_count)?;
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for &r in slice {
                rgba.extend_from_slice(&[r, r, r, 255]);
            }
            rgba
        }
        TextureFormat::Rg8Unorm => {
            let byte_len = pixel_count.checked_mul(2)?;
            let slice = data.get(..byte_len)?;
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for px in slice.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[px[0], px[1], 0, 255]);
            }
            rgba
        }
        _ => {
            let mut rgba = Vec::with_capacity(pixel_count.checked_mul(4)?);
            for y in 0..height {
                for x in 0..width {
                    let color = image.get_color_at(x, y).ok()?;
                    let channels = if srgb {
                        let c: Srgba = color.into();
                        [c.red, c.green, c.blue, c.alpha]
                    } else {
                        let c: LinearRgba = color.into();
                        [c.red, c.green, c.blue, c.alpha]
                    };
                    for ch in channels {
                        rgba.push((ch.clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                    }
                }
            }
            rgba
        }
    };
    Some((width, height, rgba, srgb, wrap))
}

/// Converts a CPU-resident Bevy [`Image`] into a `ThreeRT` [`world::Texture`].
pub(crate) fn image_to_texture(image: &Image) -> Option<world::Texture> {
    let width = image.width();
    let height = image.height();
    if width == 0 || height == 0 {
        return None;
    }
    let data = image.data.as_ref()?;
    let format = image.texture_descriptor.format;
    let srgb = format.is_srgb();
    let wrap = image_wrap(image);
    let pixel_count = (width as usize).checked_mul(height as usize)?;
    let source = match format {
        TextureFormat::Rgba32Float => {
            let byte_len = pixel_count.checked_mul(16)?;
            let slice = data.get(..byte_len)?;
            let mut rgba = Vec::with_capacity(pixel_count);
            for px in slice.as_chunks::<16>().0 {
                rgba.push([
                    f32::from_le_bytes([px[0], px[1], px[2], px[3]]),
                    f32::from_le_bytes([px[4], px[5], px[6], px[7]]),
                    f32::from_le_bytes([px[8], px[9], px[10], px[11]]),
                    f32::from_le_bytes([px[12], px[13], px[14], px[15]]),
                ]);
            }
            world::TextureSource::HdrPixels {
                width,
                height,
                flip_y: false,
                rgba: Arc::new(rgba),
            }
        }
        TextureFormat::Rgba16Float => {
            let mut rgba = Vec::with_capacity(pixel_count);
            for y in 0..height {
                for x in 0..width {
                    let lin: LinearRgba = image.get_color_at(x, y).ok()?.into();
                    rgba.push([lin.red, lin.green, lin.blue, lin.alpha]);
                }
            }
            world::TextureSource::HdrPixels {
                width,
                height,
                flip_y: false,
                rgba: Arc::new(rgba),
            }
        }
        _ => {
            let (_, _, rgba, _, _) = image_to_rgba8(image)?;
            world::TextureSource::Pixels {
                width,
                height,
                rgba: Arc::new(rgba),
            }
        }
    };

    Some(world::Texture {
        source,
        srgb,
        wrap,
        repeat: [1.0, 1.0],
        offset: [0.0, 0.0],
    })
}

/// Converts a CPU-resident Bevy [`Image`] into a streaming `ThreeRT` [`world::Texture`].
pub(crate) fn image_to_stream_texture(
    image: &Image,
    name: &str,
) -> Option<(world::Texture, u32, u32, Arc<Vec<u8>>)> {
    let (width, height, rgba, srgb, wrap) = image_to_rgba8(image)?;
    let rgba = Arc::new(rgba);
    let tex = world::Texture {
        source: world::TextureSource::Stream {
            name: String::from(name),
            width,
            height,
            rgba: Arc::clone(&rgba),
        },
        srgb,
        wrap,
        repeat: [1.0, 1.0],
        offset: [0.0, 0.0],
    };
    Some((tex, width, height, rgba))
}

/// Converts a Bevy [`StandardMaterial`] and optional [`ThreeRtMaterialFn`] into a `ThreeRT` [`desc::Material`].
pub(crate) fn material_to_desc(
    name: String,
    mat: &StandardMaterial,
    extra: Option<&ThreeRtMaterialFn>,
    has_vertex_colors: bool,
    mut resolve_tex: impl FnMut(&Handle<Image>) -> Option<u32>,
) -> desc::Material {
    let base: LinearRgba = mat.base_color.into();
    let emissive = mat.emissive.to_f32_array();
    let emissive_rgb = [
        emissive[0].max(0.0),
        emissive[1].max(0.0),
        emissive[2].max(0.0),
    ];
    let has_emissive = emissive_rgb[0] > 0.0
        || emissive_rgb[1] > 0.0
        || emissive_rgb[2] > 0.0
        || mat.emissive_texture.is_some();

    let (alpha_test, transparent) = match mat.alpha_mode {
        AlphaMode::Opaque => (None, false),
        AlphaMode::Mask(threshold) => (Some(threshold), false),
        AlphaMode::Blend
        | AlphaMode::Premultiplied
        | AlphaMode::AlphaToCoverage
        | AlphaMode::Add
        | AlphaMode::Multiply => (None, true),
    };
    let opacity = if matches!(mat.alpha_mode, AlphaMode::Opaque) {
        1.0
    } else {
        base.alpha.clamp(0.0, 1.0)
    };

    let map = mat.base_color_texture.as_ref().and_then(&mut resolve_tex);
    let normal_map = mat.normal_map_texture.as_ref().and_then(&mut resolve_tex);
    let mr_map = mat
        .metallic_roughness_texture
        .as_ref()
        .and_then(&mut resolve_tex);
    let ao_map = mat.occlusion_texture.as_ref().and_then(&mut resolve_tex);
    let emissive_map = mat.emissive_texture.as_ref().and_then(&mut resolve_tex);
    #[cfg(feature = "pbr_transmission_textures")]
    let transmission_map = mat
        .specular_transmission_texture
        .as_ref()
        .and_then(&mut resolve_tex);
    #[cfg(not(feature = "pbr_transmission_textures"))]
    let transmission_map = None;

    let shader = extra.and_then(|e| {
        if e.id.is_empty() {
            None
        } else {
            let textures = e
                .textures
                .iter()
                .take(8)
                .map(|opt| opt.as_ref().and_then(&mut resolve_tex))
                .collect();
            Some(desc::ShaderRef {
                id: e.id.clone(),
                params: e.params.clone(),
                textures,
            })
        }
    });

    let vertex = extra.and_then(|e| {
        e.vertex_fn.as_ref().and_then(|id| {
            if id.is_empty() {
                None
            } else {
                Some(desc::ShaderRef {
                    id: id.clone(),
                    params: e.vertex_params.clone(),
                    textures: Vec::new(),
                })
            }
        })
    });

    desc::Material {
        name,
        color: [base.red.max(0.0), base.green.max(0.0), base.blue.max(0.0)],
        opacity,
        metalness: mat.metallic.clamp(0.0, 1.0),
        roughness: mat.perceptual_roughness.clamp(0.0, 1.0),
        emissive: emissive_rgb,
        emissive_intensity: if has_emissive { 1.0 } else { 0.0 },
        map,
        normal_map,
        normal_scale: normal_map.map(|_| [mat.normal_map_scale, mat.normal_map_scale]),
        roughness_map: mr_map,
        metalness_map: mr_map,
        ao_map,
        emissive_map,
        // Bevy PBR defines f0 = 0.16 * reflectance^2 while ThreeRT evaluates
        // f0 = 0.04 * specular_intensity.
        specular_intensity: Some((4.0 * mat.reflectance * mat.reflectance).clamp(0.0, 4.0)),
        clearcoat: (mat.clearcoat > 0.0).then_some(mat.clearcoat),
        clearcoat_roughness: (mat.clearcoat > 0.0).then_some(mat.clearcoat_perceptual_roughness),
        transmission: (mat.specular_transmission > 0.0).then_some(mat.specular_transmission),
        transmission_map,
        ior: Some(mat.ior),
        double_sided: mat.double_sided,
        alpha_test,
        transparent,
        shader,
        vertex,
        unlit: mat.unlit,
        vertex_colors: has_vertex_colors,
        vertex_color_data: false,
        thin_walled: extra.is_some_and(|e| e.thin_walled),
        tone_mapped: extra.is_none_or(|e| e.tone_mapped),
    }
}

/// Default fallback material used when a [`ThreeRtMesh3d`](crate::components::ThreeRtMesh3d)
/// does not have a loaded `StandardMaterial` yet.
pub(crate) fn fallback_material() -> desc::Material {
    desc::Material {
        name: String::from("bevy_threert_default"),
        color: [0.8, 0.8, 0.8],
        opacity: 1.0,
        metalness: 0.0,
        roughness: 0.5,
        emissive: [0.0, 0.0, 0.0],
        emissive_intensity: 0.0,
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

/// Converts a [`ThreeRtVoxelPaletteEntry`] into a `ThreeRT` [`desc::Material`].
pub(crate) fn voxel_palette_entry_to_desc(entry: ThreeRtVoxelPaletteEntry) -> desc::Material {
    let color = color_to_linear_rgb(entry.color).map(|c| c.max(0.0));
    let emissive = entry
        .emissive
        .map(|c| if c.is_finite() { c.max(0.0) } else { 0.0 });
    let has_emissive = emissive[0] > 0.0 || emissive[1] > 0.0 || emissive[2] > 0.0;
    desc::Material {
        name: String::from("bevy_threert_voxel"),
        color,
        roughness: entry.roughness.clamp(0.0, 1.0),
        metalness: entry.metallic.clamp(0.0, 1.0),
        emissive,
        emissive_intensity: if has_emissive { 1.0 } else { 0.0 },
        ..fallback_material()
    }
}

/// Converts a greedy-meshed [`MeshPart`] into a `ThreeRT` [`world::Geometry`].
pub(crate) fn voxel_mesh_part_to_geometry(part: MeshPart) -> world::Geometry {
    let vertex_count = part.positions.len() / 3;
    world::Geometry {
        positions: part.positions,
        normals: part.normals,
        uvs: vec![0.0; vertex_count * 2],
        indices: part.indices,
        groups: Vec::new(),
        colors: part.colors,
    }
}

const MAX_OCCUPANCY_WORDS: usize = 1 << 24;

/// Builds a world-aligned bit-packed [`world::Occupancy`] grid from visible [`ThreeRtVoxels`]
/// entities so stateful [`ThreeRtGpuParticles`](crate::components::ThreeRtGpuParticles) can
/// collide against voxel geometry.
pub(crate) fn build_voxel_occupancy<'a>(
    voxels: impl Iterator<Item = (&'a ThreeRtVoxels, &'a GlobalTransform)> + Clone,
) -> Option<world::Occupancy> {
    let mut lo = Vec3::splat(f32::MAX);
    let mut hi = Vec3::splat(f32::MIN);
    let mut cell = f32::MAX;
    for (vox, gt) in voxels.clone() {
        let Some((blo, bhi)) = vox.grid.bounds() else {
            continue;
        };
        let size = vox.voxel_size.max(1e-4);
        let local_lo = vox.origin + Vec3::new(blo[0] as f32, blo[1] as f32, blo[2] as f32) * size;
        let local_hi = vox.origin + Vec3::new(bhi[0] as f32, bhi[1] as f32, bhi[2] as f32) * size;
        for c in 0..8 {
            let corner = Vec3::new(
                if (c & 1) == 0 { local_lo.x } else { local_hi.x },
                if (c & 2) == 0 { local_lo.y } else { local_hi.y },
                if (c & 4) == 0 { local_lo.z } else { local_hi.z },
            );
            let world_p = gt.transform_point(corner);
            lo = lo.min(world_p);
            hi = hi.max(world_p);
        }
        let mat = gt.to_matrix();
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

    for (vox, gt) in voxels {
        if vox.grid.bricks.is_empty() {
            continue;
        }
        let size = vox.voxel_size.max(1e-4);
        let to_cells = |p: Vec3| (gt.transform_point(vox.origin + p * size) - origin) / cell;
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

    Some(world::Occupancy {
        origin: origin.to_array(),
        cell,
        dims,
        words,
        dirty: Vec::new(),
    })
}

/// Computes contiguous half-open `[start, end)` word ranges that differ between two same-length
/// occupancy bit arrays.
pub(crate) fn diff_occupancy_words(old: &[u32], new: &[u32]) -> Vec<(usize, usize)> {
    debug_assert_eq!(old.len(), new.len());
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

/// Converts a Bevy [`DirectionalLight`] (lux) into a `ThreeRT` directional light.
pub(crate) fn directional_light_to_desc(light: &DirectionalLight) -> desc::Light {
    desc::Light::Directional {
        color: color_to_linear_rgb(light.color),
        cast_shadow: light.shadow_maps_enabled,
        intensity: light.illuminance.max(0.0),
        angular_diameter: 0.545,
        volumetric_scattering: 1.0,
        specular_scale: 1.0,
    }
}

/// Converts a Bevy [`PointLight`] (lumens) into a `ThreeRT` point light (candela).
pub(crate) fn point_light_to_desc(light: &PointLight) -> desc::Light {
    desc::Light::Point {
        color: color_to_linear_rgb(light.color),
        cast_shadow: light.shadow_maps_enabled,
        intensity: (light.intensity / (4.0 * PI)).max(0.0),
        radius: light.radius.max(0.0),
        range: light.range.max(0.0),
        volumetric_scattering: 1.0,
        specular_scale: 1.0,
    }
}

/// Converts a Bevy [`SpotLight`] (lumens, inner/outer angles) into a `ThreeRT` spot light (candela).
pub(crate) fn spot_light_to_desc(light: &SpotLight) -> desc::Light {
    let outer = light.outer_angle.clamp(0.0, PI);
    let inner = light.inner_angle.clamp(0.0, outer);
    let penumbra = if outer > 1e-5 {
        (1.0 - inner / outer).clamp(0.0, 1.0)
    } else {
        0.0
    };
    desc::Light::Spot {
        color: color_to_linear_rgb(light.color),
        cast_shadow: light.shadow_maps_enabled,
        intensity: (light.intensity / (4.0 * PI)).max(0.0),
        radius: light.radius.max(0.0),
        range: light.range.max(0.0),
        angle: outer,
        penumbra,
        volumetric_scattering: 1.0,
        specular_scale: 1.0,
    }
}

/// Converts a [`ThreeRtRectLight`] (nits) into a `ThreeRT` rectangular area light.
pub(crate) fn rect_light_to_desc(light: &ThreeRtRectLight) -> desc::Light {
    desc::Light::Rect {
        color: color_to_linear_rgb(light.color),
        cast_shadow: light.cast_shadow,
        intensity: light.intensity.max(0.0),
        width: light.width.max(0.0),
        height: light.height.max(0.0),
        range: light.range.max(0.0),
        barn_door_angle: light.barn_door_angle.clamp(0.0, 90.0),
        volumetric_scattering: light.volumetric_scattering.max(0.0),
        specular_scale: light.specular_scale.max(0.0),
        visible: light.visible,
    }
}

/// Converts a [`ThreeRtEnvironment`] resource into a `ThreeRT` [`desc::Environment`].
pub(crate) fn environment_to_desc(
    env: &ThreeRtEnvironment,
    sun_id: Option<u32>,
    mut resolve_tex: impl FnMut(&Handle<Image>) -> Option<u32>,
) -> desc::Environment {
    let sky = match &env.sky {
        ThreeRtSky::Atmosphere {
            ground_albedo,
            rayleigh_scale,
            mie_scale,
            mie_anisotropy,
            sky_light_intensity,
            dynamic,
            glow,
            horizon_glow,
            aerial,
            altitude,
        } => desc::Sky::Atmosphere {
            sun: sun_id,
            ground_albedo: *ground_albedo,
            rayleigh_scale: *rayleigh_scale,
            mie_scale: *mie_scale,
            mie_anisotropy: *mie_anisotropy,
            sky_light_intensity: *sky_light_intensity,
            dynamic: *dynamic,
            glow: *glow,
            horizon_glow: *horizon_glow,
            aerial: *aerial,
            altitude: *altitude,
        },
        ThreeRtSky::Color {
            color,
            intensity,
            sky_light_intensity,
        } => desc::Sky::Color {
            color: color_to_linear_rgb(*color),
            intensity: *intensity,
            sky_light_intensity: *sky_light_intensity,
        },
        ThreeRtSky::Hdri {
            texture,
            intensity,
            rotation,
            sky_light_intensity,
        } => match resolve_tex(texture) {
            Some(tex_id) => desc::Sky::Hdri {
                texture: tex_id,
                intensity: *intensity,
                rotation: *rotation,
                sky_light_intensity: *sky_light_intensity,
            },
            None => desc::Sky::Color {
                color: [0.0, 0.0, 0.0],
                intensity: 0.0,
                sky_light_intensity: 1.0,
            },
        },
        ThreeRtSky::Gradient {
            zenith,
            horizon,
            ground,
            intensity,
            horizon_exponent,
            glow,
            clouds,
            sky_light_intensity,
        } => desc::Sky::Gradient {
            zenith: color_to_linear_rgb(*zenith),
            horizon: color_to_linear_rgb(*horizon),
            ground: color_to_linear_rgb(*ground),
            intensity: *intensity,
            horizon_exponent: *horizon_exponent,
            glow: glow.map(sky_glow_to_desc),
            clouds: clouds
                .as_ref()
                .map(|c| sky_clouds_to_desc(c, &mut resolve_tex)),
            sky_light_intensity: *sky_light_intensity,
        },
    };

    desc::Environment {
        sky,
        fog: env.fog.map(fog_to_desc),
        background: env.background.map(color_to_linear_rgb),
        wetness: env.wetness.clamp(0.0, 1.0),
        rain: env.rain.clamp(0.0, 1.0),
        cloud_cover: env.cloud_cover.clamp(0.0, 1.0),
    }
}

fn sky_glow_to_desc(glow: ThreeRtSkyGlow) -> desc::SkyGlow {
    desc::SkyGlow {
        color: color_to_linear_rgb(glow.color),
        intensity: glow.intensity.max(0.0),
        height: glow.height.max(0.0),
        width: glow.width,
        power: glow.power,
    }
}

fn sky_clouds_to_desc(
    clouds: &ThreeRtSkyClouds,
    resolve_tex: &mut impl FnMut(&Handle<Image>) -> Option<u32>,
) -> desc::SkyClouds {
    desc::SkyClouds {
        coverage: clouds.coverage.clamp(0.0, 1.0),
        color: color_to_linear_rgb(clouds.color),
        scale: clouds.scale.max(1e-4),
        seed: clouds.seed,
        map: clouds.map.as_ref().and_then(resolve_tex),
        threshold: clouds.threshold,
        gain: clouds.gain,
        projection: clouds.projection,
        bias: clouds.bias,
        fade: clouds.fade,
    }
}

fn fog_to_desc(fog: ThreeRtFog) -> desc::Fog {
    desc::Fog {
        density: fog.density.max(0.0),
        height_falloff: fog.height_falloff.max(0.0),
        height: fog.height,
        color: color_to_linear_rgb(fog.color),
        intensity: fog.intensity,
        start_distance: fog.start_distance.max(0.0),
        max_opacity: fog.max_opacity,
        volumetric: fog.volumetric.map(volumetric_fog_to_desc),
    }
}

fn volumetric_fog_to_desc(vol: ThreeRtVolumetricFog) -> desc::Volumetric {
    desc::Volumetric {
        scattering: vol.scattering.clamp(0.0, 1.0),
        anisotropy: vol.anisotropy.clamp(-0.99, 0.99),
        extinction_scale: vol.extinction_scale.max(0.0),
        albedo: vol.albedo.map(color_to_linear_rgb),
        distance: vol.distance.max(0.0),
    }
}

/// Builds a sensible default [`desc::Environment`] when the user has not inserted [`ThreeRtEnvironment`].
pub(crate) fn default_environment(sun_id: Option<u32>) -> desc::Environment {
    if let Some(sun) = sun_id {
        desc::Environment {
            sky: desc::Sky::Atmosphere {
                sun: Some(sun),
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
            },
            fog: None,
            background: None,
            wetness: 0.0,
            rain: 0.0,
            cloud_cover: 0.0,
        }
    } else {
        desc::Environment {
            sky: desc::Sky::Gradient {
                zenith: [0.15, 0.30, 0.65],
                horizon: [0.65, 0.76, 0.88],
                ground: [0.12, 0.11, 0.10],
                intensity: 1.0,
                horizon_exponent: Some(0.6),
                glow: None,
                clouds: None,
                sky_light_intensity: 1.0,
            },
            fog: None,
            background: None,
            wetness: 0.0,
            rain: 0.0,
            cloud_cover: 0.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_asset::RenderAssetUsages;
    use bevy_math::Vec4;
    use bevy_mesh::VertexAttributeValues;
    use bevy_transform::components::Transform;
    use wgpu::Extent3d;

    fn make_image(width: u32, height: u32, format: TextureFormat, data: Vec<u8>) -> Image {
        Image::new(
            Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            wgpu::TextureDimension::D2,
            data,
            format,
            RenderAssetUsages::default(),
        )
    }

    fn pixel_bytes(tex: world::Texture) -> Vec<u8> {
        let world::TextureSource::Pixels { rgba, .. } = tex.source else {
            panic!("expected pixel texture source");
        };
        rgba.as_slice().to_vec()
    }

    #[test]
    fn mesh_to_geometry_flips_uv_v_and_computes_normals() {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_UV_0,
            vec![[0.0, 0.0], [1.0, 0.25], [0.5, 1.0]],
        );
        mesh.insert_indices(Indices::U16(vec![0, 1, 2]));

        let geo = mesh_to_geometry(&mesh).expect("valid triangle mesh");
        assert_eq!(geo.positions.len(), 9);
        assert_eq!(geo.normals.len(), 9);
        assert_eq!(geo.indices, vec![0, 1, 2]);
        // UV v is flipped (1 - v) for ThreeRT.
        assert_eq!(geo.uvs, vec![0.0, 1.0, 1.0, 0.75, 0.5, 0.0]);
        // Cross product (1,0,0) x (0,0,-1) = (0, 1, 0).
        assert!((geo.normals[1] - 1.0).abs() < 1e-5);
        assert!(geo.colors.is_empty());
    }

    #[test]
    fn mesh_to_geometry_supports_triangle_strip_and_vertex_colors() {
        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleStrip,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![
                [0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0],
                [0.0, 1.0, 0.0],
                [1.0, 1.0, 0.0],
            ],
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_COLOR,
            VertexAttributeValues::Float32x4(vec![[1.0, 0.0, 0.0, 1.0]; 4]),
        );
        let geo = mesh_to_geometry(&mesh).expect("valid strip mesh");
        assert_eq!(geo.indices, vec![0, 1, 2, 1, 3, 2]);
        assert_eq!(geo.colors.len(), 12);
        assert_eq!(&geo.colors[0..3], &[1.0, 0.0, 0.0]);
    }

    #[test]
    fn image_to_texture_converts_srgb_bgra_and_hdr() {
        let srgb_img = make_image(
            2,
            1,
            TextureFormat::Rgba8UnormSrgb,
            vec![255, 0, 0, 255, 0, 255, 0, 255],
        );
        let tex = image_to_texture(&srgb_img).expect("rgba8 srgb image");
        assert!(tex.srgb);
        assert!(tex.wrap);
        assert!(matches!(
            tex.source,
            world::TextureSource::Pixels {
                width: 2,
                height: 1,
                ..
            }
        ));

        let bgra_img = make_image(1, 1, TextureFormat::Bgra8Unorm, vec![10, 20, 30, 255]);
        let bgra_tex = image_to_texture(&bgra_img).expect("bgra8 image");
        assert!(!bgra_tex.srgb);
        assert_eq!(pixel_bytes(bgra_tex), [30, 20, 10, 255]);

        let hdr_px: [f32; 4] = [2.5, 1.0, 0.5, 1.0];
        let hdr_bytes: Vec<u8> = hdr_px.iter().flat_map(|v| v.to_le_bytes()).collect();
        let hdr_img = make_image(1, 1, TextureFormat::Rgba32Float, hdr_bytes);
        let hdr_tex = image_to_texture(&hdr_img).expect("hdr image");
        let world::TextureSource::HdrPixels { rgba, flip_y, .. } = hdr_tex.source else {
            panic!("expected hdr pixel source");
        };
        assert!(!flip_y);
        assert_eq!(rgba.as_slice(), &[hdr_px]);
    }

    #[test]
    fn image_to_texture_preserves_linear_r8_rg8_and_16bit() {
        let r8 = make_image(1, 1, TextureFormat::R8Unorm, vec![128]);
        let r8_tex = image_to_texture(&r8).expect("r8 image");
        assert!(!r8_tex.srgb);
        assert_eq!(pixel_bytes(r8_tex), [128, 128, 128, 255]);

        let rg8 = make_image(1, 1, TextureFormat::Rg8Unorm, vec![64, 192]);
        let rg8_tex = image_to_texture(&rg8).expect("rg8 image");
        assert!(!rg8_tex.srgb);
        assert_eq!(pixel_bytes(rg8_tex), [64, 192, 0, 255]);

        let rgba16_bytes: Vec<u8> = [0u16, 32768u16, 65535u16, 65535u16]
            .into_iter()
            .flat_map(u16::to_le_bytes)
            .collect();
        let rgba16 = make_image(1, 1, TextureFormat::Rgba16Unorm, rgba16_bytes);
        let rgba16_tex = image_to_texture(&rgba16).expect("rgba16 image");
        assert!(!rgba16_tex.srgb);
        assert_eq!(pixel_bytes(rgba16_tex), [0, 128, 255, 255]);
    }

    #[test]
    fn material_to_desc_maps_reflectance_and_alpha_mode() {
        let opaque = StandardMaterial {
            base_color: Color::linear_rgba(0.5, 0.4, 0.3, 0.2),
            reflectance: 0.25,
            alpha_mode: AlphaMode::Opaque,
            ..StandardMaterial::default()
        };
        let desc_opaque = material_to_desc(String::from("opaque"), &opaque, None, false, |_| None);
        assert_eq!(desc_opaque.opacity, 1.0);
        assert!(!desc_opaque.transparent);
        assert!((desc_opaque.specular_intensity.unwrap() - 0.25).abs() < 1e-5);

        let default_mat = StandardMaterial::default();
        let desc_default =
            material_to_desc(String::from("default"), &default_mat, None, false, |_| None);
        assert!((desc_default.specular_intensity.unwrap() - 1.0).abs() < 1e-5);

        let blended = StandardMaterial {
            base_color: Color::linear_rgba(0.5, 0.4, 0.3, 0.2),
            reflectance: 1.0,
            alpha_mode: AlphaMode::Blend,
            ..StandardMaterial::default()
        };
        let desc_blend = material_to_desc(String::from("blend"), &blended, None, false, |_| None);
        assert!((desc_blend.opacity - 0.2).abs() < 1e-5);
        assert!(desc_blend.transparent);
        assert!((desc_blend.specular_intensity.unwrap() - 4.0).abs() < 1e-5);
    }

    #[test]
    fn light_to_desc_preserves_physical_units() {
        let dir = DirectionalLight {
            illuminance: 32_000.0,
            shadow_maps_enabled: true,
            ..DirectionalLight::default()
        };
        let desc::Light::Directional {
            intensity,
            cast_shadow,
            ..
        } = directional_light_to_desc(&dir)
        else {
            panic!("expected directional light");
        };
        assert_eq!(intensity, 32_000.0);
        assert!(cast_shadow);

        let point = PointLight {
            intensity: 4.0 * PI * 100.0,
            radius: 0.25,
            range: 15.0,
            shadow_maps_enabled: true,
            ..PointLight::default()
        };
        let desc::Light::Point {
            intensity,
            radius,
            range,
            ..
        } = point_light_to_desc(&point)
        else {
            panic!("expected point light");
        };
        assert!((intensity - 100.0).abs() < 1e-4);
        assert_eq!(radius, 0.25);
        assert_eq!(range, 15.0);

        let spot = SpotLight {
            intensity: 4.0 * PI * 50.0,
            inner_angle: 0.2,
            outer_angle: 0.8,
            ..SpotLight::default()
        };
        let desc::Light::Spot {
            intensity,
            angle,
            penumbra,
            ..
        } = spot_light_to_desc(&spot)
        else {
            panic!("expected spot light");
        };
        assert!((intensity - 50.0).abs() < 1e-4);
        assert!((angle - 0.8).abs() < 1e-5);
        assert!((penumbra - 0.75).abs() < 1e-5);
    }

    #[test]
    fn camera_from_view_extracts_basis_and_fov() {
        let gt = GlobalTransform::from(
            Transform::from_xyz(1.0, 2.0, 3.0).looking_at(Vec3::new(1.0, 2.0, 0.0), Vec3::Y),
        );
        let fov_y = 60.0_f32.to_radians();
        let f = 1.0 / ops::tan(fov_y * 0.5);
        let aspect = 16.0 / 9.0;
        let proj = Mat4::from_cols(
            Vec4::new(f / aspect, 0.0, 0.0, 0.0),
            Vec4::new(0.0, f, 0.0, 0.0),
            Vec4::new(0.0, 0.0, 0.0, -1.0),
            Vec4::new(0.0, 0.0, 0.1, 0.0),
        );
        let cam = camera_from_view(&gt, proj);
        assert_eq!(cam.pos.to_array(), [1.0, 2.0, 3.0]);
        assert!((cam.fwd.z + 1.0).abs() < 1e-5);
        assert!((cam.tan_half_fov - ops::tan(fov_y * 0.5)).abs() < 1e-5);
    }

    #[test]
    fn reconstruction_maps_every_variant() {
        assert_eq!(
            reconstruction_to_threert(ThreeRtReconstruction::Auto),
            RtReconstruction::Auto
        );
        assert_eq!(
            reconstruction_to_threert(ThreeRtReconstruction::Builtin),
            RtReconstruction::from(RtMethod::Builtin)
        );
        assert_eq!(
            reconstruction_to_threert(ThreeRtReconstruction::Dlss),
            RtReconstruction::from(RtMethod::Dlss)
        );
        assert_eq!(
            reconstruction_to_threert(ThreeRtReconstruction::DlssRr),
            RtReconstruction::from(RtMethod::DlssRr)
        );
        assert_eq!(
            reconstruction_to_threert(ThreeRtReconstruction::MetalFxDenoised),
            RtReconstruction::from(RtMethod::MetalFxDenoised)
        );
        assert_eq!(
            reconstruction_to_threert(ThreeRtReconstruction::Fsr),
            RtReconstruction::from(RtMethod::Fsr)
        );
        assert_eq!(
            reconstruction_to_threert(ThreeRtReconstruction::Off),
            RtReconstruction::from(RtMethod::Off)
        );
    }

    #[test]
    fn voxel_palette_and_mesh_part_convert_cleanly() {
        let entry = ThreeRtVoxelPaletteEntry {
            color: Color::linear_rgb(0.2, 0.5, 0.8),
            roughness: 0.35,
            metallic: 0.9,
            emissive: [4.0, 1.0, 0.0],
        };
        let mat = voxel_palette_entry_to_desc(entry);
        assert_eq!(mat.color, [0.2, 0.5, 0.8]);
        assert_eq!(mat.roughness, 0.35);
        assert_eq!(mat.metalness, 0.9);
        assert_eq!(mat.emissive, [4.0, 1.0, 0.0]);
        assert_eq!(mat.emissive_intensity, 1.0);

        let mut grid = crate::components::VoxelGrid::default();
        grid.set(0, 0, 0, 1);
        let meshed =
            threert_render::voxel_core::greedy_mesh(&grid, [0.0; 3], 0.5, &mut |_, _, _| false);
        assert_eq!(meshed.parts.len(), 1);
        let geo = voxel_mesh_part_to_geometry(meshed.parts.into_iter().next().unwrap());
        assert_eq!(geo.positions.len(), 24 * 3);
        assert_eq!(geo.normals.len(), 24 * 3);
        assert_eq!(geo.uvs.len(), 24 * 2);
        assert_eq!(geo.indices.len(), 36);
    }

    #[test]
    fn post_process_to_overrides_merges_into_preset() {
        use crate::components::{
            ThreeRtBloom, ThreeRtColorGrading, ThreeRtLensDirt, ThreeRtLensFlare,
            ThreeRtLocalExposure, ThreeRtMotionBlur, ThreeRtPostProcess, ThreeRtPostShader,
            ThreeRtToneOperator,
        };

        assert!(post_process_to_overrides(&ThreeRtPostProcess::default()).is_none());
        assert!(post_process_to_overrides(&ThreeRtPostProcess {
            color_grading: Some(ThreeRtColorGrading::default()),
            bloom: Some(ThreeRtBloom::default()),
            local_exposure: Some(ThreeRtLocalExposure::default()),
            motion_blur: Some(ThreeRtMotionBlur::default()),
            lens_flare: Some(ThreeRtLensFlare::default()),
            lens_dirt: Some(ThreeRtLensDirt::default()),
            ..ThreeRtPostProcess::default()
        })
        .is_none());

        let presets_dir = threert_render::default_presets_dir();

        let post = ThreeRtPostProcess {
            tonemapper: Some(ThreeRtToneOperator::AcesFilmic),
            color_grading: Some(ThreeRtColorGrading {
                expand_gamut: Some(0.25),
                blue_correction: Some(0.4),
                white_temp: Some(5800.0),
                white_tint: Some(-0.15),
                saturation: Some([1.1, 1.0, 0.9]),
                contrast: Some([1.05, 1.05, 1.05]),
                shadows_gain: Some([0.95, 1.0, 1.05]),
                highlights_gain: Some([1.1, 1.02, 0.96]),
            }),
            bloom: Some(ThreeRtBloom {
                intensity: Some(0.42),
                threshold: Some(0.8),
                size_scale: Some(1.25),
                sizes: Some(vec![0.5, 2.0, 6.0]),
                tints: Some(vec![0.4, 0.35, 0.25]),
            }),
            vignette: Some(0.55),
            film_grain: Some(0.12),
            chromatic_aberration: Some(1.5),
            local_exposure: Some(ThreeRtLocalExposure {
                highlight_contrast: Some(0.7),
                shadow_contrast: Some(0.8),
                detail_strength: Some(1.3),
                blurred_luminance_blend: Some(0.45),
                blurred_luminance_kernel: Some(40.0),
            }),
            motion_blur: Some(ThreeRtMotionBlur {
                amount: Some(0.35),
                max: Some(3.5),
                target_fps: Some(60.0),
            }),
            lens_flare: Some(ThreeRtLensFlare {
                intensity: Some(0.3),
                threshold: Some(0.4),
                ghost_dispersal: Some(0.28),
                halo_radius: Some(0.36),
                chroma_shift: Some(0.01),
            }),
            lens_dirt: Some(ThreeRtLensDirt {
                intensity: Some(0.22),
                tint: Some([1.0, 0.9, 0.8]),
                scale: Some(1.5),
            }),
            shaders: Some(vec![
                ThreeRtPostShader::new("tint").with_params(vec![0.2, 0.4])
            ]),
        };
        let overrides = post_process_to_overrides(&post).expect("overrides");
        let mut world = world::World::default();
        world.settings.overrides = Some(overrides);
        let preset = threert_render::scene::preset_of(&world, &presets_dir, None)
            .expect("resolve merged preset");

        assert_eq!(
            preset.post.tonemapper.operator,
            desc::ToneOperator::AcesFilmic
        );
        assert_eq!(preset.post.color_grading.expand_gamut, 0.25);
        assert_eq!(preset.post.color_grading.blue_correction, 0.4);
        assert_eq!(preset.post.color_grading.white_temp, 5800.0);
        assert_eq!(preset.post.color_grading.white_tint, -0.15);
        assert_eq!(
            preset.post.color_grading.saturation,
            desc::Rgb([1.1, 1.0, 0.9])
        );
        assert_eq!(
            preset.post.color_grading.contrast,
            desc::Rgb([1.05, 1.05, 1.05])
        );
        assert_eq!(
            preset.post.color_grading.shadows_gain,
            desc::Rgb([0.95, 1.0, 1.05])
        );
        assert_eq!(
            preset.post.color_grading.highlights_gain,
            desc::Rgb([1.1, 1.02, 0.96])
        );
        assert_eq!(preset.post.bloom.intensity, 0.42);
        assert_eq!(preset.post.bloom.threshold, 0.8);
        assert_eq!(preset.post.bloom.size_scale, 1.25);
        assert_eq!(preset.post.bloom.sizes, vec![0.5, 2.0, 6.0]);
        assert_eq!(preset.post.bloom.tints, vec![0.4, 0.35, 0.25]);
        assert_eq!(preset.post.vignette, 0.55);
        assert_eq!(preset.post.film_grain, 0.12);
        assert_eq!(preset.post.chromatic_aberration, 1.5);
        assert_eq!(preset.post.local_exposure.highlight_contrast, 0.7);
        assert_eq!(preset.post.local_exposure.shadow_contrast, 0.8);
        assert_eq!(preset.post.local_exposure.detail_strength, 1.3);
        assert_eq!(preset.post.local_exposure.blurred_luminance_blend, 0.45);
        assert_eq!(preset.post.local_exposure.blurred_luminance_kernel, 40.0);
        assert_eq!(preset.post.motion_blur.amount, 0.35);
        assert_eq!(preset.post.motion_blur.max, 3.5);
        assert_eq!(preset.post.motion_blur.target_fps, 60.0);
        assert_eq!(preset.post.lens_flare.intensity, 0.3);
        assert_eq!(preset.post.lens_flare.threshold, 0.4);
        assert_eq!(preset.post.lens_flare.ghost_dispersal, 0.28);
        assert_eq!(preset.post.lens_flare.halo_radius, 0.36);
        assert_eq!(preset.post.lens_flare.chroma_shift, 0.01);
        assert_eq!(preset.post.lens_dirt.intensity, 0.22);
        assert_eq!(preset.post.lens_dirt.tint, desc::Rgb([1.0, 0.9, 0.8]));
        assert_eq!(preset.post.lens_dirt.scale, 1.5);
        assert_eq!(
            preset.post.shaders,
            vec![desc::PostShaderRef {
                id: String::from("tint"),
                params: vec![0.2, 0.4],
            }]
        );

        for (op, expected) in [
            (ThreeRtToneOperator::UeFilmic, desc::ToneOperator::UeFilmic),
            (ThreeRtToneOperator::Linear, desc::ToneOperator::Linear),
            (ThreeRtToneOperator::Reinhard, desc::ToneOperator::Reinhard),
            (ThreeRtToneOperator::Cineon, desc::ToneOperator::Cineon),
            (
                ThreeRtToneOperator::AcesFilmic,
                desc::ToneOperator::AcesFilmic,
            ),
            (ThreeRtToneOperator::Agx, desc::ToneOperator::Agx),
            (ThreeRtToneOperator::Neutral, desc::ToneOperator::Neutral),
        ] {
            let mut w = world::World::default();
            w.settings.overrides = post_process_to_overrides(&ThreeRtPostProcess {
                tonemapper: Some(op),
                ..ThreeRtPostProcess::default()
            });
            let p = threert_render::scene::preset_of(&w, &presets_dir, None).unwrap();
            assert_eq!(p.post.tonemapper.operator, expected);
        }
    }

    #[test]
    fn deform_mesh_to_geometry_applies_morph_and_skinning() {
        use bevy_mesh::morph::MorphAttributes;

        let mut mesh = Mesh::new(
            PrimitiveTopology::TriangleList,
            RenderAssetUsages::default(),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_POSITION,
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_NORMAL,
            vec![[0.0, 0.0, 1.0], [1.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        );
        mesh.insert_indices(Indices::U32(vec![0, 1, 2]));
        // Two morph targets in target-major order (2 targets * 3 vertices).
        mesh = mesh.with_morph_targets(vec![
            MorphAttributes::new(Vec3::new(0.0, 1.0, 0.0), Vec3::ZERO, Vec3::ZERO),
            MorphAttributes::new(Vec3::new(0.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO),
            MorphAttributes::new(Vec3::new(0.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO),
            MorphAttributes::new(Vec3::new(2.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO),
            MorphAttributes::new(Vec3::new(0.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO),
            MorphAttributes::new(Vec3::new(0.0, 0.0, 0.0), Vec3::ZERO, Vec3::ZERO),
        ]);
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_INDEX,
            VertexAttributeValues::Uint16x4(vec![[0, 0, 0, 0], [1, 0, 0, 0], [0, 1, 0, 0]]),
        );
        mesh.insert_attribute(
            Mesh::ATTRIBUTE_JOINT_WEIGHT,
            vec![
                [1.0, 0.0, 0.0, 0.0],
                [1.0, 0.0, 0.0, 0.0],
                [0.5, 0.5, 0.0, 0.0],
            ],
        );

        let joint0 = Mat4::from_translation(Vec3::new(0.0, 10.0, 0.0));
        // Non-uniform scale on joint 1 tests inverse-transpose normal transform.
        let joint1 = Mat4::from_scale(Vec3::new(2.0, 1.0, 1.0));
        let geo = deform_mesh_to_geometry(&mesh, Some(&[0.5, 0.25]), Some(&[joint0, joint1]))
            .expect("deformed geometry");

        // Vertex 0: (0,0,0) + 0.5*(0,1,0) + 0.25*(2,0,0) = (0.5, 0.5, 0.0), then + (0, 10, 0).
        assert!((geo.positions[0] - 0.5).abs() < 1e-5);
        assert!((geo.positions[1] - 10.5).abs() < 1e-5);
        assert!((geo.positions[2] - 0.0).abs() < 1e-5);
        // Vertex 1: (1,0,0) * scale(2,1,1) = (2, 0, 0).
        assert!((geo.positions[3] - 2.0).abs() < 1e-5);
        assert!((geo.positions[4] - 0.0).abs() < 1e-5);
        // Vertex 1 normal: (1,1,0).normalize() under inverse-transpose(diag(2,1,1)) = diag(0.5,1,1).
        let expected_n1 = Vec3::new(0.5, 1.0, 0.0).normalize();
        assert!((geo.normals[3] - expected_n1.x).abs() < 1e-5);
        assert!((geo.normals[4] - expected_n1.y).abs() < 1e-5);
        assert!((geo.normals[5] - expected_n1.z).abs() < 1e-5);
        // Vertex 2: 0.5 * (joint0*(0,1,0)) + 0.5 * (joint1*(0,1,0)) = 0.5*(0,11,0) + 0.5*(0,1,0) = (0,6,0).
        assert!((geo.positions[6] - 0.0).abs() < 1e-5);
        assert!((geo.positions[7] - 6.0).abs() < 1e-5);

        // Zero joint weights fall back to identity instead of collapsing the vertex to the origin.
        mesh.insert_attribute(Mesh::ATTRIBUTE_JOINT_WEIGHT, vec![[0.0, 0.0, 0.0, 0.0]; 3]);
        let geo_id = deform_mesh_to_geometry(&mesh, Some(&[0.5, 0.25]), Some(&[joint0, joint1]))
            .expect("deformed geometry zero-weight fallback");
        assert!((geo_id.positions[0] - 0.5).abs() < 1e-5);
        assert!((geo_id.positions[1] - 0.5).abs() < 1e-5);
        assert!((geo_id.positions[3] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn voxel_occupancy_and_diff_words_track_bits_and_ranges() {
        use crate::components::ThreeRtVoxels;

        let empty_vox = ThreeRtVoxels::new(0.5);
        let id = GlobalTransform::IDENTITY;
        assert!(build_voxel_occupancy(core::iter::once((&empty_vox, &id))).is_none());

        let mut vox = ThreeRtVoxels::new(1.0);
        vox.set(0, 0, 0, 1);
        vox.set(2, 1, 1, 1);
        let occ = build_voxel_occupancy(core::iter::once((&vox, &id))).expect("occupancy");
        assert_eq!(occ.cell, 1.0);
        // Origin is padded by 1 cell below min corner (0,0,0), so voxel (x,y,z) maps to cell (x+1,y+1,z+1).
        assert_eq!(occ.origin, [-1.0, -1.0, -1.0]);
        let row_words = (occ.dims[0] as usize).div_ceil(32);
        let bit_at = |x: usize, y: usize, z: usize| -> bool {
            let w = (y * occ.dims[2] as usize + z) * row_words + x / 32;
            (occ.words[w] & (1u32 << (x % 32))) != 0
        };
        assert!(bit_at(1, 1, 1));
        assert!(bit_at(3, 2, 2));
        assert!(!bit_at(2, 1, 1));

        let old = [0u32, 1, 2, 3, 4, 5, 6];
        let new = [0u32, 9, 8, 3, 4, 7, 11];
        assert_eq!(diff_occupancy_words(&old, &new), vec![(1, 3), (5, 7)]);
        assert!(diff_occupancy_words(&old, &old).is_empty());
    }

    #[test]
    fn environment_to_desc_maps_atmosphere_horizon_glow_and_gradient_sky() {
        use crate::components::{ThreeRtEnvironment, ThreeRtSky, ThreeRtSkyClouds, ThreeRtSkyGlow};

        let atmo_env = ThreeRtEnvironment {
            sky: ThreeRtSky::Atmosphere {
                ground_albedo: [0.22, 0.20, 0.18],
                rayleigh_scale: 1.0,
                mie_scale: 1.0,
                mie_anisotropy: 0.76,
                sky_light_intensity: 1.0,
                dynamic: true,
                glow: None,
                horizon_glow: Some([0.8, 0.4, 0.1, 0.15]),
                aerial: 0.0,
                altitude: None,
            },
            ..ThreeRtEnvironment::default()
        };
        let desc::Sky::Atmosphere { horizon_glow, .. } =
            environment_to_desc(&atmo_env, Some(7), |_| None).sky
        else {
            panic!("expected atmosphere sky");
        };
        assert_eq!(horizon_glow, Some([0.8, 0.4, 0.1, 0.15]));

        let cloud_handle = Handle::<Image>::default();
        let grad_env = ThreeRtEnvironment {
            sky: ThreeRtSky::Gradient {
                zenith: Color::linear_rgb(0.05, 0.08, 0.2),
                horizon: Color::linear_rgb(0.3, 0.25, 0.2),
                ground: Color::linear_rgb(0.02, 0.02, 0.03),
                intensity: 2.5,
                horizon_exponent: Some(0.8),
                glow: Some(ThreeRtSkyGlow {
                    color: Color::linear_rgb(1.0, 0.5, 0.2),
                    intensity: 0.6,
                    height: 0.12,
                    width: Some(2.0),
                    power: Some(3.0),
                }),
                clouds: Some(ThreeRtSkyClouds {
                    coverage: 0.7,
                    color: Color::linear_rgb(0.4, 0.45, 0.5),
                    scale: 1.8,
                    seed: 4.0,
                    map: Some(cloud_handle),
                    threshold: Some([0.2, 0.8]),
                    gain: Some(1.4),
                    projection: Some(0.9),
                    bias: Some(0.1),
                    fade: Some(0.05),
                }),
                sky_light_intensity: 0.75,
            },
            ..ThreeRtEnvironment::default()
        };
        let desc::Sky::Gradient {
            glow,
            clouds,
            intensity,
            sky_light_intensity,
            ..
        } = environment_to_desc(&grad_env, None, |_| Some(42)).sky
        else {
            panic!("expected gradient sky");
        };
        assert_eq!(intensity, 2.5);
        assert_eq!(sky_light_intensity, 0.75);
        let glow = glow.expect("glow");
        assert_eq!(glow.color, [1.0, 0.5, 0.2]);
        assert_eq!(glow.intensity, 0.6);
        assert_eq!(glow.height, 0.12);
        assert_eq!(glow.width, Some(2.0));
        assert_eq!(glow.power, Some(3.0));
        let clouds = clouds.expect("clouds");
        assert_eq!(clouds.coverage, 0.7);
        assert_eq!(clouds.color, [0.4, 0.45, 0.5]);
        assert_eq!(clouds.scale, 1.8);
        assert_eq!(clouds.seed, 4.0);
        assert_eq!(clouds.map, Some(42));
        assert_eq!(clouds.threshold, Some([0.2, 0.8]));
        assert_eq!(clouds.gain, Some(1.4));
        assert_eq!(clouds.projection, Some(0.9));
        assert_eq!(clouds.bias, Some(0.1));
        assert_eq!(clouds.fade, Some(0.05));
    }

    #[test]
    fn image_to_stream_texture_builds_stream_source() {
        let img = make_image(
            2,
            1,
            TextureFormat::Rgba8UnormSrgb,
            vec![10, 20, 30, 255, 40, 50, 60, 128],
        );
        let (tex, w, h, rgba) = image_to_stream_texture(&img, "feed").expect("stream texture");
        assert_eq!((w, h), (2, 1));
        assert!(tex.srgb);
        assert_eq!(rgba.as_slice(), &[10, 20, 30, 255, 40, 50, 60, 128]);
        let world::TextureSource::Stream {
            name,
            width,
            height,
            rgba: src_rgba,
        } = tex.source
        else {
            panic!("expected TextureSource::Stream");
        };
        assert_eq!(name, "feed");
        assert_eq!((width, height), (2, 1));
        assert_eq!(src_rgba.as_slice(), rgba.as_slice());
    }
}
