//! Versioned 2D canvas and decoded-image registry wrapping [`CanvasEngine`].
//!
//! Tracks a monotonic `version: u64` per canvas ID so ECS and GPU consumers
//! ([`crate::Canvas2dPlugin`], [`crate::Canvas2dJsPlugin`], `THREE.CanvasTexture`)
//! only re-upload pixels when a canvas actually changed.

use alloc::vec::Vec;
use core::cell::LazyCell;

use bevy_platform::collections::HashMap;

use crate::{
    engine::CanvasEngine,
    ops::{
        CanvasBatch, CanvasOp, CanvasTextAlign, CanvasTextBaseline, CanvasTextDirection,
        CanvasTextMetrics,
    },
};

/// Shared 2D canvas and decoded-image registry with per-surface version tracking.
pub struct Canvas2dRegistry {
    /// Created when it is first used, because it searches for the fonts of the system.
    engine: LazyCell<CanvasEngine>,
    versions: HashMap<u32, u64>,
    next_id: u32,
}

impl Default for Canvas2dRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Canvas2dRegistry {
    /// Creates an empty [`Canvas2dRegistry`].
    #[must_use]
    pub fn new() -> Self {
        Self {
            engine: LazyCell::new(CanvasEngine::new),
            versions: HashMap::default(),
            next_id: 1,
        }
    }

    /// Allocates a new canvas ID with initial `(width, height)` dimensions.
    pub fn create_canvas(&mut self, width: u32, height: u32) -> u32 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        self.engine.apply_op(&CanvasOp::Target(id));
        self.engine.apply_op(&CanvasOp::Resize {
            width: width.max(1),
            height: height.max(1),
        });
        self.versions.insert(id, 1);
        id
    }

    /// Resizes an existing canvas ID and bumps its version.
    pub fn resize_canvas(&mut self, id: u32, width: u32, height: u32) {
        self.engine.apply_op(&CanvasOp::Target(id));
        self.engine.apply_op(&CanvasOp::Resize {
            width: width.max(1),
            height: height.max(1),
        });
        self.bump(id);
    }

    /// Destroys a canvas ID and releases its backing pixmap.
    pub fn destroy_canvas(&mut self, id: u32) {
        self.engine.discard_canvas(id);
        self.versions.remove(&id);
    }

    /// Applies `ops` targeting `canvas_id` and bumps its version if modified.
    pub fn apply_ops(&mut self, canvas_id: u32, ops: &[CanvasOp]) {
        self.engine.apply_op(&CanvasOp::Target(canvas_id));
        for op in ops {
            self.engine.apply_op(op);
        }
        if self.engine.is_dirty(canvas_id) {
            self.bump(canvas_id);
        }
    }

    /// Applies a [`CanvasBatch`] and bumps versions for all dirty canvases.
    pub fn apply_batch(&mut self, batch: &CanvasBatch) {
        self.engine.apply_batch(batch);
        self.bump_dirty();
    }

    /// Bumps the monotonic version of every tracked canvas currently marked dirty.
    pub fn bump_dirty(&mut self) {
        let ids: Vec<u32> = self.versions.keys().copied().collect();
        for id in ids {
            if self.engine.is_dirty(id) {
                self.bump(id);
            }
        }
    }

    /// Registers or replaces a decoded straight-RGBA8 image for `drawImage` / patterns.
    pub fn set_image(&mut self, id: u32, width: u32, height: u32, rgba: Vec<u8>) {
        self.engine.set_image(id, width, height, rgba);
        self.bump(id);
    }

    /// Returns the monotonic version of `id`, or `None` if unknown.
    #[must_use]
    pub fn version(&self, id: u32) -> Option<u64> {
        self.versions.get(&id).copied()
    }

    /// Flushes pending vector ops and reads straight `RGBA8` pixels `(width, height, rgba)`.
    pub fn read_rgba(&mut self, canvas_id: u32) -> Option<(u32, u32, Vec<u8>)> {
        self.engine.read_rgba(canvas_id)
    }

    /// Reads a rectangular straight-RGBA8 sub-region (`getImageData`).
    pub fn read_image_data(
        &mut self,
        canvas_id: u32,
        sx: i32,
        sy: i32,
        sw: u32,
        sh: u32,
    ) -> Option<Vec<u8>> {
        self.engine.read_image_data(canvas_id, sx, sy, sw, sh)
    }

    /// Measures text metrics (`measureText`).
    #[expect(
        clippy::too_many_arguments,
        reason = "matches HTML5 CanvasRenderingContext2D typography state"
    )]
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
        self.engine.measure_text(
            text,
            font,
            align,
            baseline,
            direction,
            letter_spacing,
            word_spacing,
        )
    }

    /// Direct mutable access to the underlying [`CanvasEngine`].
    pub fn engine_mut(&mut self) -> &mut CanvasEngine {
        &mut self.engine
    }

    fn bump(&mut self, id: u32) {
        let version = self.versions.entry(id).or_insert(0);
        *version = version.wrapping_add(1);
    }
}
