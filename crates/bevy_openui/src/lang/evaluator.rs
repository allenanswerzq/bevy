//! `OpenUI` 1.0 schema-aware materializer, reactive evaluator, `$state` store,
//! `Query`/`Mutation` lifecycle manager, and `ActionPlan` runner.

use alloc::{boxed::Box, format, string::String, vec::Vec};

use bevy_platform::collections::{HashMap, HashSet};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::lang::{
    ast::{BinaryOp, Expr, Statement, StatementKind, UnaryOp},
    builtins::{eval_builtin, is_builtin_action, is_builtin_function},
    diagnostics::{OpenUiError, OpenUiErrorCode, OpenUiErrorSource},
    merge::merge_patch,
    parser::{OpenUiStreamParser, ParsedProgram},
    schema::{OpenUiComponentSpec, OpenUiLibrarySpec, OpenUiParamSpec, OpenUiPropType},
    value::{OpenUiActionPlan, OpenUiActionStep, OpenUiElement, OpenUiValue},
};

/// One field stored inside a form scope or page-level scope (§5.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenUiFormField {
    /// Current field value.
    pub value: OpenUiValue,
    /// Component kind that owns this field (e.g. `"input"`, `"select"`, `"checkbox"`).
    pub component_type: String,
}

/// Metadata extracted for a `name = Query(...)` statement (§6.1).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiQueryDef {
    /// Statement identifier.
    pub statement_id: String,
    /// Tool name to invoke.
    pub tool: String,
    /// Evaluated tool arguments.
    pub args: OpenUiValue,
    /// Fallback default shown before data arrives.
    pub defaults: OpenUiValue,
    /// Optional polling refresh interval in seconds.
    pub refresh_secs: Option<f64>,
    /// Upstream query IDs that this query depends on.
    pub query_deps: Vec<String>,
    /// Whether this query is part of a circular query dependency.
    pub in_cycle: bool,
}

/// Metadata extracted for a `name = Mutation(...)` statement (§6.2).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiMutationDef {
    /// Statement identifier.
    pub statement_id: String,
    /// Tool name to invoke on `@Run`.
    pub tool: String,
    /// Argument expression evaluated when `@Run` fires.
    pub args_expr: Expr,
}

/// Runtime status of a `Mutation` statement (§6.2).
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiMutationState {
    /// `"idle"`, `"loading"`, `"success"`, or `"error"`.
    pub status: String,
    /// Latest returned data, if any.
    pub data: OpenUiValue,
    /// Latest error message, if any.
    pub error: OpenUiValue,
}

impl Default for OpenUiMutationState {
    fn default() -> Self {
        Self {
            status: String::from("idle"),
            data: OpenUiValue::Null,
            error: OpenUiValue::Null,
        }
    }
}

impl OpenUiMutationState {
    fn to_value(&self) -> OpenUiValue {
        let mut map = IndexMap::new();
        map.insert(
            String::from("status"),
            OpenUiValue::String(self.status.clone()),
        );
        map.insert(String::from("data"), self.data.clone());
        map.insert(String::from("error"), self.error.clone());
        OpenUiValue::Object(map)
    }
}

/// Outbound host tool call requested by a `Query` or `@Run(mutation)`.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenUiPendingToolCall {
    /// Unique monotonically increasing call ID for correlating responses.
    pub call_id: u64,
    /// Originating query or mutation statement ID.
    pub statement_id: String,
    /// Case-sensitive tool name.
    pub tool: String,
    /// Evaluated argument payload.
    pub args: OpenUiValue,
    /// `true` for a `Mutation`, `false` for a `Query`.
    pub is_mutation: bool,
}

/// Outbound host action event produced by `@ToAssistant`, `@OpenUrl`, or custom `@Actions` (§6.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenUiTriggeredAction {
    /// `"continue_conversation"`, `"open_url"`, or custom action name.
    pub action_type: String,
    /// Human-friendly message (`@ToAssistant` message, or `""` for `open_url` / custom).
    pub human_friendly_message: String,
    /// Action parameters (`context`, `url`, or custom named params).
    pub params: IndexMap<String, OpenUiValue>,
    /// Nearest enclosing form name, if triggered inside a form.
    pub form_name: Option<String>,
    /// Snapshot of form/page state at the moment this step executed (§6.3).
    pub form_state: IndexMap<String, OpenUiValue>,
}

/// Result of materializing and evaluating an `OpenUI` program.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct OpenUiEvalResult {
    /// Root component tree ready for rendering, or `None` when empty/fatal.
    pub root: Option<OpenUiElement>,
    /// Structured diagnostics emitted during parsing and evaluation.
    pub errors: Vec<OpenUiError>,
    /// Referenced statement names not yet defined.
    pub unresolved: Vec<String>,
    /// Unreachable value statement names.
    pub orphans: Vec<String>,
    /// `true` when streaming input required implicit closing.
    pub incomplete: bool,
    /// Statement names present in the parsed program (deduplicated, source order).
    pub statement_ids: Vec<String>,
    /// Discovered `Query` statements.
    pub queries: Vec<OpenUiQueryDef>,
    /// Discovered `Mutation` statements.
    pub mutations: Vec<OpenUiMutationDef>,
}

impl OpenUiEvalResult {
    /// Serializes the evaluation summary in the `OpenUI` 1.0 conformance fixture shape.
    #[must_use]
    pub fn to_conformance_json(&self) -> serde_json::Value {
        let mut map = serde_json::Map::new();
        map.insert(
            String::from("root"),
            self.root.as_ref().map_or(serde_json::Value::Null, |el| {
                OpenUiValue::Element(Box::new(el.clone())).to_json()
            }),
        );
        map.insert(
            String::from("errors"),
            serde_json::to_value(&self.errors).unwrap_or_default(),
        );
        map.insert(
            String::from("unresolved"),
            serde_json::to_value(&self.unresolved).unwrap_or_default(),
        );
        map.insert(
            String::from("orphans"),
            serde_json::to_value(&self.orphans).unwrap_or_default(),
        );
        map.insert(
            String::from("incomplete"),
            serde_json::Value::Bool(self.incomplete),
        );
        serde_json::Value::Object(map)
    }
}

#[derive(Clone, Debug)]
struct InFlightCall {
    statement_id: String,
    is_mutation: bool,
    args: OpenUiValue,
    remaining_steps: Vec<OpenUiActionStep>,
    form_name: Option<String>,
}

/// Stateful `OpenUI` 1.0 runtime managing streaming parsing, `$state`, form
/// scopes, `Query`/`Mutation` lifecycles, and `ActionPlan` execution.
#[derive(Clone, Debug)]
pub struct OpenUiRuntime {
    library: OpenUiLibrarySpec,
    stream: OpenUiStreamParser,
    is_streaming: bool,
    program: ParsedProgram,
    state: IndexMap<String, OpenUiValue>,
    state_defaults: IndexMap<String, OpenUiValue>,
    user_modified: HashSet<String>,
    form_fields: IndexMap<String, IndexMap<String, OpenUiFormField>>,
    page_fields: IndexMap<String, OpenUiFormField>,
    query_results: IndexMap<String, OpenUiValue>,
    query_fetched_args: IndexMap<String, OpenUiValue>,
    mutation_states: IndexMap<String, OpenUiMutationState>,
    next_call_id: u64,
    in_flight: HashMap<u64, InFlightCall>,
    pending_tool_calls: Vec<OpenUiPendingToolCall>,
    pending_actions: Vec<OpenUiTriggeredAction>,
    last_eval: OpenUiEvalResult,
}

impl OpenUiRuntime {
    /// Creates a new [`OpenUiRuntime`] bound to `library`.
    #[must_use]
    pub fn new(library: OpenUiLibrarySpec) -> Self {
        Self {
            library,
            stream: OpenUiStreamParser::new(),
            is_streaming: false,
            program: ParsedProgram::default(),
            state: IndexMap::new(),
            state_defaults: IndexMap::new(),
            user_modified: HashSet::default(),
            form_fields: IndexMap::new(),
            page_fields: IndexMap::new(),
            query_results: IndexMap::new(),
            query_fetched_args: IndexMap::new(),
            mutation_states: IndexMap::new(),
            next_call_id: 1,
            in_flight: HashMap::default(),
            pending_tool_calls: Vec::new(),
            pending_actions: Vec::new(),
            last_eval: OpenUiEvalResult::default(),
        }
    }

    /// Borrows the active [`OpenUiLibrarySpec`].
    #[must_use]
    pub fn library(&self) -> &OpenUiLibrarySpec {
        &self.library
    }

    /// Borrows the latest [`OpenUiEvalResult`].
    #[must_use]
    pub fn result(&self) -> &OpenUiEvalResult {
        &self.last_eval
    }

    /// Borrows the current `$state` map.
    #[must_use]
    pub fn state(&self) -> &IndexMap<String, OpenUiValue> {
        &self.state
    }

    /// Reads a `$state` variable (accepts with or without leading `$`).
    #[must_use]
    pub fn get_state(&self, name: &str) -> OpenUiValue {
        let key = normalize_state_key(name);
        self.state.get(&key).cloned().unwrap_or(OpenUiValue::Null)
    }

    /// Returns the buffered `OpenUI` source text.
    #[must_use]
    pub fn source(&self) -> &str {
        self.stream.buffer()
    }

    /// Restores persisted `$state` values over defaults (§5.1).
    pub fn restore_state(&mut self, persisted: IndexMap<String, OpenUiValue>) {
        for (k, v) in persisted {
            let key = normalize_state_key(&k);
            self.user_modified.insert(key.clone());
            self.state.insert(key, v);
        }
    }

    /// Appends a streamed LLM chunk and re-evaluates (§4).
    pub fn push_chunk(&mut self, chunk: &str) -> &OpenUiEvalResult {
        self.is_streaming = true;
        self.program = self.stream.push(chunk);
        self.re_evaluate();
        &self.last_eval
    }

    /// Replaces the entire source buffer and evaluates in streaming or finalized mode.
    pub fn set_source(&mut self, source: &str, is_streaming: bool) -> &OpenUiEvalResult {
        self.is_streaming = is_streaming;
        self.program = self.stream.set_source(source, is_streaming);
        self.re_evaluate();
        if !is_streaming {
            self.schedule_ready_queries();
        }
        &self.last_eval
    }

    /// Signals end-of-stream (§4.7), finalizing pending statements and launching ready `Query` calls.
    pub fn finish_stream(&mut self) -> &OpenUiEvalResult {
        self.is_streaming = false;
        self.program = self.stream.finish();
        self.re_evaluate();
        self.schedule_ready_queries();
        &self.last_eval
    }

    /// Merges an incremental edit patch into the current program (§7) and re-evaluates.
    pub fn apply_patch(&mut self, patch: &str) -> &OpenUiEvalResult {
        let merged = merge_patch(self.stream.buffer(), patch);
        self.set_source(&merged, false)
    }

    /// Updates a `$state` variable from user interaction or host code, re-evaluates,
    /// and triggers any `Query` whose evaluated arguments changed.
    pub fn set_state(&mut self, name: &str, value: OpenUiValue) -> &OpenUiEvalResult {
        let key = normalize_state_key(name);
        if self.state.get(&key) == Some(&value) {
            return &self.last_eval;
        }
        self.user_modified.insert(key.clone());
        self.state.insert(key, value);
        self.re_evaluate();
        if !self.is_streaming {
            self.schedule_ready_queries();
        }
        &self.last_eval
    }

    /// Writes a field value into a named form scope (or page-level scope when `form_name` is `None`).
    pub fn set_form_field(
        &mut self,
        form_name: Option<&str>,
        field_name: impl Into<String>,
        component_type: impl Into<String>,
        value: OpenUiValue,
    ) {
        let entry = OpenUiFormField {
            value,
            component_type: component_type.into(),
        };
        if let Some(form) = form_name {
            self.form_fields
                .entry(String::from(form))
                .or_default()
                .insert(field_name.into(), entry);
        } else {
            self.page_fields.insert(field_name.into(), entry);
        }
    }

    /// Executes an [`OpenUiActionPlan`] sequentially (§6.3).
    ///
    /// Synchronous steps (`@Set`, `@Reset`, `@ToAssistant`, `@OpenUrl`, custom
    /// actions, `@Run(query)`) execute immediately. `@Run(mutation)` pauses the
    /// remaining steps until [`Self::complete_tool_call`] finishes; if the
    /// mutation fails, remaining steps are dropped.
    pub fn trigger_action(&mut self, plan: &OpenUiActionPlan, form_name: Option<String>) {
        self.run_action_steps(&plan.steps, form_name);
    }

    /// Delivers the host's result for a previously emitted [`OpenUiPendingToolCall`].
    pub fn complete_tool_call(&mut self, call_id: u64, result: Result<OpenUiValue, String>) {
        let Some(flight) = self.in_flight.remove(&call_id) else {
            return;
        };

        if flight.is_mutation {
            match result {
                Ok(data) => {
                    self.mutation_states.insert(
                        flight.statement_id,
                        OpenUiMutationState {
                            status: String::from("success"),
                            data,
                            error: OpenUiValue::Null,
                        },
                    );
                    self.re_evaluate();
                    if !flight.remaining_steps.is_empty() {
                        self.run_action_steps(&flight.remaining_steps, flight.form_name);
                    }
                }
                Err(err_msg) => {
                    self.mutation_states.insert(
                        flight.statement_id,
                        OpenUiMutationState {
                            status: String::from("error"),
                            data: OpenUiValue::Null,
                            error: OpenUiValue::String(err_msg),
                        },
                    );
                    self.re_evaluate();
                    // Failed mutation stops remaining steps (§6.3).
                }
            }
        } else {
            // Discard stale query response if args changed while in flight (§6.1).
            let still_current = self
                .query_fetched_args
                .get(&flight.statement_id)
                .is_none_or(|latest| latest == &flight.args);
            if !still_current {
                return;
            }
            if let Ok(data) = result {
                self.query_results.insert(flight.statement_id, data);
                self.re_evaluate();
                self.schedule_ready_queries();
            }
        }
    }

    /// Drains outbound tool calls (`Query` / `Mutation`) queued since the last drain.
    pub fn drain_tool_calls(&mut self) -> Vec<OpenUiPendingToolCall> {
        core::mem::take(&mut self.pending_tool_calls)
    }

    /// Drains outbound host action events (`@ToAssistant`, `@OpenUrl`, custom `@Actions`).
    pub fn drain_actions(&mut self) -> Vec<OpenUiTriggeredAction> {
        core::mem::take(&mut self.pending_actions)
    }

    /// Re-evaluates the current parsed program against the latest `$state`,
    /// query results, and mutation states.
    pub fn re_evaluate(&mut self) {
        let mut sym_map: IndexMap<String, Statement> = IndexMap::new();
        for stmt in &self.program.statements {
            sym_map.insert(stmt.id.clone(), stmt.clone());
        }

        // 1. Evaluate `$state` declaration defaults in source order (§5.1).
        let mut declared_defaults: IndexMap<String, OpenUiValue> = IndexMap::new();
        for stmt in sym_map.values() {
            if stmt.kind == StatementKind::StateDecl {
                let mut ctx = EvalCtx::new_for_defaults(
                    &self.library,
                    &sym_map,
                    &declared_defaults,
                    self.is_streaming,
                );
                let val = ctx.eval_expr(&stmt.expr, false).into_value();
                declared_defaults.insert(stmt.id.clone(), val.clone());
                self.state_defaults.insert(stmt.id.clone(), val.clone());
                if !self.user_modified.contains(&stmt.id) {
                    self.state.insert(stmt.id.clone(), val);
                }
            }
        }

        // Auto-declare any referenced `$var` with `null` (§5.1).
        let mut all_state_refs = Vec::new();
        for stmt in sym_map.values() {
            stmt.expr.collect_state_refs(&mut all_state_refs);
        }
        for sref in all_state_refs {
            self.state.entry(sref).or_insert(OpenUiValue::Null);
        }

        // 2. Discover Query & Mutation statements and detect query cycles (§6.1).
        let query_ids: HashSet<String> = sym_map
            .values()
            .filter(|s| s.kind == StatementKind::Query)
            .map(|s| s.id.clone())
            .collect();

        let mut query_dep_map: IndexMap<String, Vec<String>> = IndexMap::new();
        for stmt in sym_map.values() {
            if stmt.kind == StatementKind::Query {
                let deps = collect_transitive_query_deps(&stmt.expr, &sym_map, &query_ids);
                query_dep_map.insert(stmt.id.clone(), deps);
            }
        }
        let cyclic_queries = find_cyclic_queries(&query_dep_map);

        let mut eval_ctx = EvalCtx::new(
            &self.library,
            &sym_map,
            &self.state,
            &self.query_results,
            &self.mutation_states,
            self.is_streaming,
        );

        for qid in &cyclic_queries {
            eval_ctx.errors.push(
                OpenUiError::parser(
                    OpenUiErrorCode::QueryCycle,
                    format!("Circular query dependency involving `{qid}`"),
                )
                .with_statement(qid.clone()),
            );
        }

        let mut queries = Vec::new();
        let mut mutations = Vec::new();
        let mut query_defaults_map: IndexMap<String, OpenUiValue> = IndexMap::new();
        for stmt in sym_map.values() {
            if stmt.kind == StatementKind::Query
                && let Expr::CompCall { args, .. } = &stmt.expr
            {
                let tool = args
                    .first()
                    .map(|e| {
                        eval_ctx
                            .eval_expr(e, false)
                            .into_value()
                            .to_display_string()
                    })
                    .unwrap_or_default();
                let qargs = args
                    .get(1)
                    .map_or(OpenUiValue::Object(IndexMap::new()), |e| {
                        eval_ctx.eval_expr(e, false).into_value()
                    });
                let defaults = args.get(2).map_or(OpenUiValue::Null, |e| {
                    eval_ctx.eval_expr(e, false).into_value()
                });
                let refresh_secs = args
                    .get(3)
                    .map(|e| eval_ctx.eval_expr(e, false).into_value().to_number())
                    .filter(|n| *n > 0.0);
                query_defaults_map.insert(stmt.id.clone(), defaults.clone());
                queries.push(OpenUiQueryDef {
                    statement_id: stmt.id.clone(),
                    tool,
                    args: qargs,
                    defaults,
                    refresh_secs,
                    query_deps: query_dep_map.get(&stmt.id).cloned().unwrap_or_default(),
                    in_cycle: cyclic_queries.contains(&stmt.id),
                });
            } else if stmt.kind == StatementKind::Mutation
                && let Expr::CompCall { args, .. } = &stmt.expr
            {
                let tool = args
                    .first()
                    .map(|e| {
                        eval_ctx
                            .eval_expr(e, false)
                            .into_value()
                            .to_display_string()
                    })
                    .unwrap_or_default();
                let args_expr = args
                    .get(1)
                    .cloned()
                    .unwrap_or_else(|| Expr::Object(IndexMap::new()));
                mutations.push(OpenUiMutationDef {
                    statement_id: stmt.id.clone(),
                    tool,
                    args_expr,
                });
            }
        }
        eval_ctx.query_defaults = query_defaults_map;

        // 3. Determine entry statement (§2.2).
        let mut root_el = None;
        let mut entry_id: Option<String> = None;

        if self.program.has_input && sym_map.is_empty() {
            if !self.is_streaming {
                eval_ctx.errors.push(OpenUiError::parser(
                    OpenUiErrorCode::ParseFailed,
                    "Response produced no valid OpenUI statements",
                ));
            }
        } else if let Some(root_stmt) = sym_map.get("root") {
            entry_id = Some(String::from("root"));
            eval_ctx.reached.insert(String::from("root"));
            let val = eval_ctx.eval_statement(root_stmt);
            match val {
                EvalOutcome::Value(OpenUiValue::Element(mut el)) => {
                    el.statement_id = Some(String::from("root"));
                    root_el = Some(*el);
                }
                _ => {
                    if !self.is_streaming {
                        eval_ctx.errors.push(
                            OpenUiError::parser(
                                OpenUiErrorCode::NoRoot,
                                "`root` statement did not evaluate to a component",
                            )
                            .with_statement("root"),
                        );
                    }
                }
            }
        } else if let Some(root_comp) = &self.library.root {
            // Fallback: first Value statement calling the library's root component (§2.2).
            let fallback = sym_map.values().find(|s| {
                s.kind == StatementKind::Value
                    && matches!(&s.expr, Expr::CompCall { name, .. } if name == root_comp)
            });
            if let Some(stmt) = fallback {
                entry_id = Some(stmt.id.clone());
                eval_ctx.reached.insert(stmt.id.clone());
                if !self.is_streaming {
                    eval_ctx.errors.push(
                        OpenUiError::parser(
                            OpenUiErrorCode::NoRoot,
                            format!(
                                "Missing `root` statement; falling back to `{}` ({root_comp})",
                                stmt.id
                            ),
                        )
                        .with_statement(stmt.id.clone())
                        .as_warning(),
                    );
                }
                if let EvalOutcome::Value(OpenUiValue::Element(mut el)) =
                    eval_ctx.eval_statement(stmt)
                {
                    el.statement_id = Some(stmt.id.clone());
                    root_el = Some(*el);
                }
            } else if !self.is_streaming && self.program.has_input {
                eval_ctx.errors.push(OpenUiError::parser(
                    OpenUiErrorCode::NoRoot,
                    format!("No `root` statement or `{root_comp}` entry component found"),
                ));
            }
        } else if !self.is_streaming && self.program.has_input {
            eval_ctx.errors.push(OpenUiError::parser(
                OpenUiErrorCode::NoRoot,
                "No `root` statement found",
            ));
        }

        // Walk static AST reachability from the entry statement and Query/Mutation args (§2.3).
        let mut static_reached: HashSet<String> = HashSet::default();
        if let Some(ref entry) = entry_id {
            mark_reachable_recursive(entry, &sym_map, &mut static_reached);
        }
        for stmt in sym_map.values() {
            if matches!(stmt.kind, StatementKind::Query | StatementKind::Mutation) {
                let mut refs = Vec::new();
                stmt.expr.collect_refs(&mut refs);
                for r in refs {
                    mark_reachable_recursive(&r, &sym_map, &mut static_reached);
                }
            }
        }
        eval_ctx.reached.extend(static_reached);

        let orphans: Vec<String> = if entry_id.is_some() {
            sym_map
                .values()
                .filter(|s| s.kind == StatementKind::Value && !eval_ctx.reached.contains(&s.id))
                .map(|s| s.id.clone())
                .collect()
        } else {
            Vec::new()
        };

        let statement_ids: Vec<String> = sym_map.keys().cloned().collect();

        self.last_eval = OpenUiEvalResult {
            root: root_el,
            errors: eval_ctx.errors,
            unresolved: eval_ctx.unresolved,
            orphans,
            incomplete: self.program.incomplete,
            statement_ids,
            queries,
            mutations,
        };
    }

    fn schedule_ready_queries(&mut self) {
        let queries = self.last_eval.queries.clone();
        for q in queries {
            if q.in_cycle {
                continue;
            }
            // Wait until every upstream query has a result (§6.1).
            let upstream_ready = q
                .query_deps
                .iter()
                .all(|dep| self.query_results.contains_key(dep));
            if !upstream_ready {
                continue;
            }
            let already_fetched = self
                .query_fetched_args
                .get(&q.statement_id)
                .is_some_and(|prev| prev == &q.args);
            if already_fetched {
                continue;
            }
            self.dispatch_query(&q);
        }
    }

    fn dispatch_query(&mut self, q: &OpenUiQueryDef) {
        let call_id = self.next_call_id;
        self.next_call_id += 1;
        self.query_fetched_args
            .insert(q.statement_id.clone(), q.args.clone());
        self.in_flight.insert(
            call_id,
            InFlightCall {
                statement_id: q.statement_id.clone(),
                is_mutation: false,
                args: q.args.clone(),
                remaining_steps: Vec::new(),
                form_name: None,
            },
        );
        self.pending_tool_calls.push(OpenUiPendingToolCall {
            call_id,
            statement_id: q.statement_id.clone(),
            tool: q.tool.clone(),
            args: q.args.clone(),
            is_mutation: false,
        });
    }

    fn run_action_steps(&mut self, steps: &[OpenUiActionStep], form_name: Option<String>) {
        for (idx, step) in steps.iter().enumerate() {
            match step {
                OpenUiActionStep::Set { target, value } => {
                    let key = normalize_state_key(target);
                    self.user_modified.insert(key.clone());
                    self.state.insert(key, value.clone());
                    self.re_evaluate();
                    if !self.is_streaming {
                        self.schedule_ready_queries();
                    }
                }
                OpenUiActionStep::Reset { targets } => {
                    for target in targets {
                        let key = normalize_state_key(target);
                        let default = self
                            .state_defaults
                            .get(&key)
                            .cloned()
                            .unwrap_or(OpenUiValue::Null);
                        self.user_modified.insert(key.clone());
                        self.state.insert(key, default);
                    }
                    self.re_evaluate();
                    if !self.is_streaming {
                        self.schedule_ready_queries();
                    }
                }
                OpenUiActionStep::Run { target } => {
                    if let Some(q) = self
                        .last_eval
                        .queries
                        .iter()
                        .find(|q| &q.statement_id == target)
                        .cloned()
                    {
                        if !q.in_cycle {
                            self.dispatch_query(&q);
                        }
                    } else if let Some(m) = self
                        .last_eval
                        .mutations
                        .iter()
                        .find(|m| &m.statement_id == target)
                        .cloned()
                    {
                        let is_loading = self
                            .mutation_states
                            .get(&m.statement_id)
                            .is_some_and(|st| st.status == "loading");
                        if is_loading {
                            // Second concurrent run rejected while loading (§6.2).
                            return;
                        }
                        let args = self.eval_detached_expr(&m.args_expr);
                        let call_id = self.next_call_id;
                        self.next_call_id += 1;
                        self.mutation_states.insert(
                            m.statement_id.clone(),
                            OpenUiMutationState {
                                status: String::from("loading"),
                                data: OpenUiValue::Null,
                                error: OpenUiValue::Null,
                            },
                        );
                        let remaining_steps = steps[idx + 1..].to_vec();
                        self.in_flight.insert(
                            call_id,
                            InFlightCall {
                                statement_id: m.statement_id.clone(),
                                is_mutation: true,
                                args: args.clone(),
                                remaining_steps,
                                form_name,
                            },
                        );
                        self.pending_tool_calls.push(OpenUiPendingToolCall {
                            call_id,
                            statement_id: m.statement_id,
                            tool: m.tool,
                            args,
                            is_mutation: true,
                        });
                        self.re_evaluate();
                        return;
                    }
                }
                OpenUiActionStep::ToAssistant { message, context } => {
                    let mut params = IndexMap::new();
                    if let Some(ctx_val) = context {
                        params.insert(String::from("context"), ctx_val.clone());
                    }
                    self.pending_actions.push(OpenUiTriggeredAction {
                        action_type: String::from("continue_conversation"),
                        human_friendly_message: message.clone(),
                        params,
                        form_name: form_name.clone(),
                        form_state: self.snapshot_form_state(form_name.as_deref()),
                    });
                }
                OpenUiActionStep::OpenUrl { url } => {
                    let mut params = IndexMap::new();
                    params.insert(String::from("url"), OpenUiValue::String(url.clone()));
                    self.pending_actions.push(OpenUiTriggeredAction {
                        action_type: String::from("open_url"),
                        human_friendly_message: String::new(),
                        params,
                        form_name: form_name.clone(),
                        form_state: self.snapshot_form_state(form_name.as_deref()),
                    });
                }
                OpenUiActionStep::Custom { name, params } => {
                    self.pending_actions.push(OpenUiTriggeredAction {
                        action_type: name.clone(),
                        human_friendly_message: String::new(),
                        params: params.clone(),
                        form_name: form_name.clone(),
                        form_state: self.snapshot_form_state(form_name.as_deref()),
                    });
                }
            }
        }
    }

    fn eval_detached_expr(&self, expr: &Expr) -> OpenUiValue {
        let mut sym_map: IndexMap<String, Statement> = IndexMap::new();
        for stmt in &self.program.statements {
            sym_map.insert(stmt.id.clone(), stmt.clone());
        }
        let mut ctx = EvalCtx::new(
            &self.library,
            &sym_map,
            &self.state,
            &self.query_results,
            &self.mutation_states,
            false,
        );
        ctx.eval_expr(expr, false).into_value()
    }

    fn snapshot_form_state(&self, form_name: Option<&str>) -> IndexMap<String, OpenUiValue> {
        let mut out = IndexMap::new();
        if let Some(form) = form_name {
            if let Some(fields) = self.form_fields.get(form) {
                let mut form_obj = IndexMap::new();
                for (field, data) in fields {
                    let mut item = IndexMap::new();
                    item.insert(String::from("value"), data.value.clone());
                    item.insert(
                        String::from("componentType"),
                        OpenUiValue::String(data.component_type.clone()),
                    );
                    form_obj.insert(field.clone(), OpenUiValue::Object(item));
                }
                out.insert(String::from(form), OpenUiValue::Object(form_obj));
            }
        } else {
            for (k, v) in &self.state {
                out.insert(k.clone(), v.clone());
            }
            for (field, data) in &self.page_fields {
                let mut item = IndexMap::new();
                item.insert(String::from("value"), data.value.clone());
                item.insert(
                    String::from("componentType"),
                    OpenUiValue::String(data.component_type.clone()),
                );
                out.insert(field.clone(), OpenUiValue::Object(item));
            }
        }
        out
    }
}

fn normalize_state_key(name: &str) -> String {
    if name.starts_with('$') {
        String::from(name)
    } else {
        format!("${name}")
    }
}

fn collect_transitive_query_deps(
    expr: &Expr,
    sym_map: &IndexMap<String, Statement>,
    query_ids: &HashSet<String>,
) -> Vec<String> {
    let mut deps = Vec::new();
    let mut visited: HashSet<String> = HashSet::default();
    let mut stack = Vec::new();
    expr.collect_refs(&mut stack);

    while let Some(r) = stack.pop() {
        if !visited.insert(r.clone()) {
            continue;
        }
        if query_ids.contains(&r) {
            deps.push(r);
        } else if let Some(stmt) = sym_map.get(&r) {
            stmt.expr.collect_refs(&mut stack);
        }
    }
    deps
}

fn find_cyclic_queries(dep_map: &IndexMap<String, Vec<String>>) -> HashSet<String> {
    let mut cyclic = HashSet::default();
    for start in dep_map.keys() {
        let mut visited: HashSet<&str> = HashSet::default();
        let mut stack: Vec<&str> = dep_map
            .get(start)
            .map(|v| v.iter().map(String::as_str).collect())
            .unwrap_or_default();
        while let Some(node) = stack.pop() {
            if node == start.as_str() {
                cyclic.insert(start.clone());
                break;
            }
            if !visited.insert(node) {
                continue;
            }
            if let Some(next) = dep_map.get(node) {
                stack.extend(next.iter().map(String::as_str));
            }
        }
    }
    cyclic
}

fn mark_reachable_recursive(
    name: &str,
    sym_map: &IndexMap<String, Statement>,
    reached: &mut HashSet<String>,
) {
    if !reached.insert(String::from(name)) {
        return;
    }
    if let Some(stmt) = sym_map.get(name) {
        let mut refs = Vec::new();
        stmt.expr.collect_refs(&mut refs);
        for r in refs {
            mark_reachable_recursive(&r, sym_map, reached);
        }
    }
}

enum EvalOutcome {
    Value(OpenUiValue),
    /// Omitted from arrays (unresolved reference or dropped invalid component).
    Omitted,
}

impl EvalOutcome {
    fn into_value(self) -> OpenUiValue {
        match self {
            Self::Value(v) => v,
            Self::Omitted => OpenUiValue::Null,
        }
    }
}

struct EvalCtx<'a> {
    library: &'a OpenUiLibrarySpec,
    sym_map: &'a IndexMap<String, Statement>,
    state: &'a IndexMap<String, OpenUiValue>,
    query_results: &'a IndexMap<String, OpenUiValue>,
    query_defaults: IndexMap<String, OpenUiValue>,
    mutation_states: &'a IndexMap<String, OpenUiMutationState>,
    is_streaming: bool,
    defaults_only: bool,
    current_statement: Option<String>,
    visiting: HashSet<String>,
    reached: HashSet<String>,
    unresolved: Vec<String>,
    errors: Vec<OpenUiError>,
    locals: Vec<(String, OpenUiValue)>,
    touched_dynamic: bool,
}

impl<'a> EvalCtx<'a> {
    fn new(
        library: &'a OpenUiLibrarySpec,
        sym_map: &'a IndexMap<String, Statement>,
        state: &'a IndexMap<String, OpenUiValue>,
        query_results: &'a IndexMap<String, OpenUiValue>,
        mutation_states: &'a IndexMap<String, OpenUiMutationState>,
        is_streaming: bool,
    ) -> Self {
        Self {
            library,
            sym_map,
            state,
            query_results,
            query_defaults: IndexMap::new(),
            mutation_states,
            is_streaming,
            defaults_only: false,
            current_statement: None,
            visiting: HashSet::default(),
            reached: HashSet::default(),
            unresolved: Vec::new(),
            errors: Vec::new(),
            locals: Vec::new(),
            touched_dynamic: false,
        }
    }

    fn new_for_defaults(
        library: &'a OpenUiLibrarySpec,
        sym_map: &'a IndexMap<String, Statement>,
        declared_defaults: &'a IndexMap<String, OpenUiValue>,
        is_streaming: bool,
    ) -> Self {
        static EMPTY_QUERIES: std::sync::LazyLock<IndexMap<String, OpenUiValue>> =
            std::sync::LazyLock::new(IndexMap::new);
        static EMPTY_MUTS: std::sync::LazyLock<IndexMap<String, OpenUiMutationState>> =
            std::sync::LazyLock::new(IndexMap::new);
        Self {
            library,
            sym_map,
            state: declared_defaults,
            query_results: &EMPTY_QUERIES,
            query_defaults: IndexMap::new(),
            mutation_states: &EMPTY_MUTS,
            is_streaming,
            defaults_only: true,
            current_statement: None,
            visiting: HashSet::default(),
            reached: HashSet::default(),
            unresolved: Vec::new(),
            errors: Vec::new(),
            locals: Vec::new(),
            touched_dynamic: false,
        }
    }

    fn record_unresolved(&mut self, name: &str) {
        if !self.unresolved.iter().any(|u| u == name) {
            self.unresolved.push(String::from(name));
        }
    }

    fn lookup_local(&self, name: &str) -> Option<OpenUiValue> {
        self.locals
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.clone())
    }

    fn eval_statement(&mut self, stmt: &Statement) -> EvalOutcome {
        let prev = self.current_statement.replace(stmt.id.clone());
        self.visiting.insert(stmt.id.clone());
        let outcome = self.eval_expr(&stmt.expr, true);
        self.visiting.remove(&stmt.id);
        self.current_statement = prev;
        match outcome {
            EvalOutcome::Value(OpenUiValue::Element(mut el)) => {
                el.statement_id = Some(stmt.id.clone());
                EvalOutcome::Value(OpenUiValue::Element(el))
            }
            other => other,
        }
    }

    fn eval_expr(&mut self, expr: &Expr, in_value_pos: bool) -> EvalOutcome {
        match expr {
            Expr::Null => EvalOutcome::Value(OpenUiValue::Null),
            Expr::Bool(b) => EvalOutcome::Value(OpenUiValue::Bool(*b)),
            Expr::Number(n) => EvalOutcome::Value(OpenUiValue::Number(*n)),
            Expr::String(s) => EvalOutcome::Value(OpenUiValue::String(s.clone())),
            Expr::StateRef(name) => {
                self.touched_dynamic = true;
                let val = self.state.get(name).cloned().unwrap_or(OpenUiValue::Null);
                EvalOutcome::Value(val)
            }
            Expr::StateAssign { value, .. } => self.eval_expr(value, false),
            Expr::Ref(name) => {
                if let Some(local) = self.lookup_local(name) {
                    return EvalOutcome::Value(local);
                }
                if self.visiting.contains(name) {
                    self.record_unresolved(name);
                    return EvalOutcome::Omitted;
                }
                let Some(target) = self.sym_map.get(name) else {
                    self.record_unresolved(name);
                    return EvalOutcome::Omitted;
                };
                self.reached.insert(name.clone());
                match target.kind {
                    StatementKind::Query => {
                        self.touched_dynamic = true;
                        if self.defaults_only {
                            return EvalOutcome::Value(OpenUiValue::Null);
                        }
                        let val = self
                            .query_results
                            .get(name)
                            .or_else(|| self.query_defaults.get(name))
                            .cloned()
                            .unwrap_or(OpenUiValue::Null);
                        EvalOutcome::Value(val)
                    }
                    StatementKind::Mutation => {
                        self.touched_dynamic = true;
                        if self.defaults_only {
                            return EvalOutcome::Value(OpenUiValue::Null);
                        }
                        let val = self
                            .mutation_states
                            .get(name)
                            .cloned()
                            .unwrap_or_default()
                            .to_value();
                        EvalOutcome::Value(val)
                    }
                    StatementKind::StateDecl | StatementKind::Value => self.eval_statement(target),
                }
            }
            Expr::Array(items) => {
                let mut out = Vec::with_capacity(items.len());
                for item in items {
                    if let EvalOutcome::Value(v) = self.eval_expr(item, true) {
                        out.push(v);
                    }
                }
                EvalOutcome::Value(OpenUiValue::Array(out))
            }
            Expr::Object(map) => {
                let mut out = IndexMap::with_capacity(map.len());
                for (k, v) in map {
                    let val = self.eval_expr(v, false).into_value();
                    out.insert(k.clone(), val);
                }
                EvalOutcome::Value(OpenUiValue::Object(out))
            }
            Expr::Member { object, field } => {
                let recv = self.eval_expr(object, false).into_value();
                let val = match recv {
                    OpenUiValue::Object(map) => {
                        map.get(field).cloned().unwrap_or(OpenUiValue::Null)
                    }
                    OpenUiValue::Array(items) => {
                        if field == "length" {
                            OpenUiValue::Number(items.len() as f64)
                        } else {
                            let numeric_idx = field.parse::<usize>().ok();
                            let plucked = items
                                .into_iter()
                                .map(|el| match el {
                                    OpenUiValue::Object(m) => {
                                        m.get(field).cloned().unwrap_or(OpenUiValue::Null)
                                    }
                                    OpenUiValue::Array(inner) => numeric_idx
                                        .and_then(|idx| inner.get(idx).cloned())
                                        .unwrap_or(OpenUiValue::Null),
                                    _ => OpenUiValue::Null,
                                })
                                .collect();
                            OpenUiValue::Array(plucked)
                        }
                    }
                    _ => OpenUiValue::Null,
                };
                EvalOutcome::Value(val)
            }
            Expr::Index { object, index } => {
                let recv = self.eval_expr(object, false).into_value();
                let idx = self.eval_expr(index, false).into_value();
                let val = match (recv, idx) {
                    (_, OpenUiValue::Null) | (OpenUiValue::Null, _) => OpenUiValue::Null,
                    (OpenUiValue::Array(items), i) => {
                        let n = i.to_number();
                        if n >= 0.0 && n.fract() == 0.0 {
                            items.get(n as usize).cloned().unwrap_or(OpenUiValue::Null)
                        } else {
                            OpenUiValue::Null
                        }
                    }
                    (OpenUiValue::Object(map), k) => map
                        .get(&k.to_display_string())
                        .cloned()
                        .unwrap_or(OpenUiValue::Null),
                    _ => OpenUiValue::Null,
                };
                EvalOutcome::Value(val)
            }
            Expr::Unary { op, operand } => {
                let val = self.eval_expr(operand, false).into_value();
                let out = match op {
                    UnaryOp::Not => OpenUiValue::Bool(!val.is_truthy()),
                    UnaryOp::Neg => {
                        let n = -val.to_number();
                        OpenUiValue::Number(if n == 0.0 { 0.0 } else { n })
                    }
                };
                EvalOutcome::Value(out)
            }
            Expr::Binary { op, left, right } => {
                match op {
                    BinaryOp::And => {
                        let lv = self.eval_expr(left, false).into_value();
                        if !lv.is_truthy() {
                            return EvalOutcome::Value(lv);
                        }
                        return EvalOutcome::Value(self.eval_expr(right, false).into_value());
                    }
                    BinaryOp::Or => {
                        let lv = self.eval_expr(left, false).into_value();
                        if lv.is_truthy() {
                            return EvalOutcome::Value(lv);
                        }
                        return EvalOutcome::Value(self.eval_expr(right, false).into_value());
                    }
                    _ => {}
                }
                let lv = self.eval_expr(left, false).into_value();
                let rv = self.eval_expr(right, false).into_value();
                let out = match op {
                    BinaryOp::Add => {
                        if matches!(lv, OpenUiValue::String(_))
                            || matches!(rv, OpenUiValue::String(_))
                        {
                            OpenUiValue::String(format!(
                                "{}{}",
                                lv.to_display_string(),
                                rv.to_display_string()
                            ))
                        } else {
                            OpenUiValue::Number(lv.to_number() + rv.to_number())
                        }
                    }
                    BinaryOp::Sub => OpenUiValue::Number(lv.to_number() - rv.to_number()),
                    BinaryOp::Mul => OpenUiValue::Number(lv.to_number() * rv.to_number()),
                    BinaryOp::Div => {
                        let d = rv.to_number();
                        OpenUiValue::Number(if d == 0.0 { 0.0 } else { lv.to_number() / d })
                    }
                    BinaryOp::Mod => {
                        let d = rv.to_number();
                        OpenUiValue::Number(if d == 0.0 { 0.0 } else { lv.to_number() % d })
                    }
                    BinaryOp::Eq => OpenUiValue::Bool(lv.loose_eq(&rv)),
                    BinaryOp::NotEq => OpenUiValue::Bool(!lv.loose_eq(&rv)),
                    BinaryOp::Gt => OpenUiValue::Bool(lv.to_number() > rv.to_number()),
                    BinaryOp::Lt => OpenUiValue::Bool(lv.to_number() < rv.to_number()),
                    BinaryOp::GtEq => OpenUiValue::Bool(lv.to_number() >= rv.to_number()),
                    BinaryOp::LtEq => OpenUiValue::Bool(lv.to_number() <= rv.to_number()),
                    BinaryOp::And | BinaryOp::Or => unreachable!(),
                };
                EvalOutcome::Value(out)
            }
            Expr::Ternary {
                cond,
                then_branch,
                else_branch,
            } => {
                let c = self.eval_expr(cond, false).into_value();
                if c.is_truthy() {
                    self.eval_expr(then_branch, in_value_pos)
                } else {
                    self.eval_expr(else_branch, in_value_pos)
                }
            }
            Expr::CompCall { name, args } => self.eval_comp_call(name, args, in_value_pos),
            Expr::FuncCall { name, args } => self.eval_func_call(name, args),
        }
    }

    fn eval_comp_call(&mut self, name: &str, args: &[Expr], in_value_pos: bool) -> EvalOutcome {
        if name == "Query" || name == "Mutation" {
            if in_value_pos {
                let mut err = OpenUiError::parser(
                    OpenUiErrorCode::InlineReserved,
                    format!("`{name}` is only valid as a top-level statement"),
                );
                if let Some(id) = &self.current_statement {
                    err = err.with_statement(id.clone());
                }
                self.errors.push(err);
                return EvalOutcome::Omitted;
            }
            return EvalOutcome::Value(OpenUiValue::Null);
        }

        if name == "Action" {
            let mut steps = Vec::new();
            if let Some(first) = args.first()
                && let OpenUiValue::Array(items) = self.eval_expr(first, false).into_value()
            {
                for item in items {
                    if let OpenUiValue::Action(plan) = item {
                        steps.extend(plan.steps);
                    }
                }
            }
            return EvalOutcome::Value(OpenUiValue::Action(OpenUiActionPlan { steps }));
        }

        let Some(spec) = self.library.components.get(name) else {
            let mut err = OpenUiError::parser(
                OpenUiErrorCode::UnknownComponent,
                format!("Unknown component {name}"),
            )
            .with_component(name)
            .with_hint(self.library.available_components_hint());
            if let Some(id) = &self.current_statement {
                err = err.with_statement(id.clone());
            }
            self.errors.push(err);
            return EvalOutcome::Omitted;
        };

        self.materialize_component(spec, args)
    }

    fn materialize_component(&mut self, spec: &OpenUiComponentSpec, args: &[Expr]) -> EvalOutcome {
        if args.len() > spec.params.len() {
            let mut err = OpenUiError::parser(
                OpenUiErrorCode::ExcessArgs,
                format!(
                    "{} received {} arguments, expected at most {}",
                    spec.name,
                    args.len(),
                    spec.params.len()
                ),
            )
            .with_component(&spec.name)
            .with_hint(spec.error_hint());
            if let Some(id) = &self.current_statement {
                err = err.with_statement(id.clone());
            }
            self.errors.push(err);
        }

        let prev_dynamic = self.touched_dynamic;
        self.touched_dynamic = false;
        let mut props = IndexMap::new();
        let mut bindings = IndexMap::new();

        for (idx, param) in spec.params.iter().enumerate() {
            let raw_expr = args.get(idx);
            let Some(expr) = raw_expr else {
                if param.required {
                    if let Some(default) = &param.default {
                        props.insert(param.name.clone(), default.clone());
                    } else {
                        if !self.is_streaming {
                            self.push_prop_error(
                                OpenUiErrorCode::MissingRequired,
                                spec,
                                param,
                                format!("missing required field \"/{}\"", param.name),
                            );
                        }
                        self.touched_dynamic |= prev_dynamic;
                        return EvalOutcome::Omitted;
                    }
                } else if let Some(default) = &param.default {
                    props.insert(param.name.clone(), default.clone());
                }
                continue;
            };

            // Detect two-way `$var` binding on bindable props (§5.2).
            if param.ty.is_bindable()
                && let Expr::StateRef(var_name) = expr
            {
                bindings.insert(param.name.clone(), var_name.clone());
            }

            let outcome = self.eval_expr(expr, true);
            let was_unresolved = matches!(outcome, EvalOutcome::Omitted);
            let value = outcome.into_value();

            if value.is_null() {
                if param.required {
                    if let Some(default) = &param.default {
                        props.insert(param.name.clone(), default.clone());
                    } else {
                        if !(self.is_streaming && was_unresolved) {
                            self.push_prop_error(
                                OpenUiErrorCode::NullRequired,
                                spec,
                                param,
                                format!("required field \"/{}\" cannot be null", param.name),
                            );
                        }
                        self.touched_dynamic |= prev_dynamic;
                        return EvalOutcome::Omitted;
                    }
                } else if let Some(default) = &param.default {
                    props.insert(param.name.clone(), default.clone());
                }
                continue;
            }

            match self.validate_prop_value(spec, param, value) {
                Some(valid) => {
                    props.insert(param.name.clone(), valid);
                }
                None => {
                    if let Some(default) = &param.default {
                        props.insert(param.name.clone(), default.clone());
                    } else if param.required {
                        self.touched_dynamic |= prev_dynamic;
                        return EvalOutcome::Omitted;
                    }
                }
            }
        }

        let has_dynamic = self.touched_dynamic;
        self.touched_dynamic = prev_dynamic || has_dynamic;

        let mut el = OpenUiElement::new(&spec.name, props);
        el.bindings = bindings;
        el.has_dynamic_props = has_dynamic;
        EvalOutcome::Value(OpenUiValue::Element(Box::new(el)))
    }

    fn validate_prop_value(
        &mut self,
        spec: &OpenUiComponentSpec,
        param: &OpenUiParamSpec,
        value: OpenUiValue,
    ) -> Option<OpenUiValue> {
        let ty = param.ty.unwrapped();
        match ty {
            OpenUiPropType::Any => Some(value),
            OpenUiPropType::String => match value {
                OpenUiValue::String(_) => Some(value),
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("expected string for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::Number => match value {
                OpenUiValue::Number(_) => Some(value),
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("expected number for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::Bool => match value {
                OpenUiValue::Bool(_) => Some(value),
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("expected boolean for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::Enum(allowed) => match &value {
                OpenUiValue::String(s) if allowed.iter().any(|a| a == s) => Some(value),
                OpenUiValue::String(_) if self.is_streaming => Some(value),
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("invalid enum value for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::Object => match value {
                OpenUiValue::Object(_) => Some(value),
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("expected object for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::ComponentSlot(_) => match value {
                OpenUiValue::Element(_) => Some(value),
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("expected component for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::Action => match value {
                OpenUiValue::Action(_) | OpenUiValue::Array(_) => Some(value),
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("expected action for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::Array(inner) => match value {
                OpenUiValue::Array(items) => {
                    let mut filtered = Vec::with_capacity(items.len());
                    for item in items {
                        // Explicit `null` literals inside arrays are kept (§8.4).
                        if item.is_null() || matches!(inner.as_ref(), OpenUiPropType::Any) {
                            filtered.push(item);
                            continue;
                        }
                        let fake = OpenUiParamSpec::optional(param.name.clone(), (**inner).clone());
                        if let Some(valid_item) = self.validate_prop_value(spec, &fake, item) {
                            filtered.push(valid_item);
                        }
                    }
                    Some(OpenUiValue::Array(filtered))
                }
                _ => {
                    self.push_prop_error(
                        OpenUiErrorCode::TypeMismatch,
                        spec,
                        param,
                        format!("expected array for \"/{}\"", param.name),
                    );
                    None
                }
            },
            OpenUiPropType::Binding(_) => unreachable!(),
        }
    }

    fn push_prop_error(
        &mut self,
        code: OpenUiErrorCode,
        spec: &OpenUiComponentSpec,
        param: &OpenUiParamSpec,
        message: String,
    ) {
        let mut err = OpenUiError::parser(code, message)
            .with_component(&spec.name)
            .with_path(format!("/{}", param.name))
            .with_hint(spec.error_hint());
        if let Some(id) = &self.current_statement {
            err = err.with_statement(id.clone());
        }
        self.errors.push(err);
    }

    fn eval_func_call(&mut self, name: &str, args: &[Expr]) -> EvalOutcome {
        // 1. `@Each(array, varName, template)` (§3.5)
        if name == "Each" {
            let list = args
                .first()
                .map_or(OpenUiValue::Null, |e| self.eval_expr(e, false).into_value());
            let Some(OpenUiValue::Array(items)) = Some(list) else {
                return EvalOutcome::Value(OpenUiValue::Array(Vec::new()));
            };
            let var_name = args
                .get(1)
                .map(|e| self.eval_expr(e, false).into_value().to_display_string())
                .unwrap_or_default();
            let Some(template) = args.get(2) else {
                return EvalOutcome::Value(OpenUiValue::Array(Vec::new()));
            };
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                self.locals.push((var_name.clone(), item));
                if let EvalOutcome::Value(v) = self.eval_expr(template, true) {
                    out.push(v);
                }
                self.locals.pop();
            }
            return EvalOutcome::Value(OpenUiValue::Array(out));
        }

        // 2. Built-in functions (§3.4)
        if is_builtin_function(name) {
            let evaluated: Vec<OpenUiValue> = args
                .iter()
                .map(|a| self.eval_expr(a, false).into_value())
                .collect();
            return EvalOutcome::Value(eval_builtin(name, &evaluated));
        }

        // 3. Built-in actions (§6.3)
        if is_builtin_action(name) {
            if self.defaults_only {
                return EvalOutcome::Value(OpenUiValue::Null);
            }
            return EvalOutcome::Value(self.build_builtin_action(name, args));
        }

        // 4. Custom library functions (§3.6)
        if let Some(func) = self.library.functions.get(name) {
            if self.defaults_only {
                return EvalOutcome::Value(OpenUiValue::Null);
            }
            if args.len() > func.params.len() && !self.is_streaming {
                let mut err = OpenUiError::parser(
                    OpenUiErrorCode::ExcessArgs,
                    format!(
                        "@{name} received {} arguments, expected at most {}",
                        args.len(),
                        func.params.len()
                    ),
                );
                if let Some(id) = &self.current_statement {
                    err = err.with_statement(id.clone());
                }
                self.errors.push(err);
            }
            let mut named_args = IndexMap::new();
            for (idx, param) in func.params.iter().enumerate() {
                let Some(arg_expr) = args.get(idx) else {
                    if let Some(default) = &param.default {
                        named_args.insert(param.name.clone(), default.clone());
                    } else if param.required {
                        if !self.is_streaming {
                            let mut err = OpenUiError::parser(
                                OpenUiErrorCode::MissingRequired,
                                format!("@{name} missing required argument \"{}\"", param.name),
                            );
                            if let Some(id) = &self.current_statement {
                                err = err.with_statement(id.clone());
                            }
                            self.errors.push(err);
                        }
                        return EvalOutcome::Value(OpenUiValue::Null);
                    }
                    continue;
                };
                let is_literal = matches!(
                    arg_expr,
                    Expr::Null
                        | Expr::Bool(_)
                        | Expr::Number(_)
                        | Expr::String(_)
                        | Expr::Array(_)
                        | Expr::Object(_)
                );
                let val = self.eval_expr(arg_expr, false).into_value();
                if val.is_null() {
                    if let Some(default) = &param.default {
                        named_args.insert(param.name.clone(), default.clone());
                    } else if param.required {
                        if matches!(arg_expr, Expr::Null) && !self.is_streaming {
                            let mut err = OpenUiError::parser(
                                OpenUiErrorCode::NullRequired,
                                format!(
                                    "@{name} required argument \"{}\" cannot be null",
                                    param.name
                                ),
                            );
                            if let Some(id) = &self.current_statement {
                                err = err.with_statement(id.clone());
                            }
                            self.errors.push(err);
                        }
                        return EvalOutcome::Value(OpenUiValue::Null);
                    }
                } else if !value_matches_prop_type(&val, &param.ty) {
                    if !self.is_streaming {
                        let err = if is_literal {
                            let mut e = OpenUiError::parser(
                                OpenUiErrorCode::TypeMismatch,
                                format!("@{name} argument \"{}\" type mismatch", param.name),
                            );
                            if let Some(id) = &self.current_statement {
                                e = e.with_statement(id.clone());
                            }
                            e
                        } else {
                            OpenUiError {
                                source: OpenUiErrorSource::Runtime,
                                code: OpenUiErrorCode::RuntimeError,
                                severity: None,
                                statement_id: self.current_statement.clone(),
                                component: None,
                                path: None,
                                tool_name: None,
                                message: format!(
                                    "@{name} argument \"{}\" type mismatch",
                                    param.name
                                ),
                                hint: None,
                            }
                        };
                        self.errors.push(err);
                    }
                    if let Some(default) = &param.default {
                        named_args.insert(param.name.clone(), default.clone());
                    } else if param.required {
                        return EvalOutcome::Value(OpenUiValue::Null);
                    }
                } else {
                    named_args.insert(param.name.clone(), val);
                }
            }
            return match (func.implementation)(&named_args) {
                Ok(val) => EvalOutcome::Value(val),
                Err(err_msg) => {
                    if !self.is_streaming {
                        let mut err = OpenUiError {
                            source: OpenUiErrorSource::Runtime,
                            code: OpenUiErrorCode::RuntimeError,
                            severity: None,
                            statement_id: self.current_statement.clone(),
                            component: None,
                            path: None,
                            tool_name: None,
                            message: format!("@{name} failed: {err_msg}"),
                            hint: None,
                        };
                        if err.statement_id.is_none() {
                            err.statement_id = self.current_statement.clone();
                        }
                        self.errors.push(err);
                    }
                    EvalOutcome::Value(OpenUiValue::Null)
                }
            };
        }

        // 5. Custom library actions (§6.3)
        if let Some(act_spec) = self.library.actions.get(name) {
            if self.defaults_only {
                return EvalOutcome::Value(OpenUiValue::Null);
            }
            let mut params = IndexMap::new();
            for (idx, param) in act_spec.params.iter().enumerate() {
                let val = args
                    .get(idx)
                    .map(|e| self.eval_expr(e, false).into_value())
                    .unwrap_or(OpenUiValue::Null);
                if val.is_null() {
                    if let Some(default) = &param.default {
                        params.insert(param.name.clone(), default.clone());
                    } else if param.required {
                        return EvalOutcome::Value(
                            OpenUiValue::Action(OpenUiActionPlan::default()),
                        );
                    }
                } else {
                    params.insert(param.name.clone(), val);
                }
            }
            return EvalOutcome::Value(OpenUiValue::Action(OpenUiActionPlan::single(
                OpenUiActionStep::Custom {
                    name: String::from(name),
                    params,
                },
            )));
        }

        // 6. Unknown `@Name` (§3.6)
        let mut err = OpenUiError::parser(
            OpenUiErrorCode::UnknownFunction,
            format!("Unknown function @{name}"),
        );
        if let Some(id) = &self.current_statement {
            err = err.with_statement(id.clone());
        }
        self.errors.push(err);
        EvalOutcome::Value(OpenUiValue::Null)
    }

    fn build_builtin_action(&mut self, name: &str, args: &[Expr]) -> OpenUiValue {
        let step = match name {
            "Set" => {
                let target = match args.first() {
                    Some(Expr::StateRef(v)) => v.clone(),
                    Some(Expr::Ref(v) | Expr::String(v)) => normalize_state_key(v),
                    _ => return OpenUiValue::Action(OpenUiActionPlan::default()),
                };
                let value = args
                    .get(1)
                    .map_or(OpenUiValue::Null, |e| self.eval_expr(e, false).into_value());
                OpenUiActionStep::Set { target, value }
            }
            "Reset" => {
                let targets = args
                    .iter()
                    .filter_map(|e| match e {
                        Expr::StateRef(v) => Some(v.clone()),
                        Expr::Ref(v) | Expr::String(v) => Some(normalize_state_key(v)),
                        _ => None,
                    })
                    .collect();
                OpenUiActionStep::Reset { targets }
            }
            "Run" => {
                let target = match args.first() {
                    Some(Expr::Ref(v) | Expr::String(v) | Expr::StateRef(v)) => v.clone(),
                    _ => return OpenUiValue::Action(OpenUiActionPlan::default()),
                };
                OpenUiActionStep::Run { target }
            }
            "ToAssistant" => {
                let message = args
                    .first()
                    .map(|e| self.eval_expr(e, false).into_value().to_display_string())
                    .unwrap_or_default();
                let context = args.get(1).map(|e| self.eval_expr(e, false).into_value());
                OpenUiActionStep::ToAssistant { message, context }
            }
            "OpenUrl" => {
                let url = args
                    .first()
                    .map(|e| self.eval_expr(e, false).into_value().to_display_string())
                    .unwrap_or_default();
                OpenUiActionStep::OpenUrl { url }
            }
            _ => return OpenUiValue::Action(OpenUiActionPlan::default()),
        };
        OpenUiValue::Action(OpenUiActionPlan::single(step))
    }
}

fn value_matches_prop_type(value: &OpenUiValue, ty: &OpenUiPropType) -> bool {
    match ty.unwrapped() {
        OpenUiPropType::Any => true,
        OpenUiPropType::String => matches!(value, OpenUiValue::String(_)),
        OpenUiPropType::Number => matches!(value, OpenUiValue::Number(_)),
        OpenUiPropType::Bool => matches!(value, OpenUiValue::Bool(_)),
        OpenUiPropType::Enum(allowed) => {
            matches!(value, OpenUiValue::String(s) if allowed.iter().any(|a| a == s))
        }
        OpenUiPropType::Object => matches!(value, OpenUiValue::Object(_)),
        OpenUiPropType::Array(inner) => match value {
            OpenUiValue::Array(items) => items
                .iter()
                .all(|item| item.is_null() || value_matches_prop_type(item, inner)),
            _ => false,
        },
        OpenUiPropType::ComponentSlot(_) => matches!(value, OpenUiValue::Element(_)),
        OpenUiPropType::Action => matches!(value, OpenUiValue::Action(_) | OpenUiValue::Array(_)),
        OpenUiPropType::Binding(_) => unreachable!(),
    }
}
