#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Pure-Rust HTML5 Canvas 2D rasterizer, Parley typography, versioned registry,
//! and Bevy ECS + `bevy_js` plugin powered by `vello_cpu` and `parley`.
//!
//! Reuses Bevy's [`bevy_text::FontCx`] (`parley::FontContext`) when present and
//! uploads dirty canvases directly to [`bevy_image::Image`] handles
//! ([`Canvas2dImage`]).
//!
//! # Quick Start
//!
//! ```no_run
//! use bevy_app::{App, Startup};
//! use bevy_ecs::system::Commands;
//! use bevy_canvas2d::prelude::*;
//!
//! fn setup(mut commands: Commands) {
//!     commands.spawn(Canvas2d::new(
//!         256,
//!         256,
//!         vec![
//!             CanvasOp::SetFill(CanvasPaint::Solid([0.22, 0.74, 0.97, 1.0])),
//!             CanvasOp::FillRect(16.0, 16.0, 224.0, 224.0),
//!         ],
//!     ));
//! }
//!
//! let mut app = App::new();
//! app.add_plugins(Canvas2dPlugin)
//!     .add_systems(Startup, setup);
//! ```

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
pub use ops::{
    CanvasBatch, CanvasComposite, CanvasFillRule, CanvasGradient, CanvasGradientKind,
    CanvasGradientStop, CanvasImage, CanvasLineCap, CanvasLineJoin, CanvasOp, CanvasPaint,
    CanvasPathEl, CanvasPattern, CanvasPatternSource, CanvasRepetition, CanvasShadow,
    CanvasSmoothing, CanvasTextAlign, CanvasTextBaseline, CanvasTextDirection, CanvasTextMetrics,
};
pub use plugin::{Canvas2d, Canvas2dImage, Canvas2dPlugin};
pub use registry::Canvas2dRegistry;
pub use text::{parse_css_font, ParsedFont};
