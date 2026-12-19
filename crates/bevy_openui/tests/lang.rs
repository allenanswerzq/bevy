//! `OpenUI` 1.0 specification conformance & language runtime tests.

use alloc::sync::Arc;

use bevy_openui::{
    default_library, generate_system_prompt, merge_patch, validate_field, OpenUiActionSpec,
    OpenUiErrorCode, OpenUiFunctionSpec, OpenUiLibrarySpec, OpenUiParamSpec, OpenUiPromptOptions,
    OpenUiPropType, OpenUiRuntime, OpenUiToolSpec, OpenUiValue,
};
use indexmap::IndexMap;

extern crate alloc;

fn fixture_library() -> OpenUiLibrarySpec {
    let raw = r##"{
      "id": "fixtures",
      "version": "1.0.0",
      "root": "Stack",
      "schema": {
        "properties": {
          "Stack": { "$ref": "#/$defs/Stack" },
          "Card": { "$ref": "#/$defs/Card" },
          "Text": { "$ref": "#/$defs/Text" },
          "Metric": { "$ref": "#/$defs/Metric" },
          "Button": { "$ref": "#/$defs/Button" },
          "Table": { "$ref": "#/$defs/Table" },
          "Col": { "$ref": "#/$defs/Col" }
        },
        "$defs": {
          "Stack": {
            "type": "object",
            "properties": {
              "children": { "type": "array", "items": { "anyOf": [{ "$ref": "#/$defs/Stack" }, { "$ref": "#/$defs/Card" }, { "$ref": "#/$defs/Text" }, { "$ref": "#/$defs/Metric" }, { "$ref": "#/$defs/Button" }, { "$ref": "#/$defs/Table" }, { "$ref": "#/$defs/Col" }] } },
              "direction": { "type": "string", "enum": ["row", "column"] }
            },
            "required": ["children"]
          },
          "Card": {
            "type": "object",
            "properties": {
              "title": { "type": "string" },
              "children": { "type": "array", "items": { "anyOf": [{ "$ref": "#/$defs/Text" }, { "$ref": "#/$defs/Metric" }] } }
            },
            "required": ["title"]
          },
          "Text": {
            "type": "object",
            "properties": {
              "text": { "type": "string" },
              "variant": { "type": "string", "enum": ["body", "heading"] }
            },
            "required": ["text"]
          },
          "Metric": {
            "type": "object",
            "properties": {
              "label": { "type": "string" },
              "value": { "type": "number" }
            },
            "required": ["label", "value"]
          },
          "Button": {
            "type": "object",
            "properties": {
              "label": { "type": "string" },
              "action": { "$ref": "#/$defs/ActionExpression" }
            },
            "required": ["label"]
          },
          "Table": {
            "type": "object",
            "properties": {
              "columns": { "type": "array", "items": { "$ref": "#/$defs/Col" } }
            },
            "required": ["columns"]
          },
          "Col": {
            "type": "object",
            "properties": {
              "label": { "type": "string" },
              "data": { "type": "array" }
            },
            "required": ["label", "data"]
          }
        }
      }
    }"##;
    OpenUiLibrarySpec::from_library_json(raw).expect("valid fixture library JSON")
}

#[test]
fn pest_grammar_handles_precedence_object_keys_subtraction_and_optional_commas() {
    let mut rt = OpenUiRuntime::new(fixture_library());
    let res = rt.set_source(
        r#"
        root = Stack([Table([c, o]) Text("end"),])
        c = Col("v", [1 + 2 * 3 - 4 / 2, -2 * -3, 7 % 4, 10 - 2 - 3, 2 > 1 == true, !!"x" && "ok", 1 || 2 && 0, (1 + 2) * 3, 1 -2])
        o = Col("o", [{name: "x", "quoted key": 1, 2: "two", $s: 3, Card: 4}])
        "#,
        false,
    );
    assert!(res.errors.is_empty(), "errors: {:?}", res.errors);
    let json = res.to_conformance_json();
    let cols = &json["root"]["props"]["children"][0]["props"]["columns"];
    assert_eq!(
        cols[0]["props"]["data"],
        serde_json::json!([5, 6, 3, 5, true, "ok", 1, 9, -1])
    );
    assert_eq!(
        cols[1]["props"]["data"][0],
        serde_json::json!({
            "name": "x",
            "quoted key": 1,
            "2": "two",
            "s": 3,
            "Card": 4
        })
    );
}

#[test]
fn extracts_markdown_fences_framing_and_comments_while_skipping_openui_js() {
    let mut rt = OpenUiRuntime::new(fixture_library());
    let raw = r#"
]]>openui:content?library=fixtures%401.0.0
Here is your dashboard:
```openui-js
console.log("ignored script");
```
```openui-lang
// top comment
root = Stack([title]) # trailing comment
title = Text("Hello // not a comment # still text", "heading")
```
]]>openui:context
{"formState": {}}
]]>openui:end
"#;
    let res = rt.set_source(raw, false);
    assert!(res.errors.is_empty(), "errors: {:?}", res.errors);
    let root = res.root.as_ref().unwrap();
    let title = root.prop_array("children").unwrap()[0]
        .as_element()
        .unwrap();
    assert_eq!(
        title.prop_str("text"),
        Some("Hello // not a comment # still text")
    );
    assert_eq!(title.prop_str("variant"), Some("heading"));
}

#[test]
fn chunked_streaming_matches_batch_parse_and_handles_multiline_ternary() {
    let chunks = [
        "root = Stack([header, kpis, status])\nheader = Te",
        "xt(\"Tickets\", \"heading\")\nkpis = Stack([open",
        ", closed])\nopen = Metric(\"Open\", @Count(@Filter(tickets.rows, \"status\", \"==\", \"open\")))\n",
        "closed = Metric(\"Closed\", 8)\n$count = 3\nstatus = $count > 0\n  ? Text(\"Active\")\n  : Text(\"Idle\")\n",
        "tickets = Query(\"listTickets\", {}, { rows: [] })\n",
    ];

    let mut streamed = OpenUiRuntime::new(fixture_library());
    // Chunk 1: partial `header = Te` renders empty Stack without crashing.
    let r1 = streamed.push_chunk(chunks[0]);
    assert!(r1.root.is_some());
    // Chunk 2 ends mid-call `kpis = Stack([open`, requiring implicit auto-close.
    let r2 = streamed.push_chunk(chunks[1]);
    assert!(r2.incomplete);

    for c in &chunks[2..] {
        streamed.push_chunk(c);
    }
    let final_stream = streamed.finish_stream().to_conformance_json();

    let full_source: String = chunks.concat();
    let mut batch = OpenUiRuntime::new(fixture_library());
    let final_batch = batch.set_source(&full_source, false).to_conformance_json();

    assert_eq!(final_stream, final_batch);
    let children = &final_stream["root"]["props"]["children"];
    assert_eq!(children[0]["props"]["text"], "Tickets");
    assert_eq!(children[1]["props"]["children"][0]["props"]["value"], 0);
    assert_eq!(children[1]["props"]["children"][1]["props"]["value"], 8);
    assert_eq!(children[2]["props"]["text"], "Active");
}

#[test]
fn incremental_merge_patch_replaces_deletes_and_gcs_unreachable_statements() {
    let base = "\
root = Stack([a, b])
a = Text(\"A\")
b = Text(\"B\")
$keep = 1";

    let patch = "\
root = Stack([a, c])
a = Text(\"A2\")
c = Text(\"C\")";

    let merged = merge_patch(base, patch);
    let mut rt = OpenUiRuntime::new(fixture_library());
    let res = rt.set_source(&merged, false);
    assert!(res.errors.is_empty(), "errors: {:?}", res.errors);
    assert_eq!(res.statement_ids, vec!["root", "a", "$keep", "c"]);
    let children = res.root.as_ref().unwrap().prop_array("children").unwrap();
    assert_eq!(
        children[0].as_element().unwrap().prop_str("text"),
        Some("A2")
    );
    assert_eq!(
        children[1].as_element().unwrap().prop_str("text"),
        Some("C")
    );

    // Explicit `name = null` deletes statement (and state decl).
    let deleted = merge_patch(&merged, "c = null\n$keep = null");
    let res2 = rt.set_source(&deleted, false);
    assert_eq!(res2.statement_ids, vec!["root", "a"]);
    assert_eq!(res2.unresolved, vec!["c"]);
}

#[test]
fn builtins_sort_filter_round_each_and_custom_functions_work() {
    let mut lib = fixture_library();
    lib = lib.with_function(OpenUiFunctionSpec {
        name: String::from("Percent"),
        params: vec![
            OpenUiParamSpec::required("part", OpenUiPropType::Number),
            OpenUiParamSpec::required("total", OpenUiPropType::Number),
        ],
        returns: OpenUiPropType::String,
        description: Some(String::from("Formats percentage")),
        implementation: Arc::new(|args| {
            let part = args.get("part").map_or(0.0, OpenUiValue::to_number);
            let total = args.get("total").map_or(0.0, OpenUiValue::to_number);
            let pct = if total == 0.0 {
                0.0
            } else {
                (part / total) * 100.0
            };
            Ok(OpenUiValue::String(format!("{}%", pct.round() as i64)))
        }),
    });

    let mut rt = OpenUiRuntime::new(lib);
    let res = rt.set_source(
        r#"
        root = Stack([summary, rows, rounded])
        items = [{ name: "Beta", score: 10 }, { name: "alpha", score: 30 }, { name: "Gamma", score: 20 }]
        high = @Filter(items, "score", ">=", 20)
        sorted = @Sort(high, "name", "asc")
        summary = Text(@Percent(@Sum(high.score), @Sum(items.score)))
        rows = Stack(@Each(sorted, "row", Text(row.name + ":" + row.score)))
        rounded = Metric("Avg", @Round(@Avg([1.25, 2.75, 3.5]), 1))
        "#,
        false,
    );
    assert!(res.errors.is_empty(), "errors: {:?}", res.errors);
    let children = res.root.as_ref().unwrap().prop_array("children").unwrap();
    assert_eq!(
        children[0].as_element().unwrap().prop_str("text"),
        Some("83%")
    );
    let row_children = children[1]
        .as_element()
        .unwrap()
        .prop_array("children")
        .unwrap();
    assert_eq!(
        row_children[0].as_element().unwrap().prop_str("text"),
        Some("alpha:30")
    );
    assert_eq!(
        row_children[1].as_element().unwrap().prop_str("text"),
        Some("Gamma:20")
    );
    assert_eq!(
        children[2].as_element().unwrap().prop_f64("value"),
        Some(2.5)
    );
}

#[test]
fn error_recovery_prunes_broken_nodes_and_renders_valid_siblings() {
    let mut rt = OpenUiRuntime::new(fixture_library());
    let res = rt.set_source(
        r#"
        root = Stack([good, badComp, badEnum, extraArgs])
        good = Text("Still renders")
        badComp = PieChart([1, 2, 3])
        badEnum = Text("Warn", "invalid_variant")
        extraArgs = Text("Trimmed", "body", "unused_extra")
        "#,
        false,
    );
    let children = res.root.as_ref().unwrap().prop_array("children").unwrap();
    // PieChart dropped; good, badEnum (optional variant dropped), extraArgs (extra dropped) all render!
    assert_eq!(children.len(), 3);
    assert_eq!(
        children[0].as_element().unwrap().prop_str("text"),
        Some("Still renders")
    );
    assert_eq!(children[1].as_element().unwrap().prop_str("variant"), None);
    assert_eq!(
        children[2].as_element().unwrap().prop_str("text"),
        Some("Trimmed")
    );
    let codes: Vec<OpenUiErrorCode> = res.errors.iter().map(|e| e.code).collect();
    assert!(codes.contains(&OpenUiErrorCode::UnknownComponent));
    assert!(codes.contains(&OpenUiErrorCode::TypeMismatch));
    assert!(codes.contains(&OpenUiErrorCode::ExcessArgs));
}

#[test]
fn validation_rules_queries_mutations_and_action_plans_follow_spec() {
    // Validation rules (§5.4)
    let rules = OpenUiValue::from_json(&serde_json::json!({
        "required": true,
        "email": true,
        "minLength": 5
    }));
    assert!(validate_field(&OpenUiValue::String(String::new()), &rules).is_some());
    assert!(validate_field(&OpenUiValue::String(String::from("nope")), &rules).is_some());
    assert!(validate_field(&OpenUiValue::String(String::from("a@b.io")), &rules).is_none());

    // Queries, Mutations, and ActionPlans (§6)
    let lib = fixture_library().with_action(OpenUiActionSpec {
        name: String::from("Copy"),
        params: vec![OpenUiParamSpec::required("text", OpenUiPropType::String)],
        description: None,
    });
    let mut rt = OpenUiRuntime::new(lib);
    rt.set_source(
        r#"
        $days = "7"
        stats = Query("analytics", { days: $days }, { total: 0 })
        save = Mutation("save_note", { days: $days })
        root = Stack([kpi, btn])
        kpi = Metric("Total", stats.total)
        btn = Button("Save", Action([@Run(save), @Set($days, "30"), @Copy("ok"), @ToAssistant("Saved", { ok: true })]))
        "#,
        false,
    );
    // Initial Query fired on finish.
    let calls = rt.drain_tool_calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].tool, "analytics");
    rt.complete_tool_call(
        calls[0].call_id,
        Ok(OpenUiValue::from_json(&serde_json::json!({ "total": 42 }))),
    );
    assert_eq!(
        rt.result()
            .root
            .as_ref()
            .unwrap()
            .prop_array("children")
            .unwrap()[0]
            .as_element()
            .unwrap()
            .prop_f64("value"),
        Some(42.0)
    );

    // Trigger ActionPlan: pauses on @Run(save) mutation, then resumes on completion!
    let plan = rt
        .result()
        .root
        .as_ref()
        .unwrap()
        .prop_array("children")
        .unwrap()[1]
        .as_element()
        .unwrap()
        .prop("action")
        .unwrap()
        .as_action()
        .unwrap()
        .clone();
    rt.trigger_action(&plan, None);
    let mut_calls = rt.drain_tool_calls();
    assert_eq!(mut_calls.len(), 1);
    assert!(mut_calls[0].is_mutation);
    assert!(
        rt.drain_actions().is_empty(),
        "post-mutation steps must wait"
    );

    rt.complete_tool_call(mut_calls[0].call_id, Ok(OpenUiValue::Bool(true)));
    // After mutation succeeds: @Set($days, "30") ran -> re-queried analytics, plus @Copy & @ToAssistant fired!
    assert_eq!(
        rt.get_state("$days"),
        OpenUiValue::String(String::from("30"))
    );
    let refetch = rt.drain_tool_calls();
    assert_eq!(refetch.len(), 1);
    assert_eq!(refetch[0].tool, "analytics");
    let actions = rt.drain_actions();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0].action_type, "Copy");
    assert_eq!(actions[1].action_type, "continue_conversation");
    assert_eq!(actions[1].human_friendly_message, "Saved");
    assert_eq!(
        actions[1].form_state.get("$days"),
        Some(&OpenUiValue::String(String::from("30")))
    );
}

#[test]
fn prompt_generator_emits_component_signatures_and_tools() {
    let lib = default_library();
    let prompt = generate_system_prompt(
        &lib.spec,
        &OpenUiPromptOptions {
            enable_bindings: true,
            enable_builtins: true,
            edit_mode: true,
            tools: vec![OpenUiToolSpec {
                name: String::from("get_metrics"),
                description: Some(String::from("Loads KPI metrics")),
                input_schema: None,
                output_schema: None,
                read_only: true,
            }],
            ..Default::default()
        },
    );
    assert!(prompt.contains("Stack(children: Component[]"));
    assert!(prompt.contains("Button(label: string, action?: Action"));
    assert!(prompt.contains("get_metrics"));
    assert!(prompt.contains("Edit Mode"));
    let _ = IndexMap::<String, OpenUiValue>::new();
}
