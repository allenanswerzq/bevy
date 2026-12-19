//! Structured `OpenUI` 1.0 diagnostic error objects (§8.2–§8.3).

use alloc::string::String;

use serde::{Deserialize, Serialize};

/// Subsystem that emitted an [`OpenUiError`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenUiErrorSource {
    /// Parser / schema materialization.
    Parser,
    /// Expression evaluation or component rendering.
    Runtime,
    /// `Query(...)` execution.
    Query,
    /// `Mutation(...)` execution.
    Mutation,
}

/// Normative `OpenUI` 1.0 error codes (§8.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OpenUiErrorCode {
    /// Component not registered in the active library.
    UnknownComponent,
    /// Required positional prop was omitted.
    MissingRequired,
    /// Required positional prop received `null`.
    NullRequired,
    /// Argument type or enum did not match schema.
    TypeMismatch,
    /// More positional arguments than declared props.
    ExcessArgs,
    /// `Query` or `Mutation` used in a value position instead of top-level RHS.
    InlineReserved,
    /// `@Name` not found in built-ins, actions, or custom functions.
    UnknownFunction,
    /// Queries form a circular dependency.
    QueryCycle,
    /// No valid root component entry (non-fatal warning when fallback renders).
    NoRoot,
    /// Non-empty input produced zero valid statements.
    ParseFailed,
    /// Internal parser exception caught safely.
    ParseException,
    /// Expression evaluation failed at runtime.
    RuntimeError,
    /// Component renderer failed.
    RenderError,
    /// Referenced host tool does not exist.
    ToolNotFound,
    /// Host tool execution returned an error.
    ToolError,
}

/// Wire-ready `OpenUI` 1.0 diagnostic error with actionable LLM recovery hint (§8.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenUiError {
    /// Originating subsystem.
    pub source: OpenUiErrorSource,
    /// Standardized `OpenUI` error code.
    pub code: OpenUiErrorCode,
    /// Optional `"warning"` for non-fatal recoverable issues (such as fallback entry).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub severity: Option<String>,
    /// Statement identifier where the issue occurred, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub statement_id: Option<String>,
    /// Component name where the issue occurred, if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// JSON Pointer prop path (e.g. `"/labels"`), if applicable.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Tool name for query/mutation failures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool_name: Option<String>,
    /// Human-readable error message.
    pub message: String,
    /// Concise LLM recovery hint (component signature or available names).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl OpenUiError {
    /// Creates a parser diagnostic error.
    #[must_use]
    pub fn parser(code: OpenUiErrorCode, message: impl Into<String>) -> Self {
        Self {
            source: OpenUiErrorSource::Parser,
            code,
            severity: None,
            statement_id: None,
            component: None,
            path: None,
            tool_name: None,
            message: message.into(),
            hint: None,
        }
    }

    /// Attaches `statement_id`.
    #[must_use]
    pub fn with_statement(mut self, id: impl Into<String>) -> Self {
        self.statement_id = Some(id.into());
        self
    }

    /// Attaches `component`.
    #[must_use]
    pub fn with_component(mut self, component: impl Into<String>) -> Self {
        self.component = Some(component.into());
        self
    }

    /// Attaches JSON Pointer prop `path`.
    #[must_use]
    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }

    /// Attaches recovery `hint`.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// Marks this diagnostic as non-fatal `"warning"`.
    #[must_use]
    pub fn as_warning(mut self) -> Self {
        self.severity = Some(String::from("warning"));
        self
    }
}
