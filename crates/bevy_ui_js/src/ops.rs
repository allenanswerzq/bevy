//! Compact batched UI operations (`UiJsOp`) emitted from TSX into Bevy ECS, and
//! interaction events (`UiJsEvent`) dispatched back from Bevy observers to JS.

use alloc::{boxed::Box, string::String};

use bevy_ecs::entity::Entity;
use serde::{Deserialize, Serialize};

use crate::style::UiJsStyle;

/// Dense node identifier assigned by the JS runtime.
pub type UiJsNodeId = u32;

/// Element kind created by a TSX tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub enum UiJsTag {
    /// Transparent layout slot (`bevy_ui::GhostNode`) used for `<Show>`, `<For>`,
    /// and dynamic reactive child regions without adding a layout box.
    Fragment,
    /// Transparent layout slot of a `<List>`. Its children are a spacer, a slot for the views of
    /// the items that can be seen, and another spacer.
    List,
    /// Flex/grid layout container (`bevy_ui::Node`).
    View,
    /// Text (`bevy_ui::widget::Text`).
    Text,
    /// Part of a [`UiJsTag::Text`] or of another part (`bevy_text::TextSpan`). It takes over the
    /// color and the font around it unless it sets its own.
    TextSpan,
    /// Headless interactive button (`bevy_ui_widgets::Button`).
    Button,
    /// Text field with a single line (`bevy_ui_widgets::TextInput`).
    Input,
    /// Text field that is as high as its text (`bevy_ui_widgets::TextInput`).
    TextArea,
    /// Headless toggle checkbox (`bevy_ui_widgets::Checkbox`).
    Checkbox,
    /// Headless numeric range slider (`bevy_ui_widgets::Slider`).
    Slider,
    /// Thumb handle inside a [`UiJsTag::Slider`] (`bevy_ui_widgets::SliderThumb`).
    SliderThumb,
    /// Scrollable container (`bevy_ui::Overflow::scroll_y`).
    Scroll,
}

impl UiJsTag {
    /// Returns whether the node itself shows text. The text in a button is a node of its own.
    pub(crate) const fn has_text(self) -> bool {
        matches!(
            self,
            Self::Text | Self::TextSpan | Self::Input | Self::TextArea
        )
    }
}

/// One UI tree mutation queued by JS and applied to Bevy ECS entities.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum UiJsOp {
    /// Lets `id` stand for an existing entity, so that a view can be put into it.
    Mount {
        /// Newly allocated node ID.
        id: UiJsNodeId,
        /// Entity that gets the view, or `None` for the entity of the script.
        entity: Option<Entity>,
    },
    /// Lets `id` stand for an existing entity, so that it can be put into a view. From then on, it
    /// belongs to the view.
    Embed {
        /// Newly allocated node ID.
        id: UiJsNodeId,
        /// Entity to show.
        entity: Entity,
    },
    /// Spawns a new UI entity for `id` with component set for `tag`.
    CreateNode {
        /// Newly allocated node ID.
        id: UiJsNodeId,
        /// Element tag.
        tag: UiJsTag,
    },
    /// Despawns the UI entity for `id` and removes its mapping. The entity of a
    /// [`UiJsOp::Mount`] stays.
    RemoveNode {
        /// Node ID to remove.
        id: UiJsNodeId,
    },
    /// Appends `child` as the last child of `parent`.
    AppendChild {
        /// Parent node ID.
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
    /// Updates the text content of a `Text` or `TextSpan` node.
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
    /// Replaces the text of an `Input` or `TextArea` node and moves the cursor to its end.
    SetValue {
        /// Target node ID.
        id: UiJsNodeId,
        /// New text.
        value: String,
    },
    /// Sets the hint that an `Input` or `TextArea` node shows while it is empty.
    SetPlaceholder {
        /// Target node ID.
        id: UiJsNodeId,
        /// New hint.
        placeholder: String,
    },
    /// Lets a `TextArea` node scroll instead of getting higher.
    SetMaxLines {
        /// Target node ID.
        id: UiJsNodeId,
        /// How many lines it shows at most, or `None` for all.
        max_lines: Option<u32>,
    },
    /// Gives a new node the focus, so that it gets all keys.
    AutoFocus {
        /// Target node ID.
        id: UiJsNodeId,
    },
    /// Keeps a new `Scroll` node at the end of its content until the user scrolls up.
    StickToEnd {
        /// Target node ID.
        id: UiJsNodeId,
    },
    /// Scrolls the `Scroll` nodes around a node until it can be seen.
    ScrollIntoView {
        /// Target node ID.
        id: UiJsNodeId,
    },
    /// Shows the end of the content of a `Scroll` node.
    ScrollToEnd {
        /// Target node ID.
        id: UiJsNodeId,
    },
    /// Changes how many items a `List` node has. They are added and removed at the end.
    SetItemCount {
        /// Target node ID.
        id: UiJsNodeId,
        /// The new number of items.
        count: usize,
    },
    /// Scrolls the `Scroll` node around a `List` node until an item is at the top.
    ScrollToItem {
        /// Target node ID.
        id: UiJsNodeId,
        /// Index of the item.
        index: usize,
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

/// What is at the top of the `Scroll` around a [`UiJsTag::List`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiJsListPlace {
    /// Index of the first visible item, or how many there are if something after them comes first.
    pub index: usize,
    /// Whether the visible part starts at the top of this item.
    pub is_at_start: bool,
    /// Whether the `Scroll` is at its end.
    pub is_at_end: bool,
}

/// Event sent from Bevy back to JS, mostly by `bevy_ui_widgets` observers.
#[derive(Clone, Debug, PartialEq)]
pub enum UiJsEvent {
    /// The entity of a [`UiJsOp::Mount`] does not exist, so all views in it end.
    Unmount {
        /// Entity that had the views.
        entity: Entity,
    },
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
    /// The text of an `Input` or `TextArea` changed.
    ChangeText {
        /// Target node ID.
        id: UiJsNodeId,
        /// The whole new text.
        value: String,
    },
    /// Enter was pressed in an `Input` or `TextArea`. A [`UiJsEvent::ChangeText`] with its text
    /// comes first.
    Submit {
        /// Target node ID.
        id: UiJsNodeId,
    },
    /// Other items of a `List` should have views than until now.
    ShowItems {
        /// Target node ID.
        id: UiJsNodeId,
        /// Index of the first item that should have a view.
        start: usize,
        /// Index after the last one.
        end: usize,
    },
    /// Another part of a `List` is visible.
    ScrollItems {
        /// Target node ID.
        id: UiJsNodeId,
        /// Where that part starts.
        place: UiJsListPlace,
    },
}
