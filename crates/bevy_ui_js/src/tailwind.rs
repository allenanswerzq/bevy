//! Pure-Rust Tailwind CSS utility parser producing [`UiJsStyle`].
//!
//! Covers flexbox, CSS grid, positioning, overflow, spacing, sizing, borders,
//! corner radii, typography, and the Tailwind v3/v4 color palette utilities
//! that developers and LLMs emit in TSX.

use crate::{
    style::{
        UiJsAlign, UiJsDisplay, UiJsEdges, UiJsFlexDirection, UiJsFontStyle, UiJsJustify,
        UiJsLength, UiJsOverflow, UiJsPosition, UiJsStyle, UiJsTextAlign, UiJsWhiteSpace,
        UiJsWordBreak,
    },
    theme::{ColorScheme, ResolvedTheme},
};

/// Parses whitespace-separated Tailwind utility tokens into a [`UiJsStyle`]. Colors can also have
/// the names that `theme` gives them.
///
/// Tokens such as `dark:text-white` only count on a dark screen. As in Tailwind, they go on top of
/// all others, wherever they are in `classes`.
///
/// Unknown tokens are silently skipped so benign Tailwind utilities never crash
/// a UI tree.
#[must_use]
pub fn parse_tailwind_classes(classes: &str, theme: &ResolvedTheme) -> UiJsStyle {
    let mut style = UiJsStyle::default();
    for token in classes.split_whitespace() {
        apply_token(&mut style, token, theme);
    }
    if theme.color_scheme() == ColorScheme::Dark {
        for token in classes.split_whitespace() {
            if let Some(token) = token.strip_prefix("dark:") {
                apply_token(&mut style, token, theme);
            }
        }
    }
    style
}

fn apply_token(style: &mut UiJsStyle, token: &str, theme: &ResolvedTheme) {
    match token {
        // Display & positioning
        "hidden" => {
            style.hidden = Some(true);
            style.display = Some(UiJsDisplay::None);
        }
        "flex" => {
            style.hidden = Some(false);
            style.display = Some(UiJsDisplay::Flex);
        }
        "grid" => {
            style.hidden = Some(false);
            style.display = Some(UiJsDisplay::Grid);
        }
        "block" => {
            style.hidden = Some(false);
            style.display = Some(UiJsDisplay::Block);
        }
        "relative" => style.position = Some(UiJsPosition::Relative),
        "absolute" => style.position = Some(UiJsPosition::Absolute),

        // Flex direction / wrap / sizing
        "flex-row" => style.flex_direction = Some(UiJsFlexDirection::Row),
        "flex-col" => style.flex_direction = Some(UiJsFlexDirection::Column),
        "flex-row-reverse" => style.flex_direction = Some(UiJsFlexDirection::RowReverse),
        "flex-col-reverse" => style.flex_direction = Some(UiJsFlexDirection::ColumnReverse),
        "flex-wrap" => style.flex_wrap = Some(true),
        "flex-nowrap" => style.flex_wrap = Some(false),
        "flex-1" | "flex-auto" => {
            style.flex_grow = Some(1.0);
            style.flex_shrink = Some(1.0);
        }
        "flex-initial" => {
            style.flex_grow = Some(0.0);
            style.flex_shrink = Some(1.0);
        }
        "flex-none" => {
            style.flex_grow = Some(0.0);
            style.flex_shrink = Some(0.0);
        }
        "grow" => style.flex_grow = Some(1.0),
        "grow-0" => style.flex_grow = Some(0.0),
        "shrink" => style.flex_shrink = Some(1.0),
        "shrink-0" => style.flex_shrink = Some(0.0),

        // Alignment & justification
        "items-start" => style.align_items = Some(UiJsAlign::Start),
        "items-center" => style.align_items = Some(UiJsAlign::Center),
        "items-end" => style.align_items = Some(UiJsAlign::End),
        "items-stretch" => style.align_items = Some(UiJsAlign::Stretch),
        "items-baseline" => style.align_items = Some(UiJsAlign::Baseline),
        "self-start" => style.align_self = Some(UiJsAlign::Start),
        "self-center" => style.align_self = Some(UiJsAlign::Center),
        "self-end" => style.align_self = Some(UiJsAlign::End),
        "self-stretch" => style.align_self = Some(UiJsAlign::Stretch),
        "self-baseline" => style.align_self = Some(UiJsAlign::Baseline),
        "justify-start" => style.justify_content = Some(UiJsJustify::Start),
        "justify-center" => style.justify_content = Some(UiJsJustify::Center),
        "justify-end" => style.justify_content = Some(UiJsJustify::End),
        "justify-between" => style.justify_content = Some(UiJsJustify::SpaceBetween),
        "justify-around" => style.justify_content = Some(UiJsJustify::SpaceAround),
        "justify-evenly" => style.justify_content = Some(UiJsJustify::SpaceEvenly),

        // Overflow
        "overflow-visible" => {
            style.overflow_x = Some(UiJsOverflow::Visible);
            style.overflow_y = Some(UiJsOverflow::Visible);
        }
        "overflow-clip" => {
            style.overflow_x = Some(UiJsOverflow::Clip);
            style.overflow_y = Some(UiJsOverflow::Clip);
        }
        "overflow-hidden" => {
            style.overflow_x = Some(UiJsOverflow::Hidden);
            style.overflow_y = Some(UiJsOverflow::Hidden);
        }
        "overflow-scroll" | "overflow-auto" => {
            style.overflow_x = Some(UiJsOverflow::Scroll);
            style.overflow_y = Some(UiJsOverflow::Scroll);
        }
        "overflow-x-visible" => style.overflow_x = Some(UiJsOverflow::Visible),
        "overflow-x-clip" => style.overflow_x = Some(UiJsOverflow::Clip),
        "overflow-x-hidden" => style.overflow_x = Some(UiJsOverflow::Hidden),
        "overflow-x-scroll" | "overflow-x-auto" => style.overflow_x = Some(UiJsOverflow::Scroll),
        "overflow-y-visible" => style.overflow_y = Some(UiJsOverflow::Visible),
        "overflow-y-clip" => style.overflow_y = Some(UiJsOverflow::Clip),
        "overflow-y-hidden" => style.overflow_y = Some(UiJsOverflow::Hidden),
        "overflow-y-scroll" | "overflow-y-auto" => style.overflow_y = Some(UiJsOverflow::Scroll),

        // Borders & corner radius
        "border" => style.border_width = UiJsEdges::all(UiJsLength::Px(1.0)),
        "rounded-none" => style.border_radius = Some(0.0),
        "rounded-sm" => style.border_radius = Some(2.0),
        "rounded" => style.border_radius = Some(4.0),
        "rounded-md" => style.border_radius = Some(6.0),
        "rounded-lg" => style.border_radius = Some(8.0),
        "rounded-xl" => style.border_radius = Some(12.0),
        "rounded-2xl" => style.border_radius = Some(16.0),
        "rounded-3xl" => style.border_radius = Some(24.0),
        "rounded-full" => style.border_radius = Some(9999.0),

        // Typography sizes, alignment & weights
        "text-xs" => style.font_size = Some(12.0),
        "text-sm" => style.font_size = Some(14.0),
        "text-base" => style.font_size = Some(16.0),
        "text-lg" => style.font_size = Some(18.0),
        "text-xl" => style.font_size = Some(20.0),
        "text-2xl" => style.font_size = Some(24.0),
        "text-3xl" => style.font_size = Some(30.0),
        "text-4xl" => style.font_size = Some(36.0),
        "text-5xl" => style.font_size = Some(48.0),
        "text-left" => style.text_align = Some(UiJsTextAlign::Left),
        "text-center" => style.text_align = Some(UiJsTextAlign::Center),
        "text-right" => style.text_align = Some(UiJsTextAlign::Right),
        "text-justify" => style.text_align = Some(UiJsTextAlign::Justify),
        "break-normal" => style.word_break = Some(UiJsWordBreak::Normal),
        "break-words" => style.word_break = Some(UiJsWordBreak::BreakWord),
        "break-all" => style.word_break = Some(UiJsWordBreak::BreakAll),
        "whitespace-normal" => style.white_space = Some(UiJsWhiteSpace::Normal),
        "whitespace-nowrap" => style.white_space = Some(UiJsWhiteSpace::Nowrap),
        "italic" => style.font_style = Some(UiJsFontStyle::Italic),
        "not-italic" => style.font_style = Some(UiJsFontStyle::Normal),
        "font-thin" => style.font_weight = Some(100),
        "font-extralight" => style.font_weight = Some(200),
        "font-light" => style.font_weight = Some(300),
        "font-normal" => style.font_weight = Some(400),
        "font-medium" => style.font_weight = Some(500),
        "font-semibold" => style.font_weight = Some(600),
        "font-bold" => style.font_weight = Some(700),
        "font-extrabold" => style.font_weight = Some(800),
        "font-black" => style.font_weight = Some(900),

        _ => apply_prefixed(style, token, theme),
    }
}

fn apply_prefixed(style: &mut UiJsStyle, token: &str, theme: &ResolvedTheme) {
    let (negative, base) = match token.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, token),
    };

    if !negative && let Some(rest) = base.strip_prefix("gap-x-") {
        if let Some(len) = parse_spacing(rest) {
            style.column_gap = Some(len);
        }
    } else if !negative && let Some(rest) = base.strip_prefix("gap-y-") {
        if let Some(len) = parse_spacing(rest) {
            style.row_gap = Some(len);
        }
    } else if !negative && let Some(rest) = base.strip_prefix("gap-") {
        if let Some(len) = parse_spacing(rest) {
            style.gap = Some(len);
        }
    } else if !negative && let Some(rest) = base.strip_prefix("grid-cols-") {
        if let Ok(cols) = rest.parse::<u16>()
            && cols > 0
        {
            style.grid_columns = Some(cols);
        }
    } else if let Some(rest) = base.strip_prefix("z-") {
        if let Some(z) = parse_z_index(rest, negative) {
            style.z_index = Some(z);
        }
    } else if apply_inset(&mut style.inset, base, negative)
        || (!negative && apply_edges(&mut style.padding, base, "p", false))
        || apply_edges(&mut style.margin, base, "m", negative)
    {
    } else if !negative && let Some(rest) = base.strip_prefix("size-") {
        if let Some(len) = parse_size(rest) {
            style.width = Some(len);
            style.height = Some(len);
        }
    } else if !negative && let Some(rest) = base.strip_prefix("w-") {
        style.width = parse_size(rest).or(style.width);
    } else if !negative && let Some(rest) = base.strip_prefix("h-") {
        style.height = parse_size(rest).or(style.height);
    } else if !negative && let Some(rest) = base.strip_prefix("min-w-") {
        style.min_width = parse_size(rest).or(style.min_width);
    } else if !negative && let Some(rest) = base.strip_prefix("min-h-") {
        style.min_height = parse_size(rest).or(style.min_height);
    } else if !negative && let Some(rest) = base.strip_prefix("max-w-") {
        style.max_width = parse_size(rest).or(style.max_width);
    } else if !negative && let Some(rest) = base.strip_prefix("max-h-") {
        style.max_height = parse_size(rest).or(style.max_height);
    } else if !negative && let Some(rest) = base.strip_prefix("bg-") {
        style.background_color = parse_color(rest, theme).or(style.background_color);
    } else if !negative && apply_border_width(&mut style.border_width, base) {
    } else if !negative && let Some(rest) = base.strip_prefix("border-") {
        style.border_color = parse_color(rest, theme).or(style.border_color);
    } else if !negative && let Some(rest) = base.strip_prefix("text-") {
        if let Some(px) = parse_arbitrary_px(rest) {
            style.font_size = Some(px);
        } else if let Some(rgba) = parse_color(rest, theme) {
            style.color = Some(rgba);
        }
    } else if !negative
        && let Some(rest) = base.strip_prefix("rounded-")
        && let Some(px) = parse_arbitrary_px(rest)
    {
        style.border_radius = Some(px);
    }
}

fn negate_length(len: UiJsLength) -> UiJsLength {
    match len {
        UiJsLength::Auto => UiJsLength::Auto,
        UiJsLength::Px(v) => UiJsLength::Px(-v),
        UiJsLength::Percent(v) => UiJsLength::Percent(-v),
    }
}

fn parse_z_index(raw: &str, negative: bool) -> Option<i32> {
    let inner = raw
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw);
    let n: i32 = inner.parse().ok()?;
    Some(if negative { -n } else { n })
}

fn apply_inset(inset: &mut UiJsEdges, base: &str, negative: bool) -> bool {
    let (sides, raw) = if let Some(r) = base.strip_prefix("inset-x-") {
        ("x", r)
    } else if let Some(r) = base.strip_prefix("inset-y-") {
        ("y", r)
    } else if let Some(r) = base.strip_prefix("inset-") {
        ("all", r)
    } else if let Some(r) = base.strip_prefix("top-") {
        ("t", r)
    } else if let Some(r) = base.strip_prefix("right-") {
        ("r", r)
    } else if let Some(r) = base.strip_prefix("bottom-") {
        ("b", r)
    } else if let Some(r) = base.strip_prefix("left-") {
        ("l", r)
    } else {
        return false;
    };
    let Some(mut val) = parse_size(raw) else {
        return false;
    };
    if negative {
        val = negate_length(val);
    }
    match sides {
        "all" => *inset = UiJsEdges::all(val),
        "x" => {
            inset.left = Some(val);
            inset.right = Some(val);
        }
        "y" => {
            inset.top = Some(val);
            inset.bottom = Some(val);
        }
        "t" => inset.top = Some(val),
        "r" => inset.right = Some(val),
        "b" => inset.bottom = Some(val),
        "l" => inset.left = Some(val),
        _ => {}
    }
    true
}

fn apply_border_width(edges: &mut UiJsEdges, base: &str) -> bool {
    let Some(rest) = base.strip_prefix("border-") else {
        return false;
    };
    let (sides, width_raw) = match rest {
        "t" => ("t", None),
        "r" => ("r", None),
        "b" => ("b", None),
        "l" => ("l", None),
        "x" => ("x", None),
        "y" => ("y", None),
        _ if rest.starts_with("t-") => ("t", Some(&rest[2..])),
        _ if rest.starts_with("r-") => ("r", Some(&rest[2..])),
        _ if rest.starts_with("b-") => ("b", Some(&rest[2..])),
        _ if rest.starts_with("l-") => ("l", Some(&rest[2..])),
        _ if rest.starts_with("x-") => ("x", Some(&rest[2..])),
        _ if rest.starts_with("y-") => ("y", Some(&rest[2..])),
        _ => ("all", Some(rest)),
    };
    let px = match width_raw {
        None => 1.0,
        Some(raw) => {
            if let Some(arb) = parse_arbitrary_px(raw) {
                arb
            } else if let Ok(n) = raw.parse::<f32>() {
                n
            } else {
                return false;
            }
        }
    };
    let val = UiJsLength::Px(px);
    match sides {
        "all" => *edges = UiJsEdges::all(val),
        "x" => {
            edges.left = Some(val);
            edges.right = Some(val);
        }
        "y" => {
            edges.top = Some(val);
            edges.bottom = Some(val);
        }
        "t" => edges.top = Some(val),
        "r" => edges.right = Some(val),
        "b" => edges.bottom = Some(val),
        "l" => edges.left = Some(val),
        _ => {}
    }
    true
}

fn apply_edges(edges: &mut UiJsEdges, token: &str, prefix: &str, negative: bool) -> bool {
    let Some(after) = token.strip_prefix(prefix) else {
        return false;
    };
    let (sides, raw) = if let Some(r) = after.strip_prefix('-') {
        ("all", r)
    } else if let Some(r) = after.strip_prefix("x-") {
        ("x", r)
    } else if let Some(r) = after.strip_prefix("y-") {
        ("y", r)
    } else if let Some(r) = after.strip_prefix("t-") {
        ("t", r)
    } else if let Some(r) = after.strip_prefix("r-") {
        ("r", r)
    } else if let Some(r) = after.strip_prefix("b-") {
        ("b", r)
    } else if let Some(r) = after.strip_prefix("l-") {
        ("l", r)
    } else {
        return false;
    };
    let Some(mut val) = parse_spacing(raw) else {
        return false;
    };
    if negative {
        val = negate_length(val);
    }
    match sides {
        "all" => *edges = UiJsEdges::all(val),
        "x" => {
            edges.left = Some(val);
            edges.right = Some(val);
        }
        "y" => {
            edges.top = Some(val);
            edges.bottom = Some(val);
        }
        "t" => edges.top = Some(val),
        "r" => edges.right = Some(val),
        "b" => edges.bottom = Some(val),
        "l" => edges.left = Some(val),
        _ => {}
    }
    true
}

fn parse_spacing(raw: &str) -> Option<UiJsLength> {
    if raw == "px" {
        return Some(UiJsLength::Px(1.0));
    }
    if raw == "auto" {
        return Some(UiJsLength::Auto);
    }
    if let Some(len) = parse_arbitrary_length(raw) {
        return Some(len);
    }
    let units: f32 = raw.parse().ok()?;
    Some(UiJsLength::Px(units * 4.0))
}

fn parse_size(raw: &str) -> Option<UiJsLength> {
    match raw {
        "full" | "screen" => Some(UiJsLength::Percent(100.0)),
        "auto" => Some(UiJsLength::Auto),
        _ => {
            if let Some((num, den)) = raw.split_once('/')
                && let (Ok(n), Ok(d)) = (num.parse::<f32>(), den.parse::<f32>())
                && d > 0.0
                && n >= 0.0
            {
                return Some(UiJsLength::Percent(n / d * 100.0));
            }
            parse_spacing(raw)
        }
    }
}

fn parse_arbitrary_length(raw: &str) -> Option<UiJsLength> {
    let inner = raw.strip_prefix('[')?.strip_suffix(']')?;
    if let Some(pct) = inner.strip_suffix('%') {
        return pct.parse::<f32>().ok().map(UiJsLength::Percent);
    }
    if let Some(rem) = inner.strip_suffix("rem") {
        return rem.parse::<f32>().ok().map(|r| UiJsLength::Px(r * 16.0));
    }
    if let Some(px) = inner.strip_suffix("px") {
        return px.parse::<f32>().ok().map(UiJsLength::Px);
    }
    None
}

fn parse_arbitrary_px(raw: &str) -> Option<f32> {
    match parse_arbitrary_length(raw)? {
        UiJsLength::Px(px) => Some(px),
        _ => None,
    }
}

/// Parses a color as in the classes of Tailwind, such as `zinc-900`, `black/50`, or `[#e3e5ef]`.
pub(crate) fn parse_tailwind_color(raw: &str) -> Option<[f32; 4]> {
    parse_color(raw, &ResolvedTheme::default())
}

fn parse_color(raw: &str, theme: &ResolvedTheme) -> Option<[f32; 4]> {
    let (base, alpha_override) = match raw.split_once('/') {
        Some((color, opacity)) => {
            let pct: f32 = opacity.parse().ok()?;
            (color, Some((pct / 100.0).clamp(0.0, 1.0)))
        }
        None => (raw, None),
    };
    let mut rgba = match theme.color(base) {
        Some(rgba) => rgba,
        None => tailwind_color(base)?,
    };
    if let Some(alpha) = alpha_override {
        rgba[3] = alpha;
    }
    Some(rgba)
}

fn tailwind_color(name: &str) -> Option<[f32; 4]> {
    match name {
        "transparent" => Some([0.0, 0.0, 0.0, 0.0]),
        "black" => Some([0.0, 0.0, 0.0, 1.0]),
        "white" => Some([1.0, 1.0, 1.0, 1.0]),
        _ if name.starts_with('[') && name.ends_with(']') => {
            parse_hex_color(&name[1..name.len() - 1])
        }
        _ => palette_color(name),
    }
}

fn parse_hex_color(hex: &str) -> Option<[f32; 4]> {
    let h = hex.strip_prefix('#')?;
    if !h.is_ascii() {
        return None;
    }
    match h.len() {
        3 => {
            let r = u8::from_str_radix(&h[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&h[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&h[2..3], 16).ok()? * 17;
            Some([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                1.0,
            ])
        }
        4 => {
            let r = u8::from_str_radix(&h[0..1], 16).ok()? * 17;
            let g = u8::from_str_radix(&h[1..2], 16).ok()? * 17;
            let b = u8::from_str_radix(&h[2..3], 16).ok()? * 17;
            let a = u8::from_str_radix(&h[3..4], 16).ok()? * 17;
            Some([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                f32::from(a) / 255.0,
            ])
        }
        6 => {
            let r = u8::from_str_radix(&h[0..2], 16).ok()?;
            let g = u8::from_str_radix(&h[2..4], 16).ok()?;
            let b = u8::from_str_radix(&h[4..6], 16).ok()?;
            Some([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                1.0,
            ])
        }
        8 => {
            let r = u8::from_str_radix(&h[0..2], 16).ok()?;
            let g = u8::from_str_radix(&h[2..4], 16).ok()?;
            let b = u8::from_str_radix(&h[4..6], 16).ok()?;
            let a = u8::from_str_radix(&h[6..8], 16).ok()?;
            Some([
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
                f32::from(a) / 255.0,
            ])
        }
        _ => None,
    }
}

fn rgb(hex: u32) -> [f32; 4] {
    [
        ((hex >> 16) & 0xff) as f32 / 255.0,
        ((hex >> 8) & 0xff) as f32 / 255.0,
        (hex & 0xff) as f32 / 255.0,
        1.0,
    ]
}

fn palette_color(token: &str) -> Option<[f32; 4]> {
    let (family, shade) = token.split_once('-')?;
    let idx = match shade {
        "50" => 0,
        "100" => 1,
        "200" => 2,
        "300" => 3,
        "400" => 4,
        "500" => 5,
        "600" => 6,
        "700" => 7,
        "800" => 8,
        "900" => 9,
        "950" => 10,
        _ => return None,
    };
    const SHADES: [(&str, [u32; 11]); 22] = [
        (
            "slate",
            [
                0xf8fafc, 0xf1f5f9, 0xe2e8f0, 0xcbd5e1, 0x94a3b8, 0x64748b, 0x475569, 0x334155,
                0x1e293b, 0x0f172a, 0x020617,
            ],
        ),
        (
            "gray",
            [
                0xf9fafb, 0xf3f4f6, 0xe5e7eb, 0xd1d5db, 0x9ca3af, 0x6b7280, 0x4b5563, 0x374151,
                0x1f2937, 0x111827, 0x030712,
            ],
        ),
        (
            "zinc",
            [
                0xfafafa, 0xf4f4f5, 0xe4e4e7, 0xd4d4d8, 0xa1a1aa, 0x71717a, 0x52525b, 0x3f3f46,
                0x27272a, 0x18181b, 0x09090b,
            ],
        ),
        (
            "neutral",
            [
                0xfafafa, 0xf5f5f5, 0xe5e5e5, 0xd4d4d4, 0xa3a3a3, 0x737373, 0x525252, 0x404040,
                0x262626, 0x171717, 0x0a0a0a,
            ],
        ),
        (
            "stone",
            [
                0xfafaf9, 0xf5f5f4, 0xe7e5e4, 0xd6d3d1, 0xa8a29e, 0x78716c, 0x57534e, 0x44403c,
                0x292524, 0x1c1917, 0x0c0a09,
            ],
        ),
        (
            "red",
            [
                0xfef2f2, 0xfee2e2, 0xfecaca, 0xfca5a5, 0xf87171, 0xef4444, 0xdc2626, 0xb91c1c,
                0x991b1b, 0x7f1d1d, 0x450a0a,
            ],
        ),
        (
            "orange",
            [
                0xfff7ed, 0xffedd5, 0xfed7aa, 0xfdba74, 0xfb923c, 0xf97316, 0xea580c, 0xc2410c,
                0x9a3412, 0x7c2d12, 0x431407,
            ],
        ),
        (
            "amber",
            [
                0xfffbeb, 0xfef3c7, 0xfde68a, 0xfcd34d, 0xfbbf24, 0xf59e0b, 0xd97706, 0xb45309,
                0x92400e, 0x78350f, 0x451a03,
            ],
        ),
        (
            "yellow",
            [
                0xfefce8, 0xfef9c3, 0xfef08a, 0xfde047, 0xfacc15, 0xeab308, 0xca8a04, 0xa16207,
                0x854d0e, 0x713f12, 0x422006,
            ],
        ),
        (
            "lime",
            [
                0xf7fee7, 0xecfccb, 0xd9f99d, 0xbef264, 0xa3e635, 0x84cc16, 0x65a30d, 0x4d7c0f,
                0x3f6212, 0x365314, 0x1a2e05,
            ],
        ),
        (
            "green",
            [
                0xf0fdf4, 0xdcfce7, 0xbbf7d0, 0x86efac, 0x4ade80, 0x22c55e, 0x16a34a, 0x15803d,
                0x166534, 0x14532d, 0x052e16,
            ],
        ),
        (
            "emerald",
            [
                0xecfdf5, 0xd1fae5, 0xa7f3d0, 0x6ee7b7, 0x34d399, 0x10b981, 0x059669, 0x047857,
                0x065f46, 0x064e3b, 0x022c22,
            ],
        ),
        (
            "teal",
            [
                0xf0fdfa, 0xccfbf1, 0x99f6e4, 0x5eead4, 0x2dd4bf, 0x14b8a6, 0x0d9488, 0x0f766e,
                0x115e59, 0x134e4a, 0x042f2e,
            ],
        ),
        (
            "cyan",
            [
                0xecfeff, 0xcffafe, 0xa5f3fc, 0x67e8f9, 0x22d3ee, 0x06b6d4, 0x0891b2, 0x0e7490,
                0x155e75, 0x164e63, 0x083344,
            ],
        ),
        (
            "sky",
            [
                0xf0f9ff, 0xe0f2fe, 0xbae6fd, 0x7dd3fc, 0x38bdf8, 0x0ea5e9, 0x0284c7, 0x0369a1,
                0x075985, 0x0c4a6e, 0x082f49,
            ],
        ),
        (
            "blue",
            [
                0xeff6ff, 0xdbeafe, 0xbfdbfe, 0x93c5fd, 0x60a5fa, 0x3b82f6, 0x2563eb, 0x1d4ed8,
                0x1e40af, 0x1e3a8a, 0x172554,
            ],
        ),
        (
            "indigo",
            [
                0xeef2ff, 0xe0e7ff, 0xc7d2fe, 0xa5b4fc, 0x818cf8, 0x6366f1, 0x4f46e5, 0x4338ca,
                0x3730a3, 0x312e81, 0x1e1b4b,
            ],
        ),
        (
            "violet",
            [
                0xf5f3ff, 0xede9fe, 0xddd6fe, 0xc4b5fd, 0xa78bfa, 0x8b5cf6, 0x7c3aed, 0x6d28d9,
                0x5b21b6, 0x4c1d95, 0x2e1065,
            ],
        ),
        (
            "purple",
            [
                0xfaf5ff, 0xf3e8ff, 0xe9d5ff, 0xd8b4fe, 0xc084fc, 0xa855f7, 0x9333ea, 0x7e22ce,
                0x6b21a8, 0x581c87, 0x3b0764,
            ],
        ),
        (
            "fuchsia",
            [
                0xfdf4ff, 0xfae8ff, 0xf5d0fe, 0xf0abfc, 0xe879f9, 0xd946ef, 0xc026d3, 0xa21caf,
                0x86198f, 0x701a75, 0x4a044e,
            ],
        ),
        (
            "pink",
            [
                0xfdf2f8, 0xfce7f3, 0xfbcfe8, 0xf9a8d4, 0xf472b6, 0xec4899, 0xdb2777, 0xbe185d,
                0x9d174d, 0x831843, 0x500724,
            ],
        ),
        (
            "rose",
            [
                0xfff1f2, 0xffe4e6, 0xfecdd3, 0xfda4af, 0xfb7185, 0xf43f5e, 0xe11d48, 0xbe123c,
                0x9f1239, 0x881337, 0x4c0519,
            ],
        ),
    ];
    let (_, table) = SHADES.iter().find(|(name, _)| *name == family)?;
    Some(rgb(table[idx]))
}
