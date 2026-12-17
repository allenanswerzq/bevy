//! Headless CLI capture & Chrome WebGPU pixel-diff tool for `bevy_threejs` (used by `tools/compare`).

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "CLI capture tool"
)]

#[allow(dead_code)]
#[path = "compare/metrics.rs"]
mod metrics;

use std::{
    io::{Read, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use argh::FromArgs;
use bevy_threejs::{ModuleRegistry, ThreeJsRuntime};
use serde_json::json;

/// Headless capture & Chrome WebGPU parity runner for vanilla `three.js r187` ES modules.
#[derive(FromArgs)]
struct Args {
    /// path to ES module script (.js) to execute.
    #[argh(option)]
    script: PathBuf,

    /// path to `three.js/build` directory.
    #[argh(option)]
    three_dir: PathBuf,

    /// optional assets root directory for sandboxed local `fetch()` calls.
    #[argh(option)]
    assets_dir: Option<PathBuf>,

    /// output Bevy PNG path.
    #[argh(option)]
    out: PathBuf,

    /// optional output Chrome WebGPU PNG path (enables live Chrome diff).
    #[argh(option)]
    chrome_out: Option<PathBuf>,

    /// optional output 3-panel diff PNG path (`Chrome | bevy_threejs | 4x CIELAB`).
    #[argh(option)]
    diff_out: Option<PathBuf>,

    /// optional JSON metrics output path.
    #[argh(option)]
    json_out: Option<PathBuf>,

    /// chrome executable path (default: google-chrome).
    #[argh(option, default = "String::from(\"google-chrome\")")]
    chrome: String,

    /// viewport width in pixels (default: 400).
    #[argh(option, default = "400")]
    width: u32,

    /// viewport height in pixels (default: 250).
    #[argh(option, default = "250")]
    height: u32,

    /// number of animation frames to step before readback (default: 6).
    #[argh(option, default = "6")]
    frames: u32,
}

fn render_example_in_chrome(
    chrome_bin: &str,
    three_build_dir: &Path,
    assets_dir: &Path,
    scene_code: &str,
    width: u32,
    height: u32,
    frames: u32,
) -> Result<Vec<u8>> {
    let listener = TcpListener::bind("127.0.0.1:0").context("bind local HTTP server")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;

    let html = format!(
        r#"<!doctype html>
<html>
<head>
<meta charset="utf-8">
<style>html,body{{margin:0;padding:0;overflow:hidden;background:#000}}</style>
<script type="importmap">
{{
  "imports": {{
    "three": "/three/three.webgpu.js",
    "three/webgpu": "/three/three.webgpu.js",
    "three/tsl": "/three/three.tsl.js",
    "three/core": "/three/three.core.js",
    "three/nodes": "/three/three.nodes.js",
    "three/addons/": "/addons/"
  }}
}}
</script>
<script>
// Deterministic viewport & WebGPU canvas capture hook
// Headless Chrome has no display vsync, so drive rAF deterministically via setTimeout
Object.defineProperty(window, 'innerWidth', {{ get: () => {width}, configurable: true }});
Object.defineProperty(window, 'innerHeight', {{ get: () => {height}, configurable: true }});
Object.defineProperty(window, 'devicePixelRatio', {{ get: () => 1, configurable: true }});
// Auto-create missing container elements (since we extract only <script type="module">)
const __origGetById = document.getElementById.bind(document);
document.getElementById = (id) => {{
  let el = __origGetById(id);
  if (!el && document.body) {{
    el = document.createElement("div");
    el.id = id;
    document.body.appendChild(el);
  }}
  return el;
}};
// Track in-flight fetch() calls so Chrome waits for .hdr/.glb/.jpg before counting frames
let __pendingFetches = 0;
const __origFetch = window.fetch.bind(window);
window.fetch = (...a) => {{
  const url = String(a[0]?.url ?? a[0] ?? "");
  if (url.startsWith("/__")) return __origFetch(...a);
  __pendingFetches++;
  return __origFetch(...a).finally(() => {{ __pendingFetches--; }});
}};

let __simNow = 0, __rafDone = 0, __captured = false, __hasRaf = false;
let __seed = 123456789; Math.random = () => {{ __seed = (Math.imul(__seed, 1664525) + 1013904223) >>> 0; return __seed / 4294967296; }};
Date.now = () => 1700000000000 + Math.floor(__simNow);
performance.now = () => __simNow;
window.requestAnimationFrame = (cb) => {{
  __hasRaf = true;
  return setTimeout(() => {{
    if (__pendingFetches > 0) {{
      // Wait for async assets to finish downloading before advancing deterministic frame counter
      setTimeout(() => window.requestAnimationFrame(cb), 10);
      return;
    }}
    __simNow += 16.6667;
    cb(__simNow);
    if (__cfgDevice && !__captured) {{
      __rafDone++;
      if (__rafDone >= {frames}) {{
        __captured = true;
        __captureNow();
      }}
    }}
  }}, 0);
}};
// Fallback for one-shot static examples that render without requestAnimationFrame:
// capture synchronously inside the same task as queue.submit before Chrome clears the swapchain.
setInterval(() => {{
  if (!__captured && __rafDone === 0 && __cfgDevice && __pendingFetches === 0) {{
    __captured = true;
    __captureNow();
  }}
}}, 250);
let __cfgDevice = null, __cfgFormat = "bgra8unorm", __cfgCtx = null;
const __origConfigure = GPUCanvasContext.prototype.configure;
GPUCanvasContext.prototype.configure = function(cfg) {{
  if (!__cfgDevice) {{
    __cfgDevice = cfg.device;
    __cfgFormat = cfg.format || navigator.gpu.getPreferredCanvasFormat();
    __cfgCtx = this;
  }}
  return __origConfigure.call(this, {{
    ...cfg,
    usage: (cfg.usage ?? GPUTextureUsage.RENDER_ATTACHMENT) | GPUTextureUsage.COPY_SRC,
  }});
}};

async function __captureNow() {{
  try {{
    const tex = __cfgCtx.getCurrentTexture();
    const w = tex.width, h = tex.height;
    const bpr = Math.ceil((w * 4) / 256) * 256;
    const readback = __cfgDevice.createBuffer({{
      size: bpr * h,
      usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
    }});
    const enc = __cfgDevice.createCommandEncoder();
    enc.copyTextureToBuffer({{ texture: tex }}, {{ buffer: readback, bytesPerRow: bpr, rowsPerImage: h }}, [w, h, 1]);
    __cfgDevice.queue.submit([enc.finish()]);
    await readback.mapAsync(GPUMapMode.READ);
    const mapped = new Uint8Array(readback.getMappedRange());
    const out = new Uint8Array(w * h * 4);
    const isBgra = __cfgFormat.startsWith("bgra");
    for (let y = 0; y < h; y++) {{
      const sRow = y * bpr, dRow = y * w * 4;
      if (isBgra) {{
        for (let x = 0; x < w; x++) {{
          const s = sRow + x * 4, d = dRow + x * 4;
          out[d] = mapped[s + 2]; out[d + 1] = mapped[s + 1]; out[d + 2] = mapped[s]; out[d + 3] = mapped[s + 3];
        }}
      }} else {{
        out.set(mapped.subarray(sRow, sRow + w * 4), dRow);
      }}
    }}
    readback.unmap();
    await fetch("/__done", {{ method: "POST", body: out }});
  }} catch (e) {{
    await fetch("/__error", {{ method: "POST", body: String(e?.stack || e) }});
  }}
}}
window.addEventListener("error", (e) => fetch("/__error", {{ method: "POST", body: String(e.message || e) }}));
window.addEventListener("unhandledrejection", (e) => fetch("/__error", {{ method: "POST", body: String(e.reason?.stack || e.reason) }}));
</script>
</head>
<body>
<script type="module" src="/__scene.js"></script>
</body>
</html>"#
    );

    let three_build = three_build_dir.to_path_buf();
    let addons_dir = three_build
        .parent()
        .map(|p| p.join("examples/jsm"))
        .unwrap_or_else(|| three_build.clone());
    let assets_root = assets_dir.to_path_buf();
    let scene_code = scene_code.to_string();
    let result_slot: Arc<Mutex<Option<Result<Vec<u8>, String>>>> = Arc::new(Mutex::new(None));
    let slot_srv = result_slot.clone();

    let server = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if slot_srv.lock().unwrap().is_some() {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(8)));
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 8192];
                    let mut header_end = None;
                    let mut content_len = 0usize;
                    loop {
                        match stream.read(&mut tmp) {
                            Ok(0) => break,
                            Ok(n) => {
                                buf.extend_from_slice(&tmp[..n]);
                                if header_end.is_none()
                                    && let Some(pos) =
                                        buf.windows(4).position(|x| x == b"\r\n\r\n")
                                {
                                    header_end = Some(pos + 4);
                                    for line in String::from_utf8_lossy(&buf[..pos]).lines() {
                                        if let Some(rest) = line
                                            .to_ascii_lowercase()
                                            .strip_prefix("content-length:")
                                        {
                                            content_len = rest.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                                if let Some(he) = header_end
                                    && buf.len() >= he + content_len
                                {
                                    break;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    let Some(he) = header_end else {
                        continue;
                    };
                    let first = String::from_utf8_lossy(&buf[..he])
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    let parts: Vec<&str> = first.split_whitespace().collect();
                    let (method, raw_path) = (
                        parts.first().copied().unwrap_or("GET"),
                        parts.get(1).copied().unwrap_or("/"),
                    );
                    let path = raw_path.split('?').next().unwrap_or(raw_path);
                    let body = &buf[he..(he + content_len).min(buf.len())];

                    if method == "POST" && path == "/__done" {
                        *slot_srv.lock().unwrap() = Some(Ok(body.to_vec()));
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok");
                        let _ = stream.flush();
                        break;
                    } else if method == "POST" && path == "/__error" {
                        *slot_srv.lock().unwrap() = Some(Err(String::from_utf8_lossy(body).into_owned()));
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok");
                        let _ = stream.flush();
                        break;
                    } else if path == "/" || path == "/index.html" {
                        let resp = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n", html.len());
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(html.as_bytes());
                    } else if path == "/__scene.js" {
                        let resp = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/javascript; charset=utf-8\r\nContent-Length: {}\r\n\r\n", scene_code.len());
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(scene_code.as_bytes());
                    } else {
                        let file_path = if let Some(rel) = path.strip_prefix("/three/") {
                            three_build.join(rel)
                        } else if let Some(rel) = path.strip_prefix("/addons/") {
                            addons_dir.join(rel)
                        } else {
                            assets_root.join(path.trim_start_matches('/'))
                        };
                        if let Ok(bytes) = std::fs::read(&file_path) {
                            let ct = if path.ends_with(".js") {
                                "application/javascript; charset=utf-8"
                            } else if path.ends_with(".json") {
                                "application/json"
                            } else if path.ends_with(".wasm") {
                                "application/wasm"
                            } else {
                                "application/octet-stream"
                            };
                            let resp = format!("HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\r\n", bytes.len());
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(&bytes);
                        } else {
                            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                        }
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let profile_dir = std::env::temp_dir().join(format!("bevy_threejs_ex_chrome_{port}"));
    let _ = std::fs::create_dir_all(&profile_dir);
    let user_data_arg = format!("--user-data-dir={}", profile_dir.display());
    let url = format!("http://127.0.0.1:{port}/");
    let mut child = Command::new(chrome_bin)
        .env_remove("LD_LIBRARY_PATH")
        .env_remove("OZONE_PLATFORM")
        .args([
            "--headless=new",
            "--ozone-platform=headless",
            &user_data_arg,
            "--no-first-run",
            "--no-default-browser-check",
            "--no-sandbox",
            "--disable-gpu-sandbox",
            "--enable-unsafe-webgpu",
            "--enable-features=Vulkan",
            "--use-gl=angle",
            "--use-angle=vulkan",
            "--enable-unsafe-swiftshader",
            "--ignore-gpu-blocklist",
            "--disable-dev-shm-usage",
            &format!("--window-size={},{}", width + 100, height + 160),
            &url,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to spawn {chrome_bin}"))?;

    let deadline = Instant::now() + Duration::from_secs(18);
    let res = loop {
        if let Some(r) = result_slot.lock().unwrap().take() {
            break r.map_err(|e| anyhow!("Chrome error: {e}"));
        }
        if Instant::now() >= deadline {
            break Err(anyhow!("timed out waiting for Chrome WebGPU"));
        }
        thread::sleep(Duration::from_millis(20));
    };

    let _ = child.kill();
    let _ = child.wait();
    let _ = server.join();
    let _ = std::fs::remove_dir_all(&profile_dir);
    res
}

fn run(args: Args) -> Result<()> {
    let source = std::fs::read_to_string(&args.script)
        .with_context(|| format!("failed to read script {}", args.script.display()))?;
    let assets_dir = args
        .assets_dir
        .clone()
        .unwrap_or_else(|| args.three_dir.parent().unwrap_or(&args.three_dir).join("examples"));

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
        label: Some("bevy_threejs_capture"),
        required_features: wgpu::Features::empty(),
        required_limits: wgpu::Limits::default(),
        ..Default::default()
    }))
    .map_err(|e| anyhow!("failed to request wgpu device: {e}"))?;

    let modules = ModuleRegistry::default()
        .with_three_build_dir(&args.three_dir)
        .with_assets_dir(&assets_dir);

    let t1 = Instant::now();
    let mut rt = ThreeJsRuntime::new(adapter, device, queue, args.width, args.height, modules)
        .map_err(|e| anyhow!("{e}"))?;
    let det_prelude = r#"
let __seed = 123456789;
Math.random = () => { __seed = (Math.imul(__seed, 1664525) + 1013904223) >>> 0; return __seed / 4294967296; };
let __simNow = 0;
Date.now = () => 1700000000000 + Math.floor(__simNow);
performance.now = () => __simNow;
const __origTick = globalThis.__bevyThreeJsTick;
globalThis.__bevyThreeJsTick = (w, h, dpr, _now) => { __simNow += 16.6667; __origTick(w, h, dpr, __simNow); };
"#;
    let _ = rt.eval_u32(&format!("{det_prelude}; 0"));
    rt.load_module(&args.script.to_string_lossy(), &source)
        .map_err(|e| anyhow!("{e}"))?;

    let mut drew = rt.has_canvas_texture();
    for _ in 0..args.frames.max(1) {
        drew |= rt
            .step(args.width, args.height, 1.0)
            .map_err(|e| anyhow!("{e}"))?;
    }
    if !drew {
        return Err(anyhow!("script never drew to the WebGPU canvas"));
    }
    let (w, h, bevy_rgba) = rt.readback_rgba8().map_err(|e| anyhow!("{e}"))?;
    let bevy_ms = t1.elapsed().as_secs_f64() * 1000.0;

    if let Some(parent) = args.out.parent() {
        std::fs::create_dir_all(parent)?;
    }
    image::save_buffer(&args.out, &bevy_rgba, w, h, image::ColorType::Rgba8)?;

    if let (Some(chrome_out), Some(diff_out)) = (args.chrome_out.as_ref(), args.diff_out.as_ref()) {
        let t0 = Instant::now();
        let ref_rgba = render_example_in_chrome(
            &args.chrome,
            &args.three_dir,
            &assets_dir,
            &source,
            w,
            h,
            args.frames.max(1),
        )?;
        let ref_ms = t0.elapsed().as_secs_f64() * 1000.0;
        let expected = (w * h * 4) as usize;
        if ref_rgba.len() != expected {
            return Err(anyhow!(
                "Chrome returned {} bytes, expected {} ({w}x{h})",
                ref_rgba.len(),
                expected
            ));
        }
        image::save_buffer(chrome_out, &ref_rgba, w, h, image::ColorType::Rgba8)?;
        let m = metrics::compare_images(&ref_rgba, &bevy_rgba, w, h, diff_out)?;
        if let Some(json_out) = args.json_out.as_ref() {
            let doc = json!({
                "passed": m.mean_delta_e <= 5.0,
                "mad_255": m.mad_255,
                "psnr_db": m.psnr_db,
                "ssim": m.ssim,
                "mean_delta_e": m.mean_delta_e,
                "p95_delta_e": m.p95_delta_e,
                "p99_delta_e": m.p99_delta_e,
                "luminance_ratio": m.luminance_ratio,
                "ref_ms": ref_ms,
                "bevy_ms": bevy_ms,
            });
            std::fs::write(json_out, serde_json::to_string_pretty(&doc)?)?;
        }
    }
    Ok(())
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_env_filter("warn").init();
    let args: Args = argh::from_env();
    match run(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("capture failed: {e:#}");
            ExitCode::FAILURE
        }
    }
}
