//! Renders an animated native WebGPU (`navigator.gpu`) WGSL shader written in TypeScript
//! fullscreen on Bevy's shared `wgpu` device via [`WebGpuCamera`].
//!
//! Run with:
//! `cargo run --example webgpu_js --features bevy_webgpu_js`

use bevy::{js::JsModule, prelude::*, webgpu_js::prelude::*};

fn main() {
    App::new()
        .add_plugins((DefaultPlugins, WebGpuJsPlugin::default()))
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn(WebGpuCamera::new(
        JsModule::name("wave.ts").from_source(SCRIPT),
    ));
}

const SCRIPT: &str = r#"
const canvas = document.createElement("canvas");
const ctx = canvas.getContext("webgpu")!;
const adapter = (await navigator.gpu.requestAdapter())!;
const device = await adapter.requestDevice();
const format = navigator.gpu.getPreferredCanvasFormat();
ctx.configure({ device, format, alphaMode: "opaque" });

const uniforms = device.createBuffer({
  size: 16,
  usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST,
});
const uniformData = new Float32Array(4);

const shader = device.createShaderModule({
  code: `
    struct Params {
      time: f32,
      width: f32,
      height: f32,
      _pad: f32,
    };
    @group(0) @binding(0) var<uniform> params: Params;

    @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
      var pos = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
      return vec4<f32>(pos[i], 0.0, 1.0);
    }

    @fragment fn fs(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
      let res = max(vec2<f32>(params.width, params.height), vec2<f32>(1.0));
      let uv = (frag.xy / res) * 2.0 - 1.0;
      let t = params.time;
      let wave = sin(uv.x * 4.0 + t * 1.8) * cos(uv.y * 4.0 - t * 1.4);
      let r = 0.25 + 0.35 * sin(wave * 2.5 + t);
      let g = 0.45 + 0.35 * cos(wave * 2.0 - t * 0.7);
      let b = 0.75 + 0.25 * sin(uv.x + uv.y + t);
      return vec4<f32>(r, g, b, 1.0);
    }
  `,
});

const pipeline = device.createRenderPipeline({
  layout: "auto",
  vertex: { module: shader, entryPoint: "vs" },
  fragment: { module: shader, entryPoint: "fs", targets: [{ format }] },
});

const bindGroup = device.createBindGroup({
  layout: pipeline.getBindGroupLayout(0),
  entries: [{ binding: 0, resource: { buffer: uniforms } }],
});

function frame(timeMs: number) {
  uniformData[0] = timeMs * 0.001;
  uniformData[1] = window.innerWidth || 1280;
  uniformData[2] = window.innerHeight || 720;
  device.queue.writeBuffer(uniforms, 0, uniformData);

  const encoder = device.createCommandEncoder();
  const pass = encoder.beginRenderPass({
    colorAttachments: [{
      view: ctx.getCurrentTexture().createView(),
      loadOp: "clear",
      storeOp: "store",
      clearValue: { r: 0.04, g: 0.06, b: 0.1, a: 1.0 },
    }],
  });
  pass.setPipeline(pipeline);
  pass.setBindGroup(0, bindGroup);
  pass.draw(3);
  pass.end();
  device.queue.submit([encoder.finish()]);

  requestAnimationFrame(frame);
}

requestAnimationFrame(frame);
"#;
