//! Side-by-side HTML5 Canvas 2D parity suite: `bevy_canvas2d` (`vello_cpu` + `parley`
//! via `bevy_threejs`) vs Google Chrome Canvas 2D across `tools/compare/canvas_scenes/*.js`.

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "CLI rendering comparison tool"
)]

#[path = "compare/metrics.rs"]
mod metrics;

use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::{Command, ExitCode, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};
use argh::FromArgs;
use bevy_threejs::{ModuleRegistry, ThreeJsRuntime};

use crate::metrics::{SceneReport, compare_images, print_summary, write_json};

/// Side-by-side HTML5 Canvas 2D parity comparison against Google Chrome.
#[derive(FromArgs)]
struct Args {
    /// run only scenes whose name contains this substring.
    #[argh(option)]
    scene: Option<String>,

    /// directory of Canvas 2D `.js` scenes (default: tools/compare/canvas_scenes).
    #[argh(option)]
    scenes_dir: Option<PathBuf>,

    /// output directory for PNGs and report.json (default: target/compare/canvas).
    #[argh(option)]
    out: Option<PathBuf>,

    /// chrome executable path (default: google-chrome).
    #[argh(option, default = "String::from(\"google-chrome\")")]
    chrome: String,
}

fn render_canvas2d_in_chrome(chrome_bin: &str, scene_code: &str, w: u32, h: u32) -> Result<Vec<u8>> {
    let listener = TcpListener::bind("127.0.0.1:0").context("bind local HTTP server")?;
    let port = listener.local_addr()?.port();
    listener.set_nonblocking(true)?;

    let html = format!(
        r#"<!doctype html>
<html>
<head><meta charset="utf-8"><style>html,body{{margin:0;padding:0;background:transparent}}</style></head>
<body>
<script type="module">
try {{
{scene_code}
const canvases = Array.from(document.querySelectorAll('canvas'));
const out = document.createElement('canvas');
out.width = {w}; out.height = {h};
const octx = out.getContext('2d');
for (const c of canvases) {{
  const l = parseFloat(c.style.left) || 0;
  const t = parseFloat(c.style.top) || 0;
  octx.drawImage(c, l, t);
}}
const data = octx.getImageData(0, 0, {w}, {h}).data;
await fetch("/done", {{ method: "POST", body: new Uint8Array(data.buffer, data.byteOffset, data.byteLength) }});
}} catch (err) {{
  await fetch("/error", {{ method: "POST", body: String(err?.stack || err) }});
}}
</script>
</body>
</html>"#
    );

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
                    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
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
                    let (method, path) = (
                        parts.first().copied().unwrap_or("GET"),
                        parts.get(1).copied().unwrap_or("/"),
                    );
                    let body = &buf[he..(he + content_len).min(buf.len())];
                    if method == "POST" && path == "/done" {
                        *slot_srv.lock().unwrap() = Some(Ok(body.to_vec()));
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok");
                        let _ = stream.flush();
                        break;
                    } else if method == "POST" && path == "/error" {
                        *slot_srv.lock().unwrap() = Some(Err(String::from_utf8_lossy(body).into_owned()));
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok");
                        let _ = stream.flush();
                        break;
                    } else {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
                            html.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(html.as_bytes());
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let profile_dir = std::env::temp_dir().join(format!("bevy_canvas2d_chrome_{port}"));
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
            "--disable-dev-shm-usage",
            &url,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to spawn {chrome_bin}"))?;

    let deadline = Instant::now() + Duration::from_secs(20);
    let res = loop {
        if let Some(r) = result_slot.lock().unwrap().take() {
            break r.map_err(|e| anyhow!("Chrome canvas error: {e}"));
        }
        if Instant::now() >= deadline {
            break Err(anyhow!("timed out waiting for Chrome Canvas 2D"));
        }
        thread::sleep(Duration::from_millis(15));
    };

    let _ = child.kill();
    let _ = child.wait();
    let _ = server.join();
    let _ = std::fs::remove_dir_all(&profile_dir);
    res
}

fn render_canvas2d_in_bevy(
    adapter: &wgpu::Adapter,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    scene_code: &str,
) -> Result<(u32, u32, Vec<u8>)> {
    let mut rt = ThreeJsRuntime::new(
        adapter.clone(),
        device.clone(),
        queue.clone(),
        800,
        500,
        ModuleRegistry::default(),
    )
    .map_err(|e| anyhow!("{e}"))?;

    // Wrap scene code so multi-canvas scenes composite onto one final output canvas
    let wrapped = format!(
        r#"
const __created = [];
const __origAppend = document.body.appendChild.bind(document.body);
document.body.appendChild = (el) => {{
  if (el && el.tagName === "CANVAS") __created.push(el);
  return __origAppend(el);
}};
{scene_code}
if (__created.length > 1) {{
  const out = document.createElement("canvas");
  out.width = 800; out.height = 500;
  const octx = out.getContext("2d");
  for (const c of __created) {{
    const l = parseFloat(c.style.left) || 0;
    const t = parseFloat(c.style.top) || 0;
    octx.drawImage(c, l, t);
  }}
  globalThis.__finalCanvasId = out._beeCanvasId;
}} else if (__created.length === 1) {{
  globalThis.__finalCanvasId = __created[0]._beeCanvasId;
}}
"#
    );

    rt.load_module("canvas_scene.js", &wrapped)
        .map_err(|e| anyhow!("{e}"))?;
    let _ = rt.step(800, 500, 1.0);

    let id = rt.eval_u32("globalThis.__finalCanvasId || 1").unwrap_or(1);
    rt.readback_canvas2d_rgba8(id).map_err(|e| anyhow!("{e}"))
}

fn run(args: Args) -> Result<bool> {
    let scenes_dir = args
        .scenes_dir
        .unwrap_or_else(|| PathBuf::from("tools/compare/canvas_scenes"));
    let out_dir = args
        .out
        .unwrap_or_else(|| PathBuf::from("target/compare/canvas"));
    std::fs::create_dir_all(&out_dir)?;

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
        label: Some("bevy_canvas2d_compare"),
        ..Default::default()
    }))
    .map_err(|e| anyhow!("failed to request device: {e}"))?;

    let mut files: Vec<PathBuf> = std::fs::read_dir(&scenes_dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("js"))
        .collect();
    files.sort();
    if let Some(ref flt) = args.scene {
        files.retain(|p| {
            p.file_stem()
                .and_then(|s| s.to_str())
                .is_some_and(|n| n.contains(flt.as_str()))
        });
    }

    println!(
        "Running {} HTML5 Canvas 2D parity scenes -> {}",
        files.len(),
        out_dir.display()
    );

    let mut reports = Vec::new();
    for path in &files {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("scene")
            .to_string();
        let code = std::fs::read_to_string(path)?;
        print!("  {:<28} ... ", name);

        let t1 = Instant::now();
        let (w, h, bevy_rgba) = render_canvas2d_in_bevy(&adapter, &device, &queue, &code)?;
        let bevy_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let t0 = Instant::now();
        let ref_rgba = render_canvas2d_in_chrome(&args.chrome, &code, w, h)?;
        let ref_ms = t0.elapsed().as_secs_f64() * 1000.0;

        image::save_buffer(
            out_dir.join(format!("{name}_chrome.png")),
            &ref_rgba,
            w,
            h,
            image::ColorType::Rgba8,
        )?;
        image::save_buffer(
            out_dir.join(format!("{name}_bevy.png")),
            &bevy_rgba,
            w,
            h,
            image::ColorType::Rgba8,
        )?;
        let diff_path = out_dir.join(format!("{name}_diff.png"));
        let m = compare_images(&ref_rgba, &bevy_rgba, w, h, &diff_path)?;

        let mut errors = Vec::new();
        // Text/font scenes have small AA/font differences vs Chrome's system fonts; geometry scenes are near-identical
        let max_de = if name.contains("text") || name.contains("dashboard") {
            6.0
        } else {
            3.5
        };
        if m.mean_delta_e > max_de {
            errors.push(format!("mean dE {:.3} > {:.1}", m.mean_delta_e, max_de));
        }
        let passed = errors.is_empty();
        println!(
            "{} (MAD={:.3}/255, PSNR={:.2} dB, SSIM={:.4}, dE={:.3})",
            if passed { "PASS" } else { "FAIL" },
            m.mad_255,
            m.psnr_db,
            m.ssim,
            m.mean_delta_e
        );
        reports.push(SceneReport {
            name,
            passed,
            metrics: m,
            errors,
            bevy_ms,
            ref_ms,
        });
    }

    print_summary(&reports, "Chrome Canvas 2D");
    write_json(&out_dir.join("report.json"), "Chrome Canvas 2D", &reports)?;
    Ok(reports.iter().all(|r| r.passed))
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_env_filter("warn").init();
    let args: Args = argh::from_env();
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("canvas_compare failed: {e:#}");
            ExitCode::FAILURE
        }
    }
}
