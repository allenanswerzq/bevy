//! Image comparison orchestration, metric parsing, summary table, and JSON reporting.

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::{anyhow, Context, Result};
use threert_render::compare;

use crate::scene::{PickCheck, PickOutcome, Scene, Thresholds};
use crate::{bevy, threert};

/// Shared rendering parameters applied identically to both engines.
#[derive(Clone, Copy, Debug)]
pub struct RenderConfig {
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub spp: u32,
    pub bounces: Option<u32>,
}

impl RenderConfig {
    pub fn bounces_for(self, scene_bounces: u32) -> u32 {
        self.bounces.unwrap_or(scene_bounces).max(1)
    }
}

/// Structured comparison metrics returned by `threert_render::compare::compare`.
#[derive(Clone, Debug)]
pub struct Metrics {
    pub psnr_db: f64,
    pub ssim: f64,
    pub mean_delta_e: f64,
    pub p95_delta_e: f64,
    pub p99_delta_e: f64,
    pub trail_px: u64,
    pub luminance_ratio: f64,
}

impl Metrics {
    pub fn from_json(v: &serde_json::Value) -> Result<Self> {
        let num = |k: &str| {
            v.get(k)
                .and_then(serde_json::Value::as_f64)
                .ok_or_else(|| anyhow!("missing numeric metric '{k}' in compare output"))
        };
        Ok(Self {
            psnr_db: num("psnr_db")?,
            ssim: num("ssim")?,
            mean_delta_e: num("mean_delta_e")?,
            p95_delta_e: num("p95_delta_e")?,
            p99_delta_e: num("p99_delta_e")?,
            trail_px: v
                .get("trail_px")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            luminance_ratio: num("luminance_ratio")?,
        })
    }

    pub fn failures(&self, thresholds: Thresholds) -> Vec<String> {
        let mut errs = Vec::new();
        if self.psnr_db < thresholds.min_psnr_db {
            errs.push(format!(
                "PSNR {:.2} dB < {:.2} dB",
                self.psnr_db, thresholds.min_psnr_db
            ));
        }
        if self.ssim < thresholds.min_ssim {
            errs.push(format!(
                "SSIM {:.4} < {:.4}",
                self.ssim, thresholds.min_ssim
            ));
        }
        if self.mean_delta_e > thresholds.max_mean_delta_e {
            errs.push(format!(
                "mean dE {:.2} > {:.2}",
                self.mean_delta_e, thresholds.max_mean_delta_e
            ));
        }
        if self.p95_delta_e > thresholds.max_p95_delta_e {
            errs.push(format!(
                "p95 dE {:.2} > {:.2}",
                self.p95_delta_e, thresholds.max_p95_delta_e
            ));
        }
        let lum_err = (self.luminance_ratio - 1.0).abs();
        if lum_err > thresholds.max_lum_ratio_err {
            errs.push(format!(
                "|lum_ratio - 1| = {:.3} > {:.3} (ratio {:.3})",
                lum_err, thresholds.max_lum_ratio_err, self.luminance_ratio
            ));
        }
        errs
    }
}

/// Per-scene comparison result including timings, image metrics, and threshold failures.
#[derive(Clone, Debug)]
pub struct SceneReport {
    pub name: String,
    pub threert_ms: f64,
    pub bevy_ms: f64,
    pub metrics: Option<Metrics>,
    pub failures: Vec<String>,
    pub skipped_reason: Option<String>,
}

impl SceneReport {
    pub fn passed(&self) -> bool {
        self.failures.is_empty()
    }

    pub fn skipped(name: String, reason: impl Into<String>) -> Self {
        Self {
            name,
            threert_ms: 0.0,
            bevy_ms: 0.0,
            metrics: None,
            failures: Vec::new(),
            skipped_reason: Some(reason.into()),
        }
    }
}

/// Renders one scene on both `ThreeRT` (`LiveCore`) and `bevy_threert` (`ThreeRtPlugin`),
/// writes `<view>_threert.png`, `<view>_bevy.png`, and `<view>_diff.png` for every camera view,
/// and compares each view independently.
pub fn compare_scene(
    scene: &Scene,
    config: RenderConfig,
    out_dir: &Path,
) -> Result<Vec<SceneReport>> {
    let views = scene.camera_views();
    let threert_pngs: Vec<PathBuf> = views
        .iter()
        .map(|(name, _)| out_dir.join(format!("{name}_threert.png")))
        .collect();
    let bevy_pngs: Vec<PathBuf> = views
        .iter()
        .map(|(name, _)| out_dir.join(format!("{name}_bevy.png")))
        .collect();
    let diff_pngs: Vec<PathBuf> = views
        .iter()
        .map(|(name, _)| out_dir.join(format!("{name}_diff.png")))
        .collect();

    let threert_refs: Vec<&Path> = threert_pngs.iter().map(PathBuf::as_path).collect();
    let bevy_refs: Vec<&Path> = bevy_pngs.iter().map(PathBuf::as_path).collect();

    let t0 = Instant::now();
    let threert_picks = threert::render(scene, config, &threert_refs)
        .with_context(|| format!("ThreeRT render failed for '{}'", scene.name))?;
    let threert_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let t1 = Instant::now();
    let bevy_picks = bevy::render(scene, config, &bevy_refs)
        .with_context(|| format!("bevy_threert render failed for '{}'", scene.name))?;
    let bevy_ms = t1.elapsed().as_secs_f64() * 1000.0;

    let pick_failures = compare_picks(&scene.pick_checks, &threert_picks, &bevy_picks);

    let mut reports = Vec::with_capacity(views.len());
    for (idx, (view_name, _)) in views.into_iter().enumerate() {
        let raw = compare::compare(&threert_pngs[idx], &bevy_pngs[idx], Some(&diff_pngs[idx]))
            .with_context(|| format!("image comparison failed for '{view_name}'"))?;
        let metrics = Metrics::from_json(&raw)?;
        let mut failures = metrics.failures(scene.thresholds);
        if idx == 0 {
            failures.extend(pick_failures.iter().cloned());
        }
        reports.push(SceneReport {
            name: view_name,
            threert_ms,
            bevy_ms,
            metrics: Some(metrics),
            failures,
            skipped_reason: None,
        });
    }
    Ok(reports)
}

fn compare_picks(
    checks: &[PickCheck],
    threert: &[PickOutcome],
    bevy: &[PickOutcome],
) -> Vec<String> {
    let mut errs = Vec::new();
    if checks.is_empty() {
        return errs;
    }
    if threert.len() != checks.len() || bevy.len() != checks.len() {
        errs.push(format!(
            "pick count mismatch: expected {}, got ThreeRT={} bevy={}",
            checks.len(),
            threert.len(),
            bevy.len()
        ));
        return errs;
    }
    for (idx, ((check, rt), bv)) in checks.iter().zip(threert).zip(bevy).enumerate() {
        if rt.uv.distance(check.uv) > 1e-5 || bv.uv.distance(check.uv) > 1e-5 {
            errs.push(format!(
                "pick[{idx}] uv mismatch: expected {:?}, ThreeRT={:?}, bevy={:?}",
                check.uv, rt.uv, bv.uv
            ));
        }
        if let Some(expected_name) = check.expect_name {
            let rt_name = rt.hit.as_ref().map(|h| h.name.as_str());
            if rt_name != Some(expected_name) {
                errs.push(format!(
                    "pick[{idx}] at ({:.3}, {:.3}): expected ThreeRT hit {expected_name:?}, got {rt_name:?}",
                    check.uv.x, check.uv.y
                ));
            }
        }
        if check.expect_instance.is_some() {
            let rt_inst = rt.hit.as_ref().and_then(|h| h.instance_index);
            if rt_inst != check.expect_instance {
                errs.push(format!(
                    "pick[{idx}] at ({:.3}, {:.3}): expected instance {:?}, got {:?}",
                    check.uv.x, check.uv.y, check.expect_instance, rt_inst
                ));
            }
        }
        match (&rt.hit, &bv.hit) {
            (None, None) => {}
            (Some(rh), Some(bh)) => {
                if rh.name != bh.name {
                    errs.push(format!(
                        "pick[{idx}] name mismatch: ThreeRT={:?} vs bevy={:?}",
                        rh.name, bh.name
                    ));
                }
                if rh.instance_index != bh.instance_index {
                    errs.push(format!(
                        "pick[{idx}] instance mismatch: ThreeRT={:?} vs bevy={:?}",
                        rh.instance_index, bh.instance_index
                    ));
                }
                let dist = rh.position.distance(bh.position);
                if dist > 1e-3 {
                    errs.push(format!(
                        "pick[{idx}] position mismatch: ThreeRT={:?} vs bevy={:?} (dist={dist:.5})",
                        rh.position, bh.position
                    ));
                }
                if !bh.resolved_entity {
                    errs.push(format!(
                        "pick[{idx}] hit {:?} did not resolve a Bevy Entity",
                        bh.name
                    ));
                }
            }
            (rt_h, bv_h) => {
                errs.push(format!(
                    "pick[{idx}] hit/miss mismatch: ThreeRT={rt_h:?} vs bevy={bv_h:?}"
                ));
            }
        }
    }
    errs
}

pub fn print_summary(reports: &[SceneReport]) {
    println!();
    println!(
        "{:<24} {:>9} {:>8} {:>8} {:>8} {:>8} {:>10} {:>10} {:>6}",
        "scene", "PSNR dB", "SSIM", "mean dE", "p95 dE", "lum", "threert ms", "bevy ms", "status"
    );
    println!("{}", "-".repeat(101));
    for r in reports {
        if let Some(ref m) = r.metrics {
            let status = if r.passed() { "PASS" } else { "FAIL" };
            println!(
                "{:<24} {:>9.2} {:>8.4} {:>8.2} {:>8.2} {:>8.3} {:>10.1} {:>10.1} {:>6}",
                r.name,
                m.psnr_db,
                m.ssim,
                m.mean_delta_e,
                m.p95_delta_e,
                m.luminance_ratio,
                r.threert_ms,
                r.bevy_ms,
                status
            );
        } else {
            println!(
                "{:<24} {:>9} {:>8} {:>8} {:>8} {:>8} {:>10} {:>10} {:>6}",
                r.name, "-", "-", "-", "-", "-", "-", "-", "SKIP"
            );
        }
    }
}

pub fn write_json(out_dir: &Path, config: RenderConfig, reports: &[SceneReport]) -> Result<()> {
    let entries: Vec<_> = reports
        .iter()
        .map(|r| {
            if let Some(ref m) = r.metrics {
                serde_json::json!({
                    "scene": r.name,
                    "passed": r.passed(),
                    "skipped": false,
                    "failures": r.failures,
                    "threert_ms": (r.threert_ms * 10.0).round() / 10.0,
                    "bevy_ms": (r.bevy_ms * 10.0).round() / 10.0,
                    "psnr_db": m.psnr_db,
                    "ssim": m.ssim,
                    "mean_delta_e": m.mean_delta_e,
                    "p95_delta_e": m.p95_delta_e,
                    "p99_delta_e": m.p99_delta_e,
                    "trail_px": m.trail_px,
                    "luminance_ratio": m.luminance_ratio,
                })
            } else {
                serde_json::json!({
                    "scene": r.name,
                    "passed": true,
                    "skipped": true,
                    "skipped_reason": r.skipped_reason,
                })
            }
        })
        .collect();
    let payload = serde_json::json!({
        "width": config.width,
        "height": config.height,
        "frames": config.frames,
        "spp": config.spp,
        "all_passed": reports.iter().all(SceneReport::passed),
        "scenes": entries,
    });
    let path = out_dir.join("report.json");
    std::fs::write(&path, serde_json::to_string_pretty(&payload)?)
        .with_context(|| format!("failed to write {}", path.display()))
}
