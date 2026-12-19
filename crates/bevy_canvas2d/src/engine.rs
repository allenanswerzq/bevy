//! Pure-Rust HTML5 Canvas 2D rasterizer backed by `vello_cpu` and `parley`.
//!
//! [`CanvasEngine`] executes [`CanvasBatch`] command streams onto persistent
//! premultiplied RGBA8 [`Pixmap`] backing stores. The exact same engine runs
//! natively inside Bevy and inside `bevy_js`
//! (WebAssembly) when a script requests synchronous pixel readback
//! (`getImageData`, `toDataURL`, `toBlob`, or `THREE.CanvasTexture`).

use alloc::{string::String, sync::Arc, vec, vec::Vec};
use core::f64::consts::{FRAC_PI_2, PI, TAU};
use std::collections::HashMap;

use vello_cpu::{
    color::{AlphaColor, PremulRgba8},
    filter_effects::{EdgeMode, Filter, FilterPrimitive},
    kurbo::{
        stroke as expand_stroke, Affine, Arc as KurboArc, BezPath, Cap, Join, PathEl, Point, Rect,
        Shape, Stroke, StrokeOpts, Vec2,
    },
    peniko::{
        ColorStop, Extend, Fill, Gradient, ImageAlphaType, ImageQuality, ImageSampler,
        InterpolationAlphaSpace,
    },
    Image, ImageSource, PaintType, PixelMetadata, Pixmap, RasterizerSettings, RenderContext,
    Resources, TargetInit,
};

use crate::ops::{
    CanvasBatch, CanvasComposite, CanvasFillRule, CanvasFilter, CanvasGradient, CanvasGradientKind,
    CanvasLineCap, CanvasLineJoin, CanvasOp, CanvasPaint, CanvasPathEl, CanvasPattern,
    CanvasPatternSource, CanvasRepetition, CanvasShadow, CanvasSmoothing, CanvasTextAlign,
    CanvasTextBaseline, CanvasTextDirection, CanvasTextMetrics,
};

use crate::{
    color::alpha_color,
    text::{parse_css_font, ParsedFont, TextEngine},
};

/// Maximum canvas dimension supported in pixels (matches GPU texture limits).
pub const MAX_CANVAS_SIZE: u32 = 8192;

/// Tolerance for flattening curves and arcs into cubic Bézier segments.
const ARC_TOLERANCE: f64 = 0.1;

/// Tolerance for expanding stroke geometry during `isPointInStroke` hit tests.
const HIT_STROKE_TOLERANCE: f64 = 0.25;

/// HTML5 Canvas 2D drawing state saved and restored by `save()` / `restore()`.
#[derive(Clone, Debug)]
struct DrawState {
    transform: Affine,
    fill: CanvasPaint,
    stroke: CanvasPaint,
    line_width: f64,
    line_cap: CanvasLineCap,
    line_join: CanvasLineJoin,
    miter_limit: f64,
    line_dash: Vec<f64>,
    line_dash_offset: f64,
    global_alpha: f32,
    composite: CanvasComposite,
    shadow: CanvasShadow,
    filter: Vec<CanvasFilter>,
    smoothing: CanvasSmoothing,
    font: ParsedFont,
    text_align: CanvasTextAlign,
    text_baseline: CanvasTextBaseline,
    direction: CanvasTextDirection,
    letter_spacing: f32,
    word_spacing: f32,
    clips: Vec<(BezPath, Fill)>,
}

impl Default for DrawState {
    fn default() -> Self {
        Self {
            transform: Affine::IDENTITY,
            fill: CanvasPaint::default(),
            stroke: CanvasPaint::default(),
            line_width: 1.0,
            line_cap: CanvasLineCap::Butt,
            line_join: CanvasLineJoin::Miter,
            miter_limit: 10.0,
            line_dash: Vec::new(),
            line_dash_offset: 0.0,
            global_alpha: 1.0,
            composite: CanvasComposite::SourceOver,
            shadow: CanvasShadow::default(),
            filter: Vec::new(),
            smoothing: CanvasSmoothing::Low,
            font: ParsedFont::default(),
            text_align: CanvasTextAlign::Start,
            text_baseline: CanvasTextBaseline::Alphabetic,
            direction: CanvasTextDirection::Ltr,
            letter_spacing: 0.0,
            word_spacing: 0.0,
            clips: Vec::new(),
        }
    }
}

impl DrawState {
    /// Builds a `kurbo::Stroke` matching this state's stroke properties.
    fn kurbo_stroke(&self) -> Stroke {
        let cap = match self.line_cap {
            CanvasLineCap::Butt => Cap::Butt,
            CanvasLineCap::Round => Cap::Round,
            CanvasLineCap::Square => Cap::Square,
        };
        let join = match self.line_join {
            CanvasLineJoin::Miter => Join::Miter,
            CanvasLineJoin::Round => Join::Round,
            CanvasLineJoin::Bevel => Join::Bevel,
        };
        let stroke = Stroke::new(self.line_width)
            .with_caps(cap)
            .with_join(join)
            .with_miter_limit(self.miter_limit);
        if self.line_dash.is_empty() {
            stroke
        } else {
            stroke.with_dashes(self.line_dash_offset, self.line_dash.as_slice())
        }
    }

    /// Returns whether this state requires isolated rasterization rather than
    /// direct batched `SourceOver` encoding.
    fn needs_isolation(&self) -> bool {
        self.composite != CanvasComposite::SourceOver
            || has_visible_shadow(&self.shadow)
            || !self.filter.is_empty()
    }
}

/// Persistent backing store and 2D context state for one HTML5 canvas.
struct CanvasSurface {
    /// Logical canvas backing width (`canvas.width`).
    logical_width: u16,
    /// Logical canvas backing height (`canvas.height`).
    logical_height: u16,
    /// Physical rasterized pixmap width (`logical_width * scale`).
    width: u16,
    /// Physical rasterized pixmap height (`logical_height * scale`).
    height: u16,
    pixmap: Pixmap,
    render_ctx: RenderContext,
    pending_draws: bool,
    pushed_clips: usize,
    dirty: bool,
    state: DrawState,
    stack: Vec<DrawState>,
    path: BezPath,
    subpath_start: Option<Point>,
    current_point: Option<Point>,
}

impl CanvasSurface {
    /// Allocates a transparent canvas of `(width, height)` logical pixels,
    /// supersampled by `scale` (`>= 1.0`) for crisp high-DPI display.
    fn new(width: u32, height: u32, scale: f64) -> Self {
        let (lw, lh, w, h) = scaled_dims(width, height, scale);
        let ctx_w = w.max(1);
        let ctx_h = h.max(1);
        Self {
            logical_width: lw,
            logical_height: lh,
            width: w,
            height: h,
            pixmap: Pixmap::new(w, h),
            render_ctx: RenderContext::new(ctx_w, ctx_h),
            pending_draws: false,
            pushed_clips: 0,
            dirty: true,
            state: DrawState::default(),
            stack: Vec::new(),
            path: BezPath::new(),
            subpath_start: None,
            current_point: None,
        }
    }

    /// Resizes and clears the canvas backing store and resets all context state.
    fn resize(&mut self, width: u32, height: u32, scale: f64) {
        let (lw, lh, w, h) = scaled_dims(width, height, scale);
        self.logical_width = lw;
        self.logical_height = lh;
        self.width = w;
        self.height = h;
        self.pixmap = Pixmap::new(w, h);
        self.render_ctx.reset_and_resize(w.max(1), h.max(1));
        self.pending_draws = false;
        self.pushed_clips = 0;
        self.dirty = true;
        self.state = DrawState::default();
        self.stack.clear();
        self.clear_path();
    }

    /// Clears pixels and resets all context state while keeping current dimensions.
    fn reset(&mut self) {
        self.pixmap.data_mut().fill(PremulRgba8::from_u32(0));
        self.pixmap.set_may_have_transparency(true);
        self.render_ctx.reset();
        self.pending_draws = false;
        self.pushed_clips = 0;
        self.dirty = true;
        self.state = DrawState::default();
        self.stack.clear();
        self.clear_path();
    }

    /// Empties the current path.
    fn clear_path(&mut self) {
        self.path.truncate(0);
        self.subpath_start = None;
        self.current_point = None;
    }

    /// Returns true if the backing store has zero area.
    fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    /// Returns the actual `(sx, sy)` physical-to-logical pixel scale of this surface.
    fn pixel_scale(&self) -> (f64, f64) {
        if self.logical_width == 0 || self.logical_height == 0 {
            return (1.0, 1.0);
        }
        (
            f64::from(self.width) / f64::from(self.logical_width),
            f64::from(self.height) / f64::from(self.logical_height),
        )
    }

    /// Returns the transform mapping logical canvas pixels to physical pixmap pixels.
    fn base_transform(&self) -> Affine {
        let (sx, sy) = self.pixel_scale();
        Affine::scale_non_uniform(sx, sy)
    }

    /// Flushes any queued batched draws onto `self.pixmap`.
    fn flush(&mut self, resources: &mut Resources) {
        if !self.pending_draws {
            return;
        }
        for _ in 0..self.pushed_clips {
            self.render_ctx.pop_clip();
        }
        self.pushed_clips = 0;
        self.render_ctx.flush();
        if !self.is_empty() {
            let settings = RasterizerSettings {
                target_init: TargetInit::SrcOver,
                ..RasterizerSettings::default()
            };
            self.render_ctx
                .render_with(&mut self.pixmap, resources, settings);
        }
        self.render_ctx.reset();
        self.pending_draws = false;
    }

    /// Ensures `self.render_ctx` has the active clip stack pushed before adding a batched draw.
    fn begin_batched_draw(&mut self) {
        if !self.pending_draws {
            self.render_ctx.set_transform(self.base_transform());
            for (clip_path, fill_rule) in &self.state.clips {
                self.render_ctx.set_fill_rule(*fill_rule);
                self.render_ctx.push_clip_path(clip_path);
            }
            self.pushed_clips = self.state.clips.len();
            self.pending_draws = true;
        }
        self.dirty = true;
    }
}

/// Resolved paint and optional local pattern clip bounds.
struct ResolvedPaint {
    paint: PaintType,
    /// Extra transform applied after the geometry's user-space transform.
    paint_transform: Affine,
    /// Optional user-space clip box for `no-repeat`, `repeat-x`, and `repeat-y` patterns.
    pattern_clip: Option<BezPath>,
}

/// Multi-canvas HTML5 Canvas 2D rasterization engine.
///
/// Holds all active canvas backing stores, uploaded bitmaps, Parley font
/// state, and reusable `vello_cpu` scratch resources. Because `vello_cpu`'s
/// `RenderContext` is `Send` but not `Sync`, store this engine in Bevy as a
/// `NonSend` resource.
pub struct CanvasEngine {
    canvases: HashMap<u32, CanvasSurface>,
    /// Optional per-canvas display supersampling factors (`> 1.0`).
    scales: HashMap<u32, f64>,
    images: HashMap<u32, Arc<Pixmap>>,
    active: u32,
    resources: Resources,
    text: TextEngine,
    scratch_ctx: RenderContext,
    scratch_pixmap: Pixmap,
    filter_pixmap: Pixmap,
    mask_pixmap: Pixmap,
}

impl Default for CanvasEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl CanvasEngine {
    /// Swaps the active Parley [`parley::FontContext`] so Bevy's `FontCx` can be shared.
    pub fn swap_font_context(&mut self, fonts: &mut parley::FontContext) {
        self.text.swap_font_context(fonts);
    }

    /// Creates an empty Canvas 2D engine with the embedded fallback font loaded.
    pub fn new() -> Self {
        Self {
            canvases: HashMap::new(),
            scales: HashMap::new(),
            images: HashMap::new(),
            active: 0,
            resources: Resources::new(),
            text: TextEngine::new(),
            scratch_ctx: RenderContext::new(1, 1),
            scratch_pixmap: Pixmap::new(1, 1),
            filter_pixmap: Pixmap::new(1, 1),
            mask_pixmap: Pixmap::new(1, 1),
        }
    }

    /// Uploads or replaces a decoded straight-RGBA8 bitmap for `drawImage` and `createPattern`.
    pub fn set_image(&mut self, id: u32, width: u32, height: u32, rgba: Vec<u8>) {
        if width == 0 || height == 0 || width > MAX_CANVAS_SIZE || height > MAX_CANVAS_SIZE {
            self.images.remove(&id);
            return;
        }
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if rgba.len() != expected {
            self.images.remove(&id);
            return;
        }
        let pixmap = Pixmap::from_parts(
            rgba,
            width as u16,
            height as u16,
            PixelMetadata::new(ImageAlphaType::Alpha, true),
        );
        self.images.insert(id, Arc::new(pixmap));
    }

    /// Removes a previously uploaded bitmap.
    pub fn remove_image(&mut self, id: u32) {
        self.images.remove(&id);
    }

    /// Returns the configured display supersampling factor (`>= 1.0`) for `canvas_id`.
    fn scale_for(&self, canvas_id: u32) -> f64 {
        self.scales.get(&canvas_id).copied().unwrap_or(1.0)
    }

    /// Sets the display supersampling factor (`>= 1.0`) for `canvas_id`.
    ///
    /// Intended for display rasterization: [`Self::read_rgba`] returns the
    /// supersampled physical pixels while [`Self::dimensions`] keeps logical dimensions.
    ///
    /// Returns `true` if `canvas_id` already has a backing store whose raster
    /// scale changed, signaling the caller to discard and replay its commands.
    pub fn set_canvas_scale(&mut self, canvas_id: u32, scale: f64) -> bool {
        let next = if scale.is_finite() && scale > 1.0 {
            scale
        } else {
            1.0
        };
        let prev = self.scale_for(canvas_id);
        if (prev - next).abs() <= 1e-4 {
            return false;
        }
        if next <= 1.0 {
            self.scales.remove(&canvas_id);
        } else {
            self.scales.insert(canvas_id, next);
        }
        self.canvases.contains_key(&canvas_id)
    }

    /// Removes any stored display scale override for `canvas_id`.
    pub fn clear_canvas_scale(&mut self, canvas_id: u32) {
        self.scales.remove(&canvas_id);
    }

    /// Drops `canvas_id`'s backing store while keeping its configured display
    /// scale so its command stream can be replayed cleanly at the new resolution.
    pub fn discard_canvas(&mut self, canvas_id: u32) {
        self.canvases.remove(&canvas_id);
    }

    /// Executes every operation in `batch` in order.
    pub fn apply_batch(&mut self, batch: &CanvasBatch) {
        for op in &batch.ops {
            self.apply_op(op);
        }
    }

    /// Executes a single [`CanvasOp`].
    pub fn apply_op(&mut self, op: &CanvasOp) {
        match op {
            CanvasOp::Target(id) => {
                self.active = *id;
                let scale = self.scale_for(*id);
                self.canvases
                    .entry(*id)
                    .or_insert_with(|| CanvasSurface::new(300, 150, scale));
            }
            CanvasOp::Resize { width, height } => {
                let id = self.active;
                let scale = self.scale_for(id);
                if let Some(surface) = self.canvases.get_mut(&id) {
                    surface.resize(*width, *height, scale);
                } else {
                    self.canvases
                        .insert(id, CanvasSurface::new(*width, *height, scale));
                }
            }
            CanvasOp::Destroy(id) => {
                self.canvases.remove(id);
            }
            CanvasOp::Save => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    let snapshot = surface.state.clone();
                    surface.stack.push(snapshot);
                }
            }
            CanvasOp::Restore => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && let Some(prev) = surface.stack.pop()
                {
                    if surface.state.clips.len() != prev.clips.len()
                        || surface.state.clips != prev.clips
                    {
                        surface.flush(&mut self.resources);
                    }
                    surface.state = prev;
                }
            }
            CanvasOp::Reset => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.reset();
                }
            }
            CanvasOp::SetTransform(coeffs) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && coeffs.iter().all(|v| v.is_finite())
                {
                    surface.state.transform = Affine::new(*coeffs);
                }
            }
            CanvasOp::SetFill(paint) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.fill = paint.clone();
                }
            }
            CanvasOp::SetStroke(paint) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.stroke = paint.clone();
                }
            }
            CanvasOp::SetLineWidth(w) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && w.is_finite()
                    && *w > 0.0
                {
                    surface.state.line_width = *w;
                }
            }
            CanvasOp::SetLineCap(cap) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.line_cap = *cap;
                }
            }
            CanvasOp::SetLineJoin(join) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.line_join = *join;
                }
            }
            CanvasOp::SetMiterLimit(limit) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && limit.is_finite()
                    && *limit > 0.0
                {
                    surface.state.miter_limit = *limit;
                }
            }
            CanvasOp::SetLineDash(dash) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && dash.iter().all(|v| v.is_finite() && *v >= 0.0)
                {
                    if !dash.len().is_multiple_of(2) {
                        let mut doubled = Vec::with_capacity(dash.len() * 2);
                        doubled.extend_from_slice(dash);
                        doubled.extend_from_slice(dash);
                        surface.state.line_dash = doubled;
                    } else {
                        surface.state.line_dash = dash.clone();
                    }
                }
            }
            CanvasOp::SetLineDashOffset(offset) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && offset.is_finite()
                {
                    surface.state.line_dash_offset = *offset;
                }
            }
            CanvasOp::SetGlobalAlpha(alpha) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && alpha.is_finite()
                    && (0.0..=1.0).contains(alpha)
                {
                    surface.state.global_alpha = *alpha;
                }
            }
            CanvasOp::SetComposite(mode) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.composite = *mode;
                }
            }
            CanvasOp::SetShadow(shadow) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.shadow = *shadow;
                }
            }
            CanvasOp::SetFilter(filter) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.filter = filter.clone();
                }
            }
            CanvasOp::SetSmoothing(smoothing) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.smoothing = *smoothing;
                }
            }
            CanvasOp::SetFont(font_str) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && let Some(parsed) = parse_css_font(font_str)
                {
                    surface.state.font = parsed;
                }
            }
            CanvasOp::SetTextAlign(align) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.text_align = *align;
                }
            }
            CanvasOp::SetTextBaseline(baseline) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.text_baseline = *baseline;
                }
            }
            CanvasOp::SetDirection(dir) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.state.direction = *dir;
                }
            }
            CanvasOp::SetLetterSpacing(spacing) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && spacing.is_finite()
                {
                    surface.state.letter_spacing = *spacing;
                }
            }
            CanvasOp::SetWordSpacing(spacing) => {
                if let Some(surface) = self.canvases.get_mut(&self.active)
                    && spacing.is_finite()
                {
                    surface.state.word_spacing = *spacing;
                }
            }
            CanvasOp::BeginPath => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.clear_path();
                }
            }
            CanvasOp::Path(el) => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    let ctm = surface.state.transform;
                    append_path_el(
                        &mut surface.path,
                        &mut surface.subpath_start,
                        &mut surface.current_point,
                        el,
                        ctm,
                    );
                }
            }
            CanvasOp::Clip { rule, path } => {
                if let Some(surface) = self.canvases.get_mut(&self.active) {
                    surface.flush(&mut self.resources);
                    let clip_path = match path {
                        Some(els) => build_path(els, surface.state.transform),
                        None => surface.path.clone(),
                    };
                    surface.state.clips.push((clip_path, to_fill(*rule)));
                }
            }
            CanvasOp::Fill { rule, path } => self.op_fill(*rule, path.as_deref()),
            CanvasOp::Stroke { path } => self.op_stroke(path.as_deref()),
            CanvasOp::FillRect(x, y, w, h) => self.op_fill_rect(*x, *y, *w, *h),
            CanvasOp::StrokeRect(x, y, w, h) => self.op_stroke_rect(*x, *y, *w, *h),
            CanvasOp::ClearRect(x, y, w, h) => self.op_clear_rect(*x, *y, *w, *h),
            CanvasOp::FillText {
                text,
                x,
                y,
                max_width,
            } => self.op_text(text, *x, *y, *max_width, false),
            CanvasOp::StrokeText {
                text,
                x,
                y,
                max_width,
            } => self.op_text(text, *x, *y, *max_width, true),
            CanvasOp::DrawImage { image_id, src, dst } => {
                if let Some(pixmap) = self.images.get(image_id).cloned() {
                    self.op_draw_pixmap(&pixmap, *src, *dst);
                }
            }
            CanvasOp::DrawCanvas {
                source_id,
                src,
                dst,
            } => {
                if let Some(source) = self.canvases.get_mut(source_id) {
                    source.flush(&mut self.resources);
                    if !source.is_empty() {
                        let (sx, sy) = source.pixel_scale();
                        let scaled_src = [src[0] * sx, src[1] * sy, src[2] * sx, src[3] * sy];
                        let snapshot = source.pixmap.clone();
                        self.op_draw_pixmap(&snapshot, scaled_src, *dst);
                    }
                }
            }
            CanvasOp::PutImageData {
                dx,
                dy,
                width,
                height,
                rgba,
            } => self.op_put_image_data(*dx, *dy, *width, *height, rgba),
        }
    }

    /// Flushes any pending draws for `canvas_id`.
    pub fn flush(&mut self, canvas_id: u32) {
        if let Some(surface) = self.canvases.get_mut(&canvas_id) {
            surface.flush(&mut self.resources);
        }
    }

    /// Flushes all canvases.
    pub fn flush_all(&mut self) {
        for surface in self.canvases.values_mut() {
            surface.flush(&mut self.resources);
        }
    }

    /// Returns whether `canvas_id` has pixel changes since the last [`Self::take_dirty`] call.
    pub fn is_dirty(&self, canvas_id: u32) -> bool {
        self.canvases.get(&canvas_id).is_some_and(|s| s.dirty)
    }

    /// Clears and returns the dirty flag for `canvas_id`.
    pub fn take_dirty(&mut self, canvas_id: u32) -> bool {
        if let Some(surface) = self.canvases.get_mut(&canvas_id) {
            let was = surface.dirty;
            surface.dirty = false;
            was
        } else {
            false
        }
    }

    /// Returns the logical dimensions `(width, height)` of `canvas_id`, if it exists.
    pub fn dimensions(&self, canvas_id: u32) -> Option<(u32, u32)> {
        self.canvases
            .get(&canvas_id)
            .map(|s| (u32::from(s.logical_width), u32::from(s.logical_height)))
    }

    /// Returns a flushed copy of `canvas_id`'s pixels as straight (unpremultiplied) RGBA8.
    pub fn read_rgba(&mut self, canvas_id: u32) -> Option<(u32, u32, Vec<u8>)> {
        let surface = self.canvases.get_mut(&canvas_id)?;
        surface.flush(&mut self.resources);
        let w = u32::from(surface.width);
        let h = u32::from(surface.height);
        let out = unpremultiply_pixmap(&surface.pixmap);
        Some((w, h, out))
    }

    /// Reads a subrectangle `(sx, sy, sw, sh)` of `canvas_id` as straight RGBA8,
    /// filling out-of-bounds pixels with transparent black (matching `getImageData`).
    pub fn read_image_data(
        &mut self,
        canvas_id: u32,
        sx: i32,
        sy: i32,
        sw: u32,
        sh: u32,
    ) -> Option<Vec<u8>> {
        let surface = self.canvases.get_mut(&canvas_id)?;
        surface.flush(&mut self.resources);
        let cw = i32::from(surface.width);
        let ch = i32::from(surface.height);
        let out_len = (sw as usize).checked_mul(sh as usize)?.checked_mul(4)?;
        let mut out = vec![0u8; out_len];
        let src = surface.pixmap.data();
        for row in 0..sh as i32 {
            let py = sy.saturating_add(row);
            if py < 0 || py >= ch {
                continue;
            }
            let src_row = (py as usize) * (cw as usize);
            let dst_row = (row as usize) * (sw as usize) * 4;
            for col in 0..sw as i32 {
                let px = sx.saturating_add(col);
                if px < 0 || px >= cw {
                    continue;
                }
                let p = src[src_row + px as usize];
                let [r, g, b, a] = unpremultiply_pixel(p);
                let idx = dst_row + (col as usize) * 4;
                out[idx] = r;
                out[idx + 1] = g;
                out[idx + 2] = b;
                out[idx + 3] = a;
            }
        }
        Some(out)
    }

    /// Measures `text` with the supplied CSS font and text parameters.
    pub fn measure_text(
        &mut self,
        text: &str,
        font: &str,
        align: CanvasTextAlign,
        baseline: CanvasTextBaseline,
        direction: CanvasTextDirection,
        letter_spacing: f32,
        word_spacing: f32,
    ) -> CanvasTextMetrics {
        let parsed = parse_css_font(font).unwrap_or_default();
        self.text.measure(
            text,
            &parsed,
            align,
            baseline,
            direction,
            letter_spacing,
            word_spacing,
        )
    }

    /// Tests whether device-space point `(x, y)` lies inside the current path
    /// (or explicit user-space `Path2D`) of `canvas_id`.
    pub fn is_point_in_path(
        &self,
        canvas_id: u32,
        x: f64,
        y: f64,
        rule: CanvasFillRule,
        path: Option<&[CanvasPathEl]>,
    ) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let Some(surface) = self.canvases.get(&canvas_id) else {
            return false;
        };
        let winding = match path {
            Some(els) => build_path(els, surface.state.transform).winding(Point::new(x, y)),
            None => surface.path.winding(Point::new(x, y)),
        };
        match rule {
            CanvasFillRule::NonZero => winding != 0,
            CanvasFillRule::EvenOdd => (winding & 1) != 0,
        }
    }

    /// Tests whether device-space point `(x, y)` lies inside the stroked outline
    /// of the current path (or explicit user-space `Path2D`) of `canvas_id`.
    pub fn is_point_in_stroke(
        &self,
        canvas_id: u32,
        x: f64,
        y: f64,
        path: Option<&[CanvasPathEl]>,
    ) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let Some(surface) = self.canvases.get(&canvas_id) else {
            return false;
        };
        let ctm = surface.state.transform;
        let Some(inv) = invertible_inverse(ctm) else {
            return false;
        };
        let local_path = match path {
            Some(els) => build_path(els, Affine::IDENTITY),
            None => inv * surface.path.clone(),
        };
        let stroke = surface.state.kurbo_stroke();
        let mut outline = expand_stroke(
            local_path.elements().iter().copied(),
            &stroke,
            &StrokeOpts::default(),
            HIT_STROKE_TOLERANCE,
        );
        outline.apply_affine(ctm);
        outline.winding(Point::new(x, y)) != 0
    }

    /// Resolves a [`CanvasPaint`] into a `vello_cpu` [`PaintType`] with `alpha_mul`.
    fn resolve_paint(
        &mut self,
        paint: &CanvasPaint,
        smoothing: CanvasSmoothing,
        alpha_mul: f32,
    ) -> Option<ResolvedPaint> {
        let alpha_mul = alpha_mul.clamp(0.0, 1.0);
        if alpha_mul <= 0.0 {
            return None;
        }
        match paint {
            CanvasPaint::Solid([r, g, b, a]) => {
                let eff_a = (*a * alpha_mul).clamp(0.0, 1.0);
                Some(ResolvedPaint {
                    paint: PaintType::Solid(alpha_color([*r, *g, *b, eff_a])),
                    paint_transform: Affine::IDENTITY,
                    pattern_clip: None,
                })
            }
            CanvasPaint::Gradient(grad) => resolve_gradient(grad, alpha_mul),
            CanvasPaint::Pattern(pat) => self.resolve_pattern(pat, smoothing, alpha_mul),
        }
    }

    /// Resolves a [`CanvasPattern`] into a tiled `vello_cpu` image brush.
    fn resolve_pattern(
        &mut self,
        pat: &CanvasPattern,
        smoothing: CanvasSmoothing,
        alpha_mul: f32,
    ) -> Option<ResolvedPaint> {
        let (pixmap, w, h, src_sx, src_sy): (Arc<Pixmap>, f64, f64, f64, f64) = match pat.source {
            CanvasPatternSource::Image(id) => {
                let pixmap = self.images.get(&id)?.clone();
                let w = f64::from(pixmap.width());
                let h = f64::from(pixmap.height());
                (pixmap, w, h, 1.0, 1.0)
            }
            CanvasPatternSource::Canvas(id) => {
                let src = self.canvases.get_mut(&id)?;
                src.flush(&mut self.resources);
                if src.is_empty() {
                    return None;
                }
                let (sx, sy) = src.pixel_scale();
                let w = f64::from(src.logical_width);
                let h = f64::from(src.logical_height);
                (Arc::new(src.pixmap.clone()), w, h, sx, sy)
            }
        };
        if w <= 0.0 || h <= 0.0 {
            return None;
        }
        let pat_transform = if pat.transform.iter().all(|v| v.is_finite()) {
            Affine::new(pat.transform)
        } else {
            Affine::IDENTITY
        };
        let (x_extend, y_extend, clip_rect) = match pat.repetition {
            CanvasRepetition::Repeat => (Extend::Repeat, Extend::Repeat, None),
            CanvasRepetition::RepeatX => (
                Extend::Repeat,
                Extend::Pad,
                Some(Rect::new(-1.0e7, 0.0, 1.0e7, h)),
            ),
            CanvasRepetition::RepeatY => (
                Extend::Pad,
                Extend::Repeat,
                Some(Rect::new(0.0, -1.0e7, w, 1.0e7)),
            ),
            CanvasRepetition::NoRepeat => {
                (Extend::Pad, Extend::Pad, Some(Rect::new(0.0, 0.0, w, h)))
            }
        };
        let pattern_clip = clip_rect.map(|r| pat_transform * r.to_path(0.1));
        let sampler = ImageSampler::new()
            .with_x_extend(x_extend)
            .with_y_extend(y_extend)
            .with_quality(to_image_quality(smoothing))
            .with_alpha(alpha_mul);
        let brush = Image {
            image: ImageSource::Pixmap(pixmap),
            sampler,
        };
        Some(ResolvedPaint {
            paint: PaintType::Image(brush),
            paint_transform: pat_transform * Affine::scale_non_uniform(1.0 / src_sx, 1.0 / src_sy),
            pattern_clip,
        })
    }

    /// Executes a draw operation either on the fast batched path or through the
    /// isolated filter/shadow/composite pipeline.
    fn execute_draw<F>(&mut self, draw_fn: F)
    where
        F: FnOnce(&mut RenderContext, &mut Resources, &mut TextEngine, &DrawState, Affine),
    {
        let id = self.active;
        let Some((w, h, sx, sy, needs_iso, state)) = self.canvases.get(&id).and_then(|s| {
            if s.is_empty() {
                None
            } else {
                let (sx, sy) = s.pixel_scale();
                Some((
                    s.width,
                    s.height,
                    sx,
                    sy,
                    s.state.needs_isolation(),
                    s.state.clone(),
                ))
            }
        }) else {
            return;
        };
        let base = Affine::scale_non_uniform(sx, sy);

        if !needs_iso {
            if let Some(surface) = self.canvases.get_mut(&id) {
                surface.begin_batched_draw();
                draw_fn(
                    &mut surface.render_ctx,
                    &mut self.resources,
                    &mut self.text,
                    &surface.state,
                    base,
                );
            }
            return;
        }

        // Flush existing batched draws before isolated compositing.
        if let Some(surface) = self.canvases.get_mut(&id) {
            surface.flush(&mut self.resources);
            surface.dirty = true;
        }

        self.ensure_scratch_size(w, h);
        self.scratch_ctx.reset();
        self.scratch_ctx.reset_transform();
        self.scratch_ctx.reset_paint_transform();
        draw_fn(
            &mut self.scratch_ctx,
            &mut self.resources,
            &mut self.text,
            &state,
            base,
        );
        self.scratch_ctx.flush();
        self.scratch_ctx
            .render(&mut self.scratch_pixmap, &mut self.resources);
        self.scratch_ctx.reset();

        // Apply CSS filters in declared order.
        if !state.filter.is_empty() {
            self.apply_filters(w, h, sx as f32, sy as f32, &state.filter);
        }

        // Apply Canvas 2D drop shadow (offset and blur in device space).
        if has_visible_shadow(&state.shadow) {
            let shadow = state.shadow;
            let avg_scale = ((sx + sy) * 0.5) as f32;
            let prim = FilterPrimitive::DropShadow {
                dx: shadow.offset_x * sx as f32,
                dy: shadow.offset_y * sy as f32,
                std_deviation: (shadow.blur * 0.5 * avg_scale).max(0.0),
                color: alpha_color(shadow.color),
                edge_mode: EdgeMode::None,
            };
            self.run_vello_filter(w, h, Filter::from_primitive(prim));
        }

        // Build clip coverage mask if any clip paths are active.
        let has_clips = !state.clips.is_empty();
        if has_clips {
            self.rasterize_clip_mask(w, h, base, &state.clips);
        }

        // Composite scratch into the destination canvas backing store.
        if let Some(surface) = self.canvases.get_mut(&id) {
            let mask = if has_clips {
                Some(&self.mask_pixmap)
            } else {
                None
            };
            composite_pixmaps(
                &mut surface.pixmap,
                &self.scratch_pixmap,
                mask,
                state.composite,
            );
        }
    }

    /// Resizes scratch buffers when the target canvas size changes.
    fn ensure_scratch_size(&mut self, w: u16, h: u16) {
        if self.scratch_ctx.width() != w || self.scratch_ctx.height() != h {
            self.scratch_ctx.reset_and_resize(w, h);
        }
        if self.scratch_pixmap.width() != w || self.scratch_pixmap.height() != h {
            self.scratch_pixmap = Pixmap::new(w, h);
        }
        if self.filter_pixmap.width() != w || self.filter_pixmap.height() != h {
            self.filter_pixmap = Pixmap::new(w, h);
        }
        if self.mask_pixmap.width() != w || self.mask_pixmap.height() != h {
            self.mask_pixmap = Pixmap::new(w, h);
        }
    }

    /// Runs a single `vello_cpu` filter primitive over `self.scratch_pixmap` in place.
    fn run_vello_filter(&mut self, w: u16, h: u16, filter: Filter) {
        let src = Arc::new(self.scratch_pixmap.clone());
        let brush = Image {
            image: ImageSource::Pixmap(src),
            sampler: ImageSampler::new().with_quality(ImageQuality::Low),
        };
        self.scratch_ctx.reset();
        self.scratch_ctx.reset_transform();
        self.scratch_ctx.reset_paint_transform();
        self.scratch_ctx.push_filter_layer(filter);
        self.scratch_ctx.set_paint(PaintType::Image(brush));
        self.scratch_ctx
            .fill_rect(&Rect::new(0.0, 0.0, f64::from(w), f64::from(h)));
        self.scratch_ctx.pop_layer();
        self.scratch_ctx.flush();
        self.scratch_ctx
            .render(&mut self.filter_pixmap, &mut self.resources);
        self.scratch_ctx.reset();
        core::mem::swap(&mut self.scratch_pixmap, &mut self.filter_pixmap);
    }

    /// Applies a list of CSS [`CanvasFilter`] functions to `self.scratch_pixmap`.
    fn apply_filters(&mut self, w: u16, h: u16, sx: f32, sy: f32, filters: &[CanvasFilter]) {
        let avg_scale = (sx + sy) * 0.5;
        for &filter in filters {
            match filter {
                CanvasFilter::Blur(radius) => {
                    if radius > 0.0 && radius.is_finite() {
                        let prim = FilterPrimitive::GaussianBlur {
                            std_deviation_x: radius * sx,
                            std_deviation_y: radius * sy,
                            edge_mode: EdgeMode::None,
                        };
                        self.run_vello_filter(w, h, Filter::from_primitive(prim));
                    }
                }
                CanvasFilter::DropShadow {
                    dx,
                    dy,
                    blur,
                    color,
                } => {
                    let prim = FilterPrimitive::DropShadow {
                        dx: dx * sx,
                        dy: dy * sy,
                        std_deviation: (blur * avg_scale).max(0.0),
                        color: alpha_color(color),
                        edge_mode: EdgeMode::None,
                    };
                    self.run_vello_filter(w, h, Filter::from_primitive(prim));
                }
                other => apply_color_filter(&mut self.scratch_pixmap, other),
            }
        }
    }

    /// Rasterizes the intersection of `clips` into `self.mask_pixmap` alpha.
    fn rasterize_clip_mask(&mut self, w: u16, h: u16, base: Affine, clips: &[(BezPath, Fill)]) {
        self.scratch_ctx.reset();
        self.scratch_ctx.set_transform(base);
        self.scratch_ctx.reset_paint_transform();
        for (clip_path, fill_rule) in clips {
            self.scratch_ctx.set_fill_rule(*fill_rule);
            self.scratch_ctx.push_clip_path(clip_path);
        }
        self.scratch_ctx.reset_transform();
        self.scratch_ctx
            .set_paint(PaintType::Solid(AlphaColor::WHITE));
        self.scratch_ctx
            .fill_rect(&Rect::new(0.0, 0.0, f64::from(w), f64::from(h)));
        for _ in 0..clips.len() {
            self.scratch_ctx.pop_clip();
        }
        self.scratch_ctx.flush();
        self.scratch_ctx
            .render(&mut self.mask_pixmap, &mut self.resources);
        self.scratch_ctx.reset();
    }

    /// Fills either the current device-space path or an explicit user-space `Path2D`.
    fn op_fill(&mut self, rule: CanvasFillRule, explicit_path: Option<&[CanvasPathEl]>) {
        let Some((fill_paint, smoothing, alpha, current_path)) =
            self.canvases.get(&self.active).map(|s| {
                (
                    s.state.fill.clone(),
                    s.state.smoothing,
                    s.state.global_alpha,
                    if explicit_path.is_none() {
                        Some(s.path.clone())
                    } else {
                        None
                    },
                )
            })
        else {
            return;
        };
        let Some(resolved) = self.resolve_paint(&fill_paint, smoothing, alpha) else {
            return;
        };
        let fill_rule = to_fill(rule);
        let user_path = explicit_path.map(|els| build_path(els, Affine::IDENTITY));

        self.execute_draw(move |ctx, _resources, _text, state, base| {
            let ctm = base * state.transform;
            let has_pat_clip = push_pattern_clip(ctx, &resolved, ctm);
            ctx.set_fill_rule(fill_rule);
            ctx.set_paint(resolved.paint);
            if let Some(ref p) = user_path {
                ctx.set_transform(ctm);
                ctx.set_paint_transform(resolved.paint_transform);
                ctx.fill_path(p);
            } else if let Some(ref dev_path) = current_path {
                ctx.set_transform(base);
                ctx.set_paint_transform(state.transform * resolved.paint_transform);
                ctx.fill_path(dev_path);
            }
            if has_pat_clip {
                ctx.pop_clip();
            }
        });
    }

    /// Strokes either the current device-space path or an explicit user-space `Path2D`.
    fn op_stroke(&mut self, explicit_path: Option<&[CanvasPathEl]>) {
        let Some((stroke_paint, smoothing, alpha, ctm, dev_path)) =
            self.canvases.get(&self.active).map(|s| {
                (
                    s.state.stroke.clone(),
                    s.state.smoothing,
                    s.state.global_alpha,
                    s.state.transform,
                    if explicit_path.is_none() {
                        Some(s.path.clone())
                    } else {
                        None
                    },
                )
            })
        else {
            return;
        };
        let Some(resolved) = self.resolve_paint(&stroke_paint, smoothing, alpha) else {
            return;
        };
        let local_path = match explicit_path {
            Some(els) => build_path(els, Affine::IDENTITY),
            None => {
                let Some(inv) = invertible_inverse(ctm) else {
                    return;
                };
                inv * dev_path.unwrap_or_default()
            }
        };

        self.execute_draw(move |ctx, _resources, _text, state, base| {
            let ctm = base * state.transform;
            let has_pat_clip = push_pattern_clip(ctx, &resolved, ctm);
            ctx.set_transform(ctm);
            ctx.set_paint_transform(resolved.paint_transform);
            ctx.set_stroke(state.kurbo_stroke());
            ctx.set_paint(resolved.paint);
            ctx.stroke_path(&local_path);
            if has_pat_clip {
                ctx.pop_clip();
            }
        });
    }

    /// Fills a user-space rectangle.
    fn op_fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        if !x.is_finite()
            || !y.is_finite()
            || !w.is_finite()
            || !h.is_finite()
            || w == 0.0
            || h == 0.0
        {
            return;
        }
        let Some((fill_paint, smoothing, alpha)) = self.canvases.get(&self.active).map(|s| {
            (
                s.state.fill.clone(),
                s.state.smoothing,
                s.state.global_alpha,
            )
        }) else {
            return;
        };
        let Some(resolved) = self.resolve_paint(&fill_paint, smoothing, alpha) else {
            return;
        };
        let rect = Rect::from_origin_size((x, y), (w, h)).abs();

        self.execute_draw(move |ctx, _resources, _text, state, base| {
            let ctm = base * state.transform;
            let has_pat_clip = push_pattern_clip(ctx, &resolved, ctm);
            ctx.set_fill_rule(Fill::NonZero);
            ctx.set_transform(ctm);
            ctx.set_paint_transform(resolved.paint_transform);
            ctx.set_paint(resolved.paint);
            ctx.fill_rect(&rect);
            if has_pat_clip {
                ctx.pop_clip();
            }
        });
    }

    /// Strokes a user-space rectangle.
    fn op_stroke_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        if !x.is_finite()
            || !y.is_finite()
            || !w.is_finite()
            || !h.is_finite()
            || (w == 0.0 && h == 0.0)
        {
            return;
        }
        let Some((stroke_paint, smoothing, alpha)) = self.canvases.get(&self.active).map(|s| {
            (
                s.state.stroke.clone(),
                s.state.smoothing,
                s.state.global_alpha,
            )
        }) else {
            return;
        };
        let Some(resolved) = self.resolve_paint(&stroke_paint, smoothing, alpha) else {
            return;
        };
        let rect = Rect::from_origin_size((x, y), (w, h)).abs();

        self.execute_draw(move |ctx, _resources, _text, state, base| {
            let ctm = base * state.transform;
            let has_pat_clip = push_pattern_clip(ctx, &resolved, ctm);
            ctx.set_transform(ctm);
            ctx.set_paint_transform(resolved.paint_transform);
            ctx.set_stroke(state.kurbo_stroke());
            ctx.set_paint(resolved.paint);
            ctx.stroke_rect(&rect);
            if has_pat_clip {
                ctx.pop_clip();
            }
        });
    }

    /// Clears a user-space rectangle to transparent black, respecting transform and clip.
    fn op_clear_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        if !x.is_finite()
            || !y.is_finite()
            || !w.is_finite()
            || !h.is_finite()
            || w == 0.0
            || h == 0.0
        {
            return;
        }
        let id = self.active;
        let Some(surface) = self.canvases.get_mut(&id) else {
            return;
        };
        if surface.is_empty() {
            return;
        }
        let rect = Rect::from_origin_size((x, y), (w, h)).abs();
        let base = surface.base_transform();
        let ctm = base * surface.state.transform;
        let coeffs = ctm.as_coeffs();
        let axis_aligned = coeffs[1].abs() <= 1e-9 && coeffs[2].abs() <= 1e-9;

        // Fast path: unclipped axis-aligned full-canvas clear discards pending draws cleanly.
        if axis_aligned && surface.state.clips.is_empty() {
            let p0 = ctm * Point::new(rect.x0, rect.y0);
            let p1 = ctm * Point::new(rect.x1, rect.y1);
            let dev = Rect::from_points(p0, p1);
            let cw = f64::from(surface.width);
            let ch = f64::from(surface.height);
            if dev.x0 <= 0.0 && dev.y0 <= 0.0 && dev.x1 >= cw && dev.y1 >= ch {
                surface.render_ctx.reset();
                surface.pending_draws = false;
                surface.pushed_clips = 0;
                surface.pixmap.data_mut().fill(PremulRgba8::from_u32(0));
                surface.pixmap.set_may_have_transparency(true);
                surface.dirty = true;
                return;
            }
            // Fast path: exact integer-pixel axis-aligned subrectangle clear.
            if (dev.x0 - dev.x0.round()).abs() <= 1e-6
                && (dev.y0 - dev.y0.round()).abs() <= 1e-6
                && (dev.x1 - dev.x1.round()).abs() <= 1e-6
                && (dev.y1 - dev.y1.round()).abs() <= 1e-6
            {
                surface.flush(&mut self.resources);
                let ix0 = (dev.x0.round() as i32).clamp(0, i32::from(surface.width)) as usize;
                let iy0 = (dev.y0.round() as i32).clamp(0, i32::from(surface.height)) as usize;
                let ix1 = (dev.x1.round() as i32).clamp(0, i32::from(surface.width)) as usize;
                let iy1 = (dev.y1.round() as i32).clamp(0, i32::from(surface.height)) as usize;
                if ix0 < ix1 && iy0 < iy1 {
                    let stride = usize::from(surface.width);
                    let data = surface.pixmap.data_mut();
                    for row in iy0..iy1 {
                        let start = row * stride + ix0;
                        data[start..start + (ix1 - ix0)].fill(PremulRgba8::from_u32(0));
                    }
                    surface.pixmap.set_may_have_transparency(true);
                    surface.dirty = true;
                }
                return;
            }
        }

        // General transformed or clipped clearRect: rasterize coverage mask and erase destination.
        surface.flush(&mut self.resources);
        surface.dirty = true;
        let sw = surface.width;
        let sh = surface.height;
        let clips = surface.state.clips.clone();

        self.ensure_scratch_size(sw, sh);
        self.scratch_ctx.reset();
        self.scratch_ctx.set_transform(base);
        self.scratch_ctx.reset_paint_transform();
        for (clip_path, fill_rule) in &clips {
            self.scratch_ctx.set_fill_rule(*fill_rule);
            self.scratch_ctx.push_clip_path(clip_path);
        }
        self.scratch_ctx.set_transform(ctm);
        self.scratch_ctx
            .set_paint(PaintType::Solid(AlphaColor::WHITE));
        self.scratch_ctx.fill_rect(&rect);
        for _ in 0..clips.len() {
            self.scratch_ctx.pop_clip();
        }
        self.scratch_ctx.flush();
        self.scratch_ctx
            .render(&mut self.mask_pixmap, &mut self.resources);
        self.scratch_ctx.reset();

        if let Some(surface) = self.canvases.get_mut(&id) {
            let mask_pixels = self.mask_pixmap.data();
            for (dst, m) in surface.pixmap.data_mut().iter_mut().zip(mask_pixels.iter()) {
                let keep = 255u16 - u16::from(m.a);
                if keep == 0 {
                    *dst = PremulRgba8::from_u32(0);
                } else if keep < 255 {
                    *dst = PremulRgba8 {
                        r: mul_div_255(dst.r, keep as u8),
                        g: mul_div_255(dst.g, keep as u8),
                        b: mul_div_255(dst.b, keep as u8),
                        a: mul_div_255(dst.a, keep as u8),
                    };
                }
            }
            surface.pixmap.set_may_have_transparency(true);
        }
    }

    /// Renders filled or stroked text.
    fn op_text(&mut self, text: &str, x: f64, y: f64, max_width: Option<f64>, stroke: bool) {
        if text.is_empty() || !x.is_finite() || !y.is_finite() {
            return;
        }
        let Some((paint, smoothing, alpha)) = self.canvases.get(&self.active).map(|s| {
            let p = if stroke {
                s.state.stroke.clone()
            } else {
                s.state.fill.clone()
            };
            (p, s.state.smoothing, s.state.global_alpha)
        }) else {
            return;
        };
        let Some(resolved) = self.resolve_paint(&paint, smoothing, alpha) else {
            return;
        };
        let owned_text = String::from(text);

        self.execute_draw(move |ctx, resources, text_engine, state, base| {
            let ctm = base * state.transform;
            let has_pat_clip = push_pattern_clip(ctx, &resolved, ctm);
            if stroke {
                ctx.set_stroke(state.kurbo_stroke());
            }
            ctx.set_paint(resolved.paint);
            text_engine.draw(
                ctx,
                resources,
                ctm,
                resolved.paint_transform,
                &owned_text,
                x,
                y,
                max_width,
                stroke,
                &state.font,
                state.text_align,
                state.text_baseline,
                state.direction,
                state.letter_spacing,
                state.word_spacing,
            );
            if has_pat_clip {
                ctx.pop_clip();
            }
        });
    }

    /// Draws a subrectangle of `pixmap` into destination rect `dst`.
    fn op_draw_pixmap(&mut self, pixmap: &Pixmap, src: [f64; 4], dst: [f64; 4]) {
        if !src.iter().all(|v| v.is_finite()) || !dst.iter().all(|v| v.is_finite()) {
            return;
        }
        let iw = f64::from(pixmap.width());
        let ih = f64::from(pixmap.height());
        if iw <= 0.0 || ih <= 0.0 {
            return;
        }

        let [mut sx, mut sy, mut sw, mut sh] = src;
        let [mut dx, mut dy, mut dw, mut dh] = dst;
        if sw == 0.0 || sh == 0.0 || dw == 0.0 || dh == 0.0 {
            return;
        }
        if sw < 0.0 {
            sx += sw;
            sw = -sw;
            dx += dw;
            dw = -dw;
        }
        if sh < 0.0 {
            sy += sh;
            sh = -sh;
            dy += dh;
            dh = -dh;
        }

        // Clip source rect to the actual bitmap bounds and proportionally adjust dst.
        let csx0 = sx.max(0.0);
        let csy0 = sy.max(0.0);
        let csx1 = (sx + sw).min(iw);
        let csy1 = (sy + sh).min(ih);
        if csx1 <= csx0 || csy1 <= csy0 {
            return;
        }
        let scale_x = dw / sw;
        let scale_y = dh / sh;
        let cdx = dx + (csx0 - sx) * scale_x;
        let cdy = dy + (csy0 - sy) * scale_y;
        let cdw = (csx1 - csx0) * scale_x;
        let cdh = (csy1 - csy0) * scale_y;

        let Some((smoothing, alpha)) = self
            .canvases
            .get(&self.active)
            .map(|s| (s.state.smoothing, s.state.global_alpha))
        else {
            return;
        };
        if alpha <= 0.0 {
            return;
        }

        let full_image = csx0 == 0.0 && csy0 == 0.0 && csx1 == iw && csy1 == ih;
        let (source_pixmap, sample_origin_x, sample_origin_y) = if full_image {
            (Arc::new(pixmap.clone()), 0.0, 0.0)
        } else {
            let rx0 = csx0.floor() as u16;
            let ry0 = csy0.floor() as u16;
            let rx1 = (csx1.ceil() as u16).min(pixmap.width());
            let ry1 = (csy1.ceil() as u16).min(pixmap.height());
            if rx1 <= rx0 || ry1 <= ry0 {
                return;
            }
            let cropped = crop_pixmap(pixmap, rx0, ry0, rx1 - rx0, ry1 - ry0);
            (
                Arc::new(cropped),
                csx0 - f64::from(rx0),
                csy0 - f64::from(ry0),
            )
        };

        let sampler = ImageSampler::new()
            .with_extend(Extend::Pad)
            .with_quality(to_image_quality(smoothing))
            .with_alpha(alpha.clamp(0.0, 1.0));
        let brush = Image {
            image: ImageSource::Pixmap(source_pixmap),
            sampler,
        };
        let dst_rect = Rect::from_origin_size((cdx, cdy), (cdw, cdh)).abs();
        let paint_transform = Affine::translate((cdx, cdy))
            * Affine::scale_non_uniform(scale_x, scale_y)
            * Affine::translate((-sample_origin_x, -sample_origin_y));

        self.execute_draw(move |ctx, _resources, _text, state, base| {
            ctx.set_fill_rule(Fill::NonZero);
            ctx.set_transform(base * state.transform);
            ctx.set_paint_transform(paint_transform);
            ctx.set_paint(PaintType::Image(brush));
            ctx.fill_rect(&dst_rect);
        });
    }

    /// Writes straight RGBA8 pixel data directly into the backing store.
    fn op_put_image_data(&mut self, dx: i32, dy: i32, width: u32, height: u32, rgba: &[u8]) {
        let Some(surface) = self.canvases.get_mut(&self.active) else {
            return;
        };
        if surface.is_empty() || width == 0 || height == 0 {
            return;
        }
        let expected = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if rgba.len() < expected {
            return;
        }
        surface.flush(&mut self.resources);
        let (sx, sy) = surface.pixel_scale();
        let cw = i32::from(surface.width);
        let ch = i32::from(surface.height);
        let dst = surface.pixmap.data_mut();
        if (sx - 1.0).abs() <= 1e-6 && (sy - 1.0).abs() <= 1e-6 {
            for row in 0..height as i32 {
                let py = dy.saturating_add(row);
                if py < 0 || py >= ch {
                    continue;
                }
                let src_row = (row as usize) * (width as usize) * 4;
                let dst_row = (py as usize) * (cw as usize);
                for col in 0..width as i32 {
                    let px = dx.saturating_add(col);
                    if px < 0 || px >= cw {
                        continue;
                    }
                    let s = src_row + (col as usize) * 4;
                    dst[dst_row + px as usize] =
                        premultiply_pixel(rgba[s], rgba[s + 1], rgba[s + 2], rgba[s + 3]);
                }
            }
        } else {
            let dst_x0 = (f64::from(dx) * sx).floor().clamp(0.0, f64::from(cw)) as i32;
            let dst_y0 = (f64::from(dy) * sy).floor().clamp(0.0, f64::from(ch)) as i32;
            let dst_x1 = ((f64::from(dx) + f64::from(width)) * sx)
                .ceil()
                .clamp(0.0, f64::from(cw)) as i32;
            let dst_y1 = ((f64::from(dy) + f64::from(height)) * sy)
                .ceil()
                .clamp(0.0, f64::from(ch)) as i32;
            let w64 = i64::from(width);
            let h64 = i64::from(height);
            for py in dst_y0..dst_y1 {
                let row = ((f64::from(py) + 0.5) / sy).floor() as i64 - i64::from(dy);
                if row < 0 || row >= h64 {
                    continue;
                }
                let src_row = (row as usize) * (width as usize) * 4;
                let dst_row = (py as usize) * (cw as usize);
                for px in dst_x0..dst_x1 {
                    let col = ((f64::from(px) + 0.5) / sx).floor() as i64 - i64::from(dx);
                    if col < 0 || col >= w64 {
                        continue;
                    }
                    let s = src_row + (col as usize) * 4;
                    dst[dst_row + px as usize] =
                        premultiply_pixel(rgba[s], rgba[s + 1], rgba[s + 2], rgba[s + 3]);
                }
            }
        }
        surface.pixmap.set_may_have_transparency(true);
        surface.dirty = true;
    }
}

/// Pushes an optional pattern clip box (for `no-repeat`, `repeat-x`, `repeat-y`).
fn push_pattern_clip(ctx: &mut RenderContext, resolved: &ResolvedPaint, ctm: Affine) -> bool {
    let Some(ref clip_local) = resolved.pattern_clip else {
        return false;
    };
    ctx.set_fill_rule(Fill::NonZero);
    ctx.set_transform(ctm);
    ctx.push_clip_path(clip_local);
    true
}

/// Resolves a [`CanvasGradient`] into a `peniko::Gradient` paint.
fn resolve_gradient(grad: &CanvasGradient, alpha_mul: f32) -> Option<ResolvedPaint> {
    if grad.stops.is_empty() {
        return None;
    }
    let mut stops: Vec<ColorStop> = grad
        .stops
        .iter()
        .filter(|s| s.offset.is_finite())
        .map(|s| ColorStop::from((s.offset.clamp(0.0, 1.0), alpha_color(s.color))))
        .collect();
    if stops.is_empty() {
        return None;
    }
    stops.sort_by(|a, b| a.offset.total_cmp(&b.offset));

    let gradient = match grad.kind {
        CanvasGradientKind::Linear { x0, y0, x1, y1 } => {
            if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() {
                return None;
            }
            if (x0 - x1).abs() <= 1e-12 && (y0 - y1).abs() <= 1e-12 {
                return None;
            }
            Gradient::new_linear((x0, y0), (x1, y1))
        }
        CanvasGradientKind::Radial {
            x0,
            y0,
            r0,
            x1,
            y1,
            r1,
        } => {
            if !x0.is_finite()
                || !y0.is_finite()
                || !r0.is_finite()
                || !x1.is_finite()
                || !y1.is_finite()
                || !r1.is_finite()
                || r0 < 0.0
                || r1 < 0.0
            {
                return None;
            }
            Gradient::new_two_point_radial((x0, y0), r0 as f32, (x1, y1), r1 as f32)
        }
        CanvasGradientKind::Conic { start_angle, x, y } => {
            if !start_angle.is_finite() || !x.is_finite() || !y.is_finite() {
                return None;
            }
            Gradient::new_sweep((x, y), start_angle as f32, (start_angle + TAU) as f32)
        }
    };

    let gradient = gradient
        .with_extend(Extend::Pad)
        .with_interpolation_alpha_space(InterpolationAlphaSpace::Unpremultiplied)
        .with_stops(stops.as_slice())
        .multiply_alpha(alpha_mul);

    Some(ResolvedPaint {
        paint: PaintType::Gradient(gradient),
        paint_transform: Affine::IDENTITY,
        pattern_clip: None,
    })
}

/// Builds a `BezPath` from a slice of [`CanvasPathEl`] under `ctm`.
fn build_path(elements: &[CanvasPathEl], ctm: Affine) -> BezPath {
    let mut path = BezPath::new();
    let mut subpath_start = None;
    let mut current_point = None;
    for el in elements {
        append_path_el(&mut path, &mut subpath_start, &mut current_point, el, ctm);
    }
    path
}

/// Appends one [`CanvasPathEl`] transformed by `ctm` onto `path`.
fn append_path_el(
    path: &mut BezPath,
    subpath_start: &mut Option<Point>,
    current_point: &mut Option<Point>,
    el: &CanvasPathEl,
    ctm: Affine,
) {
    match *el {
        CanvasPathEl::MoveTo(x, y) => {
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            let p = ctm * Point::new(x, y);
            path.move_to(p);
            *subpath_start = Some(p);
            *current_point = Some(p);
        }
        CanvasPathEl::LineTo(x, y) => {
            if !x.is_finite() || !y.is_finite() {
                return;
            }
            let p = ctm * Point::new(x, y);
            if current_point.is_some() {
                path.line_to(p);
            } else {
                path.move_to(p);
                *subpath_start = Some(p);
            }
            *current_point = Some(p);
        }
        CanvasPathEl::QuadTo(cx, cy, x, y) => {
            if !cx.is_finite() || !cy.is_finite() || !x.is_finite() || !y.is_finite() {
                return;
            }
            let c = ctm * Point::new(cx, cy);
            let p = ctm * Point::new(x, y);
            if current_point.is_none() {
                path.move_to(c);
                *subpath_start = Some(c);
            }
            path.quad_to(c, p);
            *current_point = Some(p);
        }
        CanvasPathEl::CubicTo(c1x, c1y, c2x, c2y, x, y) => {
            if !c1x.is_finite()
                || !c1y.is_finite()
                || !c2x.is_finite()
                || !c2y.is_finite()
                || !x.is_finite()
                || !y.is_finite()
            {
                return;
            }
            let c1 = ctm * Point::new(c1x, c1y);
            let c2 = ctm * Point::new(c2x, c2y);
            let p = ctm * Point::new(x, y);
            if current_point.is_none() {
                path.move_to(c1);
                *subpath_start = Some(c1);
            }
            path.curve_to(c1, c2, p);
            *current_point = Some(p);
        }
        CanvasPathEl::Arc {
            x,
            y,
            radius,
            start_angle,
            end_angle,
            counterclockwise,
        } => {
            append_ellipse(
                path,
                subpath_start,
                current_point,
                ctm,
                x,
                y,
                radius,
                radius,
                0.0,
                start_angle,
                end_angle,
                counterclockwise,
            );
        }
        CanvasPathEl::Ellipse {
            x,
            y,
            radius_x,
            radius_y,
            rotation,
            start_angle,
            end_angle,
            counterclockwise,
        } => {
            append_ellipse(
                path,
                subpath_start,
                current_point,
                ctm,
                x,
                y,
                radius_x,
                radius_y,
                rotation,
                start_angle,
                end_angle,
                counterclockwise,
            );
        }
        CanvasPathEl::ArcTo {
            x1,
            y1,
            x2,
            y2,
            radius,
        } => {
            append_arc_to(
                path,
                subpath_start,
                current_point,
                ctm,
                x1,
                y1,
                x2,
                y2,
                radius,
            );
        }
        CanvasPathEl::Rect(x, y, w, h) => {
            if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
                return;
            }
            let p0 = ctm * Point::new(x, y);
            let p1 = ctm * Point::new(x + w, y);
            let p2 = ctm * Point::new(x + w, y + h);
            let p3 = ctm * Point::new(x, y + h);
            path.move_to(p0);
            path.line_to(p1);
            path.line_to(p2);
            path.line_to(p3);
            path.close_path();
            path.move_to(p0);
            *subpath_start = Some(p0);
            *current_point = Some(p0);
        }
        CanvasPathEl::RoundRect { x, y, w, h, radii } => {
            append_round_rect(path, subpath_start, current_point, ctm, x, y, w, h, radii);
        }
        CanvasPathEl::Svg(ref d) => {
            if let Ok(parsed) = BezPath::from_svg(d) {
                for seg in parsed.elements() {
                    match *seg {
                        PathEl::MoveTo(p) => {
                            let tp = ctm * p;
                            path.move_to(tp);
                            *subpath_start = Some(tp);
                            *current_point = Some(tp);
                        }
                        PathEl::LineTo(p) => {
                            let tp = ctm * p;
                            path.line_to(tp);
                            *current_point = Some(tp);
                        }
                        PathEl::QuadTo(c, p) => {
                            let tc = ctm * c;
                            let tp = ctm * p;
                            path.quad_to(tc, tp);
                            *current_point = Some(tp);
                        }
                        PathEl::CurveTo(c1, c2, p) => {
                            let tc1 = ctm * c1;
                            let tc2 = ctm * c2;
                            let tp = ctm * p;
                            path.curve_to(tc1, tc2, tp);
                            *current_point = Some(tp);
                        }
                        PathEl::ClosePath => {
                            path.close_path();
                            *current_point = *subpath_start;
                        }
                    }
                }
            }
        }
        CanvasPathEl::ClosePath => {
            if current_point.is_some() {
                path.close_path();
                *current_point = *subpath_start;
            }
        }
    }
}

/// Appends an HTML5 Canvas 2D circular or elliptical arc.
fn append_ellipse(
    path: &mut BezPath,
    subpath_start: &mut Option<Point>,
    current_point: &mut Option<Point>,
    ctm: Affine,
    x: f64,
    y: f64,
    radius_x: f64,
    radius_y: f64,
    rotation: f64,
    start_angle: f64,
    end_angle: f64,
    counterclockwise: bool,
) {
    if !x.is_finite()
        || !y.is_finite()
        || !radius_x.is_finite()
        || !radius_y.is_finite()
        || !rotation.is_finite()
        || !start_angle.is_finite()
        || !end_angle.is_finite()
        || radius_x < 0.0
        || radius_y < 0.0
    {
        return;
    }

    let delta = end_angle - start_angle;
    let sweep = if !counterclockwise && delta >= TAU {
        TAU
    } else if counterclockwise && -delta >= TAU {
        -TAU
    } else {
        let mut s = delta % TAU;
        if !counterclockwise {
            if s < 0.0 {
                s += TAU;
            } else if s == 0.0 && delta != 0.0 {
                s = TAU;
            }
        } else if s > 0.0 {
            s -= TAU;
        } else if s == 0.0 && delta != 0.0 {
            s = -TAU;
        }
        s
    };

    let (sin_r, cos_r) = rotation.sin_cos();
    let sample = |angle: f64| -> Point {
        let ex = radius_x * angle.cos();
        let ey = radius_y * angle.sin();
        ctm * Point::new(x + ex * cos_r - ey * sin_r, y + ex * sin_r + ey * cos_r)
    };

    let p0 = sample(start_angle);
    if current_point.is_some() {
        path.line_to(p0);
    } else {
        path.move_to(p0);
        *subpath_start = Some(p0);
    }
    *current_point = Some(p0);

    if sweep.abs() <= 0.0 {
        return;
    }
    if radius_x <= 0.0 || radius_y <= 0.0 {
        let p_end = sample(start_angle + sweep);
        path.line_to(p_end);
        *current_point = Some(p_end);
        return;
    }

    let arc = KurboArc::new((x, y), (radius_x, radius_y), start_angle, sweep, rotation);
    for seg in arc.append_iter(ARC_TOLERANCE) {
        if let PathEl::CurveTo(c1, c2, p) = seg {
            let tc1 = ctm * c1;
            let tc2 = ctm * c2;
            let tp = ctm * p;
            path.curve_to(tc1, tc2, tp);
            *current_point = Some(tp);
        }
    }
}

/// Appends an HTML5 Canvas 2D `arcTo(x1, y1, x2, y2, radius)` tangent arc.
fn append_arc_to(
    path: &mut BezPath,
    subpath_start: &mut Option<Point>,
    current_point: &mut Option<Point>,
    ctm: Affine,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    radius: f64,
) {
    if !x1.is_finite()
        || !y1.is_finite()
        || !x2.is_finite()
        || !y2.is_finite()
        || !radius.is_finite()
        || radius < 0.0
    {
        return;
    }
    let p1 = Point::new(x1, y1);
    let p2 = Point::new(x2, y2);
    let Some(cur_dev) = *current_point else {
        let tp1 = ctm * p1;
        path.move_to(tp1);
        *subpath_start = Some(tp1);
        *current_point = Some(tp1);
        return;
    };
    let Some(inv) = invertible_inverse(ctm) else {
        return;
    };
    let p0 = inv * cur_dev;
    let d0 = p0 - p1;
    let d2 = p2 - p1;
    let len0 = d0.hypot();
    let len2 = d2.hypot();
    if radius == 0.0 || len0 <= 1e-12 || len2 <= 1e-12 {
        let tp1 = ctm * p1;
        path.line_to(tp1);
        *current_point = Some(tp1);
        return;
    }

    let v0 = d0 / len0;
    let v2 = d2 / len2;
    let cross = v0.x * v2.y - v0.y * v2.x;
    if cross.abs() <= 1e-10 {
        let tp1 = ctm * p1;
        path.line_to(tp1);
        *current_point = Some(tp1);
        return;
    }

    let dot = v0.dot(v2).clamp(-1.0, 1.0);
    let half_angle = 0.5 * dot.acos();
    let dist = radius / half_angle.tan();
    let t1 = p1 + v0 * dist;
    let t2 = p1 + v2 * dist;
    let n0 = if cross > 0.0 {
        Vec2::new(-v0.y, v0.x)
    } else {
        Vec2::new(v0.y, -v0.x)
    };
    let center = t1 + n0 * radius;
    let a1 = (t1.y - center.y).atan2(t1.x - center.x);
    let a2 = (t2.y - center.y).atan2(t2.x - center.x);

    append_ellipse(
        path,
        subpath_start,
        current_point,
        ctm,
        center.x,
        center.y,
        radius,
        radius,
        0.0,
        a1,
        a2,
        cross > 0.0,
    );
}

/// Appends an HTML5 Canvas 2D `roundRect(x, y, w, h, radii)` subpath.
fn append_round_rect(
    path: &mut BezPath,
    subpath_start: &mut Option<Point>,
    current_point: &mut Option<Point>,
    ctm: Affine,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    mut radii: [[f64; 2]; 4],
) {
    if !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
        return;
    }
    for pair in &mut radii {
        if !pair[0].is_finite() || !pair[1].is_finite() || pair[0] < 0.0 || pair[1] < 0.0 {
            return;
        }
    }

    // Normalize negative width/height while flipping corner order per WHATWG spec.
    let (rx, rw) = if w < 0.0 {
        radii.swap(0, 1);
        radii.swap(2, 3);
        (x + w, -w)
    } else {
        (x, w)
    };
    let (ry, rh) = if h < 0.0 {
        radii.swap(0, 3);
        radii.swap(1, 2);
        (y + h, -h)
    } else {
        (y, h)
    };

    // Scale down overlapping corner radii proportionally.
    let mut scale = 1.0f64;
    let checks = [
        (rw, radii[0][0] + radii[1][0]),
        (rw, radii[3][0] + radii[2][0]),
        (rh, radii[0][1] + radii[3][1]),
        (rh, radii[1][1] + radii[2][1]),
    ];
    for (edge, sum) in checks {
        if sum > 0.0 {
            scale = scale.min(edge / sum);
        }
    }
    for pair in &mut radii {
        pair[0] *= scale;
        pair[1] *= scale;
    }

    let [tl, tr, br, bl] = radii;
    let start = ctm * Point::new(rx + tl[0], ry);
    path.move_to(start);
    *subpath_start = Some(start);
    *current_point = Some(start);

    // Top edge + top-right corner.
    let p_tr = ctm * Point::new(rx + rw - tr[0], ry);
    path.line_to(p_tr);
    *current_point = Some(p_tr);
    if tr[0] > 0.0 && tr[1] > 0.0 {
        append_ellipse(
            path,
            subpath_start,
            current_point,
            ctm,
            rx + rw - tr[0],
            ry + tr[1],
            tr[0],
            tr[1],
            0.0,
            -FRAC_PI_2,
            0.0,
            false,
        );
    }

    // Right edge + bottom-right corner.
    let p_br = ctm * Point::new(rx + rw, ry + rh - br[1]);
    path.line_to(p_br);
    *current_point = Some(p_br);
    if br[0] > 0.0 && br[1] > 0.0 {
        append_ellipse(
            path,
            subpath_start,
            current_point,
            ctm,
            rx + rw - br[0],
            ry + rh - br[1],
            br[0],
            br[1],
            0.0,
            0.0,
            FRAC_PI_2,
            false,
        );
    }

    // Bottom edge + bottom-left corner.
    let p_bl = ctm * Point::new(rx + bl[0], ry + rh);
    path.line_to(p_bl);
    *current_point = Some(p_bl);
    if bl[0] > 0.0 && bl[1] > 0.0 {
        append_ellipse(
            path,
            subpath_start,
            current_point,
            ctm,
            rx + bl[0],
            ry + rh - bl[1],
            bl[0],
            bl[1],
            0.0,
            FRAC_PI_2,
            PI,
            false,
        );
    }

    // Left edge + top-left corner.
    let p_tl = ctm * Point::new(rx, ry + tl[1]);
    path.line_to(p_tl);
    *current_point = Some(p_tl);
    if tl[0] > 0.0 && tl[1] > 0.0 {
        append_ellipse(
            path,
            subpath_start,
            current_point,
            ctm,
            rx + tl[0],
            ry + tl[1],
            tl[0],
            tl[1],
            0.0,
            PI,
            PI + FRAC_PI_2,
            false,
        );
    }

    path.close_path();
    let origin = ctm * Point::new(rx, ry);
    path.move_to(origin);
    *subpath_start = Some(origin);
    *current_point = Some(origin);
}

/// Crops `(x, y, w, h)` out of `src` into a standalone `Pixmap`.
fn crop_pixmap(src: &Pixmap, x: u16, y: u16, w: u16, h: u16) -> Pixmap {
    let mut out = Pixmap::new(w, h);
    let src_stride = usize::from(src.width());
    let dst_stride = usize::from(w);
    let src_data = src.data();
    let dst_data = out.data_mut();
    for row in 0..usize::from(h) {
        let s = (usize::from(y) + row) * src_stride + usize::from(x);
        let d = row * dst_stride;
        dst_data[d..d + dst_stride].copy_from_slice(&src_data[s..s + dst_stride]);
    }
    out.set_may_have_transparency(src.may_have_transparency());
    out
}

/// Applies one color-space CSS filter function to every pixel of `pixmap`.
fn apply_color_filter(pixmap: &mut Pixmap, filter: CanvasFilter) {
    let data = pixmap.data_mut();
    for px in data.iter_mut() {
        if px.a == 0 {
            continue;
        }
        let a = f32::from(px.a) / 255.0;
        let inv_a = 1.0 / a;
        let mut r = (f32::from(px.r) / 255.0 * inv_a).clamp(0.0, 1.0);
        let mut g = (f32::from(px.g) / 255.0 * inv_a).clamp(0.0, 1.0);
        let mut b = (f32::from(px.b) / 255.0 * inv_a).clamp(0.0, 1.0);
        let mut out_a = a;

        match filter {
            CanvasFilter::Brightness(amount) => {
                let k = amount.max(0.0);
                r *= k;
                g *= k;
                b *= k;
            }
            CanvasFilter::Contrast(amount) => {
                let k = amount.max(0.0);
                let intercept = 0.5 * (1.0 - k);
                r = r * k + intercept;
                g = g * k + intercept;
                b = b * k + intercept;
            }
            CanvasFilter::Grayscale(amount) => {
                let t = amount.clamp(0.0, 1.0);
                let inv = 1.0 - t;
                let nr = (0.2126 + 0.7874 * inv) * r
                    + (0.7152 - 0.7152 * inv) * g
                    + (0.0722 - 0.0722 * inv) * b;
                let ng = (0.2126 - 0.2126 * inv) * r
                    + (0.7152 + 0.2848 * inv) * g
                    + (0.0722 - 0.0722 * inv) * b;
                let nb = (0.2126 - 0.2126 * inv) * r
                    + (0.7152 - 0.7152 * inv) * g
                    + (0.0722 + 0.9278 * inv) * b;
                r = nr;
                g = ng;
                b = nb;
            }
            CanvasFilter::Sepia(amount) => {
                let t = amount.clamp(0.0, 1.0);
                let inv = 1.0 - t;
                let nr = (0.393 + 0.607 * inv) * r
                    + (0.769 - 0.769 * inv) * g
                    + (0.189 - 0.189 * inv) * b;
                let ng = (0.349 - 0.349 * inv) * r
                    + (0.686 + 0.314 * inv) * g
                    + (0.168 - 0.168 * inv) * b;
                let nb = (0.272 - 0.272 * inv) * r
                    + (0.534 - 0.534 * inv) * g
                    + (0.131 + 0.869 * inv) * b;
                r = nr;
                g = ng;
                b = nb;
            }
            CanvasFilter::Saturate(amount) => {
                let s = amount.max(0.0);
                let nr =
                    (0.213 + 0.787 * s) * r + (0.715 - 0.715 * s) * g + (0.072 - 0.072 * s) * b;
                let ng =
                    (0.213 - 0.213 * s) * r + (0.715 + 0.285 * s) * g + (0.072 - 0.072 * s) * b;
                let nb =
                    (0.213 - 0.213 * s) * r + (0.715 - 0.715 * s) * g + (0.072 + 0.928 * s) * b;
                r = nr;
                g = ng;
                b = nb;
            }
            CanvasFilter::HueRotate(deg) => {
                let rad = f64::from(deg).to_radians();
                let (sin_a, cos_a) = (rad.sin() as f32, rad.cos() as f32);
                let nr = (0.213 + cos_a * 0.787 - sin_a * 0.213) * r
                    + (0.715 - cos_a * 0.715 - sin_a * 0.715) * g
                    + (0.072 - cos_a * 0.072 + sin_a * 0.928) * b;
                let ng = (0.213 - cos_a * 0.213 + sin_a * 0.143) * r
                    + (0.715 + cos_a * 0.285 + sin_a * 0.140) * g
                    + (0.072 - cos_a * 0.072 - sin_a * 0.283) * b;
                let nb = (0.213 - cos_a * 0.213 - sin_a * 0.787) * r
                    + (0.715 - cos_a * 0.715 + sin_a * 0.715) * g
                    + (0.072 + cos_a * 0.928 + sin_a * 0.072) * b;
                r = nr;
                g = ng;
                b = nb;
            }
            CanvasFilter::Invert(amount) => {
                let t = amount.clamp(0.0, 1.0);
                r = r * (1.0 - 2.0 * t) + t;
                g = g * (1.0 - 2.0 * t) + t;
                b = b * (1.0 - 2.0 * t) + t;
            }
            CanvasFilter::Opacity(amount) => {
                out_a *= amount.clamp(0.0, 1.0);
            }
            CanvasFilter::Blur(_) | CanvasFilter::DropShadow { .. } => {}
        }

        r = r.clamp(0.0, 1.0);
        g = g.clamp(0.0, 1.0);
        b = b.clamp(0.0, 1.0);
        out_a = out_a.clamp(0.0, 1.0);

        *px = PremulRgba8 {
            r: to_u8(r * out_a),
            g: to_u8(g * out_a),
            b: to_u8(b * out_a),
            a: to_u8(out_a),
        };
    }
    pixmap.set_may_have_transparency(true);
}

/// Composites `src` onto `dst` using any of the 26 HTML5 `globalCompositeOperation`
/// modes, constrained by `clip_mask` if present.
fn composite_pixmaps(
    dst: &mut Pixmap,
    src: &Pixmap,
    clip_mask: Option<&Pixmap>,
    mode: CanvasComposite,
) {
    let dst_data = dst.data_mut();
    let src_data = src.data();
    let mask_data = clip_mask.map(Pixmap::data);

    for i in 0..dst_data.len() {
        let cov = match mask_data {
            Some(m) => f32::from(m[i].a) / 255.0,
            None => 1.0,
        };
        if cov <= 0.0 {
            continue;
        }
        let d = dst_data[i];
        let s = src_data[i];
        let [dr, dg, db, da] = premul_to_f32(d);
        let [sr, sg, sb, sa] = premul_to_f32(s);

        // Skip no-op transparent source pixels for modes where src == 0 leaves dst untouched.
        if sa == 0.0 && preserves_dst_when_src_empty(mode) {
            continue;
        }

        let [or, og, ob, oa] = composite_pixel([sr, sg, sb, sa], [dr, dg, db, da], mode);

        let (fr, fg, fb, fa) = if cov < 1.0 {
            let inv = 1.0 - cov;
            (
                dr * inv + or * cov,
                dg * inv + og * cov,
                db * inv + ob * cov,
                da * inv + oa * cov,
            )
        } else {
            (or, og, ob, oa)
        };

        dst_data[i] = PremulRgba8 {
            r: to_u8(fr),
            g: to_u8(fg),
            b: to_u8(fb),
            a: to_u8(fa),
        };
    }
    dst.set_may_have_transparency(true);
}

/// Returns true when a transparent source pixel leaves the destination unchanged.
fn preserves_dst_when_src_empty(mode: CanvasComposite) -> bool {
    !matches!(
        mode,
        CanvasComposite::SourceIn
            | CanvasComposite::SourceOut
            | CanvasComposite::DestinationIn
            | CanvasComposite::DestinationAtop
            | CanvasComposite::Copy
    )
}

/// Computes premultiplied RGBA output for one pixel under any W3C composite/blend mode.
fn composite_pixel(src: [f32; 4], dst: [f32; 4], mode: CanvasComposite) -> [f32; 4] {
    let [sr, sg, sb, sa] = src;
    let [dr, dg, db, da] = dst;

    // Porter-Duff compositing operators directly in premultiplied space.
    match mode {
        CanvasComposite::SourceOver => {
            let inv = 1.0 - sa;
            return [sr + dr * inv, sg + dg * inv, sb + db * inv, sa + da * inv];
        }
        CanvasComposite::SourceIn => {
            return [sr * da, sg * da, sb * da, sa * da];
        }
        CanvasComposite::SourceOut => {
            let inv = 1.0 - da;
            return [sr * inv, sg * inv, sb * inv, sa * inv];
        }
        CanvasComposite::SourceAtop => {
            let inv = 1.0 - sa;
            return [
                sr * da + dr * inv,
                sg * da + dg * inv,
                sb * da + db * inv,
                da,
            ];
        }
        CanvasComposite::DestinationOver => {
            let inv = 1.0 - da;
            return [dr + sr * inv, dg + sg * inv, db + sb * inv, da + sa * inv];
        }
        CanvasComposite::DestinationIn => {
            return [dr * sa, dg * sa, db * sa, da * sa];
        }
        CanvasComposite::DestinationOut => {
            let inv = 1.0 - sa;
            return [dr * inv, dg * inv, db * inv, da * inv];
        }
        CanvasComposite::DestinationAtop => {
            let inv = 1.0 - da;
            return [
                dr * sa + sr * inv,
                dg * sa + sg * inv,
                db * sa + sb * inv,
                sa,
            ];
        }
        CanvasComposite::Lighter => {
            return [
                (sr + dr).min(1.0),
                (sg + dg).min(1.0),
                (sb + db).min(1.0),
                (sa + da).min(1.0),
            ];
        }
        CanvasComposite::Copy => {
            return [sr, sg, sb, sa];
        }
        CanvasComposite::Xor => {
            let inv_s = 1.0 - sa;
            let inv_d = 1.0 - da;
            return [
                sr * inv_d + dr * inv_s,
                sg * inv_d + dg * inv_s,
                sb * inv_d + db * inv_s,
                sa * inv_d + da * inv_s,
            ];
        }
        _ => {}
    }

    // W3C blend modes operate on straight (unpremultiplied) RGB channels.
    let cs = if sa > 0.0 {
        [
            (sr / sa).clamp(0.0, 1.0),
            (sg / sa).clamp(0.0, 1.0),
            (sb / sa).clamp(0.0, 1.0),
        ]
    } else {
        [0.0, 0.0, 0.0]
    };
    let cb = if da > 0.0 {
        [
            (dr / da).clamp(0.0, 1.0),
            (dg / da).clamp(0.0, 1.0),
            (db / da).clamp(0.0, 1.0),
        ]
    } else {
        [0.0, 0.0, 0.0]
    };

    let blended = match mode {
        CanvasComposite::Multiply => [cb[0] * cs[0], cb[1] * cs[1], cb[2] * cs[2]],
        CanvasComposite::Screen => [
            blend_screen(cb[0], cs[0]),
            blend_screen(cb[1], cs[1]),
            blend_screen(cb[2], cs[2]),
        ],
        CanvasComposite::Overlay => [
            blend_hard_light(cs[0], cb[0]),
            blend_hard_light(cs[1], cb[1]),
            blend_hard_light(cs[2], cb[2]),
        ],
        CanvasComposite::Darken => [cb[0].min(cs[0]), cb[1].min(cs[1]), cb[2].min(cs[2])],
        CanvasComposite::Lighten => [cb[0].max(cs[0]), cb[1].max(cs[1]), cb[2].max(cs[2])],
        CanvasComposite::ColorDodge => [
            blend_color_dodge(cb[0], cs[0]),
            blend_color_dodge(cb[1], cs[1]),
            blend_color_dodge(cb[2], cs[2]),
        ],
        CanvasComposite::ColorBurn => [
            blend_color_burn(cb[0], cs[0]),
            blend_color_burn(cb[1], cs[1]),
            blend_color_burn(cb[2], cs[2]),
        ],
        CanvasComposite::HardLight => [
            blend_hard_light(cb[0], cs[0]),
            blend_hard_light(cb[1], cs[1]),
            blend_hard_light(cb[2], cs[2]),
        ],
        CanvasComposite::SoftLight => [
            blend_soft_light(cb[0], cs[0]),
            blend_soft_light(cb[1], cs[1]),
            blend_soft_light(cb[2], cs[2]),
        ],
        CanvasComposite::Difference => [
            (cb[0] - cs[0]).abs(),
            (cb[1] - cs[1]).abs(),
            (cb[2] - cs[2]).abs(),
        ],
        CanvasComposite::Exclusion => [
            cb[0] + cs[0] - 2.0 * cb[0] * cs[0],
            cb[1] + cs[1] - 2.0 * cb[1] * cs[1],
            cb[2] + cs[2] - 2.0 * cb[2] * cs[2],
        ],
        CanvasComposite::Hue => set_lum(set_sat(cs, sat(cb)), lum(cb)),
        CanvasComposite::Saturation => set_lum(set_sat(cb, sat(cs)), lum(cb)),
        CanvasComposite::Color => set_lum(cs, lum(cb)),
        CanvasComposite::Luminosity => set_lum(cb, lum(cs)),
        _ => cs,
    };

    let inv_s = 1.0 - sa;
    let inv_d = 1.0 - da;
    let out_r = sa * (inv_d * cs[0] + da * blended[0]) + dr * inv_s;
    let out_g = sa * (inv_d * cs[1] + da * blended[1]) + dg * inv_s;
    let out_b = sa * (inv_d * cs[2] + da * blended[2]) + db * inv_s;
    let out_a = sa + da * inv_s;
    [out_r, out_g, out_b, out_a]
}

fn blend_screen(b: f32, s: f32) -> f32 {
    b + s - b * s
}

fn blend_hard_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        b * (2.0 * s)
    } else {
        blend_screen(b, 2.0 * s - 1.0)
    }
}

fn blend_color_dodge(b: f32, s: f32) -> f32 {
    if b == 0.0 {
        0.0
    } else if s >= 1.0 {
        1.0
    } else {
        (b / (1.0 - s)).min(1.0)
    }
}

fn blend_color_burn(b: f32, s: f32) -> f32 {
    if b >= 1.0 {
        1.0
    } else if s == 0.0 {
        0.0
    } else {
        1.0 - ((1.0 - b) / s).min(1.0)
    }
}

fn blend_soft_light(b: f32, s: f32) -> f32 {
    if s <= 0.5 {
        b - (1.0 - 2.0 * s) * b * (1.0 - b)
    } else {
        let d = if b <= 0.25 {
            ((16.0 * b - 12.0) * b + 4.0) * b
        } else {
            b.sqrt()
        };
        b + (2.0 * s - 1.0) * (d - b)
    }
}

fn lum(c: [f32; 3]) -> f32 {
    0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]
}

fn sat(c: [f32; 3]) -> f32 {
    c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2])
}

fn clip_color(mut c: [f32; 3]) -> [f32; 3] {
    let l = lum(c);
    let n = c[0].min(c[1]).min(c[2]);
    let x = c[0].max(c[1]).max(c[2]);
    if n < 0.0 && (l - n) > 1e-6 {
        let denom = l - n;
        for ch in &mut c {
            *ch = l + ((*ch - l) * l) / denom;
        }
    }
    if x > 1.0 && (x - l) > 1e-6 {
        let denom = x - l;
        for ch in &mut c {
            *ch = l + ((*ch - l) * (1.0 - l)) / denom;
        }
    }
    [
        c[0].clamp(0.0, 1.0),
        c[1].clamp(0.0, 1.0),
        c[2].clamp(0.0, 1.0),
    ]
}

fn set_lum(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - lum(c);
    clip_color([c[0] + d, c[1] + d, c[2] + d])
}

fn set_sat(mut c: [f32; 3], s: f32) -> [f32; 3] {
    let mut order = [0usize, 1, 2];
    if c[order[0]] > c[order[1]] {
        order.swap(0, 1);
    }
    if c[order[1]] > c[order[2]] {
        order.swap(1, 2);
    }
    if c[order[0]] > c[order[1]] {
        order.swap(0, 1);
    }
    let [min_i, mid_i, max_i] = order;
    if c[max_i] > c[min_i] {
        c[mid_i] = ((c[mid_i] - c[min_i]) * s) / (c[max_i] - c[min_i]);
        c[max_i] = s;
    } else {
        c[mid_i] = 0.0;
        c[max_i] = 0.0;
    }
    c[min_i] = 0.0;
    c
}

/// Converts a [`CanvasFillRule`] to a `peniko::Fill`.
fn to_fill(rule: CanvasFillRule) -> Fill {
    match rule {
        CanvasFillRule::NonZero => Fill::NonZero,
        CanvasFillRule::EvenOdd => Fill::EvenOdd,
    }
}

/// Converts a [`CanvasSmoothing`] quality to a `peniko::ImageQuality`.
fn to_image_quality(smoothing: CanvasSmoothing) -> ImageQuality {
    match smoothing {
        CanvasSmoothing::Disabled => ImageQuality::Low,
        CanvasSmoothing::Low | CanvasSmoothing::Medium => ImageQuality::Medium,
        CanvasSmoothing::High => ImageQuality::High,
    }
}

/// Returns whether `shadow` has a non-transparent color and a non-zero blur or offset.
fn has_visible_shadow(shadow: &CanvasShadow) -> bool {
    shadow.color[3] > 0.0 && (shadow.blur > 0.0 || shadow.offset_x != 0.0 || shadow.offset_y != 0.0)
}

/// Clamps canvas dimensions to `0..=MAX_CANVAS_SIZE`.
fn clamp_dims(width: u32, height: u32) -> (u16, u16) {
    (
        width.min(MAX_CANVAS_SIZE) as u16,
        height.min(MAX_CANVAS_SIZE) as u16,
    )
}

/// Computes clamped logical `(lw, lh)` and supersampled physical `(pw, ph)`
/// dimensions for a canvas backing store, preserving aspect ratio under
/// [`MAX_CANVAS_SIZE`].
fn scaled_dims(width: u32, height: u32, scale: f64) -> (u16, u16, u16, u16) {
    let (lw, lh) = clamp_dims(width, height);
    if lw == 0 || lh == 0 {
        return (lw, lh, 0, 0);
    }
    let max_dim = f64::from(lw.max(lh));
    let max_scale = (f64::from(MAX_CANVAS_SIZE) / max_dim).max(1.0);
    let eff_scale = if scale.is_finite() && scale > 1.0 {
        scale.min(max_scale)
    } else {
        1.0
    };
    if (eff_scale - 1.0).abs() <= 1e-4 {
        return (lw, lh, lw, lh);
    }
    let pw = (f64::from(lw) * eff_scale)
        .round()
        .clamp(1.0, f64::from(MAX_CANVAS_SIZE)) as u16;
    let ph = (f64::from(lh) * eff_scale)
        .round()
        .clamp(1.0, f64::from(MAX_CANVAS_SIZE)) as u16;
    (lw, lh, pw, ph)
}

/// Returns `ctm.inverse()` when `ctm` is finite and non-singular.
fn invertible_inverse(ctm: Affine) -> Option<Affine> {
    let det = ctm.determinant();
    if !det.is_finite() || det.abs() <= 1e-12 {
        return None;
    }
    let inv = ctm.inverse();
    inv.as_coeffs().iter().all(|v| v.is_finite()).then_some(inv)
}

/// Unpremultiplies an entire `Pixmap` into straight RGBA8 bytes.
fn unpremultiply_pixmap(pixmap: &Pixmap) -> Vec<u8> {
    let src = pixmap.data();
    let mut out = Vec::with_capacity(src.len() * 4);
    for &p in src {
        out.extend_from_slice(&unpremultiply_pixel(p));
    }
    out
}

/// Converts one premultiplied pixel to straight RGBA8.
#[inline]
fn unpremultiply_pixel(p: PremulRgba8) -> [u8; 4] {
    if p.a == 0 {
        [0, 0, 0, 0]
    } else if p.a == 255 {
        [p.r, p.g, p.b, 255]
    } else {
        let a = u32::from(p.a);
        let unpremul = |c: u8| -> u8 { ((u32::from(c) * 255 + (a / 2)) / a).min(255) as u8 };
        [unpremul(p.r), unpremul(p.g), unpremul(p.b), p.a]
    }
}

/// Converts one straight RGBA8 pixel to premultiplied RGBA8.
#[inline]
fn premultiply_pixel(r: u8, g: u8, b: u8, a: u8) -> PremulRgba8 {
    if a == 255 {
        PremulRgba8 { r, g, b, a }
    } else if a == 0 {
        PremulRgba8::from_u32(0)
    } else {
        PremulRgba8 {
            r: mul_div_255(r, a),
            g: mul_div_255(g, a),
            b: mul_div_255(b, a),
            a,
        }
    }
}

/// Exact rounded `(a * b) / 255`.
#[inline]
fn mul_div_255(a: u8, b: u8) -> u8 {
    let prod = u16::from(a) * u16::from(b) + 128;
    ((prod + (prod >> 8)) >> 8) as u8
}

#[inline]
fn premul_to_f32(p: PremulRgba8) -> [f32; 4] {
    [
        f32::from(p.r) / 255.0,
        f32::from(p.g) / 255.0,
        f32::from(p.b) / 255.0,
        f32::from(p.a) / 255.0,
    ]
}

#[inline]
fn to_u8(v: f32) -> u8 {
    (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}
