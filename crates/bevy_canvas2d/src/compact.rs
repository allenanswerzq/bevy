//! Command-stream compaction for retained HTML5 Canvas 2D histories.
//!
//! Used by `bee_js` (for lazy local pixel readback) and `bee_render` (for
//! replaying static canvases when the display DPI scale changes) to prune
//! visually overwritten drawing operations, superseded paths, empty
//! `Save`/`Restore` scopes, and redundant state setters.

use alloc::{vec, vec::Vec};
use core::mem;
use std::collections::HashMap;

use crate::ops::{CanvasComposite, CanvasOp, CanvasPaint, CanvasPatternSource};

/// Bounded, self-compacting history of [`CanvasOp`]s used to replay static
/// canvases on DPI changes or lazily materialize a local [`CanvasEngine`](crate::CanvasEngine).
#[derive(Clone, Debug, Default)]
pub struct CanvasHistory {
    ops: Vec<CanvasOp>,
    overflowed: bool,
}

impl CanvasHistory {
    /// Compact retained history once it reaches this many operations.
    pub const COMPACT_THRESHOLD: usize = 4_096;
    /// Hard cap on retained operations after compaction.
    pub const MAX_OPS: usize = 65_536;

    /// Appends `ops`, compacting when large.
    ///
    /// Returns `false` when already overflowed or when the compacted history
    /// exceeds [`Self::MAX_OPS`]. On first overflow, the compacted operations
    /// remain readable so callers can either drain them into a materialized
    /// engine or discard them via [`Self::mark_overflowed`].
    pub fn extend(&mut self, ops: &[CanvasOp]) -> bool {
        if self.overflowed {
            return false;
        }
        self.ops.extend_from_slice(ops);
        if self.ops.len() >= Self::COMPACT_THRESHOLD {
            compact_canvas_ops(&mut self.ops);
            if self.ops.len() > Self::MAX_OPS {
                return false;
            }
        }
        true
    }

    /// Returns the retained operations in replay order.
    pub fn ops(&self) -> &[CanvasOp] {
        &self.ops
    }

    /// Drains all retained operations without marking overflow.
    pub fn take_ops(&mut self) -> Vec<CanvasOp> {
        mem::take(&mut self.ops)
    }

    /// Drops retained operations and marks this history as overflowed so future
    /// calls to [`Self::extend`] are no-ops.
    pub fn mark_overflowed(&mut self) {
        self.ops.clear();
        self.overflowed = true;
    }

    /// Returns `true` if this history was marked overflowed.
    pub fn is_overflowed(&self) -> bool {
        self.overflowed
    }

    /// Clears retained operations and resets the overflow flag.
    pub fn clear(&mut self) {
        self.ops.clear();
        self.overflowed = false;
    }
}

/// Lightweight per-canvas state tracker used by [`compact_canvas_ops`] to detect
/// full-canvas clears and opaque fills that supersede earlier draws.
#[derive(Clone)]
struct TrackState {
    transform: [f64; 6],
    clip_depth: usize,
    composite: CanvasComposite,
    global_alpha: f32,
    fill_opaque: bool,
    fill_pattern_canvas: Option<u32>,
    stroke_pattern_canvas: Option<u32>,
    has_shadow: bool,
    has_filter: bool,
}

impl Default for TrackState {
    fn default() -> Self {
        Self {
            transform: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            clip_depth: 0,
            composite: CanvasComposite::SourceOver,
            global_alpha: 1.0,
            fill_opaque: true,
            fill_pattern_canvas: None,
            stroke_pattern_canvas: None,
            has_shadow: false,
            has_filter: false,
        }
    }
}

/// Per-canvas dimension and state stack tracked during history compaction.
struct TrackCanvas {
    width: u32,
    height: u32,
    state: TrackState,
    stack: Vec<TrackState>,
}

impl Default for TrackCanvas {
    fn default() -> Self {
        Self {
            width: 300,
            height: 150,
            state: TrackState::default(),
            stack: Vec::new(),
        }
    }
}

/// Returns whether axis-aligned rect `(x, y, w, h)` under `t` covers `[0..cw, 0..ch]`.
fn rect_covers_canvas(t: [f64; 6], x: f64, y: f64, w: f64, h: f64, cw: u32, ch: u32) -> bool {
    if cw == 0 || ch == 0 || !x.is_finite() || !y.is_finite() || !w.is_finite() || !h.is_finite() {
        return false;
    }
    let [a, b, c, d, e, f] = t;
    if b != 0.0 || c != 0.0 || a == 0.0 || d == 0.0 {
        return false;
    }
    let x0 = a * x + e;
    let x1 = a * (x + w) + e;
    let y0 = d * y + f;
    let y1 = d * (y + h) + f;
    let min_x = x0.min(x1);
    let max_x = x0.max(x1);
    let min_y = y0.min(y1);
    let max_y = y0.max(y1);
    min_x <= 0.0 && min_y <= 0.0 && max_x >= f64::from(cw) && max_y >= f64::from(ch)
}

/// Returns the source canvas ID if `paint` is a canvas-backed pattern.
fn pattern_canvas_id(paint: &CanvasPaint) -> Option<u32> {
    if let CanvasPaint::Pattern(pattern) = paint
        && let CanvasPatternSource::Canvas(id) = pattern.source
    {
        Some(id)
    } else {
        None
    }
}

/// Returns a unique bitmask for pure state setter ops so superseded setters
/// between frames without surviving draws can be pruned safely.
fn set_op_bit(op: &CanvasOp) -> Option<u32> {
    let idx = match op {
        CanvasOp::SetTransform(_) => 0,
        CanvasOp::SetFill(_) => 1,
        CanvasOp::SetStroke(_) => 2,
        CanvasOp::SetLineWidth(_) => 3,
        CanvasOp::SetLineCap(_) => 4,
        CanvasOp::SetLineJoin(_) => 5,
        CanvasOp::SetMiterLimit(_) => 6,
        CanvasOp::SetLineDash(_) => 7,
        CanvasOp::SetLineDashOffset(_) => 8,
        CanvasOp::SetGlobalAlpha(_) => 9,
        CanvasOp::SetComposite(_) => 10,
        CanvasOp::SetShadow(_) => 11,
        CanvasOp::SetFilter(_) => 12,
        CanvasOp::SetSmoothing(_) => 13,
        CanvasOp::SetFont(_) => 14,
        CanvasOp::SetTextAlign(_) => 15,
        CanvasOp::SetTextBaseline(_) => 16,
        CanvasOp::SetDirection(_) => 17,
        CanvasOp::SetLetterSpacing(_) => 18,
        CanvasOp::SetWordSpacing(_) => 19,
        _ => return None,
    };
    Some(1u32 << idx)
}

/// Prunes visually overwritten drawing ops, superseded paths, empty
/// `Save`/`Restore` scopes, and redundant state setters from a retained
/// Canvas 2D command history.
pub fn compact_canvas_ops(ops: &mut Vec<CanvasOp>) {
    if ops.is_empty() {
        return;
    }

    // Pass 1 (forward): resolve each op's target canvas and mark full-canvas overwrites.
    let mut canvases: HashMap<u32, TrackCanvas> = HashMap::new();
    let mut active: u32 = 0;
    let mut targets = Vec::with_capacity(ops.len());
    let mut full_cover = vec![false; ops.len()];
    let mut pattern_canvas_dep: Vec<Option<u32>> = vec![None; ops.len()];

    for (i, op) in ops.iter().enumerate() {
        if let CanvasOp::Target(id) = op {
            active = *id;
            canvases.entry(*id).or_default();
        } else if let CanvasOp::Destroy(id) = op {
            canvases.remove(id);
            targets.push(*id);
            continue;
        }
        targets.push(active);
        let Some(c) = canvases.get_mut(&active) else {
            continue;
        };
        match op {
            CanvasOp::Resize { width, height } => {
                c.width = *width;
                c.height = *height;
                c.state = TrackState::default();
                c.stack.clear();
            }
            CanvasOp::Reset => {
                c.state = TrackState::default();
                c.stack.clear();
            }
            CanvasOp::Save => {
                let snap = c.state.clone();
                c.stack.push(snap);
            }
            CanvasOp::Restore => {
                if let Some(prev) = c.stack.pop() {
                    c.state = prev;
                }
            }
            CanvasOp::SetTransform(m) if m.iter().all(|v| v.is_finite()) => {
                c.state.transform = *m;
            }
            CanvasOp::SetFill(paint) => {
                c.state.fill_opaque =
                    matches!(paint, CanvasPaint::Solid([_, _, _, a]) if *a >= 1.0);
                c.state.fill_pattern_canvas = pattern_canvas_id(paint);
            }
            CanvasOp::SetStroke(paint) => {
                c.state.stroke_pattern_canvas = pattern_canvas_id(paint);
            }
            CanvasOp::SetGlobalAlpha(a) if a.is_finite() && (0.0..=1.0).contains(a) => {
                c.state.global_alpha = *a;
            }
            CanvasOp::SetComposite(mode) => c.state.composite = *mode,
            CanvasOp::SetShadow(s) => {
                c.state.has_shadow =
                    s.color[3] > 0.0 && (s.blur > 0.0 || s.offset_x != 0.0 || s.offset_y != 0.0);
            }
            CanvasOp::SetFilter(f) => c.state.has_filter = !f.is_empty(),
            CanvasOp::Clip { .. } => c.state.clip_depth += 1,
            CanvasOp::ClearRect(x, y, w, h) => {
                if c.state.clip_depth == 0
                    && rect_covers_canvas(c.state.transform, *x, *y, *w, *h, c.width, c.height)
                {
                    full_cover[i] = true;
                }
            }
            CanvasOp::FillRect(x, y, w, h) => {
                pattern_canvas_dep[i] = c.state.fill_pattern_canvas;
                if c.state.clip_depth == 0
                    && c.state.composite == CanvasComposite::SourceOver
                    && c.state.global_alpha >= 1.0
                    && c.state.fill_opaque
                    && !c.state.has_shadow
                    && !c.state.has_filter
                    && rect_covers_canvas(c.state.transform, *x, *y, *w, *h, c.width, c.height)
                {
                    full_cover[i] = true;
                }
            }
            CanvasOp::Fill { .. } | CanvasOp::FillText { .. } => {
                pattern_canvas_dep[i] = c.state.fill_pattern_canvas;
            }
            CanvasOp::Stroke { .. } | CanvasOp::StrokeRect(..) | CanvasOp::StrokeText { .. } => {
                pattern_canvas_dep[i] = c.state.stroke_pattern_canvas;
            }
            _ => {}
        }
    }

    // Pass 2 (backward): liveness for pixels, state, paths, and overwritten setters.
    let mut pixels_needed: HashMap<u32, bool> = HashMap::new();
    let mut state_needed: HashMap<u32, bool> = HashMap::new();
    let mut path_needed: HashMap<u32, bool> = HashMap::new();
    let mut dims_needed: HashMap<u32, bool> = HashMap::new();
    let mut overwritten_sets: HashMap<u32, u32> = HashMap::new();
    let mut keep = vec![false; ops.len()];

    for i in (0..ops.len()).rev() {
        let cid = targets[i];
        let need_px = *pixels_needed.entry(cid).or_insert(true);
        let need_st = *state_needed.entry(cid).or_insert(true);
        let need_path = *path_needed.entry(cid).or_insert(true);
        let need_dims = *dims_needed.entry(cid).or_insert(true);
        match &ops[i] {
            CanvasOp::Target(_) => {}
            CanvasOp::Destroy(id) => {
                pixels_needed.insert(*id, false);
                state_needed.insert(*id, false);
                path_needed.insert(*id, false);
                dims_needed.insert(*id, false);
                overwritten_sets.insert(*id, 0);
            }
            CanvasOp::Resize { .. } => {
                if need_px || need_st || need_dims {
                    keep[i] = true;
                    pixels_needed.insert(cid, false);
                    state_needed.insert(cid, false);
                    path_needed.insert(cid, false);
                    dims_needed.insert(cid, false);
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::Reset => {
                // Reset clears pixels and state but preserves dimensions set by an earlier Resize.
                if need_px || need_st {
                    keep[i] = true;
                    pixels_needed.insert(cid, false);
                    state_needed.insert(cid, false);
                    path_needed.insert(cid, false);
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::ClearRect(..) | CanvasOp::FillRect(..) if full_cover[i] => {
                if need_px {
                    keep[i] = true;
                    pixels_needed.insert(cid, false);
                    if let Some(src_id) = pattern_canvas_dep[i] {
                        pixels_needed.insert(src_id, true);
                        state_needed.insert(src_id, true);
                        dims_needed.insert(src_id, true);
                    }
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::DrawCanvas { source_id, .. } => {
                if need_px {
                    keep[i] = true;
                    pixels_needed.insert(*source_id, true);
                    state_needed.insert(*source_id, true);
                    dims_needed.insert(*source_id, true);
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::Fill { path, .. } | CanvasOp::Stroke { path } => {
                if need_px {
                    keep[i] = true;
                    if path.is_none() {
                        path_needed.insert(cid, true);
                    }
                    if let Some(src_id) = pattern_canvas_dep[i] {
                        pixels_needed.insert(src_id, true);
                        state_needed.insert(src_id, true);
                        dims_needed.insert(src_id, true);
                    }
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::FillRect(..)
            | CanvasOp::StrokeRect(..)
            | CanvasOp::ClearRect(..)
            | CanvasOp::FillText { .. }
            | CanvasOp::StrokeText { .. }
            | CanvasOp::DrawImage { .. }
            | CanvasOp::PutImageData { .. } => {
                if need_px {
                    keep[i] = true;
                    if let Some(src_id) = pattern_canvas_dep[i] {
                        pixels_needed.insert(src_id, true);
                        state_needed.insert(src_id, true);
                        dims_needed.insert(src_id, true);
                    }
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::BeginPath => {
                if need_st && need_path {
                    keep[i] = true;
                    path_needed.insert(cid, false);
                }
            }
            CanvasOp::Path(_) => {
                if need_st && need_path {
                    keep[i] = true;
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::Clip { path, .. } => {
                if need_st {
                    keep[i] = true;
                    if path.is_none() {
                        path_needed.insert(cid, true);
                    }
                    overwritten_sets.insert(cid, 0);
                }
            }
            CanvasOp::Save | CanvasOp::Restore => {
                if need_st {
                    keep[i] = true;
                    overwritten_sets.insert(cid, 0);
                }
            }
            op => {
                if need_st && let Some(bit) = set_op_bit(op) {
                    let mask = overwritten_sets.entry(cid).or_insert(0);
                    if (*mask & bit) == 0 {
                        *mask |= bit;
                        keep[i] = true;
                    }
                }
            }
        }
    }

    // Pass 3 (forward): drop balanced Save..Restore scopes with no surviving pixel or path ops.
    let mut save_stacks: HashMap<u32, Vec<(usize, bool)>> = HashMap::new();
    for i in 0..ops.len() {
        if !keep[i] {
            continue;
        }
        let cid = targets[i];
        match &ops[i] {
            CanvasOp::Save => {
                save_stacks.entry(cid).or_default().push((i, false));
            }
            CanvasOp::Restore => {
                if let Some((start, has_effect)) = save_stacks.entry(cid).or_default().pop() {
                    if !has_effect {
                        for j in start..=i {
                            if targets[j] == cid {
                                keep[j] = false;
                            }
                        }
                    } else if let Some(parent) = save_stacks.entry(cid).or_default().last_mut() {
                        parent.1 = true;
                    }
                }
            }
            CanvasOp::Resize { .. } | CanvasOp::Reset => {
                save_stacks.entry(cid).or_default().clear();
            }
            CanvasOp::Fill { .. }
            | CanvasOp::Stroke { .. }
            | CanvasOp::FillRect(..)
            | CanvasOp::StrokeRect(..)
            | CanvasOp::ClearRect(..)
            | CanvasOp::FillText { .. }
            | CanvasOp::StrokeText { .. }
            | CanvasOp::DrawImage { .. }
            | CanvasOp::DrawCanvas { .. }
            | CanvasOp::PutImageData { .. }
            | CanvasOp::BeginPath
            | CanvasOp::Path(_) => {
                if let Some(top) = save_stacks.entry(cid).or_default().last_mut() {
                    top.1 = true;
                }
            }
            _ => {}
        }
    }

    // Pass 4: rebuild compact op stream with minimal Target switches.
    let old = mem::take(ops);
    let mut last_target: Option<u32> = None;
    for (i, op) in old.into_iter().enumerate() {
        if !keep[i] {
            continue;
        }
        let cid = targets[i];
        if last_target != Some(cid) {
            ops.push(CanvasOp::Target(cid));
            last_target = Some(cid);
        }
        ops.push(op);
    }
}
