//! Core tests for `bevy_js`.

use core::time::Duration;

use bevy_app::App;
use bevy_js::{
    rquickjs::{self, Ctx, Function},
    JsAppExt, JsError, JsExtension, JsExtensionData, JsModule, JsModuleError, JsPlugin, JsRuntime,
    JsRuntimeSettings, JsRuntimes,
};

struct AnswerExtension;

impl JsExtension for AnswerExtension {
    fn name(&self) -> &str {
        "answer"
    }

    fn install<'js>(&self, ctx: &Ctx<'js>, data: &mut JsExtensionData) -> rquickjs::Result<()> {
        data.insert(42u32);
        ctx.globals()
            .set("answer", Function::new(ctx.clone(), || 42u32)?)
    }
}

#[test]
fn extension_and_exports() {
    let rt = JsRuntime::new("test.js", JsRuntimeSettings::default()).unwrap();
    rt.install_extension(&AnswerExtension).unwrap();
    rt.load_module(JsModule::name("test.js").from_source("export const v = answer() + 8;"))
        .unwrap();

    assert_eq!(rt.with_extension_data::<u32, _>(|v| *v), Some(42));
    assert_eq!(rt.export::<i32>("v").unwrap(), Some(50));
}

#[test]
fn time_limit_stops_infinite_loop() {
    let settings = JsRuntimeSettings {
        step_time_limit: Duration::from_millis(20),
        ..JsRuntimeSettings::default()
    };
    let rt = JsRuntime::new("loop.js", settings).unwrap();
    let err = rt.eval::<()>("while (true) {}").unwrap_err();
    assert!(matches!(err, JsError::Timeout(_)));
}

#[test]
fn ecs_lifecycle_update_reload_error() {
    let mut app = App::new();
    // Registering an extension *before* JsPlugin must be preserved.
    app.add_js_extension(AnswerExtension)
        .add_plugins(JsPlugin::default());

    let entity = app
        .world_mut()
        .spawn(
            JsModule::name("tick.js")
                .from_source("export let n = 0; export function update() { n += answer(); }"),
        )
        .id();

    app.update();
    app.update();
    let runtimes = app.world().non_send::<JsRuntimes>();
    assert_eq!(runtimes.len(), 1);
    assert_eq!(
        runtimes.get(entity).unwrap().export::<i32>("n").unwrap(),
        Some(84)
    );

    app.world_mut()
        .entity_mut(entity)
        .insert(JsModule::name("bad.js").from_source("throw new Error('fail');"));
    app.update();
    assert!(app.world().get::<JsModuleError>(entity).is_some());
}

#[test]
fn prelude_does_not_leak_globals() {
    let rt = JsRuntime::new("clean.js", JsRuntimeSettings::default()).unwrap();
    let ok: bool = rt
        .eval(
            r#"typeof fmt === "undefined" && typeof __bevy_log === "undefined" && typeof console.log === "function" && typeof performance.now() === "number""#,
        )
        .unwrap();
    assert!(ok);
}
