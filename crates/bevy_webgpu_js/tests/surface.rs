//! ECS tests for Step 5B-1: `WebGpuSurface` -> `WebGpuSurfaceImage(Handle<Image>)`.

use bevy_app::App;
use bevy_asset::Assets;
use bevy_image::Image;
use bevy_js::JsModule;
use bevy_webgpu_js::{WebGpuJsPlugin, WebGpuSurface, WebGpuSurfaceImage};
use wgpu::TextureUsages;

#[test]
fn plugin_creates_and_resizes_gpu_surface_image() {
    let mut app = App::new();
    app.init_resource::<Assets<Image>>()
        .add_plugins(WebGpuJsPlugin::default());

    let entity = app
        .world_mut()
        .spawn(WebGpuSurface::new(
            JsModule::name("scene.ts").source("export {};"),
            256,
            128,
        ))
        .id();

    app.update();

    let handle = app
        .world()
        .get::<WebGpuSurfaceImage>(entity)
        .unwrap()
        .0
        .clone();
    {
        let images = app.world().resource::<Assets<Image>>();
        let image = images.get(&handle).unwrap();
        assert_eq!((image.width(), image.height()), (256, 128));
        assert!(image.texture_descriptor.usage.contains(
            TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_SRC
        ));
    }

    // Mutating dimensions resizes the same Handle<Image> in place.
    app.world_mut()
        .get_mut::<WebGpuSurface>(entity)
        .unwrap()
        .width = 512;
    app.update();

    let images = app.world().resource::<Assets<Image>>();
    let image = images.get(&handle).unwrap();
    assert_eq!((image.width(), image.height()), (512, 128));
}

#[test]
fn webgpu_camera_disables_double_tonemapping_and_msaa() {
    use bevy_render::view::{DebandDither, Msaa, Tonemapping};
    use bevy_webgpu_js::WebGpuCamera;

    let mut app = App::new();
    app.init_resource::<Assets<Image>>()
        .add_plugins(WebGpuJsPlugin::default());

    let cam = app
        .world_mut()
        .spawn(WebGpuCamera::new(
            JsModule::name("cam.ts").source("export {};"),
        ))
        .id();

    app.update();

    assert_eq!(app.world().get::<Msaa>(cam), Some(&Msaa::Off));
    assert_eq!(
        app.world().get::<Tonemapping>(cam),
        Some(&Tonemapping::None)
    );
    assert_eq!(
        app.world().get::<DebandDither>(cam),
        Some(&DebandDither::Disabled)
    );
}
