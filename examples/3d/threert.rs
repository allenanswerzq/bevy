//! Demonstrates real-time full compute path tracing in Bevy using `bevy_threert`.

use argh::FromArgs;
use bevy::{
    asset::RenderAssetUsages,
    camera_controller::free_camera::{FreeCamera, FreeCameraPlugin},
    image::{ImageAddressMode, ImageSampler, ImageSamplerDescriptor},
    math::ops,
    mesh::VertexAttributeValues,
    prelude::*,
    render::{
        render_resource::{Extent3d, TextureDimension, TextureFormat},
        view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
    },
    threert::prelude::*,
};
use std::f32::consts::PI;

/// `bevy_threert` path-tracing showcase.
#[derive(FromArgs, Resource, Clone)]
struct Args {
    /// optional path to save a verification screenshot and exit automatically.
    #[argh(option)]
    screenshot: Option<String>,
    /// number of frames to accumulate before capturing `--screenshot` (default: 24).
    #[argh(option, default = "24")]
    frames: u32,
}

const IRIDESCENT_WGSL: &str = r#"
fn mf_iridescent(i: MatIn, m: Material, base: MatOut) -> MatOut {
    var o = base;
    let ndotv = clamp(abs(dot(i.n, i.view)), 0.0, 1.0);
    let freq = max(m.mp[0].x, 1.0);
    let phase = (1.0 - ndotv) * 4.5 + i.wp.y * freq + i.time * 1.4;
    let irid = 0.5 + 0.5 * cos(phase + vec3<f32>(0.0, 2.094, 4.188));
    o.base = mix(base.base, irid, 0.78);
    o.roughness = 0.14 + 0.08 * sin(i.wp.y * freq * 2.0);
    o.metallic = 0.85;
    o.animated = true;
    return o;
}
"#;

#[derive(Component)]
struct OrbitingLantern {
    center: Vec3,
    radius: f32,
    speed: f32,
}

#[derive(Component)]
struct HudText;

#[derive(Resource, Default)]
struct ScreenshotState {
    frames_rendered: u32,
    triggered: bool,
}

fn main() {
    let args: Args = argh::from_env();

    let mut app = App::new();
    app.add_plugins((
        DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Bevy ThreeRT Path Tracing".into(),
                resolution: (1280, 720).into(),
                ..default()
            }),
            ..default()
        }),
        ThreeRtPlugin,
        FreeCameraPlugin,
    ))
    .insert_resource(args)
    .init_resource::<ScreenshotState>()
    .add_systems(Startup, setup)
    .add_systems(
        Update,
        (
            animate_lantern,
            handle_controls,
            update_hud,
            maybe_take_screenshot,
        ),
    );

    app.run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut shaders: ResMut<ThreeRtShaders>,
) {
    // Register custom WGSL material function.
    shaders.insert_material_fn("iridescent", ThreeRtShaderSource::new(IRIDESCENT_WGSL));

    // Physical atmosphere sky driven by the directional sun below.
    commands.insert_resource(ThreeRtEnvironment {
        sky: ThreeRtSky::Atmosphere {
            ground_albedo: [0.24, 0.22, 0.20],
            rayleigh_scale: 1.0,
            mie_scale: 1.1,
            mie_anisotropy: 0.78,
            sky_light_intensity: 1.0,
            dynamic: true,
            glow: None,
            horizon_glow: None,
            aerial: 0.15,
            altitude: None,
        },
        ..default()
    });

    // Procedural stone checkerboard texture for the floor.
    let floor_tex = images.add(make_checker_image(512, 8));
    let mut floor_mesh = Plane3d::default().mesh().size(28.0, 28.0).build();
    if let Some(VertexAttributeValues::Float32x2(uvs)) =
        floor_mesh.attribute_mut(Mesh::ATTRIBUTE_UV_0)
    {
        for uv in uvs {
            uv[0] *= 7.0;
            uv[1] *= 7.0;
        }
    }
    let floor_handle = meshes.add(floor_mesh);
    commands.spawn((
        Name::new("Floor"),
        ThreeRtMesh3d(floor_handle),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            base_color_texture: Some(floor_tex),
            perceptual_roughness: 0.32,
            metallic: 0.0,
            reflectance: 0.55,
            ..default()
        })),
        Transform::IDENTITY,
    ));

    // Shared primitive meshes.
    let sphere = meshes.add(Sphere::new(0.75).mesh().uv(48, 24));
    let pedestal = meshes.add(Cuboid::new(1.3, 0.22, 1.3));
    let backdrop = meshes.add(Cuboid::new(9.5, 3.6, 0.35));
    let torus = meshes.add(Torus::new(0.32, 0.72));
    let lantern_sphere = meshes.add(Sphere::new(0.24).mesh().uv(24, 16));

    let pedestal_mat = materials.add(StandardMaterial {
        base_color: Color::srgb(0.14, 0.15, 0.17),
        perceptual_roughness: 0.45,
        metallic: 0.1,
        ..default()
    });

    // Architectural backdrop wall catching bounced light and shadows.
    commands.spawn((
        Name::new("Backdrop"),
        ThreeRtMesh3d(backdrop),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.86, 0.84, 0.80),
            perceptual_roughness: 0.78,
            ..default()
        })),
        Transform::from_xyz(0.0, 1.8, -2.6),
    ));

    // 1. Matte terracotta sphere.
    spawn_display_piece(
        &mut commands,
        "MatteClay",
        Vec3::new(-3.2, 0.0, 0.0),
        &pedestal,
        &pedestal_mat,
        &sphere,
        materials.add(StandardMaterial {
            base_color: Color::srgb(0.78, 0.34, 0.24),
            perceptual_roughness: 0.86,
            metallic: 0.0,
            ..default()
        }),
    );

    // 2. Brushed gold metallic sphere.
    spawn_display_piece(
        &mut commands,
        "BrushedGold",
        Vec3::new(-1.6, 0.0, 0.0),
        &pedestal,
        &pedestal_mat,
        &sphere,
        materials.add(StandardMaterial {
            base_color: Color::srgb(0.95, 0.76, 0.36),
            perceptual_roughness: 0.20,
            metallic: 1.0,
            ..default()
        }),
    );

    // 3. Refractive glass sphere with a vivid accent pillar behind it.
    spawn_display_piece(
        &mut commands,
        "RefractiveGlass",
        Vec3::new(0.0, 0.0, 0.0),
        &pedestal,
        &pedestal_mat,
        &sphere,
        materials.add(StandardMaterial {
            base_color: Color::srgb(0.90, 0.98, 1.0),
            perceptual_roughness: 0.02,
            metallic: 0.0,
            specular_transmission: 0.96,
            ior: 1.52,
            ..default()
        }),
    );
    commands.spawn((
        Name::new("RefractionAccent"),
        ThreeRtMesh3d(meshes.add(Cuboid::new(0.55, 1.2, 0.55))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.15, 0.45, 0.85),
            perceptual_roughness: 0.35,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.6, -1.55).with_rotation(Quat::from_rotation_y(0.55)),
    ));

    // 4. Clearcoat crimson lacquer sphere.
    spawn_display_piece(
        &mut commands,
        "ClearcoatCrimson",
        Vec3::new(1.6, 0.0, 0.0),
        &pedestal,
        &pedestal_mat,
        &sphere,
        materials.add(StandardMaterial {
            base_color: Color::srgb(0.68, 0.06, 0.10),
            perceptual_roughness: 0.42,
            metallic: 0.15,
            clearcoat: 1.0,
            clearcoat_perceptual_roughness: 0.04,
            ..default()
        }),
    );

    // 5. Custom WGSL iridescent torus.
    commands.spawn((
        Name::new("IridescentPedestal"),
        ThreeRtMesh3d(pedestal),
        MeshMaterial3d(pedestal_mat),
        Transform::from_xyz(3.2, 0.11, 0.0),
    ));
    commands.spawn((
        Name::new("IridescentTorus"),
        ThreeRtMesh3d(torus),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.16,
            metallic: 0.85,
            ..default()
        })),
        ThreeRtMaterialFn::new("iridescent").with_params(vec![5.0]),
        Transform::from_xyz(3.2, 1.12, 0.0).with_rotation(Quat::from_euler(
            EulerRot::XYZ,
            1.15,
            -0.45,
            0.2,
        )),
    ));

    // Orbiting emissive lantern demonstrating live in-place transform commits.
    commands.spawn((
        Name::new("OrbitingLantern"),
        ThreeRtMesh3d(lantern_sphere),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(1.0, 0.85, 0.6),
            emissive: LinearRgba::rgb(12_000.0, 4_800.0, 1_200.0),
            ..default()
        })),
        OrbitingLantern {
            center: Vec3::new(0.0, 2.05, 0.5),
            radius: 2.8,
            speed: 0.75,
        },
        Transform::from_xyz(2.8, 2.05, 0.5),
    ));

    // Late-afternoon directional sun driving the atmosphere sky.
    commands.spawn((
        Name::new("Sun"),
        DirectionalLight {
            color: Color::srgb(1.0, 0.94, 0.84),
            illuminance: 36_000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        ThreeRtSun,
        Transform::from_xyz(8.0, 5.5, 6.0).looking_at(Vec3::ZERO, Vec3::Y),
    ));

    // Soft rectangular area fill light shining from the front-left.
    commands.spawn((
        Name::new("StudioSoftbox"),
        ThreeRtRectLight {
            color: Color::srgb(0.82, 0.90, 1.0),
            intensity: 1800.0,
            width: 2.2,
            height: 1.4,
            visible: true,
            ..default()
        },
        Transform::from_xyz(-4.8, 2.8, 3.2).looking_at(Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
    ));

    // Path-traced camera with free-fly controls.
    commands.spawn((
        Name::new("MainCamera"),
        Camera3d::default(),
        ThreeRtCamera {
            spp: 1,
            bounces: 5,
            quality: ThreeRtQuality::Native,
            preset: ThreeRtPreset::Cinematic,
            exposure: ThreeRtExposure::Auto {
                compensation: 0.0,
                min_ev100: -1.0,
                max_ev100: 15.0,
            },
            ..default()
        },
        FreeCamera {
            walk_speed: 3.5,
            run_speed: 9.0,
            ..default()
        },
        Transform::from_xyz(0.4, 2.35, 6.8).looking_at(Vec3::new(0.0, 0.95, -0.3), Vec3::Y),
    ));

    // Bevy UI HUD overlay composited directly on top of ThreeRT's path-traced output.
    commands.spawn((
        Node {
            position_type: PositionType::Absolute,
            bottom: px(12.0),
            left: px(12.0),
            padding: UiRect::axes(px(12.0), px(8.0)),
            border_radius: BorderRadius::all(px(6.0)),
            ..default()
        },
        BackgroundColor(Color::srgba(0.05, 0.06, 0.08, 0.72)),
        children![(
            HudText,
            Text::new("bevy_threert"),
            TextFont {
                font_size: FontSize::Px(11.0),
                ..default()
            },
            TextColor(Color::srgb(0.95, 0.96, 0.98)),
        )],
    ));
}

fn spawn_display_piece(
    commands: &mut Commands,
    name: &'static str,
    base_pos: Vec3,
    pedestal: &Handle<Mesh>,
    pedestal_mat: &Handle<StandardMaterial>,
    mesh: &Handle<Mesh>,
    material: Handle<StandardMaterial>,
) {
    commands.spawn((
        Name::new(format!("{name}Pedestal")),
        ThreeRtMesh3d(pedestal.clone()),
        MeshMaterial3d(pedestal_mat.clone()),
        Transform::from_translation(base_pos + Vec3::Y * 0.11),
    ));

    commands.spawn((
        Name::new(name),
        ThreeRtMesh3d(mesh.clone()),
        MeshMaterial3d(material),
        Transform::from_translation(base_pos + Vec3::Y * 0.97),
    ));
}

fn make_checker_image(size: u32, tiles: u32) -> Image {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let tile_px = (size / tiles).max(1);
    for y in 0..size {
        for x in 0..size {
            let dark = ((x / tile_px) + (y / tile_px)).is_multiple_of(2);
            let border = (x % tile_px) < 2 || (y % tile_px) < 2;
            let rgb = if border {
                [72, 74, 78]
            } else if dark {
                [112, 118, 126]
            } else {
                [218, 214, 206]
            };
            let idx = ((y * size + x) * 4) as usize;
            rgba[idx] = rgb[0];
            rgba[idx + 1] = rgb[1];
            rgba[idx + 2] = rgb[2];
            rgba[idx + 3] = 255;
        }
    }
    let mut image = Image::new(
        Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: 1,
        },
        TextureDimension::D2,
        rgba,
        TextureFormat::Rgba8UnormSrgb,
        RenderAssetUsages::default(),
    );
    image.sampler = ImageSampler::Descriptor(ImageSamplerDescriptor {
        address_mode_u: ImageAddressMode::Repeat,
        address_mode_v: ImageAddressMode::Repeat,
        ..default()
    });
    image
}

fn animate_lantern(time: Res<Time>, mut query: Query<(&OrbitingLantern, &mut Transform)>) {
    let t = time.elapsed_secs();
    for (orbit, mut transform) in &mut query {
        let angle = t * orbit.speed + PI * 0.15;
        transform.translation = orbit.center
            + Vec3::new(
                ops::cos(angle) * orbit.radius,
                ops::sin(t * 1.4) * 0.28,
                ops::sin(angle) * (orbit.radius * 0.55),
            );
    }
}

fn handle_controls(
    input: Res<ButtonInput<KeyCode>>,
    mut time: ResMut<Time<Virtual>>,
    mut camera: Single<&mut ThreeRtCamera>,
) {
    if input.just_pressed(KeyCode::KeyR) {
        camera.reset_history = true;
    }
    if input.just_pressed(KeyCode::KeyP) {
        camera.rays = !camera.rays;
    }
    if input.just_pressed(KeyCode::Digit1) {
        camera.quality = ThreeRtQuality::Native;
    }
    if input.just_pressed(KeyCode::Digit2) {
        camera.quality = ThreeRtQuality::Balanced;
    }
    if input.just_pressed(KeyCode::Digit3) {
        camera.quality = ThreeRtQuality::Performance;
    }
    if input.just_pressed(KeyCode::Space) {
        time.toggle();
    }
}

fn update_hud(camera: Single<&ThreeRtCamera>, mut text: Single<&mut Text, With<HudText>>) {
    let mode = if camera.rays {
        "Path Traced"
    } else {
        "Primary Preview"
    };
    text.0 = format!(
        "bevy_threert | {mode} | Quality: {:?} | {} spp | {} bounces\n[WASD/Mouse] Fly  [1/2/3] Quality  [P] Toggle Rays  [R] Reset  [Space] Pause",
        camera.quality, camera.spp, camera.bounces
    );
}

fn maybe_take_screenshot(
    args: Res<Args>,
    mut state: ResMut<ScreenshotState>,
    mut commands: Commands,
) {
    let Some(path) = args.screenshot.clone() else {
        return;
    };
    if state.triggered {
        return;
    }
    state.frames_rendered += 1;
    if state.frames_rendered >= args.frames.max(1) {
        state.triggered = true;
        commands
            .spawn(Screenshot::primary_window())
            .observe(save_to_disk(path))
            .observe(|_: On<ScreenshotCaptured>, mut commands: Commands| {
                commands.write_message(AppExit::Success);
            });
    }
}
