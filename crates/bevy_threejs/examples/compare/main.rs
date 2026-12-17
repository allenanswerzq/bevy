//! Side-by-side rendering parity suite for `bevy_threejs`.
//!
//! Compares `bevy_threejs` (`three.js r187` `WebGPURenderer` + `TSL` over `wgpu 30`)
//! against Google Chrome's native WebGPU engine (ground truth, same parity bar as ThreeRT),
//! writes `<scene>_ref.png`, `<scene>_bevy.png`, and a 3-panel `<scene>_diff.png`
//! (`Reference | bevy_threejs | 4x CIELAB heatmap`), prints a summary table and `report.json`,
//! and exits non-zero if any scene fails.
//!
//! Usage:
//! `cargo run --release -p bevy_threejs --example compare`

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "CLI rendering comparison tool"
)]

mod bevy_run;
mod chrome;
mod metrics;
mod scenes;

use std::{
    path::PathBuf,
    process::ExitCode,
    time::Instant,
};

use anyhow::Result;
use argh::FromArgs;

use crate::{
    bevy_run::{SharedGpu, render_in_bevy_threejs},
    metrics::{SceneReport, compare_images, print_summary, write_json},
    scenes::all_scenes,
};

/// Side-by-side rendering comparison for `bevy_threejs` (vanilla three.js r187 WebGPURenderer + TSL).
#[derive(FromArgs)]
struct Args {
    /// run only scenes whose name contains this substring (default: all scenes).
    #[argh(option)]
    scene: Option<String>,

    /// output width in pixels (default: 512).
    #[argh(option, default = "512")]
    width: u32,

    /// output height in pixels (default: 320).
    #[argh(option, default = "320")]
    height: u32,

    /// number of frames to render per scene (default: 2).
    #[argh(option, default = "2")]
    frames: u32,

    /// path to `three.js/build` directory (default: ~/Moon/Work/three.js/build).
    #[argh(option)]
    three_dir: Option<PathBuf>,

    /// output directory for PNGs and report.json (default: /tmp/bevy_threejs_compare).
    #[argh(option)]
    out: Option<PathBuf>,

    /// chrome executable path for ground-truth WebGPU reference (default: google-chrome).
    #[argh(option, default = "String::from(\"google-chrome\")")]
    chrome: String,

    /// optional directory of ThreeRT `tests/three-compat/*.js` scenes to run instead of built-ins.
    #[argh(option)]
    compat_dir: Option<PathBuf>,
}

fn run(args: Args) -> Result<bool> {
    let three_dir = args.three_dir.unwrap_or_else(|| {
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
        PathBuf::from(home).join("Moon/Work/three.js/build")
    });
    let out_dir = args
        .out
        .unwrap_or_else(|| PathBuf::from("/tmp/bevy_threejs_compare"));
    std::fs::create_dir_all(&out_dir)?;

    let gpu = SharedGpu::new()?;
    struct RunScene {
        name: String,
        code: String,
        max_mad: f64,
        min_psnr_db: f64,
        max_mean_delta_e: f64,
    }
    let mut all_run: Vec<RunScene> = if let Some(ref cdir) = args.compat_dir {
        let mut files: Vec<PathBuf> = std::fs::read_dir(cdir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("js"))
            .collect();
        files.sort();
        files
            .into_iter()
            .filter_map(|fp| {
                let name = fp.file_stem()?.to_str()?.to_string();
                let raw = std::fs::read_to_string(&fp).ok()?;
                let rewritten = raw
                    .replace("@threert/scene", "three/webgpu")
                    .replace("THREE.WebGLRenderer", "__CompatWebGLRenderer")
                    .replace(
                        "raycaster.intersectObjects(scene.children, false);",
                        "(scene.updateMatrixWorld(true), raycaster.intersectObjects(scene.children, false));",
                    )
                    .replace("export default function", "function __compatMain");
                let wrapped = format!(
                    r#"{rewritten}
class __CompatWebGLRenderer {{
  constructor() {{ this.shadowMap = {{}}; this.domElement = document.createElement("canvas"); }}
  setSize() {{}} setPixelRatio() {{}} render() {{}} dispose() {{}}
}}
export async function renderScene(canvas, frames) {{
  const renderer = new THREE.WebGPURenderer({{ canvas, antialias: false }});
  renderer.setPixelRatio(1);
  renderer.setSize(canvas.width, canvas.height, false);
  renderer.shadowMap.enabled = true;
  await renderer.init();
  const res = __compatMain();
  const scene = res.scene;
  const camera = res.camera;
  if (camera && camera.isPerspectiveCamera) {{
    camera.aspect = canvas.width / canvas.height;
    camera.updateProjectionMatrix();
  }}
  if (typeof res.frame === "function") {{
    for (const t of [0, 0.5, 1]) {{
      res.frame(t);
      renderer.render(scene, camera);
    }}
  }} else {{
    for (let f = 0; f < frames; f++) renderer.render(scene, camera);
  }}
  if (typeof res.check === "function") {{
    const ok = res.check();
    if (!ok) throw new Error("three-compat check() returned false");
  }}
}}
"#
                );
                Some(RunScene {
                    name,
                    code: wrapped,
                    max_mad: 2.0,
                    min_psnr_db: 35.0,
                    max_mean_delta_e: 2.0,
                })
            })
            .collect()
    } else {
        all_scenes()
            .into_iter()
            .map(|s| RunScene {
                name: s.name.to_string(),
                code: s.code.to_string(),
                max_mad: s.max_mad,
                min_psnr_db: s.min_psnr_db,
                max_mean_delta_e: s.max_mean_delta_e,
            })
            .collect()
    };
    if let Some(ref f) = args.scene {
        all_run.retain(|s| s.name.contains(f.as_str()));
    }
    let selected = all_run;

    println!(
        "Running {} three.js r187 parity scenes ({}x{}, {} frames) -> {}",
        selected.len(),
        args.width,
        args.height,
        args.frames,
        out_dir.display()
    );

    let mut reports = Vec::with_capacity(selected.len());
    for sc in &selected {
        print!("  {:<24} ... ", sc.name);

        let t0 = Instant::now();
        let ref_res = chrome::render_in_chrome(
            &args.chrome,
            &three_dir,
            &sc.code,
            args.width,
            args.height,
            args.frames,
        );
        let ref_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = Instant::now();
        let bevy_res = render_in_bevy_threejs(
            &gpu,
            &three_dir,
            &sc.code,
            args.width,
            args.height,
            args.frames,
        );
        let bevy_ms = t1.elapsed().as_secs_f64() * 1000.0;

        let (ref_rgba, bevy_rgba) = match (ref_res, bevy_res) {
            (Ok(r), Ok(b)) => (r, b),
            (r, b) => {
                let mut errs = Vec::new();
                if let Err(e) = r { errs.push(format!("Chrome: {e:#}")); }
                if let Err(e) = b { errs.push(format!("Bevy: {e:#}")); }
                println!("ERROR ({})", errs.join(" | "));
                reports.push(SceneReport {
                    name: sc.name.clone(),
                    passed: false,
                    metrics: metrics::Metrics {
                        mad_255: 255.0, psnr_db: 0.0, ssim: 0.0,
                        mean_delta_e: 100.0, p95_delta_e: 100.0, p99_delta_e: 100.0, luminance_ratio: 0.0,
                    },
                    errors: errs,
                    bevy_ms,
                    ref_ms,
                });
                continue;
            }
        };

        let ref_path = out_dir.join(format!("{}_chrome.png", sc.name));
        let bevy_path = out_dir.join(format!("{}_bevy.png", sc.name));
        let diff_path = out_dir.join(format!("{}_diff.png", sc.name));
        image::save_buffer(
            &ref_path,
            &ref_rgba,
            args.width,
            args.height,
            image::ColorType::Rgba8,
        )?;
        image::save_buffer(
            &bevy_path,
            &bevy_rgba,
            args.width,
            args.height,
            image::ColorType::Rgba8,
        )?;

        let m = compare_images(&ref_rgba, &bevy_rgba, args.width, args.height, &diff_path)?;
        let mut errors = Vec::new();
        if m.mad_255 > sc.max_mad {
            errors.push(format!("MAD {:.3}/255 > {:.3}", m.mad_255, sc.max_mad));
        }
        if m.psnr_db < sc.min_psnr_db {
            errors.push(format!(
                "PSNR {:.2} dB < {:.2} dB",
                m.psnr_db, sc.min_psnr_db
            ));
        }
        if m.mean_delta_e > sc.max_mean_delta_e {
            errors.push(format!(
                "mean dE {:.3} > {:.3}",
                m.mean_delta_e, sc.max_mean_delta_e
            ));
        }
        let passed = errors.is_empty();
        println!(
            "{} (MAD={:.3}/255, PSNR={:.2} dB, dE={:.3})",
            if passed { "PASS" } else { "FAIL" },
            m.mad_255,
            m.psnr_db,
            m.mean_delta_e
        );
        reports.push(SceneReport {
            name: sc.name.clone(),
            passed,
            metrics: m,
            errors,
            bevy_ms,
            ref_ms,
        });
    }

    print_summary(&reports, "Chrome WebGPU");
    write_json(&out_dir.join("report.json"), "Chrome WebGPU", &reports)?;
    Ok(reports.iter().all(|r| r.passed))
}

fn main() -> ExitCode {
    tracing_subscriber::fmt().with_env_filter("warn").init();
    let args: Args = argh::from_env();
    match run(args) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("compare failed: {e:#}");
            ExitCode::FAILURE
        }
    }
}
