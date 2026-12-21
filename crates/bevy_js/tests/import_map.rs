//! Tests for `JsImportMap` resolution, sandboxing, and TypeScript stripping.

use std::{env, fs, io, path::PathBuf, process};

use bevy_app::App;
use bevy_js::{JsImportMap, JsModule, JsPlugin, JsRuntime, JsRuntimeSettings, JsRuntimes};

#[test]
fn resolves_in_memory_bare_and_relative_imports() {
    let import_map = JsImportMap::default()
        .with_module(JsModule::name("math").from_source("export const add = (a, b) => a + b;"))
        .with_module(JsModule::name("app/helpers.js").from_source("export const scale = 10;"));

    let rt = JsRuntime::with_import_map("app/main.js", JsRuntimeSettings::default(), import_map)
        .unwrap();
    rt.load_module(JsModule::name("app/main.js").from_source(
        r#"
        import { add } from "math";
        import { scale } from "./helpers.js";
        export const result = add(2, 3) * scale;
        "#,
    ))
    .unwrap();

    assert_eq!(rt.export::<i32>("result").unwrap(), Some(50));
}

#[test]
fn resolves_mounted_dir_and_blocks_escape() {
    let root = env::temp_dir().join(format!("bevy_js_mod_test_{}", process::id()));
    let mounted = root.join("pkg");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&mounted).unwrap();
    fs::write(
        mounted.join("entry.js"),
        "import { x } from './inner.js'; export const out = x + 1;",
    )
    .unwrap();
    fs::write(mounted.join("inner.js"), "export const x = 41;").unwrap();
    fs::write(root.join("secret.js"), "export const secret = 99;").unwrap();

    let import_map = JsImportMap::default().with_dir("@pkg/", &mounted);

    let rt =
        JsRuntime::with_import_map("main.js", JsRuntimeSettings::default(), import_map.clone())
            .unwrap();
    rt.load_module(
        JsModule::name("main.js")
            .from_source("import { out } from '@pkg/entry.js'; export const value = out;"),
    )
    .unwrap();
    assert_eq!(rt.export::<i32>("value").unwrap(), Some(42));

    assert!(import_map.resolve("main.js", "@pkg/../secret.js").is_none());
    let entry_path = mounted.join("entry.js").to_string_lossy().into_owned();
    assert!(import_map.resolve(&entry_path, "../secret.js").is_none());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn plugin_uses_js_import_map_resource() {
    let mut app = App::new();
    app.insert_resource(
        JsImportMap::default()
            .with_module(JsModule::name("const").from_source("export const K = 7;")),
    )
    .add_plugins(JsPlugin::default());

    let entity = app
        .world_mut()
        .spawn(
            JsModule::name("app.js")
                .from_source("import { K } from 'const'; export const out = K * 6;"),
        )
        .id();

    app.update();
    assert_eq!(
        app.world()
            .non_send::<JsRuntimes>()
            .get(entity)
            .unwrap()
            .export::<i32>("out")
            .unwrap(),
        Some(42)
    );
}

#[test]
fn strips_typescript_in_entry_and_imported_modules() {
    let import_map = JsImportMap::default()
        .with_module(JsModule::name("types/greet.ts").from_source(
            "export function greet(name: string): string { return `hello ${name}`; }",
        ));
    let rt =
        JsRuntime::with_import_map("app.ts", JsRuntimeSettings::default(), import_map).unwrap();
    rt.load_module(JsModule::name("app.ts").from_source(
        r#"
        import { greet } from "types/greet.ts";
        interface Boxed { text: string; }
        const boxed: Boxed = { text: greet("bevy") };
        export const message: string = boxed.text;
        "#,
    ))
    .unwrap();
    assert_eq!(
        rt.export::<String>("message").unwrap().as_deref(),
        Some("hello bevy")
    );
}

#[test]
fn longest_prefix_wins_for_nested_mounts() {
    let root = env::temp_dir().join(format!("bevy_js_nested_test_{}", process::id()));
    let base_dir = root.join("base");
    let sub_dir = root.join("sub");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(&base_dir).unwrap();
    fs::create_dir_all(&sub_dir).unwrap();
    fs::write(base_dir.join("a.js"), "export const which = 'base';").unwrap();
    fs::write(sub_dir.join("a.js"), "export const which = 'sub';").unwrap();

    let mut import_map = JsImportMap::default();
    import_map.add_dir("lib/", &base_dir);
    import_map.add_dir("lib/sub/", &sub_dir);

    let rt =
        JsRuntime::with_import_map("main.js", JsRuntimeSettings::default(), import_map).unwrap();
    rt.load_module(
        JsModule::name("main.js").from_source(
            "import { which as w1 } from 'lib/a.js'; import { which as w2 } from 'lib/sub/a.js'; export const out = w1 + ':' + w2;",
        ),
    )
    .unwrap();
    assert_eq!(
        rt.export::<String>("out").unwrap().as_deref(),
        Some("base:sub")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn compiles_tsx_using_automatic_jsx_runtime() {
    let import_map = JsImportMap::default().with_module(
        JsModule::name("bevy/ui/jsx-runtime").from_source(
            "export function jsx(type, props) { return { type, props }; } export const jsxs = jsx; export const Fragment = 'Fragment';",
        ),
    );
    let rt =
        JsRuntime::with_import_map("app.tsx", JsRuntimeSettings::default(), import_map).unwrap();
    rt.load_module(JsModule::name("app.tsx").from_source(
        r#"
        const View = "View";
        const tree = <View id="root">hello</View>;
        export const tag: string = tree.type;
        export const id: string = tree.props.id;
        export const child: string = tree.props.children;
        "#,
    ))
    .unwrap();
    assert_eq!(rt.export::<String>("tag").unwrap().as_deref(), Some("View"));
    assert_eq!(rt.export::<String>("id").unwrap().as_deref(), Some("root"));
    assert_eq!(
        rt.export::<String>("child").unwrap().as_deref(),
        Some("hello")
    );
}

#[test]
fn from_file_loads_multi_file_module() {
    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    let root = TempDir(env::temp_dir().join(format!("bevy_js_from_file_{}", process::id())));
    let app_dir = root.0.join("app");
    let nested = app_dir.join("nested");
    let _ = fs::remove_dir_all(&root.0);
    fs::create_dir_all(&nested).unwrap();

    fs::write(
        app_dir.join("math.ts"),
        r#"
export let offset: number = 10;
export function bump(delta: number): void {
  offset += delta;
}
export function add(a: number, b: number): number {
  return a + b + offset;
}
"#,
    )
    .unwrap();
    fs::write(
        nested.join("format.js"),
        r#"
import { offset } from "../math.ts";
export function formatResult(value) {
  return `total=${value}@${offset}`;
}
"#,
    )
    .unwrap();
    fs::write(
        app_dir.join("main.ts"),
        r#"
import { add, bump } from "./math.ts";
import { formatResult } from "./nested/format.js";
bump(5);
export const sum: number = add(20, 7);
export const summary: string = formatResult(sum);
"#,
    )
    .unwrap();
    fs::write(root.0.join("secret.js"), "export const nope = 1;").unwrap();

    let missing = JsModule::from_file(app_dir.join("missing.ts")).unwrap_err();
    assert_eq!(missing.kind(), io::ErrorKind::NotFound);

    let entry = app_dir.join("main.ts");
    let module = JsModule::from_file(&entry).unwrap();
    assert_eq!(module.name, entry.to_string_lossy());

    let mut app = App::new();
    app.insert_resource(JsImportMap::default().with_dir("@app/", &app_dir))
        .add_plugins(JsPlugin::default());

    let entity = app.world_mut().spawn(module).id();
    app.update();

    let runtimes = app.world().non_send::<JsRuntimes>();
    let rt = runtimes.get(entity).unwrap();
    assert_eq!(rt.export::<i32>("sum").unwrap(), Some(42));
    assert_eq!(
        rt.export::<String>("summary").unwrap().as_deref(),
        Some("total=42@15")
    );
    assert!(app
        .world()
        .resource::<JsImportMap>()
        .resolve(&entry.to_string_lossy(), "../secret.js")
        .is_none());
}
