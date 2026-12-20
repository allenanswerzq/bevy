//! Integration tests for `bevy_canvas2d`.

use bevy_app::App;
use bevy_asset::Assets;
use bevy_canvas2d::{
    Canvas2d, Canvas2dImage, Canvas2dPlugin, Canvas2dRegistry, CanvasOp, CanvasPaint,
};
use bevy_image::Image;
use bevy_js::{JsModule, JsPlugin, JsWebPlugin};
use bevy_text::FontCx;

#[test]
fn registry_default_allocates_one_based_ids() {
    let mut registry = Canvas2dRegistry::default();
    assert_eq!(registry.create_canvas(4, 4), 1);
    assert_eq!(registry.create_canvas(4, 4), 2);
}

#[test]
fn plugin_rasterizes_canvas_to_bevy_image_with_shared_font_cx() {
    let mut app = App::new();
    app.init_resource::<Assets<Image>>()
        .init_resource::<FontCx>()
        .add_plugins(Canvas2dPlugin);

    let entity = app
        .world_mut()
        .spawn(Canvas2d::new(
            16,
            16,
            vec![
                CanvasOp::SetFill(CanvasPaint::Solid([1.0, 0.0, 0.0, 1.0])),
                CanvasOp::FillRect(0.0, 0.0, 16.0, 16.0),
            ],
        ))
        .id();

    app.update();

    let handle = app.world().get::<Canvas2dImage>(entity).unwrap().0.clone();
    let images = app.world().resource::<Assets<Image>>();
    let image = images.get(&handle).unwrap();
    assert_eq!(image.width(), 16);
    assert_eq!(image.height(), 16);
    assert_eq!(&image.data.as_ref().unwrap()[0..4], &[255, 0, 0, 255]);
}

#[test]
fn js_extension_renders_and_hot_reloads_canvas2d_into_bevy_image() {
    let mut app = App::new();
    app.init_resource::<Assets<Image>>().add_plugins((
        JsPlugin::default(),
        JsWebPlugin::new(),
        Canvas2dPlugin,
    ));

    let entity = app
        .world_mut()
        .spawn(JsModule::name("draw.ts").from_source(
            r##"
            const canvas = document.createElement("canvas");
            canvas.width = 8;
            canvas.height = 8;
            const ctx = canvas.getContext("2d");
            requestAnimationFrame(() => {
              ctx.fillStyle = "#00ff00";
              ctx.fillRect(0, 0, 8, 8);
            });
            "##,
        ))
        .id();

    app.update();

    let handle = app.world().get::<Canvas2dImage>(entity).unwrap().0.clone();
    assert_eq!(
        &app.world()
            .resource::<Assets<Image>>()
            .get(&handle)
            .unwrap()
            .data
            .as_ref()
            .unwrap()[0..4],
        &[0, 255, 0, 255]
    );

    // Hot-reload with a different color must re-upload even though the new
    // runtime's version counter starts fresh.
    app.world_mut()
        .entity_mut(entity)
        .insert(JsModule::name("draw.ts").from_source(
            r##"
            const canvas = document.createElement("canvas");
            canvas.width = 8;
            canvas.height = 8;
            const ctx = canvas.getContext("2d");
            ctx.fillStyle = "#0000ff";
            ctx.fillRect(0, 0, 8, 8);
            "##,
        ));
    app.update();

    assert_eq!(
        &app.world()
            .resource::<Assets<Image>>()
            .get(&handle)
            .unwrap()
            .data
            .as_ref()
            .unwrap()[0..4],
        &[0, 0, 255, 255]
    );
}

#[test]
fn js_canvas2d_does_not_leak_host_globals_and_supports_path2d_and_matrix() {
    use bevy_canvas2d::Canvas2dJsExtension;
    use bevy_js::{JsRuntime, JsRuntimeSettings, JsWebExtension};

    let rt = JsRuntime::new("clean_c2d.ts", JsRuntimeSettings::default()).unwrap();
    rt.install_extension(&JsWebExtension::new()).unwrap();
    rt.install_extension(&Canvas2dJsExtension).unwrap();
    rt.load_module(JsModule::name("clean_c2d.ts").from_source(
        r##"
        export const cleanGlobals: boolean =
          typeof globalThis.__bevy === "undefined" &&
          typeof globalThis.__bee_canvas_flush === "undefined";

        const canvas = document.createElement("canvas");
        canvas.width = 4;
        canvas.height = 4;
        const ctx = canvas.getContext("2d");
        const path = new Path2D();
        path.rect(0, 0, 4, 4);
        ctx.setTransform(new DOMMatrix());
        ctx.fillStyle = "#ff0000";
        ctx.fill(path);

        export const dataUrl: string = canvas.toDataURL("image/png");
        export const formatted: string = new Intl.NumberFormat("en-US").format(12345);
        "##,
    ))
    .unwrap();

    assert_eq!(rt.export::<bool>("cleanGlobals").unwrap(), Some(true));
    assert!(rt
        .export::<String>("dataUrl")
        .unwrap()
        .unwrap()
        .starts_with("data:image/png;base64,"));
    assert_eq!(
        rt.export::<String>("formatted").unwrap().as_deref(),
        Some("12,345")
    );
    let (w, h, rgba) = Canvas2dJsExtension::read_rgba(&rt, 1).unwrap();
    assert_eq!((w, h), (4, 4));
    assert_eq!(&rgba[0..4], &[255, 0, 0, 255]);
}
