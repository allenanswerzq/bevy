//! Pure-Rust, display-agnostic `OpenUI` Lang 1.0 language engine.
//!
//! Has zero dependency on `bevy_ui` or any GPU backend, making it reusable
//! across Bevy windows, WASM, headless agent servers, and terminal UIs.

pub mod ast;
pub mod builtins;
pub mod diagnostics;
pub mod evaluator;
pub mod merge;
pub mod parser;
pub mod preprocess;
pub mod prompt;
pub mod schema;
pub mod value;

pub use ast::{BinaryOp, Expr, Statement, StatementKind, UnaryOp};
pub use builtins::{eval_builtin, is_builtin_action, is_builtin_function, validate_field};
pub use diagnostics::{OpenUiError, OpenUiErrorCode, OpenUiErrorSource};
pub use evaluator::{
    OpenUiEvalResult, OpenUiFormField, OpenUiMutationDef, OpenUiMutationState,
    OpenUiPendingToolCall, OpenUiQueryDef, OpenUiRuntime, OpenUiTriggeredAction,
};
pub use merge::merge_patch;
pub use parser::{parse_program, parse_single_statement, OpenUiStreamParser, ParsedProgram};
pub use preprocess::{
    auto_close, extract_fences, prepare_source, split_statement_sources, strip_comments,
    strip_message_framing,
};
pub use prompt::{generate_system_prompt, OpenUiPromptOptions};
pub use schema::{
    OpenUiActionSpec, OpenUiComponentSpec, OpenUiFunctionImpl, OpenUiFunctionSpec,
    OpenUiLibrarySpec, OpenUiParamSpec, OpenUiPropType, OpenUiToolSpec, RESERVED_NAMES,
};
pub use value::{
    format_js_number, js_parse_number, OpenUiActionPlan, OpenUiActionStep, OpenUiElement,
    OpenUiValue,
};
