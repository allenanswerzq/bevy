#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(
    html_logo_url = "https://bevy.org/assets/icon.png",
    html_favicon_url = "https://bevy.org/assets/icon.png"
)]

//! Declarative TSX, fine-grained signals, and Tailwind utility styling layered
//! directly over Bevy's native `bevy_ui` and `bevy_ui_widgets`.
//!
//! Designed for clarity and LLM code-generation ergonomics: standard `.tsx`
//! components (`<View>`, `<Text>`, `<Embed>`, `<Scroll>`, `<Button>`, `<Input>`,
//! `<TextArea>`, `<Checkbox>`, `<Slider>`, `<SliderThumb>`, `<Show>`, `<For>`, `<List>`) emit
//! compact [`UiJsOp`] batches instead of diffing a Virtual DOM,
//! [`parse_tailwind_classes`] compiles Tailwind utilities into [`UiJsStyle`],
//! and [`JsUiPlugin`] reconciles those ops onto real Bevy UI entities under a
//! [`UiJsRoot`]. Classes that start with `dark:` count while [`ColorScheme`] says so, and a
//! [`Theme`] adds colors of its own, such as for `text-primary`.
//!
//! # Quick Start
//!
//! ```no_run
//! use bevy_app::{App, Startup};
//! use bevy_ecs::system::Commands;
//! use bevy_js::{JsModule, JsPlugin};
//! use bevy_ui::Node;
//! use bevy_ui_js::prelude::*;
//!
//! fn setup(mut commands: Commands) {
//!     commands.spawn((
//!         Node::default(),
//!         UiJsRoot,
//!         JsModule::name("app.tsx").from_source(
//!             r#"
//!             import { mount, signal, View, Text, Button } from "bevy/ui";
//!             function App() {
//!               const count = signal(0);
//!               return (
//!                 <View className="flex flex-col gap-4 p-6 bg-slate-900">
//!                   <Text className="text-xl font-bold text-white">Count: {count}</Text>
//!                   <Button onPress={() => count.update((n) => n + 1)}>
//!                     <Text>+1</Text>
//!                   </Button>
//!                 </View>
//!               );
//!             }
//!             mount(App);
//!             "#,
//!         ),
//!     ));
//! }
//!
//! let mut app = App::new();
//! app.add_plugins((JsPlugin::default(), JsUiPlugin))
//!     .add_systems(Startup, setup);
//! ```

extern crate alloc;

mod extension;
mod input;
mod list;
mod ops;
mod plugin;
mod style;
mod tailwind;
mod theme;

/// Commonly used `bevy_ui_js` types.
pub mod prelude {
    pub use crate::{
        parse_tailwind_classes, ColorScheme, JsUiPlugin, ResolvedTheme, Theme, ThemeColor,
        UiJsAlign, UiJsDisplay, UiJsEdges, UiJsEvent, UiJsExtension, UiJsFlexDirection,
        UiJsJustify, UiJsLength, UiJsNodeId, UiJsOp, UiJsOverflow, UiJsPosition, UiJsRoot,
        UiJsStyle, UiJsSystems, UiJsTag, UiJsTextAlign, UI_JS_TYPES_DTS,
    };
}

pub use extension::{UiJsExtension, UI_JS_TYPES_DTS};
pub use ops::{UiJsEvent, UiJsListPlace, UiJsNodeId, UiJsOp, UiJsTag};
pub use plugin::{send_ui_js_events, JsUiPlugin, UiJsRoot, UiJsSystems};
pub use style::{
    UiJsAlign, UiJsDisplay, UiJsEdges, UiJsFlexDirection, UiJsJustify, UiJsLength, UiJsOverflow,
    UiJsPosition, UiJsStyle, UiJsTextAlign,
};
pub use tailwind::parse_tailwind_classes;
pub use theme::{ColorScheme, ResolvedTheme, Theme, ThemeColor};
