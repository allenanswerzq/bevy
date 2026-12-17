//! Runs a deterministic `three.js r187` scene through `bevy_threejs::ThreeJsRuntime`
//! and returns RGBA8 pixels (width x height).

use std::path::Path;

use anyhow::{Result, anyhow};
use bevy_threejs::{ModuleRegistry, ThreeJsRuntime};

pub struct SharedGpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
}

impl SharedGpu {
    pub fn new() -> Result<Self> {
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::PRIMARY;
        let instance = wgpu::Instance::new(desc);
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .map_err(|e| anyhow!("no suitable wgpu adapter: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("bevy_threejs_compare"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            ..Default::default()
        }))
        .map_err(|e| anyhow!("failed to request wgpu device: {e}"))?;
        Ok(Self {
            adapter,
            device,
            queue,
        })
    }
}

pub fn render_in_bevy_threejs(
    gpu: &SharedGpu,
    three_dir: &Path,
    scene_code: &str,
    width: u32,
    height: u32,
    frames: u32,
) -> Result<Vec<u8>> {
    let entry = format!(
        r#"
import {{ renderScene }} from "compare_scene";
renderScene(globalThis.__bevyGpuCanvas, {frames}).catch((e) => {{
  globalThis.__compareError = String(e?.stack || e);
  console.error("compare scene failed:", e);
}});
"#
    );

    let modules = ModuleRegistry::default()
        .with_three_build_dir(three_dir)
        .with_module("compare_scene", scene_code);

    let mut rt = ThreeJsRuntime::new(
        gpu.adapter.clone(),
        gpu.device.clone(),
        gpu.queue.clone(),
        width,
        height,
        modules,
    )
    .map_err(|e| anyhow!("{e}"))?;

    rt.load_module("entry.js", &entry)
        .map_err(|e| anyhow!("{e}"))?;

    // Tick once to flush any remaining microtasks/timers
    let _ = rt.step(width, height, 1.0).map_err(|e| anyhow!("{e}"))?;

    let (w, h, rgba) = rt.readback_rgba8().map_err(|e| anyhow!("{e}"))?;
    if w != width || h != height {
        return Err(anyhow!(
            "bevy_threejs returned {w}x{h}, expected {width}x{height}"
        ));
    }
    Ok(rgba)
}
