//! Side-by-side rendering comparison between native `threert-render` (`LiveCore`)
//! and `bevy_threert` (`ThreeRtPlugin`).
//!
//! Renders each scene headlessly at identical resolution, sample count, bounce depth,
//! and frame sequence on both engines, writes `<scene>_threert.png`, `<scene>_bevy.png`,
//! and a 3-panel `<scene>_diff.png` (`ThreeRT | bevy_threert | 4x CIELAB heatmap`),
//! prints a summary table and `report.json`, and exits non-zero if any scene fails.
//!
//! Usage:
//! `cargo run --release -p bevy_threert --example compare`

#![expect(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "CLI rendering comparison tool"
)]

extern crate alloc;

mod bevy;
mod report;
mod scene;
mod scenes;
mod threert;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use argh::FromArgs;
use bevy_log::tracing_subscriber::{fmt, EnvFilter};
use threert_render::gpu::Gpu;

use crate::report::{compare_scene, print_summary, write_json, RenderConfig, SceneReport};

/// Side-by-side rendering comparison between `bevy_threert` and native `threert-render`.
#[derive(FromArgs)]
struct Args {
    /// run only scenes whose name contains this substring (default: all scenes).
    #[argh(option)]
    scene: Option<String>,

    /// output width in pixels (default: 640).
    #[argh(option, default = "640")]
    width: u32,

    /// output height in pixels (default: 360).
    #[argh(option, default = "360")]
    height: u32,

    /// number of frames to accumulate on both engines (default: 16).
    #[argh(option, default = "16")]
    frames: u32,

    /// samples per pixel per frame (default: 2).
    #[argh(option, default = "2")]
    spp: u32,

    /// optional bounce-depth override applied to all selected scenes.
    #[argh(option)]
    bounces: Option<u32>,

    /// output directory for PNGs, diff sheets, and report.json (default: target/threert-compare).
    #[argh(option, default = "default_out_dir()")]
    out: PathBuf,

    /// list available scenes and exit.
    #[argh(switch)]
    list: bool,
}

fn default_out_dir() -> PathBuf {
    PathBuf::from("target/threert-compare")
}

fn main() -> ExitCode {
    match run() {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<bool> {
    let _ = fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("warn,bevy_threert=info")),
        )
        .try_init();

    let args: Args = argh::from_env();
    let all = scenes::all();

    if args.list {
        for s in &all {
            let tag = if s.requires_hwrt { "[hwrt] " } else { "" };
            println!("{:<24} {tag}{}", s.name, s.description);
        }
        return Ok(true);
    }

    let selected: Vec<_> = match &args.scene {
        Some(filter) => all
            .into_iter()
            .filter(|s| s.name.contains(filter.as_str()))
            .collect(),
        None => all,
    };
    if selected.is_empty() {
        anyhow::bail!("no scenes matched filter {:?}", args.scene);
    }

    std::fs::create_dir_all(&args.out)
        .with_context(|| format!("failed to create output dir {}", args.out.display()))?;

    let config = RenderConfig {
        width: args.width.max(16),
        height: args.height.max(16),
        frames: args.frames.max(1),
        spp: args.spp.clamp(1, 16),
        bounces: args.bounces,
    };
    let hwrt = Gpu::new()?.hwrt;

    println!(
        "bevy_threert compare ({}x{}, {} frames x {} spp, hwrt={}) -> {}",
        config.width,
        config.height,
        config.frames,
        config.spp,
        hwrt,
        args.out.display()
    );
    println!();

    let mut reports: Vec<SceneReport> = Vec::with_capacity(selected.len());
    for scene in &selected {
        print!("  running {:<24} ... ", scene.name);
        let _ = std::io::stdout().flush();
        if scene.requires_hwrt && !hwrt {
            let reason = "requires hardware ray tracing (hwrt=false)";
            println!("SKIP ({reason})");
            for (view_name, _) in scene.camera_views() {
                reports.push(SceneReport::skipped(view_name, reason));
            }
            continue;
        }
        let scene_reports = compare_scene(scene, config, &args.out)?;
        if scene_reports.len() == 1 {
            let report = &scene_reports[0];
            let status = if report.passed() { "PASS" } else { "FAIL" };
            if let Some(ref m) = report.metrics {
                println!(
                    "{status} (PSNR {:.2} dB, SSIM {:.4}, mean dE {:.2}, p95 dE {:.2}, lum {:.3})",
                    m.psnr_db, m.ssim, m.mean_delta_e, m.p95_delta_e, m.luminance_ratio
                );
            }
        } else {
            let all_ok = scene_reports.iter().all(SceneReport::passed);
            println!("{}", if all_ok { "PASS" } else { "FAIL" });
            for report in &scene_reports {
                let status = if report.passed() { "PASS" } else { "FAIL" };
                if let Some(ref m) = report.metrics {
                    println!(
                        "    view  {:<22} -> {status} (PSNR {:.2} dB, SSIM {:.4}, mean dE {:.2}, p95 dE {:.2}, lum {:.3})",
                        report.name,
                        m.psnr_db,
                        m.ssim,
                        m.mean_delta_e,
                        m.p95_delta_e,
                        m.luminance_ratio
                    );
                }
            }
        }
        reports.extend(scene_reports);
    }

    print_summary(&reports);
    write_json(&args.out, config, &reports)?;

    let all_passed = reports.iter().all(SceneReport::passed);
    if !all_passed {
        eprintln!();
        for r in reports.iter().filter(|r| !r.passed()) {
            eprintln!("FAIL {}: {}", r.name, r.failures.join("; "));
        }
    }
    Ok(all_passed)
}
