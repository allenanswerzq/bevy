//! Headless GPU verification: runs unmodified vanilla `three.js r187` `WebGPURenderer` + `TSL`
//! through `bevy_threejs::ThreeJsRuntime` and writes `/tmp/bevy_threejs_headless.png`.

use std::path::PathBuf;

use bevy_threejs::{ModuleRegistry, ThreeJsRuntime};

const SCENE_JS: &str = r#"
import * as THREE from "three/webgpu";
import { color, mix, normalWorld, positionWorld, sin } from "three/tsl";

async function main() {
  const canvas = globalThis.__bevyGpuCanvas;
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.1;
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x10141d);

  const camera = new THREE.PerspectiveCamera(42, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 2.1, 6.4);
  camera.lookAt(0, 1.35, 0);

  const hemi = new THREE.HemisphereLight(0xdbe8ff, 0x262936, 1.1);
  scene.add(hemi);

  const key = new THREE.DirectionalLight(0xfff1dc, 2.8);
  key.position.set(4, 6, 4);
  scene.add(key);

  const rim = new THREE.DirectionalLight(0x52a8ff, 1.4);
  rim.position.set(-4, 3, -3);
  scene.add(rim);

  const knotMat = new THREE.MeshStandardNodeMaterial({ metalness: 0.35, roughness: 0.28 });
  const rimMix = normalWorld.y.mul(0.5).add(0.5);
  knotMat.colorNode = mix(color(0x2d6bff), color(0xff9f43), rimMix);

  const knot = new THREE.Mesh(new THREE.TorusKnotGeometry(0.95, 0.32, 96, 24), knotMat);
  knot.position.set(0, 1.55, 0);
  scene.add(knot);

  const floorMat = new THREE.MeshStandardNodeMaterial({ roughness: 0.72, metalness: 0.08 });
  const wave = sin(positionWorld.x.mul(3.0)).mul(sin(positionWorld.z.mul(3.0))).mul(0.5).add(0.5);
  floorMat.colorNode = mix(color(0x1c212e), color(0x283042), wave);

  const floor = new THREE.Mesh(new THREE.PlaneGeometry(18, 18), floorMat);
  floor.rotation.x = -Math.PI / 2;
  scene.add(floor);

  let frame = 0;
  const step = () => {
    knot.rotation.y = 0.45 + frame * 0.15;
    knot.rotation.x = 0.25 + frame * 0.05;
    renderer.render(scene, camera);
    frame++;
    requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

main().catch((err) => {
  console.error("three.js scene failed:", err);
});
"#;

fn main() {
    tracing_subscriber::fmt().with_env_filter("info").init();
    let three_dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
            PathBuf::from(home).join("Moon/Work/three.js/build")
        });

    let width = 640u32;
    let height = 360u32;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: None,
        force_fallback_adapter: false,
        ..Default::default()
    }))
    .expect("no suitable wgpu adapter");
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        label: Some("bevy_threejs_headless"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        ..Default::default()
    }))
    .expect("failed to request wgpu device");

    let modules = ModuleRegistry::default().with_three_build_dir(&three_dir);
    let mut rt = ThreeJsRuntime::new(adapter, device, queue, width, height, modules)
        .expect("failed to create ThreeJsRuntime");

    rt.load_module("scene.js", SCENE_JS)
        .expect("failed to load three.js r187 scene");

    let mut drew = false;
    for _ in 0..4 {
        drew |= rt.step(width, height, 1.0).expect("step failed");
    }
    assert!(drew, "three.js WebGPURenderer did not draw to the canvas");

    let (w, h, rgba) = rt.readback_rgba8().expect("readback failed");
    let mut min_luma = 255u8;
    let mut max_luma = 0u8;
    for px in rgba.chunks_exact(4) {
        let luma = ((px[0] as u32 * 77 + px[1] as u32 * 150 + px[2] as u32 * 29) >> 8) as u8;
        min_luma = min_luma.min(luma);
        max_luma = max_luma.max(luma);
    }
    let out_path = "/tmp/bevy_threejs_headless.png";
    image::save_buffer(out_path, &rgba, w, h, image::ColorType::Rgba8)
        .expect("failed to save PNG");
    println!(
        "Rendered vanilla three.js r187 WebGPURenderer + TSL ({w}x{h}) -> {out_path} (luma range: {min_luma}..{max_luma})"
    );
    assert!(
        max_luma > min_luma + 30,
        "rendered image looks flat/blank (luma {min_luma}..{max_luma})"
    );
}
