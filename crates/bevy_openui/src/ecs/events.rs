//! Bevy [`EntityEvent`]s emitted by [`crate::OpenUiSurface`] entities for host
//! actions (`@ToAssistant`, `@OpenUrl`, custom `@Actions`) and tool calls
//! (`Query(...)`, `Mutation(...)`).

use alloc::string::String;

use bevy_ecs::{entity::Entity, event::EntityEvent};
use indexmap::IndexMap;

use crate::lang::{OpenUiPendingToolCall, OpenUiTriggeredAction, OpenUiValue};

/// Triggered on an [`crate::OpenUiSurface`] entity whenever an `OpenUI` action
/// (`@ToAssistant`, `@OpenUrl`, or a custom library `@Action`) fires (§6.3).
#[derive(Clone, Debug, PartialEq, EntityEvent)]
pub struct OpenUiActionEvent {
    /// The [`crate::OpenUiSurface`] entity that originated the action.
    pub entity: Entity,
    /// `"continue_conversation"`, `"open_url"`, or custom action name.
    pub action_type: String,
    /// Human-friendly message (`@ToAssistant` message, or empty string).
    pub message: String,
    /// Action parameters (`context`, `url`, or custom named params).
    pub params: IndexMap<String, OpenUiValue>,
    /// Nearest enclosing form name, if triggered inside a `Form`.
    pub form_name: Option<String>,
    /// Snapshot of form or page state at the moment the action ran.
    pub form_state: IndexMap<String, OpenUiValue>,
}

impl OpenUiActionEvent {
    /// Constructs an [`OpenUiActionEvent`] from a runtime [`OpenUiTriggeredAction`].
    #[must_use]
    pub fn from_triggered(entity: Entity, action: OpenUiTriggeredAction) -> Self {
        Self {
            entity,
            action_type: action.action_type,
            message: action.human_friendly_message,
            params: action.params,
            form_name: action.form_name,
            form_state: action.form_state,
        }
    }
}

/// Triggered on an [`crate::OpenUiSurface`] entity whenever a `Query(...)` or
/// `@Run(mutation)` requests data from a host tool (§6.1–§6.2).
///
/// Answer the call synchronously or asynchronously via
/// [`crate::OpenUiSurface::complete_tool_call`].
#[derive(Clone, Debug, PartialEq, EntityEvent)]
pub struct OpenUiToolCall {
    /// The [`crate::OpenUiSurface`] entity requesting the tool call.
    pub entity: Entity,
    /// Unique call identifier to pass back to [`crate::OpenUiSurface::complete_tool_call`].
    pub call_id: u64,
    /// Originating query or mutation statement identifier.
    pub statement_id: String,
    /// Case-sensitive tool name.
    pub tool: String,
    /// Evaluated tool argument object.
    pub args: OpenUiValue,
    /// `true` for a `Mutation`, `false` for a `Query`.
    pub is_mutation: bool,
}

impl OpenUiToolCall {
    /// Constructs an [`OpenUiToolCall`] from a runtime [`OpenUiPendingToolCall`].
    #[must_use]
    pub fn from_pending(entity: Entity, call: OpenUiPendingToolCall) -> Self {
        Self {
            entity,
            call_id: call.call_id,
            statement_id: call.statement_id,
            tool: call.tool,
            args: call.args,
            is_mutation: call.is_mutation,
        }
    }
}
