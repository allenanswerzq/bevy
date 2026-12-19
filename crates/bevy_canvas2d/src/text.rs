//! CSS font parsing, Parley text layout, metrics, and `vello_cpu` glyph rendering.
//!
//! Embeds IBM Plex Sans Regular so WebAssembly and native builds share consistent
//! default typography and `measureText` metrics, while native builds with
//! `fonts` additionally discover installed system fonts via Fontique.

use alloc::{borrow::Cow, string::String, sync::Arc, vec::Vec};

use parley::{
    fontique::{Blob, GenericFamily as FontiqueGeneric},
    FontContext, FontFamily, FontStyle, FontWeight, FontWidth, Layout, LayoutContext,
    PositionedLayoutItem, StyleProperty,
};
use vello_cpu::{kurbo::Affine, peniko::FontData, Glyph, RenderContext, Resources};

use crate::ops::{CanvasTextAlign, CanvasTextBaseline, CanvasTextDirection, CanvasTextMetrics};

/// Embedded sans-serif OpenType font (IBM Plex Sans Regular, SIL OFL 1.1).
const DEFAULT_FONT_BYTES: &[u8] = include_bytes!("../assets/IBMPlexSans-Regular.otf");

/// Minimum and maximum clamped CSS font sizes in pixels.
const MIN_FONT_SIZE: f32 = 0.5;
const MAX_FONT_SIZE: f32 = 2048.0;

/// Parsed fields of a CSS `font` shorthand string.
#[derive(Clone, Debug, PartialEq)]
pub struct ParsedFont {
    /// Font size in CSS pixels.
    pub size: f32,
    /// CSS font weight (`1.0..=1000.0`, normal = `400.0`, bold = `700.0`).
    pub weight: f32,
    /// Whether italic or oblique style was requested.
    pub style: FontStyle,
    /// CSS font-stretch / width factor.
    pub width: FontWidth,
    /// Raw CSS `font-family` list (e.g. `"Helvetica Neue", Arial, sans-serif`).
    pub family: String,
}

impl Default for ParsedFont {
    fn default() -> Self {
        Self {
            size: 10.0,
            weight: 400.0,
            style: FontStyle::Normal,
            width: FontWidth::NORMAL,
            family: String::from("sans-serif"),
        }
    }
}

/// CSS `font` shorthand prefix keywords (style, weight, variant, stretch).
#[derive(strum::EnumString)]
#[strum(serialize_all = "kebab-case", ascii_case_insensitive)]
enum FontKeyword {
    #[strum(serialize = "normal", serialize = "small-caps", serialize = "none")]
    Ignore,
    Italic,
    Oblique,
    #[strum(serialize = "bold", serialize = "bolder")]
    Bold,
    Lighter,
    UltraCondensed,
    ExtraCondensed,
    Condensed,
    SemiCondensed,
    SemiExpanded,
    Expanded,
    ExtraExpanded,
    UltraExpanded,
}

/// CSS absolute font-size keywords.
#[derive(strum::EnumString)]
#[strum(serialize_all = "kebab-case", ascii_case_insensitive)]
enum FontSizeKeyword {
    XxSmall,
    XSmall,
    Small,
    Medium,
    Large,
    XLarge,
    XxLarge,
    XxxLarge,
}

impl FontSizeKeyword {
    fn px(self) -> f32 {
        match self {
            Self::XxSmall => 9.0,
            Self::XSmall => 10.0,
            Self::Small => 13.0,
            Self::Medium => 16.0,
            Self::Large => 18.0,
            Self::XLarge => 24.0,
            Self::XxLarge => 32.0,
            Self::XxxLarge => 48.0,
        }
    }
}

/// Parses a CSS `font` shorthand string (e.g. `"bold 14px/1.4 'Inter', sans-serif"`).
///
/// Follows the Canvas 2D default of `10px sans-serif` for missing pieces and
/// returns `None` if no valid font size and family can be found.
pub fn parse_css_font(input: &str) -> Option<ParsedFont> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }

    let tokens = tokenize_font(trimmed);
    if tokens.is_empty() {
        return None;
    }

    let mut style = FontStyle::Normal;
    let mut weight = 400.0f32;
    let mut width = FontWidth::NORMAL;

    let mut size_idx = None;
    let mut size_px = 10.0f32;

    for (idx, &(_, token)) in tokens.iter().enumerate() {
        if let Some(px) = parse_font_size(token) {
            size_idx = Some(idx);
            size_px = px;
            break;
        }
        match token.parse::<FontKeyword>() {
            Ok(FontKeyword::Ignore) => {}
            Ok(FontKeyword::Italic) => style = FontStyle::Italic,
            Ok(FontKeyword::Oblique) => style = FontStyle::Oblique(None),
            Ok(FontKeyword::Bold) => weight = 700.0,
            Ok(FontKeyword::Lighter) => weight = 300.0,
            Ok(FontKeyword::UltraCondensed) => width = FontWidth::ULTRA_CONDENSED,
            Ok(FontKeyword::ExtraCondensed) => width = FontWidth::EXTRA_CONDENSED,
            Ok(FontKeyword::Condensed) => width = FontWidth::CONDENSED,
            Ok(FontKeyword::SemiCondensed) => width = FontWidth::SEMI_CONDENSED,
            Ok(FontKeyword::SemiExpanded) => width = FontWidth::SEMI_EXPANDED,
            Ok(FontKeyword::Expanded) => width = FontWidth::EXPANDED,
            Ok(FontKeyword::ExtraExpanded) => width = FontWidth::EXTRA_EXPANDED,
            Ok(FontKeyword::UltraExpanded) => width = FontWidth::ULTRA_EXPANDED,
            Err(_) => {
                if let Ok(num) = token.parse::<f32>()
                    && (1.0..=1000.0).contains(&num)
                {
                    weight = num;
                } else {
                    return None;
                }
            }
        }
    }

    let size_idx = size_idx?;
    let &(family_offset, _) = tokens.get(size_idx + 1)?;
    let family = trimmed[family_offset..].trim();
    if family.is_empty() {
        return None;
    }

    Some(ParsedFont {
        size: size_px.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
        weight,
        style,
        width,
        family: String::from(family),
    })
}

/// Splits a CSS `font` prefix on whitespace while preserving quoted strings.
fn tokenize_font(input: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let start = i;
        if bytes[i] == b'"' || bytes[i] == b'\'' {
            let quote = bytes[i];
            i += 1;
            while i < bytes.len() && bytes[i] != quote {
                if bytes[i] == b'\\' && i + 1 < bytes.len() {
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if i < bytes.len() {
                i += 1;
            }
        } else {
            while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                i += 1;
            }
        }
        out.push((start, &input[start..i]));
    }
    out
}

/// Parses the `<font-size>[/<line-height>]` token into CSS pixels.
fn parse_font_size(token: &str) -> Option<f32> {
    let size_part = token.split('/').next()?.trim();
    if let Ok(keyword) = size_part.parse::<FontSizeKeyword>() {
        return Some(keyword.px());
    }
    let lower = size_part.to_ascii_lowercase();
    const UNITS: &[(&str, f32)] = &[
        ("px", 1.0),
        ("pt", 96.0 / 72.0),
        ("pc", 16.0),
        ("rem", 16.0),
        ("em", 16.0),
        ("in", 96.0),
        ("cm", 96.0 / 2.54),
        ("mm", 96.0 / 25.4),
        ("%", 0.16),
    ];
    let (num_str, factor) = UNITS
        .iter()
        .find_map(|(unit, factor)| lower.strip_suffix(unit).map(|s| (s, *factor)))?;

    let val: f32 = num_str.parse().ok()?;
    if val.is_finite() && val >= 0.0 {
        Some(val * factor)
    } else {
        None
    }
}

/// Persistent Parley font database and layout scratch space for Canvas 2D text.
pub(crate) struct TextEngine {
    fonts: FontContext,
    layout: LayoutContext<()>,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    /// Initializes Parley with the embedded IBM Plex Sans Regular fallback font
    /// (and system fonts when the `fonts` feature is enabled).
    pub(crate) fn new() -> Self {
        Self::with_fonts(FontContext::new())
    }

    /// Swaps the active Parley [`FontContext`] (used to borrow Bevy's `FontCx`).
    pub(crate) fn swap_font_context(&mut self, other: &mut FontContext) {
        core::mem::swap(&mut self.fonts, other);
    }

    /// Initializes Parley with an existing font context plus the embedded fallback font.
    fn with_fonts(mut fonts: FontContext) -> Self {
        let registered = fonts
            .collection
            .register_fonts(Blob::new(Arc::new(DEFAULT_FONT_BYTES)), None);
        if let Some((family_id, _)) = registered.first() {
            let family_id = *family_id;
            let generics = [
                FontiqueGeneric::SansSerif,
                FontiqueGeneric::Serif,
                FontiqueGeneric::Monospace,
                FontiqueGeneric::Cursive,
                FontiqueGeneric::Fantasy,
                FontiqueGeneric::SystemUi,
                FontiqueGeneric::UiSansSerif,
                FontiqueGeneric::UiSerif,
                FontiqueGeneric::UiMonospace,
                FontiqueGeneric::UiRounded,
            ];
            for generic in generics {
                fonts
                    .collection
                    .append_generic_families(generic, core::iter::once(family_id));
            }
        }
        Self {
            fonts,
            layout: LayoutContext::new(),
        }
    }

    /// Shapes `text` into a single un-wrapped Parley layout.
    fn shape(
        &mut self,
        text: &str,
        font: &ParsedFont,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> Layout<()> {
        let normalized: Cow<'_, str> = if text
            .bytes()
            .any(|b| matches!(b, b'\t' | b'\n' | b'\r' | 0x0C))
        {
            Cow::Owned(
                text.chars()
                    .map(|c| {
                        if matches!(c, '\t' | '\n' | '\r' | '\u{000C}') {
                            ' '
                        } else {
                            c
                        }
                    })
                    .collect(),
            )
        } else {
            Cow::Borrowed(text)
        };

        let mut builder = self
            .layout
            .ranged_builder(&mut self.fonts, &normalized, 1.0, false);
        builder.push_default(StyleProperty::FontFamily(FontFamily::Source(
            Cow::Borrowed(&font.family),
        )));
        builder.push_default(StyleProperty::FontSize(font.size));
        builder.push_default(StyleProperty::FontWeight(FontWeight::new(font.weight)));
        builder.push_default(StyleProperty::FontStyle(font.style));
        builder.push_default(StyleProperty::FontWidth(font.width));
        if letter_spacing != 0.0 {
            builder.push_default(StyleProperty::LetterSpacing(letter_spacing));
        }
        if word_spacing != 0.0 {
            builder.push_default(StyleProperty::WordSpacing(word_spacing));
        }
        let mut layout = builder.build(&normalized);
        layout.break_all_lines(None);
        layout
    }

    /// Computes Canvas 2D `TextMetrics` for `text`.
    pub(crate) fn measure(
        &mut self,
        text: &str,
        font: &ParsedFont,
        align: CanvasTextAlign,
        baseline: CanvasTextBaseline,
        direction: CanvasTextDirection,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> CanvasTextMetrics {
        let layout = self.shape(text, font, letter_spacing, word_spacing);
        let Some(line) = layout.lines().next() else {
            let ascent = font.size * 0.8;
            let descent = font.size * 0.2;
            return CanvasTextMetrics {
                font_bounding_box_ascent: ascent,
                font_bounding_box_descent: descent,
                em_height_ascent: ascent,
                em_height_descent: descent,
                ..Default::default()
            };
        };

        let width = adjusted_line_width(&line, text, font.size);
        let (ascent, descent) = primary_ascent_descent(&line, font.size);
        let anchor_x = horizontal_offset(width, align, direction);
        let baseline_shift = baseline_offset(ascent, descent, baseline);

        let actual_left = (-anchor_x).max(0.0);
        let actual_right = (width + anchor_x).max(0.0);

        CanvasTextMetrics {
            width,
            actual_bounding_box_left: actual_left,
            actual_bounding_box_right: actual_right,
            font_bounding_box_ascent: ascent - baseline_shift,
            font_bounding_box_descent: descent + baseline_shift,
            actual_bounding_box_ascent: ascent - baseline_shift,
            actual_bounding_box_descent: descent + baseline_shift,
            em_height_ascent: ascent - baseline_shift,
            em_height_descent: descent + baseline_shift,
            alphabetic_baseline: -baseline_shift,
            hanging_baseline: ascent * 0.8 - baseline_shift,
            ideographic_baseline: -descent - baseline_shift,
        }
    }

    /// Renders filled or stroked glyphs into `render_ctx` at `(x, y)` under `base_transform`.
    pub(crate) fn draw(
        &mut self,
        render_ctx: &mut RenderContext,
        resources: &mut Resources,
        base_transform: Affine,
        base_paint_transform: Affine,
        text: &str,
        x: f64,
        y: f64,
        max_width: Option<f64>,
        stroke: bool,
        font: &ParsedFont,
        align: CanvasTextAlign,
        baseline: CanvasTextBaseline,
        direction: CanvasTextDirection,
        letter_spacing: f32,
        word_spacing: f32,
    ) {
        if text.is_empty() {
            return;
        }
        if let Some(mw) = max_width
            && (!mw.is_finite() || mw <= 0.0)
        {
            return;
        }

        let layout = self.shape(text, font, letter_spacing, word_spacing);
        let Some(line) = layout.lines().next() else {
            return;
        };
        let advance = line.metrics().advance;
        if advance <= 0.0 {
            return;
        }

        let (ascent, descent) = primary_ascent_descent(&line, font.size);
        let scale_x = match max_width {
            Some(mw) if f64::from(advance) > mw => mw / f64::from(advance),
            _ => 1.0,
        };
        let offset_x = f64::from(horizontal_offset(advance, align, direction));
        let offset_y = f64::from(baseline_offset(ascent, descent, baseline));

        let local_text = Affine::translate((x, y))
            * Affine::scale_non_uniform(scale_x, 1.0)
            * Affine::translate((offset_x, offset_y));
        let text_transform = base_transform * local_text;

        render_ctx.set_transform(text_transform);
        render_ctx.set_paint_transform(local_text.inverse() * base_paint_transform);

        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyph_run) = item else {
                continue;
            };
            let run = glyph_run.run();
            let font_data: &FontData = run.font();
            let line_baseline = glyph_run.baseline();

            let coords: Vec<i16> = run
                .normalized_coords()
                .iter()
                .map(|c| c.to_bits())
                .collect();
            let mut builder = render_ctx
                .glyph_run(resources, font_data)
                .font_size(run.font_size())
                .normalized_coords(&coords);

            if let Some(skew) = run.synthesis().skew() {
                builder =
                    builder.glyph_transform(Affine::skew(f64::from(skew).to_radians().tan(), 0.0));
            }

            let glyphs = glyph_run.positioned_glyphs().map(|g| Glyph {
                id: g.id,
                x: g.x,
                y: g.y - line_baseline,
            });

            if stroke {
                let _ = builder.stroke_glyphs(glyphs);
            } else {
                let _ = builder.fill_glyphs(glyphs);
            }
        }
    }
}

/// Floors the advance of wide East Asian clusters that shaped exclusively to
/// `.notdef` (`glyph.id == 0`) to at least `1 em` per character.
///
/// Libraries such as `ECharts` (`zrender`) probe `measureText("国").width` to
/// estimate default line height. On builds without system CJK fonts (such as
/// WASM with only the embedded Latin fallback font), the narrow Latin `.notdef`
/// glyph otherwise halves multiline label spacing.
fn adjusted_line_width(line: &parley::Line<'_, ()>, text: &str, font_size: f32) -> f32 {
    let mut width = line.metrics().advance;
    if text.is_ascii() {
        return width;
    }
    for run in line.runs() {
        for cluster in run.clusters() {
            let mut glyphs = cluster.glyphs();
            let Some(first) = glyphs.next() else {
                continue;
            };
            if first.id != 0 || glyphs.any(|g| g.id != 0) {
                continue;
            }
            let Some(slice) = text.get(cluster.text_range()) else {
                continue;
            };
            let wide_chars = slice.chars().filter(|&c| is_wide_fallback_char(c)).count();
            if wide_chars > 0 {
                let min_advance = font_size * wide_chars as f32;
                let actual = cluster.advance();
                if actual < min_advance {
                    width += min_advance - actual;
                }
            }
        }
    }
    width
}

/// Returns `true` for East Asian wide or fullwidth characters whose nominal
/// advance is roughly `1 em`.
fn is_wide_fallback_char(c: char) -> bool {
    matches!(
        c,
        '\u{1100}'..='\u{115F}'
            | '\u{2E80}'..='\u{303E}'
            | '\u{3040}'..='\u{A4CF}'
            | '\u{AC00}'..='\u{D7A3}'
            | '\u{F900}'..='\u{FAFF}'
            | '\u{FE10}'..='\u{FE6F}'
            | '\u{FF00}'..='\u{FF60}'
            | '\u{FFE0}'..='\u{FFE6}'
            | '\u{20000}'..='\u{3FFFF}'
    )
}

/// Extracts primary ascent and descent from the first shaped run (or font-size fallback).
fn primary_ascent_descent(line: &parley::Line<'_, ()>, font_size: f32) -> (f32, f32) {
    if let Some(run) = line.runs().next() {
        let m = run.font_metrics();
        if m.ascent > 0.0 || m.descent > 0.0 {
            return (m.ascent, m.descent);
        }
    }
    (font_size * 0.8, font_size * 0.2)
}

/// Horizontal translation from `x` to the left edge of the shaped text run.
fn horizontal_offset(width: f32, align: CanvasTextAlign, direction: CanvasTextDirection) -> f32 {
    match align {
        CanvasTextAlign::Left => 0.0,
        CanvasTextAlign::Right => -width,
        CanvasTextAlign::Center => -width * 0.5,
        CanvasTextAlign::Start => match direction {
            CanvasTextDirection::Ltr => 0.0,
            CanvasTextDirection::Rtl => -width,
        },
        CanvasTextAlign::End => match direction {
            CanvasTextDirection::Ltr => -width,
            CanvasTextDirection::Rtl => 0.0,
        },
    }
}

/// Vertical translation from `y` to the alphabetic baseline.
fn baseline_offset(ascent: f32, descent: f32, baseline: CanvasTextBaseline) -> f32 {
    match baseline {
        CanvasTextBaseline::Alphabetic => 0.0,
        CanvasTextBaseline::Top => ascent,
        CanvasTextBaseline::Hanging => ascent * 0.8,
        CanvasTextBaseline::Middle => (ascent - descent) * 0.5,
        CanvasTextBaseline::Ideographic | CanvasTextBaseline::Bottom => -descent,
    }
}
