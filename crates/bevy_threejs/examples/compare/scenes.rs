//! Deterministic `three.js r187` (`WebGPURenderer` + `TSL`) parity scenes.
//!
//! Every scene exports `renderScene(canvas, frames)` and runs identically in
//! `bevy_threejs`, Chrome WebGPU, and ThreeRT `webgpu-shot`.

pub struct SceneDef {
    pub name: &'static str,
    #[allow(dead_code)]
    pub description: &'static str,
    pub max_mad: f64,
    pub min_psnr_db: f64,
    pub max_mean_delta_e: f64,
    pub code: &'static str,
}

pub fn all_scenes() -> Vec<SceneDef> {
    vec![
        SceneDef {
            name: "tsl_studio",
            description: "TSL MeshStandardNodeMaterial TorusKnot + procedural TSL wave floor + ACESFilmic",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";
import { color, mix, normalWorld, positionWorld, sin } from "three/tsl";

export async function renderScene(canvas, frames) {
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

  scene.add(new THREE.HemisphereLight(0xdbe8ff, 0x262936, 1.1));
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

  for (let f = 0; f < frames; f++) {
    knot.rotation.y = 0.45 + f * 0.15;
    knot.rotation.x = 0.25 + f * 0.05;
    renderer.render(scene, camera);
  }
}
"#,
        },
        SceneDef {
            name: "pbr_material_grid",
            description: "5x3 metallic x roughness PBR sphere matrix + emissive accents",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x151822);

  const camera = new THREE.PerspectiveCamera(38, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 0.4, 8.2);
  camera.lookAt(0, 0, 0);

  scene.add(new THREE.AmbientLight(0x404860, 0.8));
  const l1 = new THREE.DirectionalLight(0xffffff, 2.5);
  l1.position.set(5, 6, 5);
  scene.add(l1);
  const l2 = new THREE.PointLight(0xff6b35, 18, 20);
  l2.position.set(-4, -2, 3);
  scene.add(l2);

  const geo = new THREE.SphereGeometry(0.42, 32, 24);
  const colors = [0xe84855, 0x3185fc, 0xf9dc5c];
  for (let row = 0; row < 3; row++) {
    for (let col = 0; col < 5; col++) {
      const mat = new THREE.MeshStandardMaterial({
        color: colors[row],
        metalness: col / 4,
        roughness: 0.1 + row * 0.4,
      });
      const m = new THREE.Mesh(geo, mat);
      m.position.set((col - 2) * 1.15, (1 - row) * 1.15, 0);
      scene.add(m);
    }
  }

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "shadows_lights",
            description: "DirectionalLight shadow map + PointLight + SpotLight on lit boxes/spheres",
            max_mad: 2.0,
            min_psnr_db: 35.0,
            max_mean_delta_e: 2.0,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  renderer.shadowMap.enabled = true;
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0f1218);

  const camera = new THREE.PerspectiveCamera(45, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(4.5, 4.0, 5.5);
  camera.lookAt(0, 0.7, 0);

  scene.add(new THREE.HemisphereLight(0x9ab8ff, 0x222026, 0.45));

  const dir = new THREE.DirectionalLight(0xfff4e0, 2.6);
  dir.position.set(4, 7, 3);
  dir.castShadow = true;
  dir.shadow.mapSize.set(512, 512);
  dir.shadow.camera.near = 1;
  dir.shadow.camera.far = 20;
  dir.shadow.camera.left = -5;
  dir.shadow.camera.right = 5;
  dir.shadow.camera.top = 5;
  dir.shadow.camera.bottom = -5;
  scene.add(dir);

  const floor = new THREE.Mesh(
    new THREE.PlaneGeometry(14, 14),
    new THREE.MeshStandardMaterial({ color: 0x3b4252, roughness: 0.85 })
  );
  floor.rotation.x = -Math.PI / 2;
  floor.receiveShadow = true;
  scene.add(floor);

  const box = new THREE.Mesh(
    new THREE.BoxGeometry(1.3, 1.3, 1.3),
    new THREE.MeshStandardMaterial({ color: 0xd08770, roughness: 0.4 })
  );
  box.position.set(-1.1, 0.65, 0.2);
  box.rotation.y = 0.5;
  box.castShadow = true;
  box.receiveShadow = true;
  scene.add(box);

  const sphere = new THREE.Mesh(
    new THREE.SphereGeometry(0.75, 32, 24),
    new THREE.MeshStandardMaterial({ color: 0x88c0d0, metalness: 0.3, roughness: 0.25 })
  );
  sphere.position.set(1.1, 0.75, -0.3);
  sphere.castShadow = true;
  sphere.receiveShadow = true;
  scene.add(sphere);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "instanced_mesh",
            description: "InstancedMesh with 144 per-instance transforms and colors",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0d1117);

  const camera = new THREE.PerspectiveCamera(45, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 7.5, 11.0);
  camera.lookAt(0, 0, 0);

  scene.add(new THREE.HemisphereLight(0xeef4ff, 0x1a1e2e, 0.9));
  const sun = new THREE.DirectionalLight(0xffffff, 2.2);
  sun.position.set(6, 10, 5);
  scene.add(sun);

  const count = 12 * 12;
  const geo = new THREE.BoxGeometry(0.55, 0.55, 0.55);
  const mat = new THREE.MeshStandardMaterial({ roughness: 0.35, metalness: 0.2 });
  const mesh = new THREE.InstancedMesh(geo, mat, count);
  const dummy = new THREE.Object3D();
  const c = new THREE.Color();
  let i = 0;
  for (let x = 0; x < 12; x++) {
    for (let z = 0; z < 12; z++) {
      const fx = (x - 5.5) * 0.85;
      const fz = (z - 5.5) * 0.85;
      const h = Math.sin(fx * 0.7) * Math.cos(fz * 0.7) * 1.1;
      dummy.position.set(fx, h, fz);
      dummy.rotation.set(fx * 0.2, fz * 0.2, 0);
      dummy.scale.set(1, 1 + Math.abs(h) * 0.7, 1);
      dummy.updateMatrix();
      mesh.setMatrixAt(i, dummy.matrix);
      c.setHSL((x / 12) * 0.65 + 0.05, 0.75, 0.55);
      mesh.setColorAt(i, c);
      i++;
    }
  }
  mesh.instanceMatrix.needsUpdate = true;
  if (mesh.instanceColor) mesh.instanceColor.needsUpdate = true;
  scene.add(mesh);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "data_textures",
            description: "Procedural RGBA8 DataTexture with repeat/nearest & linear samplers",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x121620);

  const camera = new THREE.PerspectiveCamera(40, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 0.6, 5.2);
  camera.lookAt(0, 0, 0);

  scene.add(new THREE.AmbientLight(0xffffff, 0.7));
  const dir = new THREE.DirectionalLight(0xffffff, 2.0);
  dir.position.set(3, 4, 5);
  scene.add(dir);

  // 64x64 procedural checkerboard + color gradient DataTexture
  const size = 64;
  const data = new Uint8Array(size * size * 4);
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      const idx = (y * size + x) * 4;
      const check = ((x >> 3) ^ (y >> 3)) & 1;
      data[idx] = check ? 240 : Math.floor((x / size) * 200 + 30);
      data[idx + 1] = check ? 240 : Math.floor((y / size) * 200 + 30);
      data[idx + 2] = check ? 240 : 210;
      data[idx + 3] = 255;
    }
  }
  const tex = new THREE.DataTexture(data, size, size, THREE.RGBAFormat);
  tex.wrapS = THREE.RepeatWrapping;
  tex.wrapT = THREE.RepeatWrapping;
  tex.repeat.set(2, 2);
  tex.magFilter = THREE.LinearFilter;
  tex.minFilter = THREE.LinearFilter;
  tex.needsUpdate = true;

  const box = new THREE.Mesh(
    new THREE.BoxGeometry(1.7, 1.7, 1.7),
    new THREE.MeshStandardMaterial({ map: tex, roughness: 0.4 })
  );
  box.position.set(-1.35, 0, 0);
  box.rotation.set(0.35, 0.6, 0);
  scene.add(box);

  const cyl = new THREE.Mesh(
    new THREE.CylinderGeometry(0.85, 0.85, 1.8, 32),
    new THREE.MeshStandardMaterial({ map: tex, roughness: 0.3, metalness: 0.25 })
  );
  cyl.position.set(1.35, 0, 0);
  cyl.rotation.set(0.25, 0.4, 0.1);
  scene.add(cyl);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "alpha_blending",
            description: "Layered transparent & additive-blended DoubleSide meshes",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0b0e14);

  const camera = new THREE.PerspectiveCamera(42, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 0.5, 5.5);
  camera.lookAt(0, 0, 0);

  scene.add(new THREE.AmbientLight(0xffffff, 0.9));
  const dir = new THREE.DirectionalLight(0xffffff, 2.0);
  dir.position.set(2, 4, 4);
  scene.add(dir);

  const back = new THREE.Mesh(
    new THREE.SphereGeometry(1.0, 32, 24),
    new THREE.MeshStandardMaterial({ color: 0x3b82f6, roughness: 0.3 })
  );
  back.position.set(0, 0, -1.2);
  scene.add(back);

  const p1 = new THREE.Mesh(
    new THREE.PlaneGeometry(2.6, 2.0),
    new THREE.MeshBasicMaterial({ color: 0xff4d6d, transparent: true, opacity: 0.55, side: THREE.DoubleSide })
  );
  p1.position.set(-0.6, 0.1, 0.2);
  p1.rotation.y = 0.25;
  scene.add(p1);

  const p2 = new THREE.Mesh(
    new THREE.PlaneGeometry(2.4, 2.0),
    new THREE.MeshBasicMaterial({
      color: 0x22d3ee,
      transparent: true,
      opacity: 0.6,
      blending: THREE.AdditiveBlending,
      depthWrite: false,
      side: THREE.DoubleSide,
    })
  );
  p2.position.set(0.6, -0.1, 0.8);
  p2.rotation.y = -0.25;
  scene.add(p2);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "tsl_vertex_displacement",
            description: "TSL positionNode vertex displacement + normal-driven colorNode",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";
import { color, mix, normalLocal, positionLocal, sin, cos } from "three/tsl";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x111520);

  const camera = new THREE.PerspectiveCamera(42, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 0.4, 4.6);
  camera.lookAt(0, 0, 0);

  scene.add(new THREE.HemisphereLight(0xdbe8ff, 0x202535, 1.0));
  const dir = new THREE.DirectionalLight(0xfff1dc, 2.5);
  dir.position.set(3, 5, 4);
  scene.add(dir);

  const mat = new THREE.MeshStandardNodeMaterial({ roughness: 0.3, metalness: 0.25 });
  const disp = sin(positionLocal.x.mul(5.0)).mul(cos(positionLocal.y.mul(5.0))).mul(0.22);
  mat.positionNode = positionLocal.add(normalLocal.mul(disp));
  mat.colorNode = mix(color(0x6366f1), color(0xf43f5e), disp.mul(2.5).add(0.5));

  const mesh = new THREE.Mesh(new THREE.IcosahedronGeometry(1.25, 5), mat);
  mesh.rotation.set(0.3, 0.6, 0);
  scene.add(mesh);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "wireframe_lines",
            description: "LineSegments (EdgesGeometry) + Points (PointsNodeMaterial) topologies",
            max_mad: 2.0,
            min_psnr_db: 34.0,
            max_mean_delta_e: 2.0,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0a0d14);

  const camera = new THREE.PerspectiveCamera(45, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 1.2, 5.2);
  camera.lookAt(0, 0, 0);

  const edges = new THREE.EdgesGeometry(new THREE.DodecahedronGeometry(1.35, 0));
  const lines = new THREE.LineSegments(edges, new THREE.LineBasicMaterial({ color: 0x38bdf8 }));
  lines.position.set(-1.2, 0, 0);
  lines.rotation.set(0.3, 0.5, 0);
  scene.add(lines);

  const ptsGeo = new THREE.SphereGeometry(1.2, 20, 16);
  const ptsMat = new THREE.PointsNodeMaterial({ color: 0xfbbf24, size: 6, sizeAttenuation: false });
  const pts = new THREE.Points(ptsGeo, ptsMat);
  pts.position.set(1.25, 0, 0);
  scene.add(pts);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "compute_particles",
            description: "WebGPU Compute Shader (TSL Fn.compute + storage buffer) driving rendered geometry",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";
import { Fn, instanceIndex, positionLocal, storage, vec3, sin, cos, float } from "three/tsl";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0c101a);

  const camera = new THREE.PerspectiveCamera(45, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 0.5, 6.2);
  camera.lookAt(0, 0, 0);

  const count = 64;
  const posArray = new Float32Array(count * 3);
  const posAttr = new THREE.StorageInstancedBufferAttribute(posArray, 3);
  const posStorage = storage(posAttr, "vec3", count);

  const computePositions = Fn(() => {
    const idx = float(instanceIndex);
    const angle = idx.mul(6.2831853 / count);
    const r = float(1.6).add(sin(angle.mul(4.0)).mul(0.55));
    posStorage.element(instanceIndex).assign(vec3(cos(angle).mul(r), sin(angle).mul(r), sin(angle.mul(3.0)).mul(0.5)));
  })().compute(count);

  const mat = new THREE.MeshBasicNodeMaterial({ color: 0x34d399 });
  mat.positionNode = positionLocal.add(storage(posAttr, "vec3", count).toReadOnly().element(instanceIndex));

  const mesh = new THREE.InstancedMesh(new THREE.BoxGeometry(0.18, 0.18, 0.18), mat, count);
  scene.add(mesh);

  for (let f = 0; f < frames; f++) {
    renderer.compute(computePositions);
    renderer.render(scene, camera);
  }
}
"#,
        },
        SceneDef {
            name: "render_target",
            description: "Multi-pass RenderTarget: offscreen 3D scene sampled onto a textured display quad",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  // Pass 1: offscreen scene -> RenderTarget
  const rt = new THREE.RenderTarget(256, 256);
  const offScene = new THREE.Scene();
  offScene.background = new THREE.Color(0x1e293b);
  const offCam = new THREE.PerspectiveCamera(45, 1, 0.1, 50);
  offCam.position.set(0, 0, 3.2);
  offScene.add(new THREE.AmbientLight(0xffffff, 0.6));
  const offDir = new THREE.DirectionalLight(0xffedd5, 2.5);
  offDir.position.set(2, 3, 4);
  offScene.add(offDir);
  const torus = new THREE.Mesh(
    new THREE.TorusGeometry(0.8, 0.3, 24, 48),
    new THREE.MeshStandardMaterial({ color: 0xf97316, roughness: 0.25, metalness: 0.4 })
  );
  torus.rotation.set(0.4, 0.5, 0);
  offScene.add(torus);

  // Pass 2: main scene displaying rt.texture on a tilted quad
  const mainScene = new THREE.Scene();
  mainScene.background = new THREE.Color(0x090c12);
  const mainCam = new THREE.PerspectiveCamera(42, canvas.width / canvas.height, 0.1, 50);
  mainCam.position.set(0, 0, 3.8);

  const quad = new THREE.Mesh(
    new THREE.PlaneGeometry(2.2, 2.2),
    new THREE.MeshBasicMaterial({ map: rt.texture })
  );
  quad.rotation.y = 0.25;
  mainScene.add(quad);

  for (let f = 0; f < frames; f++) {
    renderer.setRenderTarget(rt);
    renderer.render(offScene, offCam);
    renderer.setRenderTarget(null);
    renderer.render(mainScene, mainCam);
  }
}
"#,
        },
        SceneDef {
            name: "image_bitmap_texture",
            description: "data: URL -> fetch -> Blob -> URL.createObjectURL -> createImageBitmap -> copyExternalImageToTexture",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";

const PNG_B64 = "iVBORw0KGgoAAAANSUhEUgAAACAAAAAgCAYAAABzenr0AAAAQklEQVR4nO3OIQEAMAhFQTLNzBBicaYXkSRoDAvxBeaJ82fppxUrrsQIECBAgAABAuOB/aoVFS4hQIAAAQIECIwHPtoYr5dVCYHXAAAAAElFTkSuQmCC";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  const resp1 = await fetch("data:image/png;base64," + PNG_B64);
  const blob = await resp1.blob();
  const objUrl = URL.createObjectURL(blob);
  const resp2 = await fetch(objUrl);
  const blob2 = await resp2.blob();
  URL.revokeObjectURL(objUrl);

  const bitmap = await createImageBitmap(blob2, { imageOrientation: "flipY" });
  const tex = new THREE.Texture(bitmap);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.magFilter = THREE.NearestFilter;
  tex.minFilter = THREE.NearestFilter;
  tex.generateMipmaps = false;
  tex.needsUpdate = true;

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x10131c);

  const camera = new THREE.PerspectiveCamera(40, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 0.5, 4.4);
  camera.lookAt(0, 0, 0);

  scene.add(new THREE.AmbientLight(0xffffff, 0.8));
  const dir = new THREE.DirectionalLight(0xffffff, 1.8);
  dir.position.set(2, 4, 4);
  scene.add(dir);

  const box = new THREE.Mesh(
    new THREE.BoxGeometry(1.8, 1.8, 1.8),
    new THREE.MeshStandardMaterial({ map: tex, roughness: 0.4 })
  );
  box.rotation.set(0.3, 0.55, 0);
  scene.add(box);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "blob_fetch_geometry",
            description: "Binary Float32/Uint16 geometry loaded via Blob + URL.createObjectURL + fetch().arrayBuffer()",
            max_mad: 1.5,
            min_psnr_db: 38.0,
            max_mean_delta_e: 1.5,
            code: r#"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  // Pack a colorful pyramid into a binary Blob and load it via fetch() like GLTFLoader does
  const verts = new Float32Array([
     0.0,  1.3,  0.0,   // apex
    -1.2, -0.8,  1.2,   // front-left
     1.2, -0.8,  1.2,   // front-right
     1.2, -0.8, -1.2,   // back-right
    -1.2, -0.8, -1.2,   // back-left
  ]);
  const colors = new Float32Array([
    1.0, 0.9, 0.2,
    0.9, 0.2, 0.3,
    0.2, 0.8, 0.4,
    0.2, 0.5, 1.0,
    0.8, 0.3, 0.9,
  ]);
  const indices = new Uint16Array([
    0, 1, 2,  0, 2, 3,  0, 3, 4,  0, 4, 1,
    1, 4, 3,  1, 3, 2,
  ]);

  const binBlob = new Blob([verts, colors, indices], { type: "application/octet-stream" });
  const binUrl = URL.createObjectURL(binBlob);
  const ab = await (await fetch(binUrl)).arrayBuffer();
  URL.revokeObjectURL(binUrl);

  const pos = new Float32Array(ab, 0, verts.length);
  const col = new Float32Array(ab, verts.byteLength, colors.length);
  const idx = new Uint16Array(ab, verts.byteLength + colors.byteLength, indices.length);

  const geo = new THREE.BufferGeometry();
  geo.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geo.setAttribute("color", new THREE.BufferAttribute(col, 3));
  geo.setIndex(new THREE.BufferAttribute(idx, 1));
  geo.computeVertexNormals();

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0d1018);

  const camera = new THREE.PerspectiveCamera(42, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(2.8, 1.8, 3.6);
  camera.lookAt(0, 0.1, 0);

  scene.add(new THREE.HemisphereLight(0xffffff, 0x222233, 0.9));
  const dir = new THREE.DirectionalLight(0xffffff, 2.0);
  dir.position.set(4, 6, 3);
  scene.add(dir);

  const mesh = new THREE.Mesh(
    geo,
    new THREE.MeshStandardMaterial({ vertexColors: true, roughness: 0.35, metalness: 0.15 })
  );
  scene.add(mesh);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"#,
        },
        SceneDef {
            name: "canvas2d_texture",
            description: "Real HTML5 Canvas 2D (gradients, paths, arcs, strokes) -> THREE.CanvasTexture -> WebGPURenderer",
            max_mad: 2.0,
            min_psnr_db: 35.0,
            max_mean_delta_e: 2.0,
            code: r##"
import * as THREE from "three/webgpu";

export async function renderScene(canvas, frames) {
  const renderer = new THREE.WebGPURenderer({ canvas, antialias: false });
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  await renderer.init();

  // Draw a rich procedural 2D canvas texture (gradients, shapes, strokes)
  const c2d = document.createElement("canvas");
  c2d.width = 256;
  c2d.height = 256;
  const ctx = c2d.getContext("2d");

  const grad = ctx.createLinearGradient(0, 0, 256, 256);
  grad.addColorStop(0, "#1e3a8a");
  grad.addColorStop(0.5, "#7c3aed");
  grad.addColorStop(1, "#ec4899");
  ctx.fillStyle = grad;
  ctx.fillRect(0, 0, 256, 256);

  // Diagonal stripes
  ctx.strokeStyle = "rgba(255,255,255,0.28)";
  ctx.lineWidth = 10;
  for (let i = -256; i < 512; i += 32) {
    ctx.beginPath();
    ctx.moveTo(i, 0);
    ctx.lineTo(i + 256, 256);
    ctx.stroke();
  }

  // Concentric glowing circle
  const rad = ctx.createRadialGradient(128, 128, 12, 128, 128, 86);
  rad.addColorStop(0, "#fef08a");
  rad.addColorStop(0.6, "#f97316");
  rad.addColorStop(1, "rgba(249,115,22,0)");
  ctx.fillStyle = rad;
  ctx.beginPath();
  ctx.arc(128, 128, 86, 0, Math.PI * 2);
  ctx.fill();

  // White border
  ctx.strokeStyle = "#ffffff";
  ctx.lineWidth = 8;
  ctx.strokeRect(12, 12, 232, 232);

  const tex = new THREE.CanvasTexture(c2d);
  tex.colorSpace = THREE.SRGBColorSpace;
  tex.needsUpdate = true;

  const scene = new THREE.Scene();
  scene.background = new THREE.Color(0x0f121a);

  const camera = new THREE.PerspectiveCamera(42, canvas.width / canvas.height, 0.1, 100);
  camera.position.set(0, 0.6, 4.4);
  camera.lookAt(0, 0, 0);

  scene.add(new THREE.AmbientLight(0xffffff, 0.85));
  const dir = new THREE.DirectionalLight(0xffffff, 1.8);
  dir.position.set(3, 5, 4);
  scene.add(dir);

  const box = new THREE.Mesh(
    new THREE.BoxGeometry(1.85, 1.85, 1.85),
    new THREE.MeshStandardMaterial({ map: tex, roughness: 0.35, metalness: 0.1 })
  );
  box.rotation.set(0.32, 0.58, 0);
  scene.add(box);

  for (let f = 0; f < frames; f++) renderer.render(scene, camera);
}
"##,
        },
    ]
}
