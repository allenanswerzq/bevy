//! Built-in comparison scenes ported from official `ThreeRT` scenes and extended
//! to cover every `bevy_threert` conversion path.

use std::f32::consts::FRAC_PI_2;

use bevy_math::{ops, Mat4, Quat, Vec2, Vec3};

use crate::scene::{
    Alpha, Bloom, Camera, ColorGrading, DensityGrid, Dof, Edit, Fog, GpuParticleSystem, GridSource,
    InstancedMesh, LensFlare, Light, Material, MaterialFn, Object, OutputMode, ParticleCollide,
    ParticleProgram, ParticleSpawn, ParticleSystem, PickCheck, PixelFormat, PostProcess,
    PostShader, Preset, ProceduralMesh, Rgb, Scene, ShaderFn, Shape, SkinnedMorphObject, Sky,
    SkyClouds, SkyGlow, Sway, Texture, Thresholds, ToneOperator, Volume, VolumeShape,
    VolumetricFog, VoxelEdit, VoxelMaterial, VoxelObject,
};

/// Returns all built-in comparison scenes in execution order.
pub fn all() -> Vec<Scene> {
    vec![
        cornell_box(false),
        material_grid(),
        pbr_and_textures(),
        cornell_box(true),
        live_edits(),
        volumes_and_fog(),
        procedural_voxels_dof(),
        particles(),
        dynamic_geometry(),
        linear_hdr(),
        multi_camera(),
        instanced_sway(),
        post_and_sky(),
        skinned_morph(),
        gpu_particles(),
    ]
}

/// Port of `ThreeRT/scenes/cornell-box.ts`.
///
/// Covers diffuse GI color bleeding, `ThreeRtRectLight` soft area shadows and visible emitter
/// orientation, manual EV100 exposure, camera FOV/basis, and `blit.wgsl` sRGB handling
/// (both non-HDR `Rgba8UnormSrgb` and `Hdr` `Rgba16Float` camera targets).
fn cornell_box(hdr: bool) -> Scene {
    let name = if hdr { "hdr_camera" } else { "cornell_box" };
    let description = if hdr {
        "Cornell Box rendered via Bevy Hdr (Rgba16Float) ViewTarget and upscaling blit"
    } else {
        "Official ThreeRT Cornell Box: GI color bleeding, rect area light, manual exposure"
    };
    let mut scene = Scene::new(
        name,
        description,
        Sky::Color {
            color: Rgb::Linear([0.0, 0.0, 0.0]),
            intensity: 0.0,
        },
        Camera {
            position: Vec3::new(0.0, 1.0, 3.9),
            target: Vec3::new(0.0, 1.0, 0.0),
            fov_deg: 39.0,
            near: 0.05,
            far: 100.0,
            ev100: 8.0,
            hdr,
            ..Camera::default()
        },
    );

    let t = 0.2_f32;
    let slab = scene.add_shape(Shape::Box {
        width: 2.0 + 2.0 * t,
        height: t,
        depth: 2.0 + t,
    });
    let back_wall = scene.add_shape(Shape::Box {
        width: 2.0 + 2.0 * t,
        height: 2.0,
        depth: t,
    });
    let side_wall = scene.add_shape(Shape::Box {
        width: t,
        height: 2.0,
        depth: 2.0,
    });
    let tall_box = scene.add_shape(Shape::Box {
        width: 0.6,
        height: 1.2,
        depth: 0.6,
    });
    let short_box = scene.add_shape(Shape::Box {
        width: 0.6,
        height: 0.6,
        depth: 0.6,
    });

    let white = scene.add_material(Material {
        name: "white",
        color: Rgb::Linear([0.73, 0.73, 0.73]),
        roughness: 0.9,
        ..Default::default()
    });
    let red = scene.add_material(Material {
        name: "red",
        color: Rgb::Linear([0.63, 0.065, 0.05]),
        roughness: 0.9,
        ..Default::default()
    });
    let green = scene.add_material(Material {
        name: "green",
        color: Rgb::Linear([0.14, 0.45, 0.091]),
        roughness: 0.9,
        ..Default::default()
    });

    scene.add_object(Object::new(
        "floor",
        slab,
        white,
        Vec3::new(0.0, -t * 0.5, -t * 0.5),
    ));
    scene.add_object(Object::new(
        "ceiling",
        slab,
        white,
        Vec3::new(0.0, 2.0 + t * 0.5, -t * 0.5),
    ));
    scene.add_object(Object::new(
        "back",
        back_wall,
        white,
        Vec3::new(0.0, 1.0, -1.0 - t * 0.5),
    ));
    scene.add_object(Object::new(
        "left",
        side_wall,
        red,
        Vec3::new(-1.0 - t * 0.5, 1.0, 0.0),
    ));
    scene.add_object(Object::new(
        "right",
        side_wall,
        green,
        Vec3::new(1.0 + t * 0.5, 1.0, 0.0),
    ));
    scene.add_object(
        Object::new("tall_box", tall_box, white, Vec3::new(-0.33, 0.6, -0.28))
            .with_rotation(Quat::from_rotation_y(0.28)),
    );
    scene.add_object(
        Object::new("short_box", short_box, white, Vec3::new(0.35, 0.3, 0.32))
            .with_rotation(Quat::from_rotation_y(-0.3)),
    );

    // In cornell-box.ts: position (0, 1.995, 0), lookAt(0, 0, 0) with ThreeRT's +Y fallback
    // places local +X (width 0.5) along world +X, local +Y (height 0.4) along world -Z, and
    // local -Z (emission direction) straight down along world -Y == rotation_x(-PI/2).
    scene.add_light(Light::Rect {
        name: "ceiling_light",
        color: Rgb::Linear([1.0, 0.85, 0.65]),
        nits: 18_000.0,
        width: 0.5,
        height: 0.4,
        position: Vec3::new(0.0, 1.995, 0.0),
        rotation: Quat::from_rotation_x(-FRAC_PI_2),
        cast_shadow: true,
        visible: true,
    });

    scene
}

/// Port of `ThreeRT/scenes/material-grid.ts`.
///
/// Covers 3x6 PBR roughness/metalness sweep, `DirectionalLight` (80,000 lux) + `ThreeRtSun` +
/// `ThreeRtSky::Atmosphere` sky baking, soft sun shadows, and sRGB/linear material colors.
fn material_grid() -> Scene {
    let mut scene = Scene::new(
        "material_grid",
        "Official ThreeRT Material Grid: 3x6 PBR sweep, directional sun, physical atmosphere",
        Sky::Atmosphere {
            ground_albedo: [0.401978, 0.401978, 0.401978],
            rayleigh_scale: 1.0,
            mie_scale: 1.0,
            mie_anisotropy: 0.8,
            sky_light_intensity: 1.0,
            dynamic: false,
            horizon_glow: None,
            aerial: 0.0,
        },
        Camera {
            position: Vec3::new(0.0, 3.4, 7.6),
            target: Vec3::new(0.0, 0.25, 0.1),
            fov_deg: 36.0,
            near: 0.1,
            far: 500.0,
            ev100: 14.6,
            hdr: false,
            ..Camera::default()
        },
    )
    .with_thresholds(Thresholds::CURVED);

    let ground_shape = scene.add_shape(Shape::GroundPlane {
        width: 60.0,
        depth: 60.0,
    });
    let sphere = scene.add_shape(Shape::Sphere {
        radius: 0.42,
        sectors: 96,
        stacks: 64,
    });
    let ground_mat = scene.add_material(Material {
        name: "ground",
        color: Rgb::Srgb(0x7a, 0x7a, 0x7a),
        roughness: 0.85,
        ..Default::default()
    });
    scene.add_object(Object::new("ground", ground_shape, ground_mat, Vec3::ZERO));

    let rows: [(&str, Rgb, f32); 3] = [
        ("white", Rgb::Srgb(0xe8, 0xe8, 0xe8), 0.0),
        ("red", Rgb::Srgb(0xc8, 0x1e, 0x1e), 0.0),
        ("gold", Rgb::Linear([1.0, 0.766, 0.336]), 1.0),
    ];
    let roughness_vals = [0.05_f32, 0.2, 0.35, 0.5, 0.7, 0.9];

    for (r, &(row_name, color, metalness)) in rows.iter().enumerate() {
        for (c, &roughness) in roughness_vals.iter().enumerate() {
            let mat = scene.add_material(Material {
                name: row_name,
                color,
                roughness,
                metalness,
                ..Default::default()
            });
            scene.add_object(Object::new(
                "ball",
                sphere,
                mat,
                Vec3::new((c as f32 - 2.5) * 1.05, 0.42, (r as f32 - 1.0) * 1.15),
            ));
        }
    }

    // setSunAngles(32, 35) from packages/scene/src/core.ts.
    let el = 32.0_f32.to_radians();
    let az = 35.0_f32.to_radians();
    let sun_pos = Vec3::new(
        ops::sin(az) * ops::cos(el),
        ops::sin(el),
        ops::cos(az) * ops::cos(el),
    ) * 100.0;

    scene.add_light(Light::Directional {
        name: "sun",
        color: Rgb::Srgb(0xff, 0xff, 0xff),
        illuminance: 80_000.0,
        position: sun_pos,
        target: Vec3::ZERO,
        cast_shadow: true,
        is_sun: true,
    });

    scene
}

const COMPARE_STRIPES_WGSL: &str = r#"
fn mf_compare_stripes(i: MatIn, m: Material, base: MatOut) -> MatOut {
    var o = base;
    let freq = max(m.mp[0].x, 1.0);
    let band = step(0.5, fract((i.wp.x + i.wp.y) * freq));
    o.base = mix(base.base, i.custom.xyz, band * clamp(i.custom.w, 0.0, 1.0));
    o.roughness = mix(0.25, 0.75, band);
    return o;
}
"#;

/// Covers texture formats, UV orientation, PBR extensions, analytic lights, gradient sky,
/// shadow flags, emissive power scaling, and custom WGSL material functions + custom data.
fn pbr_and_textures() -> Scene {
    let mut scene = Scene::new(
        "pbr_and_textures",
        "Textures (Rgba8Srgb/Bgra8Srgb/R8/Rg8), UV flip, reflectance, clearcoat, glass, cutout, PointLight, SpotLight, Gradient sky, custom WGSL",
        Sky::Gradient {
            zenith: Rgb::Srgb(42, 74, 138),
            horizon: Rgb::Srgb(168, 192, 218),
            ground: Rgb::Srgb(48, 44, 40),
            intensity: 120.0,
            horizon_exponent: Some(2.2),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 2.1, 6.2),
            target: Vec3::new(0.0, 1.25, -0.8),
            fov_deg: 42.0,
            near: 0.1,
            far: 100.0,
            ev100: 7.5,
            hdr: false,
            ..Camera::default()
        },
    );

    scene.add_shader(ShaderFn {
        name: "compare_stripes",
        code: COMPARE_STRIPES_WGSL,
        helpers: "",
    });

    let quad_rgba = quadrant_rgba(128);
    let quad_srgb = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::Rgba8Srgb,
        wrap: false,
        rgba: quad_rgba.clone(),
        stream_name: None,
    });
    let quad_bgra = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::Bgra8Srgb,
        wrap: false,
        rgba: quad_rgba,
        stream_name: None,
    });
    let cutout_ring = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::Rgba8Srgb,
        wrap: false,
        rgba: cutout_ring_rgba(128),
        stream_name: None,
    });
    let ao_r8 = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::R8Unorm,
        wrap: true,
        rgba: ao_gradient_rgba(128),
        stream_name: None,
    });
    let rough_rg8 = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::Rg8Unorm,
        wrap: true,
        rgba: roughness_stripes_rgba(128),
        stream_name: None,
    });

    let floor_shape = scene.add_shape(Shape::GroundPlane {
        width: 24.0,
        depth: 24.0,
    });
    let wall_shape = scene.add_shape(Shape::Box {
        width: 10.0,
        height: 4.5,
        depth: 0.3,
    });
    let card_shape = scene.add_shape(Shape::Quad {
        width: 1.35,
        height: 1.35,
    });
    let cube_shape = scene.add_shape(Shape::Box {
        width: 0.9,
        height: 0.9,
        depth: 0.9,
    });
    let pillar_shape = scene.add_shape(Shape::Box {
        width: 0.45,
        height: 1.35,
        depth: 0.45,
    });
    let emitter_shape = scene.add_shape(Shape::Quad {
        width: 0.65,
        height: 1.35,
    });

    let floor_mat = scene.add_material(Material {
        name: "floor",
        color: Rgb::Srgb(150, 154, 162),
        roughness: 0.65,
        ..Default::default()
    });
    let wall_mat = scene.add_material(Material {
        name: "wall",
        color: Rgb::Srgb(196, 192, 186),
        roughness: 0.85,
        ..Default::default()
    });
    let rgba_quad_mat = scene.add_material(Material {
        name: "rgba_quad",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.55,
        base_color_texture: Some(quad_srgb),
        ..Default::default()
    });
    let bgra_quad_mat = scene.add_material(Material {
        name: "bgra_quad",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.55,
        base_color_texture: Some(quad_bgra),
        ..Default::default()
    });
    let ao_rough_mat = scene.add_material(Material {
        name: "ao_rough_quad",
        color: Rgb::Srgb(220, 210, 195),
        roughness: 1.0,
        metallic_roughness_texture: Some(rough_rg8),
        occlusion_texture: Some(ao_r8),
        ..Default::default()
    });
    let cutout_mat = scene.add_material(Material {
        name: "cutout_quad",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.5,
        base_color_texture: Some(cutout_ring),
        alpha: Alpha::Mask(0.5),
        double_sided: true,
        ..Default::default()
    });
    let low_reflectance_mat = scene.add_material(Material {
        name: "low_reflectance",
        color: Rgb::Srgb(28, 32, 42),
        roughness: 0.08,
        reflectance: 0.25,
        ..Default::default()
    });
    let clearcoat_mat = scene.add_material(Material {
        name: "high_reflectance_clearcoat",
        color: Rgb::Srgb(170, 22, 32),
        roughness: 0.45,
        reflectance: 0.9,
        clearcoat: 1.0,
        clearcoat_roughness: 0.05,
        ..Default::default()
    });
    let glass_mat = scene.add_material(Material {
        name: "glass_block",
        color: Rgb::Srgb(230, 250, 255),
        roughness: 0.03,
        transmission: 0.95,
        ior: 1.52,
        ..Default::default()
    });
    let accent_blue_mat = scene.add_material(Material {
        name: "accent_blue",
        color: Rgb::Srgb(30, 110, 235),
        roughness: 0.4,
        ..Default::default()
    });
    let custom_wgsl_mat = scene.add_material(Material {
        name: "custom_wgsl",
        color: Rgb::Srgb(40, 50, 65),
        roughness: 0.4,
        material_fn: Some(MaterialFn {
            name: "compare_stripes",
            params: vec![4.0],
        }),
        ..Default::default()
    });
    let emissive_mat = scene.add_material(Material {
        name: "emissive_beacon",
        color: Rgb::Srgb(255, 220, 170),
        roughness: 0.4,
        emissive: [250.0, 140.0, 50.0],
        ..Default::default()
    });

    scene.add_object(Object::new("floor", floor_shape, floor_mat, Vec3::ZERO));
    scene.add_object(Object::new(
        "back_wall",
        wall_shape,
        wall_mat,
        Vec3::new(0.0, 2.25, -2.2),
    ));

    // Upper row: 4 textured / alpha-cutout vertical quads facing +Z.
    scene.add_object(Object::new(
        "quad_rgba",
        card_shape,
        rgba_quad_mat,
        Vec3::new(-2.4, 2.15, -1.8),
    ));
    scene.add_object(Object::new(
        "quad_bgra",
        card_shape,
        bgra_quad_mat,
        Vec3::new(-0.8, 2.15, -1.8),
    ));
    scene.add_object(Object::new(
        "quad_ao_rough",
        card_shape,
        ao_rough_mat,
        Vec3::new(0.8, 2.15, -1.8),
    ));
    scene.add_object(Object::new(
        "quad_cutout",
        card_shape,
        cutout_mat,
        Vec3::new(2.4, 2.15, -1.45),
    ));

    // Lower row: reflectance, clearcoat, transmission + accent pillar, custom WGSL, emissive.
    scene.add_object(
        Object::new(
            "shadowless_cube",
            cube_shape,
            low_reflectance_mat,
            Vec3::new(-3.0, 0.45, 0.55),
        )
        .with_cast_shadow(false)
        .with_rotation(Quat::from_rotation_y(0.35)),
    );
    scene.add_object(
        Object::new(
            "clearcoat_cube",
            cube_shape,
            clearcoat_mat,
            Vec3::new(-1.5, 0.45, 0.55),
        )
        .with_rotation(Quat::from_rotation_y(0.25)),
    );
    // Lift 2 mm above the floor plane so refracted rays do not tie-break on a coplanar
    // `y = 0.0` surface whose winner depends on primitive triangle ordering.
    scene.add_object(
        Object::new(
            "glass_cube",
            cube_shape,
            glass_mat,
            Vec3::new(0.0, 0.452, 0.65),
        )
        .with_rotation(Quat::from_rotation_y(-0.2)),
    );
    scene.add_object(Object::new(
        "accent_pillar",
        pillar_shape,
        accent_blue_mat,
        Vec3::new(0.0, 0.675, -0.55),
    ));
    scene.add_object(
        Object::new(
            "custom_wgsl_cube",
            cube_shape,
            custom_wgsl_mat,
            Vec3::new(1.5, 0.45, 0.55),
        )
        .with_rotation(Quat::from_rotation_y(-0.35))
        .with_custom([0.95, 0.68, 0.12, 1.0]),
    );
    // Use a single-face Quad emitter so both engines sample identical surface orientation
    // (Cuboid vs BoxGeometry list their 6 faces in different orders in ThreeRT's emissive
    // triangle CDF, causing uncorrelated face-selection variance at low spp).
    scene.add_object(
        Object::new(
            "emissive_beacon",
            emitter_shape,
            emissive_mat,
            Vec3::new(2.9, 0.72, 0.2),
        )
        .with_rotation(Quat::from_rotation_y(-0.45))
        .with_power(2.0),
    );

    scene.add_light(Light::Point {
        name: "warm_point",
        color: Rgb::Srgb(255, 224, 185),
        candela: 380.0,
        radius: 0.12,
        range: 18.0,
        position: Vec3::new(-2.6, 3.2, 2.4),
        cast_shadow: true,
        power: 1.0,
    });
    scene.add_light(Light::Spot {
        name: "cool_spot",
        color: Rgb::Srgb(190, 220, 255),
        candela: 1400.0,
        radius: 0.08,
        range: 20.0,
        inner_angle: 0.22,
        outer_angle: 0.55,
        position: Vec3::new(2.4, 4.2, 3.0),
        target: Vec3::new(0.3, 0.7, -0.6),
        cast_shadow: true,
    });

    scene
}

/// Covers incremental `LiveCore::commit` edits across transform moves, visibility toggles,
/// material color changes, and light power scaling.
fn live_edits() -> Scene {
    let mut scene = Scene::new(
        "live_edits",
        "Incremental LiveCore::commit edits: move transform, hide entity, edit material color, scale light power",
        Sky::Color {
            color: Rgb::Srgb(30, 38, 52),
            intensity: 40.0,
        },
        Camera {
            position: Vec3::new(0.0, 2.1, 4.8),
            target: Vec3::new(0.0, 0.7, 0.0),
            fov_deg: 40.0,
            near: 0.1,
            far: 100.0,
            ev100: 5.5,
            hdr: false,
            ..Camera::default()
        },
    );

    let floor_shape = scene.add_shape(Shape::GroundPlane {
        width: 16.0,
        depth: 16.0,
    });
    let cube_shape = scene.add_shape(Shape::Box {
        width: 0.9,
        height: 0.9,
        depth: 0.9,
    });
    let backdrop_shape = scene.add_shape(Shape::Box {
        width: 8.0,
        height: 3.5,
        depth: 0.25,
    });

    let floor_mat = scene.add_material(Material {
        name: "floor",
        color: Rgb::Srgb(160, 160, 165),
        roughness: 0.75,
        ..Default::default()
    });
    let mover_mat = scene.add_material(Material {
        name: "mover",
        color: Rgb::Srgb(220, 80, 60),
        roughness: 0.4,
        ..Default::default()
    });
    let hidden_mat = scene.add_material(Material {
        name: "hidden_box",
        color: Rgb::Srgb(70, 180, 95),
        roughness: 0.5,
        ..Default::default()
    });
    let recolored_mat = scene.add_material(Material {
        name: "recolored",
        color: Rgb::Srgb(60, 100, 210),
        roughness: 0.35,
        ..Default::default()
    });

    scene.add_object(Object::new("floor", floor_shape, floor_mat, Vec3::ZERO));
    scene.add_object(Object::new(
        "backdrop",
        backdrop_shape,
        floor_mat,
        Vec3::new(0.0, 1.75, -2.2),
    ));
    let mover = scene.add_object(Object::new(
        "mover",
        cube_shape,
        mover_mat,
        Vec3::new(-1.5, 0.45, 0.0),
    ));
    let to_hide = scene.add_object(Object::new(
        "to_hide",
        cube_shape,
        hidden_mat,
        Vec3::new(0.0, 0.45, 0.0),
    ));
    scene.add_object(Object::new(
        "to_recolor",
        cube_shape,
        recolored_mat,
        Vec3::new(1.5, 0.45, 0.0),
    ));

    let key_light = scene.add_light(Light::Point {
        name: "key",
        color: Rgb::Srgb(255, 240, 215),
        candela: 300.0,
        radius: 0.15,
        range: 20.0,
        position: Vec3::new(0.5, 3.0, 2.2),
        cast_shadow: true,
        power: 1.0,
    });

    // Apply incremental edits after 4 frames so both initial load and live commit are exercised.
    scene.add_edits(
        4,
        vec![
            Edit::MoveObject {
                object: mover,
                position: Vec3::new(-0.9, 0.75, 0.5),
                rotation: Quat::from_rotation_y(0.65),
            },
            Edit::SetObjectVisible {
                object: to_hide,
                visible: false,
            },
            Edit::SetMaterialColor {
                material: recolored_mat,
                color: Rgb::Srgb(235, 190, 45),
            },
            Edit::SetLightPower {
                light: key_light,
                power: 2.2,
            },
        ],
    );

    scene
}

const COMPARE_ORB_VOLUME_WGSL: &str = r#"
fn vf_compare_orb(i: VIn, p: array<vec4<f32>, 8>) -> VOut {
    let r = length(i.lp) * 2.0;
    let falloff = max(0.0, 1.0 - r * r);
    let ext = falloff * falloff * p[0].x;
    let albedo = clamp(i.custom.xyz, vec3<f32>(0.05), vec3<f32>(0.98));
    let emit = albedo * p[0].y * falloff * falloff * falloff;
    return VOut(ext, albedo, emit);
}
"#;

const COMPARE_CLOUD_VOLUME_WGSL: &str = r#"
fn vf_compare_cloud(i: VIn, p: array<vec4<f32>, 8>) -> VOut {
    let g = vgrid(i, i.lp);
    return VOut(max(g.x, 0.0) * p[0].x, vec3<f32>(0.88, 0.91, 0.96), vec3<f32>(0.0));
}
"#;

const COMPARE_SIM_VOLUME_WGSL: &str = r#"
fn vf_compare_sim(i: VIn, p: array<vec4<f32>, 8>) -> VOut {
    let g = vgrid(i, i.lp);
    let d = max(g.x, 0.0);
    let tint = clamp(g.yzw, vec3<f32>(0.0), vec3<f32>(1.0));
    return VOut(d * p[0].x, vec3<f32>(0.85, 0.88, 0.92), tint * d * p[0].y);
}
"#;

const COMPARE_GRID_SIM_WGSL: &str = r#"
fn gp_compare_sim(s_in: Cell, i: CIn, p: array<vec4<f32>, 8>) -> Cell {
    var s = s_in;
    s.a = max(s.a * p[0].x, vec4<f32>(0.0));
    for (var k = 0u; k < i.sources; k = k + 1u) {
        let src = source(k);
        let dist = length(i.p - src.p);
        if (dist <= src.radius) {
            let w = 1.0 - dist / max(src.radius, 1e-4);
            s.a = max(s.a, src.a * w);
            s.b = max(s.b, src.b * w);
        }
    }
    return s;
}
"#;

/// Covers `ThreeRtFog` + `ThreeRtVolumetricFog`, analytic spherical `ThreeRtVolume`,
/// CPU-backed `ThreeRtDensityGrid`, and GPU-simulated `ThreeRtDensityGrid` with live
/// `ThreeRtGridSource` updates that preserve simulated GPU state without resetting.
fn volumes_and_fog() -> Scene {
    let mut scene = Scene::new(
        "volumes_and_fog",
        "Height + volumetric fog, analytic Sphere volume, CPU DensityGrid, and GPU-simulated DensityGrid with live source edits",
        Sky::Gradient {
            zenith: Rgb::Srgb(18, 30, 62),
            horizon: Rgb::Srgb(72, 92, 128),
            ground: Rgb::Srgb(16, 18, 24),
            intensity: 45.0,
            horizon_exponent: Some(2.0),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 1.55, 5.4),
            target: Vec3::new(0.0, 1.1, -0.3),
            fov_deg: 44.0,
            near: 0.1,
            far: 120.0,
            ev100: 8.2,
            ..Camera::default()
        },
    )
    .with_fog(Fog {
        density: 0.04,
        height_falloff: 0.3,
        height: 0.0,
        color: Rgb::Srgb(110, 140, 185),
        intensity: Some(12.0),
        start_distance: 0.5,
        max_opacity: Some(0.85),
        volumetric: Some(VolumetricFog {
            scattering: 0.85,
            anisotropy: 0.62,
            extinction_scale: 1.0,
            albedo: Some(Rgb::Linear([0.85, 0.90, 1.0])),
            distance: 35.0,
        }),
    });

    scene.add_volume_fn(ShaderFn {
        name: "compare_orb",
        code: COMPARE_ORB_VOLUME_WGSL,
        helpers: "",
    });
    scene.add_volume_fn(ShaderFn {
        name: "compare_cloud",
        code: COMPARE_CLOUD_VOLUME_WGSL,
        helpers: "",
    });
    scene.add_volume_fn(ShaderFn {
        name: "compare_sim",
        code: COMPARE_SIM_VOLUME_WGSL,
        helpers: "",
    });
    scene.add_grid_program(ShaderFn {
        name: "compare_sim",
        code: COMPARE_GRID_SIM_WGSL,
        helpers: "",
    });

    let ground = scene.add_shape(Shape::GroundPlane {
        width: 28.0,
        depth: 28.0,
    });
    let pillar = scene.add_shape(Shape::Box {
        width: 0.65,
        height: 3.0,
        depth: 0.65,
    });
    let lintel = scene.add_shape(Shape::Box {
        width: 5.4,
        height: 0.45,
        depth: 0.7,
    });

    let floor_mat = scene.add_material(Material {
        name: "slate_floor",
        color: Rgb::Srgb(72, 76, 84),
        roughness: 0.75,
        ..Default::default()
    });
    let stone_mat = scene.add_material(Material {
        name: "arch_stone",
        color: Rgb::Srgb(112, 114, 120),
        roughness: 0.88,
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground, floor_mat, Vec3::ZERO));
    scene.add_object(Object::new(
        "left_pillar",
        pillar,
        stone_mat,
        Vec3::new(-2.3, 1.5, -2.8),
    ));
    scene.add_object(Object::new(
        "right_pillar",
        pillar,
        stone_mat,
        Vec3::new(2.3, 1.5, -2.8),
    ));
    scene.add_object(Object::new(
        "arch_lintel",
        lintel,
        stone_mat,
        Vec3::new(0.0, 3.0, -2.8),
    ));

    // Analytic spherical glowing medium on the left.
    scene.add_volume(Volume {
        name: "analytic_orb",
        function: "compare_orb",
        params: vec![3.2, 65.0],
        shape: VolumeShape::Sphere,
        majorant: 3.5,
        anisotropy: 0.35,
        homogeneous: false,
        animated: false,
        position: Vec3::new(-1.65, 1.15, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::splat(1.35),
        custom: [0.95, 0.48, 0.20, 1.0],
        grid: None,
    });

    // CPU-populated 16^3 density grid in the center.
    let cloud_dims = [16u32, 16, 16];
    let mut cloud_data = Vec::with_capacity((16 * 16 * 16) as usize);
    let sq = |v: f32| v * v;
    for z in 0..cloud_dims[2] {
        let fz = (z as f32 + 0.5) / cloud_dims[2] as f32 - 0.5;
        for y in 0..cloud_dims[1] {
            let fy = (y as f32 + 0.5) / cloud_dims[1] as f32 - 0.5;
            for x in 0..cloud_dims[0] {
                let fx = (x as f32 + 0.5) / cloud_dims[0] as f32 - 0.5;
                let d1 = (sq(fx + 0.12) + sq(fy + 0.06) + sq(fz)).sqrt();
                let d2 = (sq(fx - 0.14) + sq(fy - 0.10) + sq(fz)).sqrt();
                let lobe = (1.0 - sq(d1 / 0.38)).max(0.0) + 0.85 * (1.0 - sq(d2 / 0.34)).max(0.0);
                let ripple = 0.8 + 0.2 * ops::sin(fx * 14.0 + fy * 10.0);
                cloud_data.push((lobe * ripple).clamp(0.0, 1.0));
            }
        }
    }
    scene.add_volume(Volume {
        name: "cpu_cloud",
        function: "compare_cloud",
        params: vec![3.6],
        shape: VolumeShape::Box,
        majorant: 4.0,
        anisotropy: 0.55,
        homogeneous: false,
        animated: false,
        position: Vec3::new(0.0, 1.2, -0.2),
        rotation: Quat::from_rotation_y(0.2),
        scale: Vec3::new(1.55, 1.45, 1.55),
        custom: [0.0; 4],
        grid: Some(DensityGrid {
            dims: cloud_dims,
            channels: 1,
            data: Some(cloud_data),
            program: None,
            program_params: Vec::new(),
            sources: Vec::new(),
        }),
    });

    // GPU-simulated 16^3 density grid on the right with a mid-run source shift.
    let sim_volume = scene.add_volume(Volume {
        name: "gpu_sim_plume",
        function: "compare_sim",
        params: vec![3.0, 55.0],
        shape: VolumeShape::Box,
        majorant: 3.5,
        anisotropy: 0.25,
        homogeneous: false,
        animated: true,
        position: Vec3::new(1.65, 1.2, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::splat(1.5),
        custom: [0.0; 4],
        grid: Some(DensityGrid {
            dims: [16, 16, 16],
            channels: 4,
            data: None,
            program: Some("compare_sim"),
            program_params: vec![0.96],
            sources: vec![GridSource {
                position: Vec3::new(1.38, 0.90, 0.0),
                radius: 0.48,
                field_a: [1.0, 0.95, 0.35, 0.10],
                field_b: [0.0; 4],
            }],
        }),
    });

    scene.add_edits(
        8,
        vec![Edit::SetGridSources {
            volume: sim_volume,
            sources: vec![GridSource {
                position: Vec3::new(1.92, 1.50, 0.0),
                radius: 0.48,
                field_a: [1.0, 0.15, 0.85, 1.0],
                field_b: [0.0; 4],
            }],
        }],
    );

    scene.add_light(Light::Directional {
        name: "moon_sun",
        color: Rgb::Srgb(255, 224, 184),
        illuminance: 2_800.0,
        position: Vec3::new(-6.0, 7.5, -5.0),
        target: Vec3::new(0.0, 1.0, 0.0),
        cast_shadow: true,
        is_sun: false,
    });
    scene.add_light(Light::Spot {
        name: "fog_beam",
        color: Rgb::Srgb(165, 210, 255),
        candela: 3_200.0,
        radius: 0.12,
        range: 25.0,
        inner_angle: 0.22,
        outer_angle: 0.48,
        position: Vec3::new(0.0, 4.4, -2.1),
        target: Vec3::new(0.0, 0.7, 0.3),
        cast_shadow: true,
    });

    scene
}

const COMPARE_PROC_SPHERES_WGSL: &str = r#"
fn gf_compare_spheres(i: GIn) -> GOut {
    let base = i.data + i.prim * 4u;
    let c = vec3<f32>(gdataf(base), gdataf(base + 1u), gdataf(base + 2u));
    let r = gdataf(base + 3u);
    let oc = i.o - c;
    let a = dot(i.d, i.d);
    let half_b = dot(oc, i.d);
    let k = dot(oc, oc) - r * r;
    let disc = half_b * half_b - a * k;
    if (disc < 0.0) {
        return GOut(-1.0, vec3<f32>(0.0, 1.0, 0.0), 0u, vec2<f32>(0.0));
    }
    let sq = sqrt(disc);
    var t = (-half_b - sq) / a;
    if (t <= i.tmin || t >= i.tmax) {
        t = (-half_b + sq) / a;
    }
    if (t <= i.tmin || t >= i.tmax) {
        return GOut(-1.0, vec3<f32>(0.0, 1.0, 0.0), 0u, vec2<f32>(0.0));
    }
    let hit_p = i.o + i.d * t;
    let n = normalize(hit_p - c);
    return GOut(t, n, i.prim, vec2<f32>(0.0));
}
"#;

/// Covers `ThreeRtProceduralMesh` (`gf_*`, 2 primitives, 2 materials), `ThreeRtVoxels`
/// (multi-material palette + live add/modify/remove voxel edits), and `ThreeRtDof`.
fn procedural_voxels_dof() -> Scene {
    let mut scene = Scene::new(
        "procedural_voxels_dof",
        "Procedural WGSL geometry (2 prims/materials), greedy-meshed Voxels with live edits, and thin-lens Depth of Field",
        Sky::Gradient {
            zenith: Rgb::Srgb(34, 58, 108),
            horizon: Rgb::Srgb(168, 188, 212),
            ground: Rgb::Srgb(42, 38, 36),
            intensity: 95.0,
            horizon_exponent: Some(2.0),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 1.25, 4.4),
            target: Vec3::new(0.0, 0.72, 0.0),
            fov_deg: 38.0,
            near: 0.1,
            far: 100.0,
            ev100: 7.5,
            dof: Some(Dof {
                focus_distance: 4.4,
                f_stop: 1.6,
                sensor_width: 36.0,
            }),
            ..Camera::default()
        },
    );

    scene.add_geometry_fn(ShaderFn {
        name: "compare_spheres",
        code: COMPARE_PROC_SPHERES_WGSL,
        helpers: "",
    });

    let ground = scene.add_shape(Shape::GroundPlane {
        width: 24.0,
        depth: 24.0,
    });
    let fg_pillar = scene.add_shape(Shape::Box {
        width: 0.34,
        height: 1.15,
        depth: 0.34,
    });
    let bg_pillar = scene.add_shape(Shape::Box {
        width: 0.65,
        height: 2.2,
        depth: 0.65,
    });

    let floor_mat = scene.add_material(Material {
        name: "studio_floor",
        color: Rgb::Srgb(148, 144, 138),
        roughness: 0.8,
        ..Default::default()
    });
    let fg_mat = scene.add_material(Material {
        name: "fg_crimson",
        color: Rgb::Srgb(205, 48, 42),
        roughness: 0.45,
        ..Default::default()
    });
    let bg_blue = scene.add_material(Material {
        name: "bg_cobalt",
        color: Rgb::Srgb(45, 92, 195),
        roughness: 0.5,
        ..Default::default()
    });
    let bg_gold = scene.add_material(Material {
        name: "bg_brass",
        color: Rgb::Srgb(225, 178, 68),
        roughness: 0.25,
        metalness: 1.0,
        ..Default::default()
    });
    let proc_gold = scene.add_material(Material {
        name: "proc_gold",
        color: Rgb::Srgb(238, 190, 74),
        roughness: 0.18,
        metalness: 1.0,
        ..Default::default()
    });
    let proc_teal = scene.add_material(Material {
        name: "proc_teal",
        color: Rgb::Srgb(40, 175, 165),
        roughness: 0.22,
        clearcoat: 0.8,
        clearcoat_roughness: 0.08,
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground, floor_mat, Vec3::ZERO));
    // Out-of-focus foreground and background pillars to make thin-lens DoF unmistakable.
    scene.add_object(
        Object::new(
            "fg_pillar",
            fg_pillar,
            fg_mat,
            Vec3::new(-1.35, 0.575, 2.15),
        )
        .with_rotation(Quat::from_rotation_y(0.35)),
    );
    scene.add_object(Object::new(
        "bg_left",
        bg_pillar,
        bg_blue,
        Vec3::new(-1.25, 1.1, -2.7),
    ));
    scene.add_object(Object::new(
        "bg_right",
        bg_pillar,
        bg_gold,
        Vec3::new(1.35, 1.1, -2.7),
    ));

    // Two analytic spheres in one ThreeRtProceduralMesh placed at the focus plane (z = 0).
    let s0 = [-0.42_f32, 0.54, 0.0, 0.50];
    let s1 = [0.22_f32, 0.38, 0.22, 0.36];
    let sphere_box = |s: [f32; 4]| {
        [
            s[0] - s[3],
            s[1] - s[3],
            s[2] - s[3],
            s[0] + s[3],
            s[1] + s[3],
            s[2] + s[3],
        ]
    };
    let mut proc_data = Vec::with_capacity(8);
    for v in s0.into_iter().chain(s1) {
        proc_data.push(v.to_bits());
    }
    scene.add_procedural_mesh(ProceduralMesh {
        name: "analytic_spheres",
        function: "compare_spheres",
        boxes: vec![sphere_box(s0), sphere_box(s1)],
        data: proc_data,
        materials: vec![proc_gold, proc_teal],
        position: Vec3::new(-0.55, 0.0, 0.0),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
        cast_shadow: true,
        custom: [0.0; 4],
    });

    // Multi-material voxel sculpture at the focus plane with a mid-run live edit.
    let mut initial_voxels = Vec::new();
    for x in 0..5 {
        for z in 0..3 {
            initial_voxels.push(VoxelEdit {
                x,
                y: 0,
                z,
                material: 1,
            });
        }
    }
    for y in 1..4 {
        initial_voxels.push(VoxelEdit {
            x: 0,
            y,
            z: 1,
            material: 1,
        });
        initial_voxels.push(VoxelEdit {
            x: 4,
            y,
            z: 1,
            material: 2,
        });
    }
    for x in 0..5 {
        initial_voxels.push(VoxelEdit {
            x,
            y: 4,
            z: 1,
            material: 2,
        });
    }
    // Material 3 (warm amber lantern) starts inside the arch and is replaced at frame 6.
    initial_voxels.push(VoxelEdit {
        x: 2,
        y: 1,
        z: 1,
        material: 3,
    });

    let voxels_id = scene.add_voxels(VoxelObject {
        name: "voxel_arch",
        voxel_size: 0.22,
        origin: Vec3::new(-0.55, 0.0, -0.33),
        palette: vec![
            VoxelMaterial {
                color: Rgb::Srgb(208, 198, 182),
                roughness: 0.85,
                metallic: 0.0,
                emissive: [0.0; 3],
            },
            VoxelMaterial {
                color: Rgb::Srgb(218, 126, 70),
                roughness: 0.24,
                metallic: 1.0,
                emissive: [0.0; 3],
            },
            VoxelMaterial {
                color: Rgb::Linear([1.0, 0.65, 0.25]),
                roughness: 0.4,
                metallic: 0.0,
                emissive: [180.0, 95.0, 25.0],
            },
            VoxelMaterial {
                color: Rgb::Linear([0.25, 0.88, 1.0]),
                roughness: 0.35,
                metallic: 0.0,
                emissive: [35.0, 145.0, 210.0],
            },
        ],
        voxels: initial_voxels,
        position: Vec3::new(0.95, 0.0, -0.05),
        rotation: Quat::from_rotation_y(-0.25),
        scale: Vec3::ONE,
        cast_shadow: true,
    });

    // Exercise live voxel remesh: clear sole material-3 voxel (stale part removal),
    // extend material-1/2 geometry in place, and introduce material-4 emissive capstone.
    scene.add_edits(
        6,
        vec![Edit::SetVoxels {
            voxels: voxels_id,
            edits: vec![
                VoxelEdit {
                    x: 2,
                    y: 1,
                    z: 1,
                    material: 0,
                },
                VoxelEdit {
                    x: 1,
                    y: 1,
                    z: 1,
                    material: 1,
                },
                VoxelEdit {
                    x: 3,
                    y: 1,
                    z: 1,
                    material: 2,
                },
                VoxelEdit {
                    x: 2,
                    y: 5,
                    z: 1,
                    material: 4,
                },
            ],
        }],
    );

    scene.add_light(Light::Directional {
        name: "key_sun",
        color: Rgb::Srgb(255, 244, 224),
        illuminance: 3_600.0,
        position: Vec3::new(4.5, 6.5, 4.0),
        target: Vec3::ZERO,
        cast_shadow: true,
        is_sun: false,
    });
    scene.add_light(Light::Point {
        name: "rim_fill",
        color: Rgb::Srgb(165, 205, 255),
        candela: 180.0,
        radius: 0.2,
        range: 18.0,
        position: Vec3::new(-2.8, 2.2, 1.5),
        cast_shadow: true,
        power: 1.0,
    });

    scene
}

/// Covers `ThreeRtDynamicGeometry` (`own_blas = true`) and live `Assets<Mesh>` vertex deformation.
fn dynamic_geometry() -> Scene {
    let mut scene = Scene::new(
        "dynamic_geometry",
        "ThreeRtDynamicGeometry (own_blas) WaveGrid deformed in place via Assets<Mesh>::get_mut",
        Sky::Gradient {
            zenith: Rgb::Srgb(32, 54, 102),
            horizon: Rgb::Srgb(162, 185, 215),
            ground: Rgb::Srgb(45, 42, 38),
            intensity: 90.0,
            horizon_exponent: Some(2.0),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 2.35, 4.4),
            target: Vec3::new(0.0, 0.55, 0.0),
            fov_deg: 40.0,
            near: 0.1,
            far: 100.0,
            ev100: 7.4,
            ..Camera::default()
        },
    );

    let checker = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::Rgba8Srgb,
        wrap: true,
        rgba: quadrant_rgba(128),
        stream_name: None,
    });

    let ground = scene.add_shape(Shape::GroundPlane {
        width: 24.0,
        depth: 24.0,
    });
    let wave = scene.add_shape(Shape::WaveGrid {
        width: 3.2,
        depth: 2.4,
        segs_x: 24,
        segs_z: 18,
        amplitude: 0.06,
        phase: 0.0,
    });
    let post = scene.add_shape(Shape::Box {
        width: 0.35,
        height: 1.4,
        depth: 0.35,
    });

    let floor_mat = scene.add_material(Material {
        name: "floor",
        color: Rgb::Srgb(132, 134, 138),
        roughness: 0.78,
        ..Default::default()
    });
    let wave_mat = scene.add_material(Material {
        name: "wave_ribbon",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.25,
        metalness: 0.35,
        clearcoat: 0.75,
        clearcoat_roughness: 0.1,
        base_color_texture: Some(checker),
        double_sided: true,
        ..Default::default()
    });
    let post_mat = scene.add_material(Material {
        name: "post_bronze",
        color: Rgb::Srgb(184, 136, 84),
        roughness: 0.35,
        metalness: 0.85,
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground, floor_mat, Vec3::ZERO));
    scene.add_object(
        Object::new("wave_sheet", wave, wave_mat, Vec3::new(0.0, 0.68, 0.0))
            .with_dynamic_geometry(true),
    );
    scene.add_object(Object::new(
        "left_post",
        post,
        post_mat,
        Vec3::new(-1.85, 0.7, -0.9),
    ));
    scene.add_object(Object::new(
        "right_post",
        post,
        post_mat,
        Vec3::new(1.85, 0.7, -0.9),
    ));

    scene.add_light(Light::Directional {
        name: "key",
        color: Rgb::Srgb(255, 240, 214),
        illuminance: 3_400.0,
        position: Vec3::new(4.0, 6.0, 3.0),
        target: Vec3::ZERO,
        cast_shadow: true,
        is_sun: false,
    });
    scene.add_light(Light::Point {
        name: "cool_accent",
        color: Rgb::Srgb(120, 190, 255),
        candela: 220.0,
        radius: 0.15,
        range: 16.0,
        position: Vec3::new(-2.0, 2.0, 1.8),
        cast_shadow: true,
        power: 1.0,
    });

    scene.add_edits(
        4,
        vec![Edit::UpdateShape {
            shape: wave,
            new_shape: Shape::WaveGrid {
                width: 3.2,
                depth: 2.4,
                segs_x: 24,
                segs_z: 18,
                amplitude: 0.36,
                phase: 1.4,
            },
        }],
    );

    scene
}

/// Covers `ThreeRtOutputMode::LinearHdr` feeding Bevy's `Hdr` (`Rgba16Float`) pipeline directly
/// (verified against `LiveCore::set_skip_post(true)` + `LiveCore::read_hdr()` + manual exposure).
fn linear_hdr() -> Scene {
    let mut scene = cornell_box(true);
    scene.name = "linear_hdr";
    scene.description = "ThreeRtOutputMode::LinearHdr (blit_linear.wgsl -> Bevy Hdr ViewTarget) vs LiveCore::read_hdr()";
    scene.camera.ev100 = 9.0;
    scene.camera.output_mode = OutputMode::LinearHdr;
    scene.camera.hdr = true;
    scene
}

/// Covers simultaneous multi-camera rendering inside one Bevy `App`, distinct per-camera
/// presets (`Cinematic` vs `Preview`), FOVs, and EV100 exposures, plus shared live scene edits.
fn multi_camera() -> Scene {
    let mut scene = Scene::new(
        "multi_camera",
        "Two simultaneous ThreeRtCamera views (Cinematic vs Preview, distinct poses/FOV/EV100) with shared live edits",
        Sky::Gradient {
            zenith: Rgb::Srgb(30, 56, 114),
            horizon: Rgb::Srgb(164, 186, 212),
            ground: Rgb::Srgb(36, 34, 32),
            intensity: 85.0,
            horizon_exponent: Some(2.0),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(-2.6, 1.9, 3.6),
            target: Vec3::new(0.0, 0.65, 0.0),
            fov_deg: 40.0,
            near: 0.1,
            far: 100.0,
            ev100: 7.2,
            preset: Preset::Cinematic,
            ..Camera::default()
        },
    );
    scene.add_extra_camera(
        "b",
        Camera {
            position: Vec3::new(2.9, 2.75, -3.2),
            target: Vec3::new(0.0, 0.65, 0.0),
            fov_deg: 54.0,
            near: 0.1,
            far: 100.0,
            ev100: 8.2,
            preset: Preset::Preview,
            ..Camera::default()
        },
    );

    let ground = scene.add_shape(Shape::GroundPlane {
        width: 24.0,
        depth: 24.0,
    });
    let tall_box = scene.add_shape(Shape::Box {
        width: 0.85,
        height: 1.5,
        depth: 0.85,
    });
    let cube = scene.add_shape(Shape::Box {
        width: 0.9,
        height: 0.9,
        depth: 0.9,
    });

    let floor_mat = scene.add_material(Material {
        name: "floor",
        color: Rgb::Srgb(142, 138, 132),
        roughness: 0.82,
        ..Default::default()
    });
    let terracotta = scene.add_material(Material {
        name: "terracotta",
        color: Rgb::Srgb(198, 92, 62),
        roughness: 0.65,
        ..Default::default()
    });
    let gold = scene.add_material(Material {
        name: "gold",
        color: Rgb::Srgb(236, 188, 72),
        roughness: 0.2,
        metalness: 1.0,
        ..Default::default()
    });
    let accent_mat = scene.add_material(Material {
        name: "accent",
        color: Rgb::Srgb(42, 178, 168),
        roughness: 0.28,
        clearcoat: 0.7,
        clearcoat_roughness: 0.1,
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground, floor_mat, Vec3::ZERO));
    scene.add_object(
        Object::new(
            "terracotta_tower",
            tall_box,
            terracotta,
            Vec3::new(-1.15, 0.75, -0.3),
        )
        .with_rotation(Quat::from_rotation_y(0.32)),
    );
    let mover = scene.add_object(
        Object::new("gold_cube", cube, gold, Vec3::new(0.15, 0.45, 0.45))
            .with_rotation(Quat::from_rotation_y(-0.2)),
    );
    scene.add_object(
        Object::new(
            "accent_cube",
            cube,
            accent_mat,
            Vec3::new(1.25, 0.45, -0.45),
        )
        .with_rotation(Quat::from_rotation_y(0.45)),
    );

    scene.add_light(Light::Rect {
        name: "overhead_softbox",
        color: Rgb::Srgb(255, 236, 206),
        nits: 6_500.0,
        width: 1.4,
        height: 1.0,
        position: Vec3::new(0.0, 3.6, 0.4),
        rotation: Quat::from_rotation_x(-FRAC_PI_2),
        cast_shadow: true,
        visible: true,
    });
    let fill = scene.add_light(Light::Point {
        name: "cool_fill",
        color: Rgb::Srgb(135, 195, 255),
        candela: 220.0,
        radius: 0.16,
        range: 18.0,
        position: Vec3::new(2.2, 2.0, 2.0),
        cast_shadow: true,
        power: 1.0,
    });

    scene.add_edits(
        6,
        vec![
            Edit::MoveObject {
                object: mover,
                position: Vec3::new(0.1, 0.65, -0.55),
                rotation: Quat::from_rotation_y(0.55),
            },
            Edit::SetMaterialColor {
                material: accent_mat,
                color: Rgb::Srgb(232, 92, 128),
            },
            Edit::SetLightPower {
                light: fill,
                power: 2.4,
            },
        ],
    );

    scene
}

const PARTICLE_RING_WGSL: &str = r#"
fn pf_compare_ring(i: PIn, p: array<vec4<f32>, 8>) -> POut {
    let t = (f32(i.index) + 0.5) / f32(max(i.count, 1u));
    let angle = t * 6.2831853 + p[0].w;
    let radius = p[0].x;
    let base_y = p[0].y;
    let half_size = p[0].z;
    let wave = i.custom.x * sin(angle * 3.0 + i.custom.y);
    let local = vec3<f32>(cos(angle) * radius, base_y + wave, sin(angle) * radius);
    let center = (i.matrix * vec4<f32>(local, 1.0)).xyz;
    let right = normalize(cross(i.fwd, i.up));
    let up = normalize(cross(right, i.fwd));
    let tint = 0.55 + 0.45 * cos(angle + vec3<f32>(0.0, 2.094, 4.188));
    return POut(center, right * half_size, up * half_size, true, vec4<f32>(tint, 1.0));
}
"#;

const PARTICLE_RIBBONS_WGSL: &str = r#"
fn pf_compare_ribbons(i: PIn, p: array<vec4<f32>, 8>) -> POut {
    let t = (f32(i.index) + 0.5) / f32(max(i.count, 1u));
    let x = (t - 0.5) * p[0].x;
    let arch = 1.0 - (2.0 * t - 1.0) * (2.0 * t - 1.0);
    let y = p[0].y + arch * p[0].z;
    let z = sin(t * 6.2831853) * 0.45;
    let center = (i.matrix * vec4<f32>(x, y, z, 1.0)).xyz;
    let tilt = t * 3.1415927;
    let u = vec3<f32>(cos(tilt), sin(tilt) * 0.45, 0.25) * p[0].w;
    let v = vec3<f32>(-sin(tilt) * 0.35, cos(tilt), 0.30) * (p[0].w * 0.55);
    let tint = 0.52 + 0.44 * cos(t * 6.2831853 + vec3<f32>(0.4, 2.3, 4.4));
    return POut(center, u, v, true, vec4<f32>(tint, 1.0));
}
"#;

const PARTICLE_ORB_MAT_WGSL: &str = r#"
fn mf_compare_particle_orb(i: MatIn, m: Material, base: MatOut) -> MatOut {
    var o = base;
    let d = length(i.uv - vec2<f32>(0.5, 0.5));
    o.opacity = select(0.0, 1.0, d < 0.46);
    let core = clamp(1.0 - d * 1.85, 0.25, 1.0);
    let tint = max(i.custom.xyz, vec3<f32>(0.05));
    o.base = tint;
    o.emissive = base.emissive * tint * core;
    return o;
}
"#;

const PARTICLE_RIBBON_MAT_WGSL: &str = r#"
fn mf_compare_particle_ribbon(i: MatIn, m: Material, base: MatOut) -> MatOut {
    var o = base;
    o.base = max(i.custom.xyz, vec3<f32>(0.05));
    o.roughness = 0.28;
    o.metallic = 0.35;
    return o;
}
"#;

/// Covers `ThreeRtParticles` (`pf_*` emitters), per-particle `POut.custom` -> `ThreeRtMaterialFn`
/// shading and alpha-mask cutout, light-sampled emissive particles (`emitter_area`), shadow-casting
/// particles (`ThreeRtCastShadow`), and mid-run in-place particle parameter/transform/power/custom
/// commits.
fn particles() -> Scene {
    let mut scene = Scene::new(
        "particles",
        "ThreeRtParticles: emissive billboard orbs (emitter_area + power + custom + live params) and shadow-casting ribbons",
        Sky::Gradient {
            zenith: Rgb::Srgb(16, 24, 46),
            horizon: Rgb::Srgb(48, 62, 92),
            ground: Rgb::Srgb(14, 16, 22),
            intensity: 30.0,
            horizon_exponent: Some(2.4),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 2.0, 5.8),
            target: Vec3::new(0.0, 1.15, -0.3),
            fov_deg: 44.0,
            ev100: 7.4,
            ..Camera::default()
        },
    )
    .with_requires_hwrt(true);

    scene.add_particle_fn(ShaderFn {
        name: "compare_ring",
        code: PARTICLE_RING_WGSL,
        helpers: "",
    });
    scene.add_particle_fn(ShaderFn {
        name: "compare_ribbons",
        code: PARTICLE_RIBBONS_WGSL,
        helpers: "",
    });
    scene.add_shader(ShaderFn {
        name: "compare_particle_orb",
        code: PARTICLE_ORB_MAT_WGSL,
        helpers: "",
    });
    scene.add_shader(ShaderFn {
        name: "compare_particle_ribbon",
        code: PARTICLE_RIBBON_MAT_WGSL,
        helpers: "",
    });

    let floor_shape = scene.add_shape(Shape::GroundPlane {
        width: 18.0,
        depth: 18.0,
    });
    let wall_shape = scene.add_shape(Shape::Box {
        width: 9.0,
        height: 4.5,
        depth: 0.25,
    });
    let pedestal_shape = scene.add_shape(Shape::Box {
        width: 1.1,
        height: 0.45,
        depth: 1.1,
    });

    let floor_mat = scene.add_material(Material {
        name: "stage_floor",
        color: Rgb::Srgb(122, 126, 134),
        roughness: 0.72,
        ..Material::default()
    });
    let wall_mat = scene.add_material(Material {
        name: "stage_wall",
        color: Rgb::Srgb(142, 146, 154),
        roughness: 0.85,
        ..Material::default()
    });
    let pedestal_mat = scene.add_material(Material {
        name: "pedestal",
        color: Rgb::Srgb(76, 80, 90),
        roughness: 0.45,
        metalness: 0.2,
        ..Material::default()
    });
    let orb_mat = scene.add_material(Material {
        name: "particle_orb",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.4,
        emissive: [2600.0, 2600.0, 2600.0],
        alpha: Alpha::Mask(0.5),
        double_sided: true,
        material_fn: Some(MaterialFn {
            name: "compare_particle_orb",
            params: Vec::new(),
        }),
        ..Material::default()
    });
    let ribbon_mat = scene.add_material(Material {
        name: "particle_ribbon",
        color: Rgb::Linear([0.9, 0.9, 0.9]),
        roughness: 0.3,
        metalness: 0.35,
        double_sided: true,
        material_fn: Some(MaterialFn {
            name: "compare_particle_ribbon",
            params: Vec::new(),
        }),
        ..Material::default()
    });

    scene.add_object(Object::new("floor", floor_shape, floor_mat, Vec3::ZERO));
    scene.add_object(Object::new(
        "back_wall",
        wall_shape,
        wall_mat,
        Vec3::new(0.0, 2.25, -2.5),
    ));
    scene.add_object(Object::new(
        "pedestal",
        pedestal_shape,
        pedestal_mat,
        Vec3::new(0.0, 0.225, -0.3),
    ));

    // Overhead key light casting clear shadows from the ribbon particles onto the floor.
    scene.add_light(Light::Directional {
        name: "key_light",
        color: Rgb::Srgb(255, 244, 226),
        illuminance: 2400.0,
        position: Vec3::new(3.5, 6.5, 3.0),
        target: Vec3::new(0.0, 0.8, -0.3),
        cast_shadow: true,
        is_sun: false,
    });

    let ring = scene.add_particles(ParticleSystem {
        name: "emissive_ring",
        count: 28,
        emitter: "compare_ring",
        params: vec![0.95, 0.85, 0.085, 0.0],
        material: orb_mat,
        emitter_area: 0.04,
        position: Vec3::new(0.0, 0.0, -0.3),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
        cast_shadow: false,
        power: 1.0,
        custom: [0.16, 0.0, 0.0, 0.0],
        data_rows: 0,
        data: Vec::new(),
    });

    scene.add_particles(ParticleSystem {
        name: "shadow_ribbons",
        count: 18,
        emitter: "compare_ribbons",
        params: vec![4.2, 1.35, 1.15, 0.17],
        material: ribbon_mat,
        emitter_area: 0.0,
        position: Vec3::new(0.0, 0.0, -0.8),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
        cast_shadow: true,
        power: 1.0,
        custom: [0.0; 4],
        data_rows: 0,
        data: Vec::new(),
    });

    // Mid-run in-place particle update: expand radius, shift height/phase, move pivot, boost power.
    scene.add_edits(
        6,
        vec![Edit::UpdateParticles {
            particles: ring,
            params: vec![1.35, 1.05, 0.095, 0.45],
            position: Vec3::new(0.12, 0.08, -0.22),
            power: 2.0,
            custom: [0.24, 1.1, 0.0, 0.0],
        }],
    );

    scene
}

const COMPARE_INST_SHADER_WGSL: &str = r#"
fn mf_compare_inst(i: MatIn, m: Material, base: MatOut) -> MatOut {
    var o = base;
    o.emissive = vec3<f32>(i.custom.x, i.custom.y, i.custom.z) * 18.0;
    o.roughness = clamp(i.custom.w, 0.12, 0.92);
    return o;
}
"#;

/// Covers `ThreeRtInstancedMesh` (per-instance matrices, colors, custom data read by a WGSL
/// material function, and in-place `UpdateInstances` edits), `ThreeRtSway` driven by Bevy `Time`,
/// and `ThreeRtPickRequests` / `ThreeRtPickResults` hitting both regular and instanced geometry.
fn instanced_sway() -> Scene {
    let mut scene = Scene::new(
        "instanced_sway",
        "GPU-instanced meshes with per-instance color/customData, wind sway over Time, and ray picking",
        Sky::Gradient {
            zenith: Rgb::Srgb(34, 62, 122),
            horizon: Rgb::Srgb(166, 190, 218),
            ground: Rgb::Srgb(46, 44, 40),
            intensity: 95.0,
            horizon_exponent: Some(2.0),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 1.9, 6.4),
            target: Vec3::new(0.0, 0.9, 0.0),
            fov_deg: 42.0,
            near: 0.1,
            far: 100.0,
            ev100: 7.4,
            ..Camera::default()
        },
    )
    .with_frame_dt(1.0 / 30.0);

    scene.add_shader(ShaderFn {
        name: "compare_inst",
        code: COMPARE_INST_SHADER_WGSL,
        helpers: "",
    });

    let ground_shape = scene.add_shape(Shape::GroundPlane {
        width: 28.0,
        depth: 28.0,
    });
    let post_shape = scene.add_shape(Shape::Box {
        width: 0.72,
        height: 1.8,
        depth: 0.72,
    });
    let inst_shape = scene.add_shape(Shape::Box {
        width: 0.54,
        height: 1.7,
        depth: 0.54,
    });

    let floor_mat = scene.add_material(Material {
        name: "inst_floor",
        color: Rgb::Srgb(148, 150, 154),
        roughness: 0.78,
        ..Default::default()
    });
    let post_mat = scene.add_material(Material {
        name: "wind_post_mat",
        color: Rgb::Srgb(218, 96, 62),
        roughness: 0.35,
        ..Default::default()
    });
    let inst_mat = scene.add_material(Material {
        name: "inst_pillar_mat",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.4,
        material_fn: Some(MaterialFn {
            name: "compare_inst",
            params: Vec::new(),
        }),
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground_shape, floor_mat, Vec3::ZERO));
    scene.add_object(
        Object::new("wind_post", post_shape, post_mat, Vec3::new(-2.1, 0.9, 0.0)).with_sway(Sway {
            direction: 0.35,
            strength: 0.14,
            frequency: 1.5,
            stiffness: 0.55,
            phase: Some(0.4),
        }),
    );

    let initial_matrices = vec![
        Mat4::from_translation(Vec3::new(-0.9, 0.85, -0.5)),
        Mat4::from_translation(Vec3::new(0.0, 0.85, 0.0)),
        Mat4::from_translation(Vec3::new(0.95, 0.85, -0.3)),
        Mat4::from_translation(Vec3::new(1.85, 0.85, 0.25)),
        Mat4::from_translation(Vec3::new(-0.45, 0.85, -1.55)),
    ];
    let initial_colors = vec![
        [0.18, 0.52, 0.85],
        [0.20, 0.76, 0.42],
        [0.90, 0.72, 0.18],
        [0.74, 0.28, 0.82],
        [0.86, 0.32, 0.34],
    ];
    let initial_custom = vec![
        [0.05, 0.12, 0.28, 0.20],
        [0.08, 0.22, 0.10, 0.35],
        [0.32, 0.22, 0.04, 0.50],
        [0.24, 0.08, 0.30, 0.65],
        [0.28, 0.06, 0.08, 0.82],
    ];

    let grid = scene.add_instanced(InstancedMesh {
        name: "pillar_grid",
        shape: inst_shape,
        material: inst_mat,
        capacity: 8,
        count: Some(5),
        matrices: initial_matrices,
        colors: Some(initial_colors),
        custom: Some(initial_custom),
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
        cast_shadow: true,
        sway: Some(Sway {
            direction: 0.0,
            strength: 0.10,
            frequency: 1.8,
            stiffness: 0.45,
            phase: None,
        }),
    });

    scene.add_light(Light::Directional {
        name: "sun_key",
        color: Rgb::Srgb(255, 246, 232),
        illuminance: 2600.0,
        position: Vec3::new(4.5, 6.5, 4.0),
        target: Vec3::new(0.0, 0.8, 0.0),
        cast_shadow: true,
        is_sun: false,
    });

    // Mid-run in-place instance edit: grow active count from 5 to 7 and refresh colors/custom.
    let updated_matrices = vec![
        Mat4::from_scale_rotation_translation(
            Vec3::new(1.0, 0.9, 1.0),
            Quat::from_rotation_y(0.25),
            Vec3::new(-0.95, 0.78, -0.45),
        ),
        Mat4::from_translation(Vec3::new(0.0, 0.85, 0.0)),
        Mat4::from_scale_rotation_translation(
            Vec3::new(1.0, 1.12, 1.0),
            Quat::from_rotation_y(-0.3),
            Vec3::new(1.0, 0.95, -0.25),
        ),
        Mat4::from_translation(Vec3::new(1.9, 0.85, 0.2)),
        Mat4::from_translation(Vec3::new(-0.45, 0.85, -1.55)),
        Mat4::from_translation(Vec3::new(0.65, 0.85, -1.55)),
        Mat4::from_translation(Vec3::new(1.65, 0.85, -1.45)),
    ];
    let updated_colors = vec![
        [0.16, 0.64, 0.90],
        [0.24, 0.82, 0.44],
        [0.95, 0.62, 0.16],
        [0.82, 0.24, 0.72],
        [0.88, 0.34, 0.32],
        [0.22, 0.82, 0.80],
        [0.92, 0.86, 0.26],
    ];
    let updated_custom = vec![
        [0.06, 0.20, 0.36, 0.18],
        [0.10, 0.30, 0.14, 0.30],
        [0.42, 0.18, 0.04, 0.42],
        [0.32, 0.08, 0.38, 0.56],
        [0.34, 0.08, 0.08, 0.70],
        [0.06, 0.32, 0.32, 0.28],
        [0.36, 0.32, 0.06, 0.48],
    ];
    scene.add_edits(
        6,
        vec![Edit::UpdateInstances {
            instanced: grid,
            count: Some(7),
            matrices: updated_matrices,
            colors: Some(updated_colors),
            custom: Some(updated_custom),
        }],
    );

    // Center ray hits instance #1 of `pillar_grid`; left ray hits `wind_post`; bottom hits `ground`.
    scene.add_pick_check(PickCheck {
        uv: Vec2::new(0.5, 0.5),
        expect_name: Some("pillar_grid"),
        expect_instance: Some(1),
    });
    scene.add_pick_check(PickCheck {
        uv: Vec2::new(0.24, 0.5),
        expect_name: Some("wind_post"),
        expect_instance: None,
    });
    scene.add_pick_check(PickCheck {
        uv: Vec2::new(0.5, 0.90),
        expect_name: Some("ground"),
        expect_instance: None,
    });

    scene
}

const COMPARE_POST_GRADE_WGSL: &str = r#"
fn post_compare_grade(c_in: vec3<f32>, i: PostIn, p: array<vec4<f32>, 8>) -> vec3<f32> {
    let radial = length(i.uv - vec2<f32>(0.5, 0.5));
    let tint = mix(vec3<f32>(1.0), p[0].rgb, clamp(radial * p[0].w, 0.0, 1.0));
    return c_in * tint;
}
"#;

/// Covers `ThreeRtPostProcess` (custom `post_*` WGSL shader, tonemapper, color grading, bloom,
/// vignette, chromatic aberration, lens flare, and live `SetCameraPost` edits),
/// `ThreeRtSky::Gradient` with `ThreeRtSkyGlow` + textured `ThreeRtSkyClouds`, and
/// `ThreeRtStreamTextures` updated in place via `LiveCore::write_stream`.
fn post_and_sky() -> Scene {
    let initial_post = PostProcess {
        tonemapper: Some(ToneOperator::Agx),
        color_grading: Some(ColorGrading {
            white_temp: Some(6100.0),
            saturation: Some([1.08, 1.05, 1.02]),
            contrast: Some([1.04, 1.04, 1.04]),
            ..ColorGrading::default()
        }),
        bloom: Some(Bloom {
            intensity: Some(0.18),
            threshold: Some(1.0),
            size_scale: Some(1.1),
        }),
        vignette: Some(0.24),
        chromatic_aberration: Some(0.003),
        lens_flare: Some(LensFlare {
            intensity: Some(0.08),
            threshold: Some(1.4),
            ghost_dispersal: Some(0.35),
            halo_radius: Some(0.45),
            chroma_shift: Some(0.01),
        }),
        shaders: Some(vec![PostShader {
            id: "compare_grade",
            params: vec![1.04, 0.96, 1.14, 1.25],
        }]),
    };

    let mut scene = Scene::new(
        "post_and_sky",
        "Custom post_* shader, tonemapper/grading/bloom/flare edits, gradient glow+clouds, and live stream texture",
        Sky::Gradient {
            zenith: Rgb::Srgb(16, 28, 68),
            horizon: Rgb::Srgb(92, 118, 162),
            ground: Rgb::Srgb(22, 24, 30),
            intensity: 65.0,
            horizon_exponent: Some(2.4),
            glow: Some(SkyGlow {
                color: Rgb::Srgb(255, 146, 86),
                intensity: 1.4,
                height: 0.16,
                width: Some(2.6),
                power: Some(3.0),
            }),
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 1.35, 5.2),
            target: Vec3::new(0.0, 1.35, -0.5),
            fov_deg: 46.0,
            near: 0.1,
            far: 120.0,
            ev100: 7.2,
            post: initial_post,
            ..Camera::default()
        },
    )
    .with_thresholds(Thresholds::CURVED);

    let cloud_tex = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::R8Unorm,
        wrap: true,
        rgba: cloud_mask_rgba(128),
        stream_name: None,
    });
    if let Sky::Gradient { ref mut clouds, .. } = scene.sky {
        *clouds = Some(SkyClouds {
            coverage: 0.58,
            color: Rgb::Srgb(236, 178, 148),
            scale: 1.35,
            seed: 2.5,
            map: Some(cloud_tex),
            threshold: Some([0.28, 0.78]),
            gain: Some(1.15),
            projection: Some(1.2),
            bias: Some(0.08),
            fade: Some(0.25),
        });
    }

    let stream_tex = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::Rgba8Srgb,
        wrap: false,
        rgba: stream_pattern_rgba(128, false),
        stream_name: Some("live_panel"),
    });

    scene.add_post_fn(ShaderFn {
        name: "compare_grade",
        code: COMPARE_POST_GRADE_WGSL,
        helpers: "",
    });

    let ground = scene.add_shape(Shape::GroundPlane {
        width: 30.0,
        depth: 30.0,
    });
    let panel = scene.add_shape(Shape::Quad {
        width: 2.1,
        height: 1.4,
    });
    let sphere = scene.add_shape(Shape::Sphere {
        radius: 0.45,
        sectors: 32,
        stacks: 20,
    });
    let beacon = scene.add_shape(Shape::Box {
        width: 0.36,
        height: 0.36,
        depth: 0.36,
    });

    let floor_mat = scene.add_material(Material {
        name: "post_floor",
        color: Rgb::Srgb(72, 76, 86),
        roughness: 0.32,
        ..Default::default()
    });
    let panel_mat = scene.add_material(Material {
        name: "stream_panel_mat",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.45,
        base_color_texture: Some(stream_tex),
        ..Default::default()
    });
    let chrome_mat = scene.add_material(Material {
        name: "chrome_ball",
        color: Rgb::Srgb(230, 232, 238),
        metalness: 0.96,
        roughness: 0.08,
        ..Default::default()
    });
    let beacon_mat = scene.add_material(Material {
        name: "bloom_beacon",
        color: Rgb::Linear([1.0, 0.9, 0.7]),
        roughness: 0.2,
        emissive: [850.0, 420.0, 120.0],
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground, floor_mat, Vec3::ZERO));
    scene.add_object(Object::new(
        "stream_panel",
        panel,
        panel_mat,
        Vec3::new(-0.95, 1.1, -0.4),
    ));
    scene.add_object(Object::new(
        "chrome_sphere",
        sphere,
        chrome_mat,
        Vec3::new(1.15, 0.65, 0.25),
    ));
    scene.add_object(Object::new(
        "bloom_beacon",
        beacon,
        beacon_mat,
        Vec3::new(1.45, 1.65, -0.8),
    ));

    scene.add_light(Light::Directional {
        name: "key_sun",
        color: Rgb::Srgb(255, 224, 196),
        illuminance: 1800.0,
        position: Vec3::new(-4.0, 5.0, 4.5),
        target: Vec3::new(0.0, 1.0, -0.4),
        cast_shadow: true,
        is_sun: false,
    });

    // Mid-run live stream texture write + post-processing override switch.
    let updated_post = PostProcess {
        tonemapper: Some(ToneOperator::AcesFilmic),
        color_grading: Some(ColorGrading {
            white_temp: Some(7100.0),
            saturation: Some([1.14, 1.06, 1.08]),
            contrast: Some([1.08, 1.08, 1.08]),
            highlights_gain: Some([1.05, 1.0, 0.96]),
            ..ColorGrading::default()
        }),
        bloom: Some(Bloom {
            intensity: Some(0.28),
            threshold: Some(0.85),
            size_scale: Some(1.25),
        }),
        vignette: Some(0.32),
        chromatic_aberration: Some(0.005),
        lens_flare: Some(LensFlare {
            intensity: Some(0.14),
            threshold: Some(1.1),
            ghost_dispersal: Some(0.4),
            halo_radius: Some(0.5),
            chroma_shift: Some(0.015),
        }),
        shaders: Some(vec![PostShader {
            id: "compare_grade",
            params: vec![1.16, 0.94, 0.92, 1.4],
        }]),
    };
    scene.add_edits(
        6,
        vec![
            Edit::WriteStreamTexture {
                texture: stream_tex,
                rgba: stream_pattern_rgba(128, true),
            },
            Edit::SetCameraPost { post: updated_post },
        ],
    );

    scene
}

/// Covers Bevy `SkinnedMesh` + `MorphWeights` CPU vertex/normal deformation, live re-posing
/// via in-place `set_geometry` BLAS refit, and ray picking on the deformed surface.
fn skinned_morph() -> Scene {
    let mut scene = Scene::new(
        "skinned_morph",
        "2-bone SkinnedMesh + MorphWeights deformation with mid-run re-posing and ray pick",
        Sky::Gradient {
            zenith: Rgb::Srgb(32, 58, 112),
            horizon: Rgb::Srgb(164, 188, 214),
            ground: Rgb::Srgb(44, 42, 38),
            intensity: 90.0,
            horizon_exponent: Some(2.0),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 1.45, 5.0),
            target: Vec3::new(0.0, 1.15, 0.0),
            fov_deg: 42.0,
            near: 0.1,
            far: 100.0,
            ev100: 7.4,
            ..Camera::default()
        },
    );

    let checker = scene.add_texture(Texture {
        width: 128,
        height: 128,
        format: PixelFormat::Rgba8Srgb,
        wrap: true,
        rgba: quadrant_rgba(128),
        stream_name: None,
    });

    let ground = scene.add_shape(Shape::GroundPlane {
        width: 24.0,
        depth: 24.0,
    });
    let floor_mat = scene.add_material(Material {
        name: "skin_floor",
        color: Rgb::Srgb(138, 142, 148),
        roughness: 0.72,
        ..Default::default()
    });
    let pillar_mat = scene.add_material(Material {
        name: "flex_pillar_mat",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.34,
        base_color_texture: Some(checker),
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground, floor_mat, Vec3::ZERO));

    let height = 2.2;
    let pillar = scene.add_skinned_morph(SkinnedMorphObject {
        name: "flex_pillar",
        material: pillar_mat,
        height,
        half_width: 0.34,
        rings: 10,
        inverse_bindposes: vec![
            Mat4::IDENTITY,
            Mat4::from_translation(Vec3::new(0.0, -height * 0.5, 0.0)),
        ],
        joint_transforms: vec![
            (Vec3::ZERO, Quat::IDENTITY, Vec3::ONE),
            (
                Vec3::new(0.0, height * 0.5, 0.0),
                Quat::from_rotation_z(-0.18),
                Vec3::ONE,
            ),
        ],
        morph_weights: vec![0.25, 0.10],
        cast_shadow: true,
    });

    scene.add_light(Light::Directional {
        name: "skin_sun",
        color: Rgb::Srgb(255, 245, 228),
        illuminance: 2400.0,
        position: Vec3::new(3.8, 6.2, 4.2),
        target: Vec3::new(0.0, 1.0, 0.0),
        cast_shadow: true,
        is_sun: false,
    });

    // Mid-run re-pose: stronger bulge/stretch morphs + bend, twist, and non-uniform scale.
    scene.add_edits(
        6,
        vec![Edit::PoseSkinnedMorph {
            object: pillar,
            morph_weights: vec![0.85, 0.55],
            joint_transforms: vec![
                (Vec3::new(-0.08, 0.0, 0.0), Quat::IDENTITY, Vec3::ONE),
                (
                    Vec3::new(0.18, height * 0.52, 0.05),
                    Quat::from_rotation_z(-0.46) * Quat::from_rotation_y(0.35),
                    Vec3::new(1.18, 0.94, 0.84),
                ),
            ],
        }],
    );

    // Center ray hits the deformed `flex_pillar` after the mid-run re-pose.
    scene.add_pick_check(PickCheck {
        uv: Vec2::new(0.5, 0.55),
        expect_name: Some("flex_pillar"),
        expect_instance: None,
    });

    scene
}

const COMPARE_PDATA_PARTICLE_WGSL: &str = r#"
fn pf_compare_pdata(i: PIn, p: array<vec4<f32>, 8>) -> POut {
    let pos_sz = pdata(i, 0u);
    let wp = (i.matrix * vec4<f32>(pos_sz.xyz, 1.0)).xyz;
    let right = normalize(cross(i.fwd, i.up));
    let up = normalize(cross(right, i.fwd));
    let half = pos_sz.w;
    return POut(wp, right * half, up * half, i.rows >= 2u && half > 0.0, vec4<f32>(0.0));
}
"#;

const COMPARE_PDATA_MAT_WGSL: &str = r#"
fn mf_compare_pdata(i: MatIn, m: Material, base: MatOut) -> MatOut {
    var o = base;
    let row1 = particle_row(i, 1u);
    o.color = row1.rgb;
    o.emissive = row1.rgb * row1.w;
    return o;
}
"#;

const COMPARE_FOUNTAIN_EMIT_WGSL: &str = r#"
fn pe_compare_fountain(i: EIn, p: array<vec4<f32>, 8>) -> PState {
    var s: PState;
    s.pos = select(i.pivot, i.at, i.spawned);
    let angle = i.rand.x * 6.2831853;
    let spread = select(0.55, 0.85, i.spawned);
    s.vel = vec3<f32>(cos(angle) * spread, 2.2 + i.rand.y * 0.9, sin(angle) * spread);
    s.age = 0.0;
    s.life = 2.0;
    s.color = select(vec4<f32>(0.35, 0.78, 1.0, 1.0), i.color, i.spawned);
    s.size = select(0.08, max(i.tag, 0.08), i.spawned);
    return s;
}
"#;

const COMPARE_FOUNTAIN_UPDATE_WGSL: &str = r#"
fn pu_compare_fountain(s_in: PState, i: UIn, p: array<vec4<f32>, 8>) -> PState {
    var s = s_in;
    s.vel.y = s.vel.y - p[0].x * i.dt;
    return s;
}
"#;

/// Covers `ThreeRtGpuParticles` (stateful `pe_*`/`pu_*` program, explicit `SpawnGpuParticles`,
/// plane + voxel occupancy collision with live `SetVoxels` diff updates) and
/// `ThreeRtParticleData` (`pdata`/`particle_row` per-particle rows + `UpdateParticleData`).
///
/// Requires a hardware ray-tracing adapter because `ThreeRT` only builds particle passes on HWRT.
fn gpu_particles() -> Scene {
    let mut scene = Scene::new(
        "gpu_particles",
        "Stateful GPU particles with spawns + voxel collision and per-particle data rows (requires HWRT)",
        Sky::Gradient {
            zenith: Rgb::Srgb(16, 24, 48),
            horizon: Rgb::Srgb(52, 68, 102),
            ground: Rgb::Srgb(14, 16, 22),
            intensity: 34.0,
            horizon_exponent: Some(2.2),
            glow: None,
            clouds: None,
        },
        Camera {
            position: Vec3::new(0.0, 2.2, 5.6),
            target: Vec3::new(0.0, 1.0, -0.2),
            fov_deg: 44.0,
            ev100: 7.4,
            ..Camera::default()
        },
    )
    .with_frame_dt(1.0 / 60.0)
    .with_requires_hwrt(true);

    scene.add_particle_fn(ShaderFn {
        name: "compare_pdata",
        code: COMPARE_PDATA_PARTICLE_WGSL,
        helpers: "",
    });
    scene.add_shader(ShaderFn {
        name: "compare_pdata",
        code: COMPARE_PDATA_MAT_WGSL,
        helpers: "",
    });
    scene.add_particle_program(ParticleProgram {
        name: "compare_fountain",
        emit: COMPARE_FOUNTAIN_EMIT_WGSL,
        update: COMPARE_FOUNTAIN_UPDATE_WGSL,
        helpers: "",
    });

    let ground = scene.add_shape(Shape::GroundPlane {
        width: 24.0,
        depth: 24.0,
    });
    let floor_mat = scene.add_material(Material {
        name: "gp_floor",
        color: Rgb::Srgb(72, 78, 88),
        roughness: 0.72,
        ..Default::default()
    });
    let pdata_mat = scene.add_material(Material {
        name: "pdata_mat",
        color: Rgb::Linear([1.0, 1.0, 1.0]),
        roughness: 0.35,
        emissive: [1.0, 1.0, 1.0],
        material_fn: Some(MaterialFn {
            name: "compare_pdata",
            params: Vec::new(),
        }),
        ..Default::default()
    });
    let fountain_mat = scene.add_material(Material {
        name: "fountain_mat",
        color: Rgb::Linear([0.85, 0.92, 1.0]),
        roughness: 0.25,
        emissive: [28.0, 42.0, 64.0],
        ..Default::default()
    });

    scene.add_object(Object::new("ground", ground, floor_mat, Vec3::ZERO));

    // Voxel bumper slab underneath the fountain for `collide.voxels` occupancy collisions.
    let mut initial_voxels = Vec::new();
    for x in -3..=3 {
        for z in -3..=3 {
            initial_voxels.push(VoxelEdit {
                x,
                y: 0,
                z,
                material: 1,
            });
        }
    }
    let vox_id = scene.add_voxels(VoxelObject {
        name: "collision_pad",
        voxel_size: 0.25,
        origin: Vec3::new(0.0, 0.0, -0.2),
        palette: vec![VoxelMaterial {
            color: Rgb::Srgb(122, 134, 152),
            roughness: 0.65,
            metallic: 0.0,
            emissive: [0.0; 3],
        }],
        voxels: initial_voxels,
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
        cast_shadow: true,
    });

    let pdata_initial = vec![
        [-1.3, 1.35, -0.4, 0.14],
        [0.95, 0.25, 0.15, 36.0],
        [-0.75, 1.55, -0.4, 0.14],
        [0.20, 0.85, 0.35, 36.0],
        [0.75, 1.55, -0.4, 0.14],
        [0.22, 0.45, 0.95, 36.0],
        [1.3, 1.35, -0.4, 0.14],
        [0.92, 0.78, 0.18, 36.0],
    ];
    let pdata_sys = scene.add_particles(ParticleSystem {
        name: "data_orbs",
        count: 4,
        emitter: "compare_pdata",
        params: Vec::new(),
        material: pdata_mat,
        emitter_area: 0.05,
        position: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
        cast_shadow: false,
        power: 1.0,
        custom: [0.0; 4],
        data_rows: 2,
        data: pdata_initial,
    });

    let fountain = scene.add_gpu_particles(GpuParticleSystem {
        name: "fountain",
        capacity: 96,
        program: "compare_fountain",
        params: vec![5.8],
        material: fountain_mat,
        emitter_area: 0.02,
        rate: 120.0,
        collide: ParticleCollide {
            plane: Some(0.0),
            voxels: true,
            restitution: 0.55,
            friction: 0.25,
        },
        position: Vec3::new(0.0, 0.75, -0.2),
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
        cast_shadow: false,
        power: 1.0,
        custom: [0.0; 4],
    });

    scene.add_light(Light::Directional {
        name: "gp_key",
        color: Rgb::Srgb(255, 244, 226),
        illuminance: 2000.0,
        position: Vec3::new(3.5, 6.0, 3.5),
        target: Vec3::new(0.0, 0.8, -0.2),
        cast_shadow: true,
        is_sun: false,
    });

    // Mid-run burst spawn + voxel occupancy diff + per-particle data row update.
    scene.add_edits(
        4,
        vec![
            Edit::SpawnGpuParticles {
                gpu_particles: fountain,
                spawns: vec![
                    ParticleSpawn {
                        position: Vec3::new(-0.25, 1.1, -0.2),
                        tag: 0.11,
                        color: [1.0, 0.45, 0.2, 1.0],
                    },
                    ParticleSpawn {
                        position: Vec3::new(0.25, 1.1, -0.2),
                        tag: 0.11,
                        color: [0.35, 1.0, 0.55, 1.0],
                    },
                ],
            },
            Edit::SetVoxels {
                voxels: vox_id,
                edits: vec![
                    VoxelEdit {
                        x: 0,
                        y: 1,
                        z: 0,
                        material: 1,
                    },
                    VoxelEdit {
                        x: 1,
                        y: 1,
                        z: 0,
                        material: 1,
                    },
                ],
            },
            Edit::UpdateParticleData {
                particles: pdata_sys,
                rows: 2,
                data: vec![
                    [-1.35, 1.50, -0.35, 0.16],
                    [0.98, 0.35, 0.18, 48.0],
                    [-0.65, 1.70, -0.35, 0.16],
                    [0.24, 0.92, 0.42, 48.0],
                    [0.65, 1.70, -0.35, 0.16],
                    [0.28, 0.55, 0.98, 48.0],
                    [1.35, 1.50, -0.35, 0.16],
                    [0.96, 0.82, 0.22, 48.0],
                ],
            },
        ],
    );

    scene
}

// -------------------------------------------------------------------------------------------------
// Procedural diagnostic textures (row 0 = top of image)
// -------------------------------------------------------------------------------------------------

/// Asymmetric 4-quadrant sRGB pattern with an orientation marker in top-left.
/// Top-left: red + white dot, top-right: green, bottom-left: blue, bottom-right: yellow.
/// Any vertical UV flip or R/B swizzle causes immediate, unmistakable visual error.
fn quadrant_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let half = size / 2;
    for y in 0..size {
        for x in 0..size {
            let border = x < 4 || y < 4 || x >= size - 4 || y >= size - 4;
            let marker = (12..28).contains(&x) && (12..28).contains(&y);
            let rgb = if border {
                [32, 32, 36]
            } else if marker {
                [245, 245, 245]
            } else if y < half && x < half {
                [220, 48, 42] // top-left: red
            } else if y < half && x >= half {
                [44, 196, 72] // top-right: green
            } else if y >= half && x < half {
                [46, 108, 230] // bottom-left: blue
            } else {
                [236, 204, 44] // bottom-right: yellow
            };
            out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    out
}

/// Tileable smooth procedural cloud mask stored as canonical `[r, r, r, 255]` (`R8Unorm`).
fn cloud_mask_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let tau = core::f32::consts::TAU;
    for y in 0..size {
        let v = y as f32 / size as f32;
        for x in 0..size {
            let u = x as f32 / size as f32;
            let w1 = 0.5 + 0.5 * ops::sin(u * tau * 2.0 + ops::cos(v * tau * 2.0));
            let w2 = 0.5 + 0.5 * ops::cos(v * tau * 3.0 - u * tau);
            let m = (0.6 * w1 + 0.4 * w2).clamp(0.0, 1.0);
            let byte = (m * 255.0).round() as u8;
            out.extend_from_slice(&[byte, byte, byte, 255]);
        }
    }
    out
}

/// Distinct initial vs updated sRGB live stream texture patterns for `post_and_sky`.
fn stream_pattern_rgba(size: u32, updated: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        let v = y as f32 / (size - 1) as f32;
        for x in 0..size {
            let u = x as f32 / (size - 1) as f32;
            let stripe = ((x / 16) + (y / 16)) % 2 == 0;
            let rgb = if updated {
                if stripe {
                    [
                        (225.0 * (0.4 + 0.6 * u)) as u8,
                        64,
                        (195.0 * (1.0 - 0.5 * v)) as u8,
                    ]
                } else {
                    [242, (190.0 * (0.5 + 0.5 * v)) as u8, 48]
                }
            } else if stripe {
                [36, (185.0 * (0.4 + 0.6 * u)) as u8, 224]
            } else {
                [26, 72, (175.0 * (0.5 + 0.5 * v)) as u8]
            };
            out.extend_from_slice(&[rgb[0], rgb[1], rgb[2], 255]);
        }
    }
    out
}

/// Alpha-masked ring texture for testing `AlphaMode::Mask`.
fn cutout_ring_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    let half = size as f32 * 0.5;
    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 + 0.5 - half) / half;
            let dy = (y as f32 + 0.5 - half) / half;
            let r = (dx * dx + dy * dy).sqrt();
            let opaque = (0.35..=0.88).contains(&r);
            let alpha = if opaque { 255 } else { 0 };
            let tint = if dy < 0.0 {
                [235, 110, 45]
            } else {
                [60, 185, 210]
            };
            out.extend_from_slice(&[tint[0], tint[1], tint[2], alpha]);
        }
    }
    out
}

/// Linear horizontal AO gradient stored as canonical `[r, r, r, 255]` (packed to `R8Unorm` on Bevy).
fn ao_gradient_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        for x in 0..size {
            let t = (x as f32 / (size - 1) as f32).clamp(0.0, 1.0);
            let band = if ((y / 16) % 2) == 0 { 1.0 } else { 0.65 };
            let v = ((0.25 + 0.75 * t) * band * 255.0).round().clamp(0.0, 255.0) as u8;
            out.extend_from_slice(&[v, v, v, 255]);
        }
    }
    out
}

/// Linear roughness stripes stored as canonical `[r, g, 0, 255]` (packed to `Rg8Unorm` on Bevy;
/// glTF/`ThreeRT` reads roughness from the G channel and metalness = 0 from the B channel).
fn roughness_stripes_rgba(size: u32) -> Vec<u8> {
    let mut out = Vec::with_capacity((size * size * 4) as usize);
    for y in 0..size {
        let rough = if ((y / 16) % 2) == 0 { 28u8 } else { 224u8 };
        for _x in 0..size {
            out.extend_from_slice(&[255, rough, 0, 255]);
        }
    }
    out
}
