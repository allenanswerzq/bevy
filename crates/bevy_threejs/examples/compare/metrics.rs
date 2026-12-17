//! Perceptual and pixel-exact image comparison metrics (MAD, PSNR, SSIM, CIELAB dE)
//! plus 3-panel diff PNG (`Reference | bevy_threejs | 4x CIELAB heatmap`) and `report.json`.

use std::path::Path;

use anyhow::Result;
use serde_json::json;

#[derive(Clone, Debug)]
pub struct Metrics {
    pub mad_255: f64,
    pub psnr_db: f64,
    pub ssim: f64,
    pub mean_delta_e: f64,
    pub p95_delta_e: f64,
    pub p99_delta_e: f64,
    pub luminance_ratio: f64,
}

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn rgb_to_lab(r8: u8, g8: u8, b8: u8) -> (f64, f64, f64) {
    let r = srgb_to_linear(r8 as f64 / 255.0);
    let g = srgb_to_linear(g8 as f64 / 255.0);
    let b = srgb_to_linear(b8 as f64 / 255.0);
    let x = (r * 0.4124564 + g * 0.3575761 + b * 0.1804375) / 0.95047;
    let y = r * 0.2126729 + g * 0.7151522 + b * 0.0721750;
    let z = (r * 0.0193339 + g * 0.1191920 + b * 0.9503041) / 1.08883;
    let f = |t: f64| {
        if t > 0.008856 {
            t.cbrt()
        } else {
            7.787 * t + 16.0 / 116.0
        }
    };
    let fx = f(x);
    let fy = f(y);
    let fz = f(z);
    (116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz))
}

fn luma(r8: u8, g8: u8, b8: u8) -> f64 {
    0.2126 * (r8 as f64) + 0.7152 * (g8 as f64) + 0.0722 * (b8 as f64)
}

/// Compare two RGBA8 images of identical dimensions `(w, h)` and write a 3-panel diff PNG.
pub fn compare_images(
    ref_rgba: &[u8],
    cand_rgba: &[u8],
    w: u32,
    h: u32,
    diff_path: &Path,
) -> Result<Metrics> {
    let n = (w * h) as usize;
    let mut sum_abs = 0.0f64;
    let mut sum_sq = 0.0f64;
    let mut des = Vec::with_capacity(n);
    let mut sum_l_ref = 0.0f64;
    let mut sum_l_cand = 0.0f64;
    let mut l_ref = Vec::with_capacity(n);
    let mut l_cand = Vec::with_capacity(n);

    // 3-panel diff image: Reference | bevy_threejs | 4x CIELAB heatmap
    let mut diff_buf = vec![0u8; (w * 3 * h * 4) as usize];

    for y in 0..h {
        for x in 0..w {
            let i = (y * w + x) as usize;
            let o = i * 4;
            let (r0, g0, b0) = (ref_rgba[o], ref_rgba[o + 1], ref_rgba[o + 2]);
            let (r1, g1, b1) = (cand_rgba[o], cand_rgba[o + 1], cand_rgba[o + 2]);

            let dr = (r0 as f64 - r1 as f64).abs();
            let dg = (g0 as f64 - g1 as f64).abs();
            let db = (b0 as f64 - b1 as f64).abs();
            sum_abs += dr + dg + db;
            sum_sq += dr * dr + dg * dg + db * db;

            let (l0, a0, bb0) = rgb_to_lab(r0, g0, b0);
            let (l1, a1, bb1) = rgb_to_lab(r1, g1, b1);
            let de = ((l0 - l1).powi(2) + (a0 - a1).powi(2) + (bb0 - bb1).powi(2)).sqrt();
            des.push(de);

            let lr = luma(r0, g0, b0);
            let lc = luma(r1, g1, b1);
            sum_l_ref += lr;
            sum_l_cand += lc;
            l_ref.push(lr);
            l_cand.push(lc);

            // Panel 0: Reference
            let p0 = ((y * w * 3 + x) * 4) as usize;
            diff_buf[p0..p0 + 4].copy_from_slice(&[r0, g0, b0, 255]);
            // Panel 1: Candidate (bevy_threejs)
            let p1 = ((y * w * 3 + w + x) * 4) as usize;
            diff_buf[p1..p1 + 4].copy_from_slice(&[r1, g1, b1, 255]);
            // Panel 2: 4x CIELAB heatmap
            let t = (de * 4.0 / 100.0).clamp(0.0, 1.0);
            let hr = (t * 255.0) as u8;
            let hg = ((1.0 - (t - 0.5).abs() * 2.0).clamp(0.0, 1.0) * 255.0) as u8;
            let hb = ((1.0 - t) * 255.0 * 0.4) as u8;
            let p2 = ((y * w * 3 + w * 2 + x) * 4) as usize;
            diff_buf[p2..p2 + 4].copy_from_slice(&[hr, hg, hb, 255]);
        }
    }

    image::save_buffer(diff_path, &diff_buf, w * 3, h, image::ColorType::Rgba8)?;

    let mad_255 = sum_abs / (n as f64 * 3.0);
    let mse = sum_sq / (n as f64 * 3.0);
    let psnr_db = if mse <= 1e-12 {
        99.99
    } else {
        10.0 * ((255.0 * 255.0) / mse).log10()
    };

    // Global SSIM on luminance
    let mu_x = sum_l_ref / n as f64;
    let mu_y = sum_l_cand / n as f64;
    let mut var_x = 0.0;
    let mut var_y = 0.0;
    let mut cov_xy = 0.0;
    for i in 0..n {
        let dx = l_ref[i] - mu_x;
        let dy = l_cand[i] - mu_y;
        var_x += dx * dx;
        var_y += dy * dy;
        cov_xy += dx * dy;
    }
    var_x /= n as f64;
    var_y /= n as f64;
    cov_xy /= n as f64;
    let c1 = (0.01 * 255.0_f64).powi(2);
    let c2 = (0.03 * 255.0_f64).powi(2);
    let ssim = ((2.0 * mu_x * mu_y + c1) * (2.0 * cov_xy + c2))
        / ((mu_x * mu_x + mu_y * mu_y + c1) * (var_x + var_y + c2));

    let mean_delta_e = des.iter().sum::<f64>() / n as f64;
    des.sort_by(|a, b| a.total_cmp(b));
    let p95_delta_e = des[(n * 95 / 100).min(n - 1)];
    let p99_delta_e = des[(n * 99 / 100).min(n - 1)];
    let luminance_ratio = if sum_l_ref > 1e-6 {
        sum_l_cand / sum_l_ref
    } else {
        1.0
    };

    Ok(Metrics {
        mad_255,
        psnr_db,
        ssim,
        mean_delta_e,
        p95_delta_e,
        p99_delta_e,
        luminance_ratio,
    })
}

pub struct SceneReport {
    pub name: String,
    pub passed: bool,
    pub metrics: Metrics,
    pub errors: Vec<String>,
    pub bevy_ms: f64,
    pub ref_ms: f64,
}

pub fn print_summary(reports: &[SceneReport], reference_label: &str) {
    println!("\n=== bevy_threejs vs {reference_label} parity summary ===");
    println!(
        "{:<24} {:>7} {:>8} {:>7} {:>8} {:>8} {:>8} {:>8}  {}",
        "Scene", "MAD/255", "PSNR dB", "SSIM", "mean dE", "p95 dE", "ref ms", "bevy ms", "Status"
    );
    println!("{}", "-".repeat(102));
    for r in reports {
        let status = if r.passed { "PASS" } else { "FAIL" };
        println!(
            "{:<24} {:>7.3} {:>8.2} {:>7.4} {:>8.3} {:>8.3} {:>8.1} {:>8.1}  {}",
            r.name,
            r.metrics.mad_255,
            r.metrics.psnr_db,
            r.metrics.ssim,
            r.metrics.mean_delta_e,
            r.metrics.p95_delta_e,
            r.ref_ms,
            r.bevy_ms,
            status
        );
        for e in &r.errors {
            println!("    ! {e}");
        }
    }
    let pass_count = reports.iter().filter(|r| r.passed).count();
    println!("{}/{} scenes passed.\n", pass_count, reports.len());
}

pub fn write_json(path: &Path, reference_label: &str, reports: &[SceneReport]) -> Result<()> {
    let items: Vec<_> = reports
        .iter()
        .map(|r| {
            json!({
                "name": r.name,
                "passed": r.passed,
                "errors": r.errors,
                "mad_255": r.metrics.mad_255,
                "psnr_db": r.metrics.psnr_db,
                "ssim": r.metrics.ssim,
                "mean_delta_e": r.metrics.mean_delta_e,
                "p95_delta_e": r.metrics.p95_delta_e,
                "p99_delta_e": r.metrics.p99_delta_e,
                "luminance_ratio": r.metrics.luminance_ratio,
                "ref_ms": r.ref_ms,
                "bevy_ms": r.bevy_ms,
            })
        })
        .collect();
    let doc = json!({
        "reference": reference_label,
        "scenes": items,
    });
    std::fs::write(path, serde_json::to_string_pretty(&doc)?)?;
    Ok(())
}
