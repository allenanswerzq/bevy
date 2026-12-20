//! Headless GPU integration tests for `bevy_webgpu_js`.

use bevy_canvas2d::Canvas2dJsExtension;
use bevy_js::{JsModule, JsRuntime, JsRuntimeSettings, JsWebExtension};
use bevy_webgpu_js::WebGpuJsExtension;

fn try_headless_gpu() -> Option<(wgpu::Adapter, wgpu::Device, wgpu::Queue)> {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::PRIMARY;
    let instance = wgpu::Instance::new(desc);
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("bevy_webgpu_js_test"),
        ..Default::default()
    }))
    .ok()?;
    Some((adapter, device, queue))
}

#[test]
fn renders_wgsl_fullscreen_triangle_and_keeps_globals_clean() {
    let Some((adapter, device, queue)) = try_headless_gpu() else {
        return; // Skip gracefully on headless machines with no GPU adapter.
    };

    let rt = JsRuntime::new("tri.ts", JsRuntimeSettings::default()).unwrap();
    rt.install_extension(&JsWebExtension::new()).unwrap();
    rt.install_extension(&WebGpuJsExtension::new(adapter, device, queue, 32, 32))
        .unwrap();

    rt.load_module(JsModule::name("tri.ts").from_source(
        r#"
        export const cleanGlobals: boolean = typeof globalThis.__native_gpu === "undefined";

        const canvas = document.createElement("canvas");
        canvas.width = 32;
        canvas.height = 32;
        const ctx = canvas.getContext("webgpu");
        const adapter = await navigator.gpu.requestAdapter();
        const device = await adapter.requestDevice();
        const format = navigator.gpu.getPreferredCanvasFormat();
        ctx.configure({ device, format, alphaMode: "opaque" });

        const shader = device.createShaderModule({
          code: `
            @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
              var pos = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
              return vec4<f32>(pos[i], 0.0, 1.0);
            }
            @fragment fn fs() -> @location(0) vec4<f32> {
              return vec4<f32>(0.0, 1.0, 0.0, 1.0);
            }
          `,
        });

        const pipeline = device.createRenderPipeline({
          layout: "auto",
          vertex: { module: shader, entryPoint: "vs" },
          fragment: { module: shader, entryPoint: "fs", targets: [{ format }] },
        });

        const encoder = device.createCommandEncoder();
        const pass = encoder.beginRenderPass({
          colorAttachments: [{
            view: ctx.getCurrentTexture().createView(),
            loadOp: "clear",
            storeOp: "store",
            clearValue: { r: 0, g: 0, b: 0, a: 1 },
          }],
        });
        pass.setPipeline(pipeline);
        pass.draw(3);
        pass.end();
        device.queue.submit([encoder.finish()]);
        "#,
    ))
    .unwrap();

    assert_eq!(rt.export::<bool>("cleanGlobals").unwrap(), Some(true));
    assert!(WebGpuJsExtension::drawn_this_frame(&rt));

    let (w, h, rgba) = WebGpuJsExtension::readback_rgba8(&rt).unwrap();
    assert_eq!((w, h), (32, 32));
    // Center pixel should be pure green (0, 255, 0, 255).
    let center = ((16 * 32 + 16) * 4) as usize;
    assert_eq!(&rgba[center..center + 4], &[0, 255, 0, 255]);
}

#[test]
fn canvas2d_interop_copies_to_webgpu_texture() {
    let Some((adapter, device, queue)) = try_headless_gpu() else {
        return;
    };

    let rt = JsRuntime::new("interop.ts", JsRuntimeSettings::default()).unwrap();
    rt.install_extension(&JsWebExtension::new()).unwrap();
    rt.install_extension(&Canvas2dJsExtension).unwrap();
    rt.install_extension(&WebGpuJsExtension::new(adapter, device, queue, 16, 16))
        .unwrap();

    rt.load_module(JsModule::name("interop.ts").from_source(
        r##"
        const c2d = document.createElement("canvas");
        c2d.width = 16;
        c2d.height = 16;
        const ctx2d = c2d.getContext("2d");
        ctx2d.fillStyle = "#0000ff";
        ctx2d.fillRect(0, 0, 16, 16);

        const gpuCanvas = document.createElement("canvas");
        gpuCanvas.width = 16;
        gpuCanvas.height = 16;
        const gpuCtx = gpuCanvas.getContext("webgpu");
        const adapter = await navigator.gpu.requestAdapter();
        const device = await adapter.requestDevice();
        const format = "rgba8unorm";
        gpuCtx.configure({
          device,
          format,
          usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_DST | GPUTextureUsage.COPY_SRC,
        });

        const dstTex = gpuCtx.getCurrentTexture();
        device.queue.copyExternalImageToTexture(
          { source: c2d },
          { texture: dstTex },
          [16, 16]
        );
        "##,
    ))
    .unwrap();

    let (w, h, rgba) = WebGpuJsExtension::readback_rgba8(&rt).unwrap();
    assert_eq!((w, h), (16, 16));
    assert_eq!(&rgba[0..4], &[0, 0, 255, 255]);
}

#[test]
fn renders_vanilla_threejs_scene_if_checkout_present() {
    use bevy_js::JsImportMap;
    use core::time::Duration;
    use std::path::Path;

    let three_build = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../three.js/build");
    if !three_build.join("three.webgpu.js").is_file() {
        return;
    }
    let Some((adapter, device, queue)) = try_headless_gpu() else {
        return;
    };

    let settings = JsRuntimeSettings {
        memory_limit_bytes: 512 << 20,
        gc_threshold_bytes: 64 << 20,
        stack_limit_bytes: 8 << 20,
        start_time_limit: Duration::from_secs(15),
        step_time_limit: Duration::from_secs(5),
    };
    let import_map = JsImportMap::default()
        .with_file("three/webgpu", three_build.join("three.webgpu.js"))
        .with_file("three/tsl", three_build.join("three.tsl.js"))
        .with_file("three/core", three_build.join("three.core.js"));
    let rt = JsRuntime::with_import_map("three_cube.ts", settings, import_map).unwrap();
    rt.install_extension(&JsWebExtension::new()).unwrap();
    rt.install_extension(&Canvas2dJsExtension).unwrap();
    rt.install_extension(&WebGpuJsExtension::new(adapter, device, queue, 64, 64))
        .unwrap();

    rt.load_module(JsModule::name("three_cube.ts").from_source(
        r#"
        import * as THREE from "three/webgpu";

        const canvas = document.createElement("canvas");
        canvas.width = 64;
        canvas.height = 64;
        const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
        renderer.setSize(64, 64, false);
        await renderer.init();

        const scene = new THREE.Scene();
        scene.background = new THREE.Color(0x102040);
        const camera = new THREE.PerspectiveCamera(45, 1, 0.1, 100);
        camera.position.set(0, 0, 3);

        const cube = new THREE.Mesh(
          new THREE.BoxGeometry(1.4, 1.4, 1.4),
          new THREE.MeshBasicMaterial({ color: 0xff3322 }),
        );
        scene.add(cube);

        renderer.render(scene, camera);
        "#,
    ))
    .unwrap();

    let (w, h, rgba) = WebGpuJsExtension::readback_rgba8(&rt).unwrap();
    assert_eq!((w, h), (64, 64));
    // Center pixel hits the red cube; corner pixel hits the dark-blue background.
    let center = ((32 * 64 + 32) * 4) as usize;
    let corner = 0;
    assert!(
        rgba[center] > 200 && rgba[center + 1] < 100,
        "center={:?}",
        &rgba[center..center + 4]
    );
    assert!(
        rgba[corner + 2] > rgba[corner],
        "corner={:?}",
        &rgba[corner..corner + 4]
    );
}
