//! CSS Color 4 parsing and color conversions for the Canvas 2D engine.

use vello_cpu::color::{parse_color, AlphaColor, Srgb};

/// Parses a CSS Color 4 string into straight sRGB `[r, g, b, a]` in `0.0..=1.0`.
///
/// Returns `None` when `input` is not a valid CSS color.
pub fn parse_css_color(input: &str) -> Option<[f32; 4]> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let parsed = parse_color(trimmed).ok()?;
    let srgb: AlphaColor<Srgb> = parsed.to_alpha_color::<Srgb>();
    let [r, g, b, a] = srgb.components;
    Some([
        r.clamp(0.0, 1.0),
        g.clamp(0.0, 1.0),
        b.clamp(0.0, 1.0),
        a.clamp(0.0, 1.0),
    ])
}

/// Converts straight sRGB `[r, g, b, a]` components into `AlphaColor<Srgb>`.
pub(crate) fn alpha_color(rgba: [f32; 4]) -> AlphaColor<Srgb> {
    AlphaColor::new([
        rgba[0].clamp(0.0, 1.0),
        rgba[1].clamp(0.0, 1.0),
        rgba[2].clamp(0.0, 1.0),
        rgba[3].clamp(0.0, 1.0),
    ])
}
