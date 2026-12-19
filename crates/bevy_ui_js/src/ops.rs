//! Compact batched UI operations (`UiJsOp`) emitted from TSX into Bevy ECS, and
//! interaction events (`UiJsEvent`) dispatched back from Bevy observers to JS.

use alloc::{boxed::Box, string::String};

use serde::{Deserialize, Serialize};

use crate::style::UiJsStyle;

/// Dense node identifier assigned by the JS runtime (`0` = host root entity).
pub type UiJsNodeId = u32;

/// Reserved [`UiJsNodeId`] representing the Bevy root entity mounting a TSX tree.
pub const UI_JS_ROOT_ID: UiJsNodeId = 0;

/// Element kind created by a TSX tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum UiJsTag {
    /// Transparent layout slot (`bevy_ui::GhostNode`) used for `<Show>`, `<For>`,
    /// and dynamic reactive child regions without adding a layout box.
    Fragment,
    /// Flex/grid layout container (`bevy_ui::Node`).
    View,
    /// Text leaf (`bevy_ui::widget::Text`).
    Text,
    /// Headless interactive button (`bevy_ui_widgets::Button`).
    Button,
    /// Headless toggle checkbox (`bevy_ui_widgets::Checkbox`).
    Checkbox,
    /// Headless numeric range slider (`bevy_ui_widgets::Slider`).
    Slider,
    /// Thumb handle inside a [`UiJsTag::Slider`] (`bevy_ui_widgets::SliderThumb`).
    SliderThumb,
    /// Scrollable container (`bevy_ui::Overflow::scroll_y`).
    Scroll,
}

/// One UI tree mutation queued by JS and applied to Bevy ECS entities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UiJsOp {
    /// Spawns a new UI entity for `id` with component set for `tag`.
    CreateNode {
        /// Newly allocated node ID.
        id: UiJsNodeId,
        /// Element tag.
        tag: UiJsTag,
    },
    /// Despawns the UI entity for `id` and removes its mapping.
    RemoveNode {
        /// Node ID to remove.
        id: UiJsNodeId,
    },
    /// Appends `child` as the last child of `parent`.
    AppendChild {
        /// Parent node ID (`UI_JS_ROOT_ID` for the root entity).
        parent: UiJsNodeId,
        /// Child node ID.
        child: UiJsNodeId,
    },
    /// Inserts `child` under `parent` immediately before `before`.
    InsertBefore {
        /// Parent node ID.
        parent: UiJsNodeId,
        /// Child node ID to insert.
        child: UiJsNodeId,
        /// Existing sibling node ID to insert before.
        before: UiJsNodeId,
    },
    /// Updates the text content of a `Text` node.
    SetText {
        /// Target node ID.
        id: UiJsNodeId,
        /// New text string.
        text: String,
    },
    /// Applies Tailwind utility classes (`className`) to `id`.
    SetClass {
        /// Target node ID.
        id: UiJsNodeId,
        /// Whitespace-separated Tailwind utility classes.
        class_name: String,
    },
    /// Applies explicit inline style overrides (`style={{ ... }}`) on top of `className`.
    SetStyle {
        /// Target node ID.
        id: UiJsNodeId,
        /// Inline style fields to merge over `className`.
        style: Box<UiJsStyle>,
    },
    /// Enables or disables interaction on a control node.
    SetDisabled {
        /// Target node ID.
        id: UiJsNodeId,
        /// `true` inserts `InteractionDisabled`.
        disabled: bool,
    },
    /// Sets the checked state of a `Checkbox` node.
    SetChecked {
        /// Target node ID.
        id: UiJsNodeId,
        /// Whether checked.
        checked: bool,
    },
    /// Updates range and value on a `Slider` node.
    SetSlider {
        /// Target node ID.
        id: UiJsNodeId,
        /// Minimum value.
        min: f32,
        /// Maximum value.
        max: f32,
        /// Optional step increment.
        step: Option<f32>,
        /// Current slider value.
        value: f32,
    },
}

/// Interaction event emitted by Bevy `bevy_ui_widgets` observers back to JS.
#[derive(Clone, Debug, PartialEq)]
pub enum UiJsEvent {
    /// A `Button` was clicked or activated via keyboard (`Enter`/`Space`).
    Press {
        /// Target node ID.
        id: UiJsNodeId,
    },
    /// A `Checkbox` toggled to a new boolean value.
    ChangeBool {
        /// Target node ID.
        id: UiJsNodeId,
        /// Proposed new checked value.
        value: bool,
    },
    /// A `Slider` changed to a new numeric value.
    ChangeNumber {
        /// Target node ID.
        id: UiJsNodeId,
        /// Proposed new numeric value.
        value: f32,
    },
}
