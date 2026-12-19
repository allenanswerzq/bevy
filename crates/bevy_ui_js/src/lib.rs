//! Declarative TSX, fine-grained signals, and Tailwind utility styling layered
//! directly over Bevy's native `bevy_ui` and `bevy_ui_widgets`.
//!
//! Designed for clarity and LLM code-generation ergonomics: standard `.tsx`
//! components (`<View>`, `<Text>`, `<Button>`, `<Slider>`, `<Checkbox>`,
//! `<Show>`, `<For>`) emit compact [`UiJsOp`] batches instead of diffing a
//! Virtual DOM, [`parse_tailwind_classes`] compiles Tailwind utilities into
//! [`UiJsStyle`], and [`UiJsPlugin`] reconciles those ops onto real Bevy ECS
//! UI entities under a [`UiJsRoot`].

extern crate alloc;

mod extension;
mod ops;
mod plugin;
mod style;
mod tailwind;

/// Commonly used `bevy_ui_js` types.
pub mod prelude {
    pub use crate::{
        parse_tailwind_classes, UiJsAlign, UiJsDisplay, UiJsEdges, UiJsEvent, UiJsExtension,
        UiJsFlexDirection, UiJsJustify, UiJsLength, UiJsNodeId, UiJsOp, UiJsOverflow, UiJsPlugin,
        UiJsPosition, UiJsRoot, UiJsStyle, UiJsTag, UiJsTextAlign, UI_JS_ROOT_ID, UI_JS_TYPES_DTS,
    };
}

pub use extension::{UiJsExtension, UI_JS_TYPES_DTS};
pub use ops::{UiJsEvent, UiJsNodeId, UiJsOp, UiJsTag, UI_JS_ROOT_ID};
pub use plugin::{UiJsPlugin, UiJsRoot};
pub use style::{
    UiJsAlign, UiJsDisplay, UiJsEdges, UiJsFlexDirection, UiJsJustify, UiJsLength, UiJsOverflow,
    UiJsPosition, UiJsStyle, UiJsTextAlign,
};
pub use tailwind::parse_tailwind_classes;
