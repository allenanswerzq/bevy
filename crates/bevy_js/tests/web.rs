//! Tests for `JsWebExtension` & `JsWebPlugin`.

use std::fs;

use bevy_app::App;
use bevy_js::{
    JsModule, JsPlugin, JsRuntime, JsRuntimeSettings, JsRuntimes, JsWebExtension, JsWebPlugin,
};

#[test]
fn timers_raf_events_and_pluggable_canvas() {
    let rt = JsRuntime::new("web.js", JsRuntimeSettings::default()).unwrap();
    rt.install_extension(&JsWebExtension::new()).unwrap();
    rt.load_module(JsModule::name("web.js").from_source(
        r#"
        export let rafCount = 0;
        export let keyPressed = "";
        export let ctxTag = "";

        globalThis.__bevyCanvasContexts["mock"] = (canvas) => ({ tag: `mock:${canvas.width}x${canvas.height}` });
        const canvas = document.createElement("canvas");
        canvas.width = 320;
        canvas.height = 200;
        ctxTag = canvas.getContext("mock").tag;

        window.addEventListener("keydown", (e) => { keyPressed = e.key; });
        requestAnimationFrame(() => { rafCount += 1; });
        "#,
    ))
    .unwrap();

    JsWebExtension::dispatch_event(&rt, "keydown", r#"{"key":"Space","code":"Space"}"#).unwrap();
    JsWebExtension::tick(&rt, 320, 200, 1.0, 16.0).unwrap();

    assert_eq!(rt.export::<i32>("rafCount").unwrap(), Some(1));
    assert_eq!(
        rt.export::<String>("keyPressed").unwrap().as_deref(),
        Some("Space")
    );
    assert_eq!(
        rt.export::<String>("ctxTag").unwrap().as_deref(),
        Some("mock:320x200")
    );
}

#[test]
fn fetch_supports_data_blob_and_sandboxed_assets() {
    let root = std::env::temp_dir().join(format!("bevy_js_web_test_{}", std::process::id()));
    let assets = root.join("assets");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&assets).unwrap();
    fs::write(assets.join("hello.txt"), "hello bevy").unwrap();
    fs::write(root.join("secret.txt"), "nope").unwrap();

    let rt = JsRuntime::new("fetch.js", JsRuntimeSettings::default()).unwrap();
    rt.install_extension(&JsWebExtension::new().with_assets_dir(&assets))
        .unwrap();
    rt.load_module(JsModule::name("fetch.js").from_source(
        r#"
        export let localText = "";
        export let blockedStatus = 0;
        export let blobText = "";
        export let dataText = "";

        const r1 = await fetch("hello.txt");
        localText = await r1.text();

        const r2 = await fetch("../secret.txt");
        blockedStatus = r2.status;

        const url = URL.createObjectURL(new Blob(["from-blob"]));
        blobText = await (await fetch(url)).text();
        URL.revokeObjectURL(url);

        dataText = await (await fetch("data:text/plain;base64," + btoa("from-data"))).text();
        "#,
    ))
    .unwrap();

    assert_eq!(
        rt.export::<String>("localText").unwrap().as_deref(),
        Some("hello bevy")
    );
    assert_eq!(rt.export::<i32>("blockedStatus").unwrap(), Some(404));
    assert_eq!(
        rt.export::<String>("blobText").unwrap().as_deref(),
        Some("from-blob")
    );
    assert_eq!(
        rt.export::<String>("dataText").unwrap().as_deref(),
        Some("from-data")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn js_web_plugin_drives_raf_in_ecs() {
    let mut app = App::new();
    app.add_plugins((JsWebPlugin::new(), JsPlugin::default()));

    let entity = app
        .world_mut()
        .spawn(JsModule::name("raf.ts").from_source(
            r#"
            export let ticks: number = 0;
            function loop() {
              ticks += 1;
              requestAnimationFrame(loop);
            }
            requestAnimationFrame(loop);
            "#,
        ))
        .id();

    app.update();
    app.update();

    let ticks = app
        .world()
        .non_send::<JsRuntimes>()
        .get(entity)
        .unwrap()
        .export::<i32>("ticks")
        .unwrap();
    assert_eq!(ticks, Some(2));
}
