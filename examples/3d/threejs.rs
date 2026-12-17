//! Demonstrates running unmodified vanilla `three.js r187` (`WebGPURenderer` + `TSL`)
//! natively inside Bevy on Bevy's shared `wgpu` device, with Bevy UI composited on top.
//!
//! Run with:
//! `cargo run --example threejs --features bevy_threejs`

use std::path::PathBuf;

use bevy::prelude::*;
use bevy::threejs::prelude::*;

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

  window.addEventListener("resize", () => {
    camera.aspect = window.innerWidth / window.innerHeight;
    camera.updateProjectionMatrix();
    renderer.setSize(window.innerWidth, window.innerHeight, false);
  });

  const hemi = new THREE.HemisphereLight(0xdbe8ff, 0x262936, 1.1);
  scene.add(hemi);

  const key = new THREE.DirectionalLight(0xfff1dc, 2.8);
  key.position.set(4, 6, 4);
  scene.add(key);

  const rim = new THREE.DirectionalLight(0x52a8ff, 1.4);
  rim.position.set(-4, 3, -3);
  scene.add(rim);

  // TSL node material: vertical/normal gradient on a metallic torus knot
  const knotMat = new THREE.MeshStandardNodeMaterial({ metalness: 0.35, roughness: 0.28 });
  const rimMix = normalWorld.y.mul(0.5).add(0.5);
  knotMat.colorNode = mix(color(0x2d6bff), color(0xff9f43), rimMix);

  const knot = new THREE.Mesh(new THREE.TorusKnotGeometry(0.95, 0.32, 128, 32), knotMat);
  knot.position.set(0, 1.55, 0);
  scene.add(knot);

  // Ground plane with a procedural TSL wave pattern
  const floorMat = new THREE.MeshStandardNodeMaterial({ roughness: 0.72, metalness: 0.08 });
  const wave = sin(positionWorld.x.mul(3.0)).mul(sin(positionWorld.z.mul(3.0))).mul(0.5).add(0.5);
  floorMat.colorNode = mix(color(0x1c212e), color(0x283042), wave);

  const floor = new THREE.Mesh(new THREE.PlaneGeometry(18, 18), floorMat);
  floor.rotation.x = -Math.PI / 2;
  scene.add(floor);

  const step = (nowMs) => {
    const t = nowMs * 0.001;
    knot.rotation.y = 0.45 + t * 0.6;
    knot.rotation.x = 0.25 + t * 0.25;
    renderer.render(scene, camera);
    requestAnimationFrame(step);
  };
  requestAnimationFrame(step);
}

main().catch((err) => {
  console.error("three.js scene failed:", err);
});
"#;

fn main() {
    let three_dir = std::env::var("THREE_BUILD_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
            PathBuf::from(home).join("Moon/Work/three.js/build")
        });

    App::new()
        .add_plugins((DefaultPlugins, ThreeJsPlugin))
        .insert_resource(ThreeJsModules::from_three_build_dir(three_dir))
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn((Camera3d::default(), ThreeJsCamera::new(SCENE_JS)));

    commands.spawn((
        Text::new("Bevy + Vanilla three.js r187 (WebGPURenderer + TSL)"),
        Node {
            position_type: PositionType::Absolute,
            top: px(12),
            left: px(12),
            ..default()
        },
    ));
}
