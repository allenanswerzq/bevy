//! HTML5 Canvas 2D command stream and wire types.

use alloc::{string::String, vec::Vec};
use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};


/// Ordered per-frame Canvas 2D commands emitted by a script.
///
/// Operations across multiple canvases stay in exact JavaScript call order so
/// cross-canvas `drawImage(otherCanvas, ...)` calls always sample the source
/// canvas at the right moment in the frame.
#[derive(Component, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct CanvasBatch {
    /// Monotonically increasing batch sequence number; host skips already-applied sequences.
    pub seq: u64,
    /// Ordered drawing operations to replay.
    pub ops: Vec<CanvasOp>,
}

/// Visible 2D canvases attached to the document, in DOM order.
#[derive(Component, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct CanvasLayout {
    /// Page background color in sRGB `[r, g, b, a]` (0..1), if set by the document.
    pub background: Option<[f32; 4]>,
    /// Visible connected 2D canvases to composite in the viewport.
    pub layers: Vec<CanvasLayer>,
}

/// Layout and compositing metadata for one visible 2D canvas.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CanvasLayer {
    /// Stable per-script canvas identifier.
    pub id: u32,
    /// Backing store width in pixels.
    pub pixel_width: u32,
    /// Backing store height in pixels.
    pub pixel_height: u32,
    /// Left offset in CSS pixels from the viewport's top-left corner.
    pub left: f32,
    /// Top offset in CSS pixels from the viewport's top-left corner.
    pub top: f32,
    /// Displayed width in CSS pixels.
    pub width: f32,
    /// Displayed height in CSS pixels.
    pub height: f32,
    /// Stacking order relative to sibling canvases.
    pub z_index: i32,
    /// CSS element opacity in `0.0..=1.0`.
    pub opacity: f32,
}

/// A decoded RGBA8 bitmap uploaded once for `drawImage` and `createPattern`.
#[derive(Component, Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct CanvasImage {
    /// Stable per-script image handle.
    pub id: u32,
    /// Image width in pixels.
    pub width: u32,
    /// Image height in pixels.
    pub height: u32,
    /// Straight (unpremultiplied) RGBA8 sRGB bytes (`width * height * 4`).
    pub rgba: Vec<u8>,
}

/// Synchronous text metrics returned by `CanvasRenderingContext2D.measureText`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasTextMetrics {
    /// Horizontal advance width in CSS pixels.
    pub width: f32,
    /// Distance left from the alignment point to the left edge of the ink box.
    pub actual_bounding_box_left: f32,
    /// Distance right from the alignment point to the right edge of the ink box.
    pub actual_bounding_box_right: f32,
    /// Distance up from the alignment baseline to the top of the font em box.
    pub font_bounding_box_ascent: f32,
    /// Distance down from the alignment baseline to the bottom of the font em box.
    pub font_bounding_box_descent: f32,
    /// Distance up from the alignment baseline to the top of the ink box.
    pub actual_bounding_box_ascent: f32,
    /// Distance down from the alignment baseline to the bottom of the ink box.
    pub actual_bounding_box_descent: f32,
    /// Distance up from the alignment baseline to the em box top.
    pub em_height_ascent: f32,
    /// Distance down from the alignment baseline to the em box bottom.
    pub em_height_descent: f32,
    /// Distance from the alignment baseline to the alphabetic baseline.
    pub alphabetic_baseline: f32,
    /// Distance from the alignment baseline to the hanging baseline.
    pub hanging_baseline: f32,
    /// Distance from the alignment baseline to the ideographic baseline.
    pub ideographic_baseline: f32,
}

/// Winding rule for path fills and clips.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum CanvasFillRule {
    /// Non-zero winding rule (default).
    #[default]
    NonZero,
    /// Even-odd winding rule.
    EvenOdd,
}

/// Stroke line cap style.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum CanvasLineCap {
    /// Flat cap flush with the endpoint.
    #[default]
    Butt,
    /// Semicircular cap extending by half the line width.
    Round,
    /// Square cap extending by half the line width.
    Square,
}

/// Stroke line join style.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum CanvasLineJoin {
    /// Sharp miter join clamped by `miterLimit`.
    #[default]
    Miter,
    /// Circular arc join.
    Round,
    /// Flat beveled join.
    Bevel,
}

/// Image sampling quality for `drawImage` and `createPattern`.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum CanvasSmoothing {
    /// Nearest-neighbor sampling (`imageSmoothingEnabled = false`).
    Disabled,
    /// Bilinear sampling (`imageSmoothingQuality = "low"`).
    #[default]
    Low,
    /// Medium quality sampling (`imageSmoothingQuality = "medium"`).
    Medium,
    /// High quality bicubic sampling (`imageSmoothingQuality = "high"`).
    High,
}

/// Pattern repeat behavior for `createPattern`.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab-case")]
pub enum CanvasRepetition {
    /// Tile in both axes.
    #[default]
    Repeat,
    /// Tile horizontally only.
    RepeatX,
    /// Tile vertically only.
    RepeatY,
    /// Do not tile outside the source bounds.
    NoRepeat,
}

/// Horizontal text alignment.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum CanvasTextAlign {
    /// Align to the start edge according to `direction`.
    #[default]
    Start,
    /// Align to the end edge according to `direction`.
    End,
    /// Align left edge to `x`.
    Left,
    /// Align right edge to `x`.
    Right,
    /// Center text on `x`.
    Center,
}

/// Vertical text baseline alignment.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum CanvasTextBaseline {
    /// Top of the em square.
    Top,
    /// Hanging baseline.
    Hanging,
    /// Middle of the em square.
    Middle,
    /// Normal alphabetic baseline (default).
    #[default]
    Alphabetic,
    /// Ideographic baseline.
    Ideographic,
    /// Bottom of the bounding box.
    Bottom,
}

/// Text layout direction.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "lowercase")]
#[strum(serialize_all = "lowercase")]
pub enum CanvasTextDirection {
    /// Left-to-right text.
    #[default]
    Ltr,
    /// Right-to-left text.
    Rtl,
}

/// All 26 HTML5 Canvas 2D `globalCompositeOperation` modes.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    strum::EnumString,
    strum::Display,
    strum::AsRefStr,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
#[serde(rename_all = "kebab-case")]
#[strum(serialize_all = "kebab-case")]
pub enum CanvasComposite {
    /// Draw source over destination (default).
    #[default]
    SourceOver,
    /// Keep source only where destination is opaque.
    SourceIn,
    /// Keep source only where destination is transparent.
    SourceOut,
    /// Draw source only over opaque destination pixels.
    SourceAtop,
    /// Draw source behind destination.
    DestinationOver,
    /// Keep destination only where source is opaque.
    DestinationIn,
    /// Erase destination where source is opaque.
    DestinationOut,
    /// Keep destination only over source, with source behind.
    DestinationAtop,
    /// Additive color blending (`plus-lighter`).
    Lighter,
    /// Replace destination with source.
    Copy,
    /// Keep non-overlapping source and destination regions.
    Xor,
    /// Multiply blend mode.
    Multiply,
    /// Screen blend mode.
    Screen,
    /// Overlay blend mode.
    Overlay,
    /// Darken blend mode.
    Darken,
    /// Lighten blend mode.
    Lighten,
    /// Color dodge blend mode.
    ColorDodge,
    /// Color burn blend mode.
    ColorBurn,
    /// Hard light blend mode.
    HardLight,
    /// Soft light blend mode.
    SoftLight,
    /// Difference blend mode.
    Difference,
    /// Exclusion blend mode.
    Exclusion,
    /// Hue blend mode.
    Hue,
    /// Saturation blend mode.
    Saturation,
    /// Color blend mode.
    Color,
    /// Luminosity blend mode.
    Luminosity,
}

/// One color stop on a [`CanvasGradient`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CanvasGradientStop {
    /// Stop offset in `0.0..=1.0`.
    pub offset: f32,
    /// Straight sRGB RGBA color in `0.0..=1.0`.
    pub color: [f32; 4],
}

/// Geometry of a [`CanvasGradient`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum CanvasGradientKind {
    /// Linear gradient from `(x0, y0)` to `(x1, y1)`.
    Linear {
        /// Start X coordinate.
        x0: f64,
        /// Start Y coordinate.
        y0: f64,
        /// End X coordinate.
        x1: f64,
        /// End Y coordinate.
        y1: f64,
    },
    /// Radial gradient between two circles.
    Radial {
        /// Start circle center X.
        x0: f64,
        /// Start circle center Y.
        y0: f64,
        /// Start circle radius.
        r0: f64,
        /// End circle center X.
        x1: f64,
        /// End circle center Y.
        y1: f64,
        /// End circle radius.
        r1: f64,
    },
    /// Conic (sweep) gradient around `(x, y)` starting at `start_angle` radians.
    Conic {
        /// Starting angle in radians.
        start_angle: f64,
        /// Center X coordinate.
        x: f64,
        /// Center Y coordinate.
        y: f64,
    },
}

/// Gradient paint definition.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct CanvasGradient {
    /// Gradient geometry.
    pub kind: CanvasGradientKind,
    /// Ordered color stops.
    pub stops: Vec<CanvasGradientStop>,
}

/// Source bitmap referenced by a [`CanvasPattern`].
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasPatternSource {
    /// Uploaded [`CanvasImage`] handle.
    Image(u32),
    /// Another canvas's backing store handle.
    Canvas(u32),
}

/// Tiled image pattern paint.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CanvasPattern {
    /// Source image or canvas.
    pub source: CanvasPatternSource,
    /// Repeat behavior along X and Y.
    pub repetition: CanvasRepetition,
    /// Optional `DOMMatrix` transform `[a, b, c, d, e, f]`.
    pub transform: [f64; 6],
}

/// Paint style for fills and strokes.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum CanvasPaint {
    /// Straight sRGB RGBA color in `0.0..=1.0`.
    Solid([f32; 4]),
    /// Linear, radial, or conic gradient.
    Gradient(CanvasGradient),
    /// Repeating image or canvas pattern.
    Pattern(CanvasPattern),
}

impl Default for CanvasPaint {
    fn default() -> Self {
        Self::Solid([0.0, 0.0, 0.0, 1.0])
    }
}

/// Drop shadow parameters on the 2D drawing state.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct CanvasShadow {
    /// Straight sRGB RGBA shadow color.
    pub color: [f32; 4],
    /// Blur radius in CSS pixels (Canvas 2D `shadowBlur`).
    pub blur: f32,
    /// Horizontal offset in pixels.
    pub offset_x: f32,
    /// Vertical offset in pixels.
    pub offset_y: f32,
}

impl Default for CanvasShadow {
    fn default() -> Self {
        Self {
            color: [0.0, 0.0, 0.0, 0.0],
            blur: 0.0,
            offset_x: 0.0,
            offset_y: 0.0,
        }
    }
}

/// One CSS filter function from `ctx.filter`.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum CanvasFilter {
    /// Gaussian blur in pixels.
    Blur(f32),
    /// Brightness multiplier (`1.0` = unchanged).
    Brightness(f32),
    /// Contrast multiplier (`1.0` = unchanged).
    Contrast(f32),
    /// Grayscale amount in `0.0..=1.0`.
    Grayscale(f32),
    /// Hue rotation in degrees.
    HueRotate(f32),
    /// Color inversion amount in `0.0..=1.0`.
    Invert(f32),
    /// Opacity multiplier in `0.0..=1.0`.
    Opacity(f32),
    /// Saturation multiplier (`1.0` = unchanged).
    Saturate(f32),
    /// Sepia amount in `0.0..=1.0`.
    Sepia(f32),
    /// Drop shadow filter function.
    DropShadow {
        /// Horizontal offset in pixels.
        dx: f32,
        /// Vertical offset in pixels.
        dy: f32,
        /// Blur standard deviation in pixels.
        blur: f32,
        /// Straight sRGB RGBA shadow color.
        color: [f32; 4],
    },
}

/// One path building element inside a `Path2D` or sub-path command.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum CanvasPathEl {
    /// Starts a new subpath at `(x, y)`.
    MoveTo(f64, f64),
    /// Draws a straight segment to `(x, y)`.
    LineTo(f64, f64),
    /// Draws a quadratic Bézier curve via `(cx, cy)` to `(x, y)`.
    QuadTo(f64, f64, f64, f64),
    /// Draws a cubic Bézier curve via `(c1x, c1y)` and `(c2x, c2y)` to `(x, y)`.
    CubicTo(f64, f64, f64, f64, f64, f64),
    /// Draws a circular arc.
    Arc {
        /// Center X.
        x: f64,
        /// Center Y.
        y: f64,
        /// Radius.
        radius: f64,
        /// Start angle in radians.
        start_angle: f64,
        /// End angle in radians.
        end_angle: f64,
        /// Whether to sweep counterclockwise.
        counterclockwise: bool,
    },
    /// Draws a tangent circular arc toward `(x1, y1)` and `(x2, y2)`.
    ArcTo {
        /// Corner control point X.
        x1: f64,
        /// Corner control point Y.
        y1: f64,
        /// Target point X.
        x2: f64,
        /// Target point Y.
        y2: f64,
        /// Arc radius.
        radius: f64,
    },
    /// Draws an elliptical arc.
    Ellipse {
        /// Center X.
        x: f64,
        /// Center Y.
        y: f64,
        /// Horizontal radius.
        radius_x: f64,
        /// Vertical radius.
        radius_y: f64,
        /// Rotation in radians.
        rotation: f64,
        /// Start angle in radians.
        start_angle: f64,
        /// End angle in radians.
        end_angle: f64,
        /// Whether to sweep counterclockwise.
        counterclockwise: bool,
    },
    /// Appends a closed axis-aligned rectangle.
    Rect(f64, f64, f64, f64),
    /// Appends a closed rounded rectangle with per-corner `(rx, ry)` radii
    /// ordered top-left, top-right, bottom-right, bottom-left.
    RoundRect {
        /// Rectangle X.
        x: f64,
        /// Rectangle Y.
        y: f64,
        /// Rectangle width.
        w: f64,
        /// Rectangle height.
        h: f64,
        /// Per-corner `(rx, ry)` radii.
        radii: [[f64; 2]; 4],
    },
    /// Appends an SVG path string (parsed via `kurbo::BezPath::from_svg`).
    Svg(String),
    /// Closes the current subpath.
    ClosePath,
}

/// One Canvas 2D command in a [`CanvasBatch`].
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum CanvasOp {
    /// Selects the active canvas handle for subsequent commands.
    Target(u32),
    /// Resizes (or clears and resets) the active canvas backing store.
    Resize {
        /// New width in pixels.
        width: u32,
        /// New height in pixels.
        height: u32,
    },
    /// Destroys a canvas handle and frees its backing store.
    Destroy(u32),
    /// Pushes the current drawing state onto the state stack.
    Save,
    /// Restores the top drawing state from the state stack.
    Restore,
    /// Resets the backing store to transparent and resets all drawing state.
    Reset,
    /// Replaces the current 2D affine transform `[a, b, c, d, e, f]`.
    SetTransform([f64; 6]),
    /// Sets the fill paint.
    SetFill(CanvasPaint),
    /// Sets the stroke paint.
    SetStroke(CanvasPaint),
    /// Sets stroke width in user-space units.
    SetLineWidth(f64),
    /// Sets stroke line cap.
    SetLineCap(CanvasLineCap),
    /// Sets stroke line join.
    SetLineJoin(CanvasLineJoin),
    /// Sets stroke miter limit.
    SetMiterLimit(f64),
    /// Sets stroke dash lengths.
    SetLineDash(Vec<f64>),
    /// Sets stroke dash offset.
    SetLineDashOffset(f64),
    /// Sets global alpha multiplier in `0.0..=1.0`.
    SetGlobalAlpha(f32),
    /// Sets `globalCompositeOperation`.
    SetComposite(CanvasComposite),
    /// Sets drop shadow parameters.
    SetShadow(CanvasShadow),
    /// Sets CSS `filter` list.
    SetFilter(Vec<CanvasFilter>),
    /// Sets image smoothing quality.
    SetSmoothing(CanvasSmoothing),
    /// Sets CSS `font` string.
    SetFont(String),
    /// Sets horizontal text alignment.
    SetTextAlign(CanvasTextAlign),
    /// Sets vertical text baseline.
    SetTextBaseline(CanvasTextBaseline),
    /// Sets text direction.
    SetDirection(CanvasTextDirection),
    /// Sets extra letter spacing in pixels.
    SetLetterSpacing(f32),
    /// Sets extra word spacing in pixels.
    SetWordSpacing(f32),
    /// Clears the current path.
    BeginPath,
    /// Appends an element to the current path using the current transform.
    Path(CanvasPathEl),
    /// Fills the current path (or an explicit user-space `Path2D`).
    Fill {
        /// Winding rule.
        rule: CanvasFillRule,
        /// Optional explicit `Path2D` elements in current user space.
        path: Option<Vec<CanvasPathEl>>,
    },
    /// Strokes the current path (or an explicit user-space `Path2D`).
    Stroke {
        /// Optional explicit `Path2D` elements in current user space.
        path: Option<Vec<CanvasPathEl>>,
    },
    /// Intersects the current clip region with the current path (or `Path2D`).
    Clip {
        /// Winding rule.
        rule: CanvasFillRule,
        /// Optional explicit `Path2D` elements in current user space.
        path: Option<Vec<CanvasPathEl>>,
    },
    /// Fills an axis-aligned rectangle in current user space.
    FillRect(f64, f64, f64, f64),
    /// Strokes an axis-aligned rectangle in current user space.
    StrokeRect(f64, f64, f64, f64),
    /// Clears a rectangle in current user space to transparent black.
    ClearRect(f64, f64, f64, f64),
    /// Draws filled text at `(x, y)` with optional `max_width`.
    FillText {
        /// UTF-8 string to render.
        text: String,
        /// Anchor X coordinate.
        x: f64,
        /// Anchor Y coordinate.
        y: f64,
        /// Optional maximum width to compress the text into.
        max_width: Option<f64>,
    },
    /// Draws stroked text at `(x, y)` with optional `max_width`.
    StrokeText {
        /// UTF-8 string to render.
        text: String,
        /// Anchor X coordinate.
        x: f64,
        /// Anchor Y coordinate.
        y: f64,
        /// Optional maximum width to compress the text into.
        max_width: Option<f64>,
    },
    /// Draws an uploaded [`CanvasImage`] from `src` rect into `dst` rect.
    DrawImage {
        /// Uploaded [`CanvasImage`] handle.
        image_id: u32,
        /// Source rectangle `[sx, sy, sw, sh]` in image pixels.
        src: [f64; 4],
        /// Destination rectangle `[dx, dy, dw, dh]` in current user space.
        dst: [f64; 4],
    },
    /// Draws another canvas's current backing store from `src` rect into `dst` rect.
    DrawCanvas {
        /// Source canvas handle.
        source_id: u32,
        /// Source rectangle `[sx, sy, sw, sh]` in source canvas pixels.
        src: [f64; 4],
        /// Destination rectangle `[dx, dy, dw, dh]` in current user space.
        dst: [f64; 4],
    },
    /// Writes straight RGBA8 pixel data directly into the backing store.
    PutImageData {
        /// Destination X offset in canvas pixels.
        dx: i32,
        /// Destination Y offset in canvas pixels.
        dy: i32,
        /// Patch width in pixels.
        width: u32,
        /// Patch height in pixels.
        height: u32,
        /// Straight RGBA8 pixel bytes (`width * height * 4`).
        rgba: Vec<u8>,
    },
}
