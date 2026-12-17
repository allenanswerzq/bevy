//! Ground-truth reference renderer using headless Google Chrome's WebGPU engine.
//!
//! Spawns a tiny local TCP HTTP server serving `three.js/build/*`, an HTML harness
//! with `<script type="importmap">`, and the scene JS module. Chrome renders the
//! exact `width x height` canvas and POSTs the PNG bytes back to `/done`.

use std::{
    io::{Read, Write},
    net::TcpListener,
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, anyhow};

pub fn render_in_chrome(
    chrome_bin: &str,
    three_dir: &Path,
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
    "three/nodes": "/three/three.nodes.js"
  }}
}}
</script>
</head>
<body>
<canvas id="c" width="{width}" height="{height}"></canvas>
<script type="module">
import {{ renderScene }} from "/scene.js";

// Capture the GPUDevice + format configured on the canvas so we can read back directly via WebGPU.
let configuredDevice = null;
let configuredFormat = "bgra8unorm";
const origConfigure = GPUCanvasContext.prototype.configure;
GPUCanvasContext.prototype.configure = function(cfg) {{
  configuredDevice = cfg.device;
  configuredFormat = cfg.format || navigator.gpu.getPreferredCanvasFormat();
  return origConfigure.call(this, {{
    ...cfg,
    usage: (cfg.usage ?? GPUTextureUsage.RENDER_ATTACHMENT) | GPUTextureUsage.COPY_SRC,
  }});
}};

async function run() {{
  try {{
    const canvas = document.getElementById("c");
    const adapter = await navigator.gpu?.requestAdapter();
    if (!adapter) throw new Error("Chrome navigator.gpu.requestAdapter() returned null");
    await renderScene(canvas, {frames});
    if (!configuredDevice) throw new Error("Canvas was not configured with WebGPU");
    const ctx = canvas.getContext("webgpu");
    const tex = ctx.getCurrentTexture();
    const w = canvas.width, h = canvas.height;
    const bpr = Math.ceil((w * 4) / 256) * 256;
    const readback = configuredDevice.createBuffer({{
      size: bpr * h,
      usage: GPUBufferUsage.COPY_DST | GPUBufferUsage.MAP_READ,
    }});
    const enc = configuredDevice.createCommandEncoder();
    enc.copyTextureToBuffer({{ texture: tex }}, {{ buffer: readback, bytesPerRow: bpr, rowsPerImage: h }}, [w, h, 1]);
    configuredDevice.queue.submit([enc.finish()]);
    await readback.mapAsync(GPUMapMode.READ);
    const mapped = new Uint8Array(readback.getMappedRange());
    const out = new Uint8Array(w * h * 4);
    const isBgra = configuredFormat.startsWith("bgra");
    for (let y = 0; y < h; y++) {{
      const srcRow = y * bpr;
      const dstRow = y * w * 4;
      if (isBgra) {{
        for (let x = 0; x < w; x++) {{
          const s = srcRow + x * 4, d = dstRow + x * 4;
          out[d] = mapped[s + 2]; out[d + 1] = mapped[s + 1]; out[d + 2] = mapped[s]; out[d + 3] = mapped[s + 3];
        }}
      }} else {{
        out.set(mapped.subarray(srcRow, srcRow + w * 4), dstRow);
      }}
    }}
    readback.unmap();
    await fetch("/done", {{ method: "POST", body: out }});
  }} catch (err) {{
    await fetch("/error", {{ method: "POST", body: String(err?.stack || err) }});
  }}
}}
run();
</script>
</body>
</html>"#
    );

    let three_dir = three_dir.to_path_buf();
    let scene_code = scene_code.to_string();
    let result_slot: Arc<Mutex<Option<Result<Vec<u8>, String>>>> = Arc::new(Mutex::new(None));
    let slot_srv = result_slot.clone();

    let server_handle = thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(30);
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
                                        buf.windows(4).position(|w| w == b"\r\n\r\n")
                                {
                                    header_end = Some(pos + 4);
                                    let hdr = String::from_utf8_lossy(&buf[..pos]);
                                    for line in hdr.lines() {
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
                    let first_line = String::from_utf8_lossy(&buf[..he])
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    let parts: Vec<&str> = first_line.split_whitespace().collect();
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
                        let msg = String::from_utf8_lossy(body).into_owned();
                        *slot_srv.lock().unwrap() = Some(Err(msg));
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: 2\r\n\r\nok");
                        let _ = stream.flush();
                        break;
                    } else if path == "/" || path == "/index.html" {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
                            html.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(html.as_bytes());
                    } else if path == "/scene.js" {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/javascript; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
                            scene_code.len()
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        let _ = stream.write_all(scene_code.as_bytes());
                    } else if let Some(rel) = path.strip_prefix("/three/") {
                        let file_path = three_dir.join(rel);
                        if let Ok(bytes) = std::fs::read(&file_path) {
                            let resp = format!(
                                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: application/javascript; charset=utf-8\r\nContent-Length: {}\r\n\r\n",
                                bytes.len()
                            );
                            let _ = stream.write_all(resp.as_bytes());
                            let _ = stream.write_all(&bytes);
                        } else {
                            let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                        }
                    } else {
                        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nConnection: close\r\nContent-Length: 0\r\n\r\n");
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(5));
                }
                Err(_) => break,
            }
        }
    });

    let url = format!("http://127.0.0.1:{port}/");
    let profile_dir = std::env::temp_dir().join(format!("bevy_threejs_chrome_{port}"));
    let _ = std::fs::create_dir_all(&profile_dir);
    let user_data_arg = format!("--user-data-dir={}", profile_dir.display());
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
            &url,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| format!("failed to spawn {chrome_bin}"))?;

    let deadline = Instant::now() + Duration::from_secs(25);
    let png_bytes = loop {
        if let Some(res) = result_slot.lock().unwrap().take() {
            break res.map_err(|e| anyhow!("Chrome scene error: {e}"));
        }
        if Instant::now() >= deadline {
            break Err(anyhow!("timed out waiting for Chrome WebGPU render"));
        }
        thread::sleep(Duration::from_millis(20));
    };

    let _ = child.kill();
    let _ = child.wait();
    let _ = server_handle.join();
    let _ = std::fs::remove_dir_all(&profile_dir);

    let raw_rgba = png_bytes?;
    let expected = (width * height * 4) as usize;
    if raw_rgba.len() != expected {
        return Err(anyhow!(
            "Chrome returned {} bytes, expected {} ({}x{} RGBA8)",
            raw_rgba.len(),
            expected,
            width,
            height
        ));
    }
    Ok(raw_rgba)
}
