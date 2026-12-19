//! Generates compact LLM system prompts directly from an [`OpenUiLibrarySpec`]
//! and optional host [`OpenUiToolSpec`]s.

use alloc::{format, string::String, vec::Vec};
use core::fmt::Write as _;

use crate::lang::schema::{OpenUiLibrarySpec, OpenUiToolSpec};

/// Configuration options for [`generate_system_prompt`].
#[derive(Clone, Debug, Default)]
pub struct OpenUiPromptOptions {
    /// Optional preamble inserted at the top of the prompt.
    pub preamble: Option<String>,
    /// Host tools exposed to `Query(...)` and `Mutation(...)`.
    pub tools: Vec<OpenUiToolSpec>,
    /// Include `$state` binding and `@Set`/`@Reset` instructions.
    pub enable_bindings: bool,
    /// Include built-in `@Count`/`@Filter`/`@Sort`/`@Each` function docs.
    pub enable_builtins: bool,
    /// Include incremental edit-mode instructions (only emit changed statements).
    pub edit_mode: bool,
    /// Extra domain-specific instructions appended at the end.
    pub additional_rules: Vec<String>,
}

/// Generates a compact, token-efficient system prompt teaching an LLM `OpenUI`
/// Lang 1.0 and every registered component, function, action, and tool.
#[must_use]
pub fn generate_system_prompt(
    library: &OpenUiLibrarySpec,
    options: &OpenUiPromptOptions,
) -> String {
    let mut out = String::new();

    if let Some(preamble) = &options.preamble {
        let _ = writeln!(out, "{preamble}\n");
    }

    let _ = writeln!(
        out,
        "Respond using OpenUI Lang (one `name = expression` statement per line, hoisted top-down starting with `root`)."
    );
    let _ = writeln!(
        out,
        "Pass component arguments positionally in schema order; use `null` to skip an optional middle argument.\n"
    );

    // Components
    let _ = writeln!(out, "## Components");
    for spec in library.components.values() {
        let sig = spec.prompt_signature();
        if let Some(desc) = &spec.description {
            let _ = writeln!(out, "- `{sig}` — {desc}");
        } else {
            let _ = writeln!(out, "- `{sig}`");
        }
    }

    // State, bindings & actions
    if options.enable_bindings || !options.tools.is_empty() {
        let _ = writeln!(out, "\n## Reactivity & Actions");
        let _ = writeln!(
            out,
            "- Declare mutable client state with `$name = default` and pass `$name` to bindable props (`$binding<T>`)."
        );
        let _ = writeln!(
            out,
            "- Actions: `@ToAssistant(message, context?)`, `@OpenUrl(url)`, `@Set($var, value)`, `@Reset($var, ...)`, `@Run(queryOrMutation)`."
        );
        let _ = writeln!(
            out,
            "- Wrap multiple actions in `Action([step1, step2, ...])`; a single action needs no wrapper."
        );
    }

    // Built-ins & custom functions
    if options.enable_builtins || !library.functions.is_empty() || !options.tools.is_empty() {
        let _ = writeln!(out, "\n## Functions");
        if options.enable_builtins || !options.tools.is_empty() {
            let _ = writeln!(
                out,
                "- Built-ins: `@Count(arr)`, `@First(arr)`, `@Last(arr)`, `@Sum(arr)`, `@Avg(arr)`, `@Min(arr)`, `@Max(arr)`, `@Filter(arr, field, op, value)`, `@Sort(arr, field, \"asc\"|\"desc\")`, `@Round(n, decimals?)`, `@Abs(n)`, `@Floor(n)`, `@Ceil(n)`, `@Each(arr, \"item\", template)`."
            );
        }
        for func in library.functions.values() {
            let params = func
                .params
                .iter()
                .map(|p| {
                    let opt = if p.required { "" } else { "?" };
                    format!("{}{opt}: {}", p.name, p.ty.signature())
                })
                .collect::<Vec<_>>()
                .join(", ");
            let desc = func
                .description
                .as_deref()
                .map(|d| format!(" — {d}"))
                .unwrap_or_default();
            let _ = writeln!(
                out,
                "- `@{name}({params}) -> {ret}`{desc}",
                name = func.name,
                ret = func.returns.signature()
            );
        }
    }

    if !library.actions.is_empty() {
        let _ = writeln!(out, "\n## Custom Actions");
        for act in library.actions.values() {
            let params = act
                .params
                .iter()
                .map(|p| {
                    let opt = if p.required { "" } else { "?" };
                    format!("{}{opt}: {}", p.name, p.ty.signature())
                })
                .collect::<Vec<_>>()
                .join(", ");
            let desc = act
                .description
                .as_deref()
                .map(|d| format!(" — {d}"))
                .unwrap_or_default();
            let _ = writeln!(out, "- `@{}({params})`{desc}", act.name);
        }
    }

    if !options.tools.is_empty() {
        let _ = writeln!(out, "\n## Tools (`Query` / `Mutation`)");
        let _ = writeln!(
            out,
            "- Read data: `res = Query(\"toolName\", {{ arg: $var }}, fallbackDefault, refreshSeconds?)`."
        );
        let _ = writeln!(
            out,
            "- Write data: `mutRes = Mutation(\"toolName\", {{ arg: $var }})` and trigger via `@Run(mutRes)`."
        );
        for tool in &options.tools {
            let kind = if tool.read_only { "Query" } else { "Mutation" };
            let desc = tool
                .description
                .as_deref()
                .map(|d| format!(" — {d}"))
                .unwrap_or_default();
            let _ = writeln!(out, "- `{}` ({kind}){desc}", tool.name);
        }
    }

    if options.edit_mode {
        let _ = writeln!(
            out,
            "\n## Edit Mode\nEmit only changed or new statements; set `name = null` to delete a statement."
        );
    }

    for rule in &options.additional_rules {
        let _ = writeln!(out, "- {rule}");
    }

    out
}
