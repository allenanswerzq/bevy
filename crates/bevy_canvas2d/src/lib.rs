//! Pure-Rust HTML5 Canvas 2D rasterizer, Parley typography, versioned registry,
//! and Bevy ECS + `bevy_js` plugin powered by `vello_cpu` and `parley`.
//!
//! Reuses Bevy's `bevy_text::FontCx` (`parley::FontContext`) when present and
//! uploads dirty canvases directly to Bevy [`bevy_image::Image`] handles
//! ([`Canvas2dImage`]).

extern crate alloc;

mod color;
mod compact;
mod engine;
mod js;
pub mod ops;
mod plugin;
mod registry;
mod text;

/// Commonly used `bevy_canvas2d` types.
pub mod prelude {
    pub use crate::engine::{CanvasEngine, MAX_CANVAS_SIZE};
    pub use crate::js::Canvas2dJsExtension;
    pub use crate::ops::{
        CanvasBatch, CanvasComposite, CanvasFillRule, CanvasGradientKind, CanvasGradientStop,
        CanvasLineCap, CanvasLineJoin, CanvasOp, CanvasPaint, CanvasPathEl, CanvasPatternSource,
        CanvasShadow, CanvasTextAlign, CanvasTextBaseline, CanvasTextDirection,
    };
    pub use crate::plugin::{Canvas2d, Canvas2dImage, Canvas2dPlugin};
    pub use crate::registry::Canvas2dRegistry;
}

pub use color::parse_css_color;
pub use compact::{compact_canvas_ops, CanvasHistory};
pub use engine::{CanvasEngine, MAX_CANVAS_SIZE};
pub use js::Canvas2dJsExtension;
pub use ops::*;
pub use plugin::{Canvas2d, Canvas2dImage, Canvas2dPlugin};
pub use registry::Canvas2dRegistry;
pub use text::{parse_css_font, ParsedFont};
