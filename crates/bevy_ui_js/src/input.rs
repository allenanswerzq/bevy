//! Text fields that tell their script what the user does in them.

use alloc::string::String;

use bevy_clipboard::Clipboard;
use bevy_ecs::{
    bundle::Bundle,
    change_detection::DetectChangesMut,
    component::Component,
    entity::Entity,
    event::EntityEvent,
    observer::On,
    query::{Has, With, Without},
    system::{Query, Res, ResMut, SystemParam},
};
use bevy_input::{
    keyboard::{Key, KeyboardInput},
    ButtonInput,
};
use bevy_input_focus::FocusedInput;
use bevy_text::{EditableText, FontCx, LayoutCx, TextEdit, TextEditChange};
use bevy_ui::InteractionDisabled;
use bevy_ui_widgets::{observe, TextInput};

use crate::{
    ops::{UiJsEvent, UiJsNodeId},
    plugin::UiJsEventInbox,
};

/// Keys that turn enter into a line break in a text field with several lines.
const LINE_BREAK_MODIFIERS: [Key; 3] = [Key::Shift, Key::Control, Key::Alt];

/// Connects a text field to its script.
#[derive(Component)]
struct ScriptInput {
    root_entity: Entity,
    id: UiJsNodeId,
    /// The text that the script got last. Bevy also reports a change when only the cursor moved,
    /// and the script must not get the same text twice.
    sent_text: String,
}

impl ScriptInput {
    /// Tells the script about the text in `field` unless it knows it.
    fn send_text(&mut self, field: &EditableText, inbox: &UiJsEventInbox) {
        let text = field.value();
        if self.sent_text == text {
            return;
        }
        self.sent_text = text.into_owned();
        let event = UiJsEvent::ChangeText {
            id: self.id,
            value: self.sent_text.clone(),
        };
        inbox.push(self.root_entity, event);
    }
}

/// Gives a text field room for several lines.
#[derive(Component, Default)]
pub(crate) struct ScriptTextArea {
    /// The field is as high as its text, up to so many lines. After that, it scrolls.
    pub(crate) max_lines: Option<u32>,
}

/// Applies the edits of a text field before Bevy would do it at the end of the frame.
#[derive(SystemParam)]
pub(crate) struct TextEditor<'w> {
    fonts: ResMut<'w, FontCx>,
    layouts: ResMut<'w, LayoutCx>,
    clipboard: ResMut<'w, Clipboard>,
}

impl TextEditor<'_> {
    fn apply_edits(&mut self, field: &mut EditableText) {
        let Self {
            fonts,
            layouts,
            clipboard,
        } = self;
        field.apply_pending_edits(fonts, layouts, clipboard, |_| true);
    }

    fn count_lines(&mut self, field: &mut EditableText) -> usize {
        let layout = field.editor.layout(&mut self.fonts, &mut self.layouts);
        layout.len()
    }

    /// Returns the top of the line that the cursor is in.
    fn cursor_line(&mut self, field: &mut EditableText) -> Option<f64> {
        let editor = &mut field.editor;
        editor.refresh_layout(&mut self.fonts, &mut self.layouts);
        Some(editor.cursor_geometry(0.0)?.y0)
    }
}

/// Returns a text field for the node `id` of the script on `root_entity`.
pub(crate) fn script_input(root_entity: Entity, id: UiJsNodeId) -> impl Bundle {
    (
        TextInput,
        ScriptInput {
            root_entity,
            id,
            sent_text: String::new(),
        },
        observe(send_changed_text),
        observe(handle_enter),
        observe(pass_on_unused_keys),
    )
}

fn send_changed_text(
    change: On<TextEditChange>,
    mut fields: Query<(&EditableText, &mut ScriptInput)>,
    inbox: Res<UiJsEventInbox>,
) {
    if let Ok((field, mut input)) = fields.get_mut(change.event_target()) {
        input.send_text(field, &inbox);
    }
}

/// Submits the text, or starts a new line if the field has several and a modifier is held.
fn handle_enter(
    mut press: On<FocusedInput<KeyboardInput>>,
    mut fields: Query<
        (&mut EditableText, &mut ScriptInput, Has<ScriptTextArea>),
        Without<InteractionDisabled>,
    >,
    held_keys: Res<ButtonInput<Key>>,
    inbox: Res<UiJsEventInbox>,
    mut editor: TextEditor,
) {
    let key = &press.input;
    if key.logical_key != Key::Enter || !key.state.is_pressed() {
        return;
    }
    let Ok((mut field, mut input, is_text_area)) = fields.get_mut(press.focused_entity) else {
        return;
    };
    // An input method uses enter to finish a word.
    if field.is_composing() {
        return;
    }
    if is_text_area && held_keys.any_pressed(LINE_BREAK_MODIFIERS) {
        field.queue_edit(TextEdit::Insert("\n".into()));
    } else if key.repeat {
        return;
    } else {
        // Text that was typed just before enter belongs to it.
        editor.apply_edits(&mut field);
        input.send_text(&field, &inbox);
        inbox.push(input.root_entity, UiJsEvent::Submit { id: input.id });
    }
    press.propagate(false);
}

/// Lets the parents of a text field have a key that does nothing in it: an arrow that leads to no
/// other line, or copy and cut while no text is selected.
fn pass_on_unused_keys(
    mut press: On<FocusedInput<KeyboardInput>>,
    mut fields: Query<&mut EditableText, With<ScriptInput>>,
    mut editor: TextEditor,
) {
    // Bevy's text field got the key first, and queued an edit if it uses it.
    if !press.input.state.is_pressed() || press.get_propagate() {
        return;
    }
    let Ok(mut field) = fields.get_mut(press.focused_entity) else {
        return;
    };
    let edits = &mut field.pending_edits;
    let Some(edit) = edits.pop_if(|edit| {
        matches!(
            edit,
            TextEdit::Up(false) | TextEdit::Down(false) | TextEdit::Copy | TextEdit::Cut
        )
    }) else {
        return;
    };
    // The cursor may still have to move for the keys before this one.
    editor.apply_edits(&mut field);
    let is_unused = if matches!(edit, TextEdit::Copy | TextEdit::Cut) {
        let has_selection = field.editor.selected_text().is_some();
        field.queue_edit(edit);
        !has_selection
    } else {
        let line = editor.cursor_line(&mut field);
        field.queue_edit(edit);
        editor.apply_edits(&mut field);
        editor.cursor_line(&mut field) == line
    };
    press.propagate(is_unused);
}

/// Makes each text field with several lines as high as its text, including what was typed in this
/// frame.
pub(crate) fn fit_text_areas(
    mut fields: Query<(&mut EditableText, &ScriptTextArea)>,
    mut editor: TextEditor,
) {
    for (mut field, area) in &mut fields {
        // Bevy marks the field as changed when it gets a new layout.
        let field = field.bypass_change_detection();
        editor.apply_edits(field);
        let lines = editor.count_lines(field) as f32;
        let max_lines = area.max_lines.map_or(f32::INFINITY, |max| max as f32);
        field.visible_lines = Some(lines.min(max_lines).max(1.0));
    }
}
