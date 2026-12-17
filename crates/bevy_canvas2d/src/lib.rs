//! Pure-Rust HTML5 Canvas 2D rasterizer, text shaping, versioned bitmap registry,
//! and Bevy ECS plugin powered by `vello_cpu` and `parley`.
//!
//! Script-engine-agnostic: used both by pure-Rust Bevy apps via [`Canvas2dPlugin`]
//! and by `bevy_threejs` for `HTMLCanvasElement.getContext('2d')` and `THREE.CanvasTexture`.

extern crate alloc;

mod color;
mod compact;
mod engine;
pub mod ops;
mod plugin;
mod registry;
mod text;

/// Commonly used `bevy_canvas2d` types.
pub mod prelude {
    pub use crate::engine::{CanvasEngine, MAX_CANVAS_SIZE};
    pub use crate::ops::{
        CanvasBatch, CanvasComposite, CanvasTextDirection, CanvasFillRule, CanvasGradientKind,
        CanvasGradientStop, CanvasLineCap, CanvasLineJoin, CanvasOp, CanvasPaint, CanvasPathEl,
        CanvasPatternSource, CanvasShadow, CanvasTextAlign,
        CanvasTextBaseline,
    };
    pub use crate::plugin::{Canvas2d, Canvas2dImage, Canvas2dPlugin};
    pub use crate::registry::BitmapRegistry;
}

pub use color::parse_css_color;
pub use compact::{CanvasHistory, compact_canvas_ops};
pub use engine::{CanvasEngine, MAX_CANVAS_SIZE};
pub use ops::*;
pub use plugin::{Canvas2d, Canvas2dImage, Canvas2dPlugin};
pub use registry::BitmapRegistry;
pub use text::{ParsedFont, parse_css_font};
