//! Display-agnostic UI style model shared between [`crate::parse_tailwind_classes`]
//! and inline JS `style={{ ... }}` objects before translation into `bevy_ui`.

use bevy_ecs::{reflect::ReflectResource, resource::Resource};
use bevy_reflect::{prelude::ReflectDefault, Reflect, ReflectDeserialize, ReflectSerialize};
use serde::{Deserialize, Serialize};

/// Whether views are on a light or a dark screen. Text without a color of its own fits it, and
/// classes such as `dark:text-white` only count on a dark one.
///
/// The app sets this, because only it knows what the user prefers. All views follow when it
/// changes.
#[derive(Resource, Reflect, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[reflect(Resource, Default, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ColorScheme {
    /// Dark text on a light background.
    Light,
    /// Light text on a dark background, as in the default colors of Bevy.
    #[default]
    Dark,
}

/// CSS length value for layout properties.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum UiJsLength {
    /// Automatic sizing (`Val::Auto`).
    Auto,
    /// Logical pixels (`Val::Px`).
    Px(f32),
    /// Percentage of parent (`Val::Percent`).
    Percent(f32),
}

/// Per-side lengths for padding, margin, or border widths.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiJsEdges {
    /// Top edge length.
    pub top: Option<UiJsLength>,
    /// Right edge length.
    pub right: Option<UiJsLength>,
    /// Bottom edge length.
    pub bottom: Option<UiJsLength>,
    /// Left edge length.
    pub left: Option<UiJsLength>,
}

impl UiJsEdges {
    /// Sets all four edges to `value`.
    #[must_use]
    pub const fn all(value: UiJsLength) -> Self {
        Self {
            top: Some(value),
            right: Some(value),
            bottom: Some(value),
            left: Some(value),
        }
    }

    /// Merges any `Some` edges from `other` over `self`.
    pub fn merge(&mut self, other: &Self) {
        if other.top.is_some() {
            self.top = other.top;
        }
        if other.right.is_some() {
            self.right = other.right;
        }
        if other.bottom.is_some() {
            self.bottom = other.bottom;
        }
        if other.left.is_some() {
            self.left = other.left;
        }
    }
}

/// Layout display mode (`bevy_ui::Display`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsDisplay {
    /// Flexbox container (`Display::Flex`).
    Flex,
    /// CSS Grid container (`Display::Grid`).
    Grid,
    /// Block flow container (`Display::Block`).
    Block,
    /// Removed from layout and rendering (`Display::None`).
    None,
}

/// Positioning mode (`bevy_ui::PositionType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsPosition {
    /// Positioned in normal layout flow (`PositionType::Relative`).
    Relative,
    /// Positioned relative to the parent's padding box (`PositionType::Absolute`).
    Absolute,
}

/// Per-axis overflow behavior (`bevy_ui::OverflowAxis`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsOverflow {
    /// Children render outside the node bounds (`OverflowAxis::Visible`).
    Visible,
    /// Children are visually clipped without affecting layout (`OverflowAxis::Clip`).
    Clip,
    /// Children are clipped and participate in hidden overflow layout (`OverflowAxis::Hidden`).
    Hidden,
    /// Scrollable overflow (`OverflowAxis::Scroll`).
    Scroll,
}

/// Horizontal text justification (`bevy_text::Justify`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsTextAlign {
    /// Left-aligned text.
    Left,
    /// Centered text.
    Center,
    /// Right-aligned text.
    Right,
    /// Full-width justified text.
    Justify,
}

/// Flexbox main-axis direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsFlexDirection {
    /// Horizontal left-to-right.
    Row,
    /// Vertical top-to-bottom.
    Column,
    /// Horizontal right-to-left.
    RowReverse,
    /// Vertical bottom-to-top.
    ColumnReverse,
}

/// Cross-axis alignment (`align-items`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsAlign {
    /// Align to start edge.
    Start,
    /// Center along cross axis.
    Center,
    /// Align to end edge.
    End,
    /// Stretch to fill cross axis.
    Stretch,
    /// Align text baselines.
    Baseline,
}

/// Main-axis distribution (`justify-content`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsJustify {
    /// Pack items at start.
    Start,
    /// Pack items centered.
    Center,
    /// Pack items at end.
    End,
    /// Even space between items.
    SpaceBetween,
    /// Even space around items.
    SpaceAround,
    /// Equal space between and around items.
    SpaceEvenly,
}

/// Slant of the letters (`font-style`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsFontStyle {
    /// Upright letters.
    Normal,
    /// Slanted letters.
    Italic,
}

/// Where a line of text that is too long goes on in the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsWordBreak {
    /// Only between words. A single word that is too long gets cut off.
    Normal,
    /// Between words, or inside a word that does not fit into a line on its own.
    BreakWord,
    /// After any character.
    BreakAll,
}

/// Whether text that is too long for its line goes on in the next one (`white-space`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum UiJsWhiteSpace {
    /// It does.
    Normal,
    /// It stays in one line, whatever [`UiJsWordBreak`] says.
    Nowrap,
}

/// Declarative style properties produced by Tailwind classes and/or inline `style`.
///
/// Colors are stored as straight sRGB `[r, g, b, a]` floats in `0.0..=1.0`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct UiJsStyle {
    /// Layout display mode (`flex`, `grid`, `block`, `none`).
    pub display: Option<UiJsDisplay>,
    /// Hide node completely (`Display::None`) when `Some(true)`.
    pub hidden: Option<bool>,
    /// Positioning mode (`relative` or `absolute`).
    pub position: Option<UiJsPosition>,
    /// Position offsets (`top`, `right`, `bottom`, `left`).
    pub inset: UiJsEdges,
    /// Stacking order relative to siblings (`bevy_ui::ZIndex`).
    pub z_index: Option<i32>,
    /// Horizontal overflow behavior.
    pub overflow_x: Option<UiJsOverflow>,
    /// Vertical overflow behavior.
    pub overflow_y: Option<UiJsOverflow>,
    /// Whether a `Scroll` node can go to the top of this node (`snap-start`).
    pub snap_start: Option<bool>,
    /// Number of equal-width columns when using `Display::Grid` (`grid-cols-N`).
    pub grid_columns: Option<u16>,
    /// Main-axis flex direction.
    pub flex_direction: Option<UiJsFlexDirection>,
    /// Whether flex children wrap onto multiple lines.
    pub flex_wrap: Option<bool>,
    /// Flex grow factor (`flex-1` -> `1.0`).
    pub flex_grow: Option<f32>,
    /// Flex shrink factor (`shrink-0` -> `0.0`).
    pub flex_shrink: Option<f32>,
    /// Cross-axis item alignment.
    pub align_items: Option<UiJsAlign>,
    /// Self cross-axis alignment override (`align-self`).
    pub align_self: Option<UiJsAlign>,
    /// Main-axis content justification.
    pub justify_content: Option<UiJsJustify>,
    /// Uniform gap between flex/grid children.
    pub gap: Option<UiJsLength>,
    /// Vertical gap between rows (`gap-y-*`, overrides `gap`).
    pub row_gap: Option<UiJsLength>,
    /// Horizontal gap between columns (`gap-x-*`, overrides `gap`).
    pub column_gap: Option<UiJsLength>,
    /// Explicit width.
    pub width: Option<UiJsLength>,
    /// Explicit height.
    pub height: Option<UiJsLength>,
    /// Minimum width.
    pub min_width: Option<UiJsLength>,
    /// Minimum height.
    pub min_height: Option<UiJsLength>,
    /// Maximum width.
    pub max_width: Option<UiJsLength>,
    /// Maximum height.
    pub max_height: Option<UiJsLength>,
    /// Inner padding per side.
    pub padding: UiJsEdges,
    /// Outer margin per side.
    pub margin: UiJsEdges,
    /// Border thickness per side.
    pub border_width: UiJsEdges,
    /// Uniform corner radius in pixels.
    pub border_radius: Option<f32>,
    /// Background fill RGBA (`0.0..=1.0`).
    pub background_color: Option<[f32; 4]>,
    /// Border stroke RGBA (`0.0..=1.0`).
    pub border_color: Option<[f32; 4]>,
    /// Text color RGBA (`0.0..=1.0`).
    pub color: Option<[f32; 4]>,
    /// Font size in pixels.
    pub font_size: Option<f32>,
    /// Font weight (`400` normal, `500` medium, `600` semibold, `700` bold).
    pub font_weight: Option<u16>,
    /// Slant of the letters (`italic`, `not-italic`).
    pub font_style: Option<UiJsFontStyle>,
    /// Horizontal text alignment (`text-left`, `text-center`, `text-right`, `text-justify`).
    pub text_align: Option<UiJsTextAlign>,
    /// Where lines break (`break-normal`, `break-words`, `break-all`).
    pub word_break: Option<UiJsWordBreak>,
    /// Whether lines break at all (`whitespace-normal`, `whitespace-nowrap`).
    pub white_space: Option<UiJsWhiteSpace>,
}

impl UiJsStyle {
    /// Overlays every set (`Some`) field from `overlay` onto `self`.
    pub fn merge(&mut self, overlay: &Self) {
        macro_rules! take {
            ($($field:ident),+ $(,)?) => {
                $(if overlay.$field.is_some() { self.$field = overlay.$field; })+
            };
        }
        if overlay.display.is_some() && overlay.hidden.is_none() {
            self.hidden = Some(overlay.display == Some(UiJsDisplay::None));
        }
        take!(
            display,
            hidden,
            position,
            z_index,
            overflow_x,
            overflow_y,
            snap_start,
            grid_columns,
            flex_direction,
            flex_wrap,
            flex_grow,
            flex_shrink,
            align_items,
            align_self,
            justify_content,
            gap,
            row_gap,
            column_gap,
            width,
            height,
            min_width,
            min_height,
            max_width,
            max_height,
            border_radius,
            background_color,
            border_color,
            color,
            font_size,
            font_weight,
            font_style,
            text_align,
            word_break,
            white_space,
        );
        self.inset.merge(&overlay.inset);
        self.padding.merge(&overlay.padding);
        self.margin.merge(&overlay.margin);
        self.border_width.merge(&overlay.border_width);
    }
}
