//! Runs the official `OpenUI` 1.0 conformance fixture suite
//! (`spec/fixtures/1.0/`) against `bevy_openui`.
//!
//! Point `OPENUI_FIXTURES` at a local checkout of `thesysdev/openui`'s
//! `spec/fixtures/1.0` directory (defaults to `/tmp/openui/spec/fixtures/1.0`).
//! Skips cleanly if no fixtures directory is present.

extern crate alloc;

use alloc::sync::Arc;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

use bevy_openui::{
    merge_patch, validate_field, OpenUiActionPlan, OpenUiActionSpec, OpenUiActionStep,
    OpenUiElement, OpenUiEvalResult, OpenUiFunctionSpec, OpenUiLibrarySpec, OpenUiParamSpec,
    OpenUiPropType, OpenUiRuntime, OpenUiValue,
};
use bevy_platform::collections::HashMap;
use indexmap::IndexMap;
use serde_json::{json, Value};

fn fixtures_root() -> Option<PathBuf> {
    if let Ok(p) = env::var("OPENUI_FIXTURES") {
        let path = PathBuf::from(p);
        if path.is_dir() {
            return Some(path);
        }
    }
    let default = PathBuf::from("/tmp/openui/spec/fixtures/1.0");
    default.is_dir().then_some(default)
}

fn load_fixture_library(root: &Path) -> OpenUiLibrarySpec {
    let raw = fs::read_to_string(root.join("library.json")).expect("read library.json");
    let mut lib = OpenUiLibrarySpec::from_library_json(&raw).expect("parse library.json");
    // Mark bindable props per fixtures README (`Input.value`, `Select.value`).
    for (comp, prop) in [("Input", "value"), ("Select", "value")] {
        if let Some(c) = lib.components.get_mut(comp)
            && let Some(p) = c.params.iter_mut().find(|p| p.name == prop)
        {
            p.ty = OpenUiPropType::Binding(Box::new(p.ty.clone()));
        }
    }
    // Mark `Button.share` as an action slot per fixtures README.
    if let Some(btn) = lib.components.get_mut("Button")
        && let Some(p) = btn.params.iter_mut().find(|p| p.name == "share")
    {
        p.ty = OpenUiPropType::Action;
    }
    // Supply `@Upper(text)` implementation and `@CopyToClipboard(text)` action.
    lib = lib
        .with_function(OpenUiFunctionSpec {
            name: String::from("Upper"),
            params: vec![OpenUiParamSpec::required("text", OpenUiPropType::String)],
            returns: OpenUiPropType::String,
            description: Some(String::from("The text in upper case")),
            implementation: Arc::new(|args| {
                let s = args
                    .get("text")
                    .and_then(OpenUiValue::as_str)
                    .ok_or_else(|| String::from("expected string"))?;
                Ok(OpenUiValue::String(s.to_uppercase()))
            }),
        })
        .with_action(OpenUiActionSpec {
            name: String::from("CopyToClipboard"),
            params: vec![OpenUiParamSpec::required("text", OpenUiPropType::String)],
            description: Some(String::from("Copies text to the clipboard")),
        });
    lib
}

fn summarize_action(plan: &OpenUiActionPlan) -> Value {
    let actions: Vec<Value> = plan
        .steps
        .iter()
        .map(|step| match step {
            OpenUiActionStep::ToAssistant { message, context } => {
                let mut args = vec![Value::String(message.clone())];
                if let Some(ctx) = context {
                    args.push(summarize_value(ctx));
                }
                json!({ "action": "ToAssistant", "args": args })
            }
            OpenUiActionStep::OpenUrl { url } => {
                json!({ "action": "OpenUrl", "args": [url] })
            }
            OpenUiActionStep::Set { target, value } => {
                json!({ "action": "Set", "args": [target, summarize_value(value)] })
            }
            OpenUiActionStep::Reset { targets } => {
                json!({ "action": "Reset", "args": targets })
            }
            OpenUiActionStep::Run { target } => {
                json!({ "action": "Run", "args": [target] })
            }
            OpenUiActionStep::Custom { name, params } => {
                let args: Vec<Value> = params.values().map(summarize_value).collect();
                json!({ "action": name, "args": args })
            }
        })
        .collect();
    json!({ "actions": actions })
}

fn summarize_element(el: &OpenUiElement) -> Value {
    let mut props = serde_json::Map::new();
    for (k, v) in &el.props {
        if let Some(var) = el.bindings.get(k) {
            props.insert(k.clone(), json!({ "$binding": var }));
        } else if !v.is_null() {
            props.insert(k.clone(), summarize_value(v));
        }
    }
    // Also include bindings whose current state value is null.
    for (k, var) in &el.bindings {
        props
            .entry(k.clone())
            .or_insert_with(|| json!({ "$binding": var }));
    }
    json!({ "type": el.component, "props": props })
}

fn summarize_value(val: &OpenUiValue) -> Value {
    match val {
        OpenUiValue::Element(el) => summarize_element(el),
        OpenUiValue::Action(plan) => summarize_action(plan),
        OpenUiValue::Array(items) => Value::Array(items.iter().map(summarize_value).collect()),
        OpenUiValue::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                out.insert(k.clone(), summarize_value(v));
            }
            Value::Object(out)
        }
        other => other.to_json(),
    }
}

fn compare_case(
    case_name: &str,
    expected: &Value,
    actual: &OpenUiEvalResult,
    state: &IndexMap<String, OpenUiValue>,
    merged_statements: Option<&[String]>,
) -> Result<(), String> {
    let actual_root = actual.root.as_ref().map_or(Value::Null, summarize_element);
    if actual_root != expected["root"] {
        return Err(format!(
            "[{case_name}] root mismatch:\n  expected: {}\n  actual:   {}",
            expected["root"], actual_root
        ));
    }

    if let Some(exp_inc) = expected.get("incomplete").and_then(Value::as_bool)
        && actual.incomplete != exp_inc
    {
        return Err(format!(
            "[{case_name}] incomplete mismatch: expected {exp_inc}, got {}",
            actual.incomplete
        ));
    }

    // Errors compared as multiset of { code, statementId? }.
    if let Some(exp_errs) = expected.get("errors").and_then(Value::as_array) {
        let mut remaining: Vec<(String, Option<String>)> = actual
            .errors
            .iter()
            .map(|e| {
                let code = serde_json::to_value(e.code)
                    .unwrap()
                    .as_str()
                    .unwrap()
                    .to_owned();
                (code, e.statement_id.clone())
            })
            .collect();
        for exp in exp_errs {
            let exp_code = exp["code"].as_str().unwrap_or("");
            let exp_stmt = exp.get("statementId").and_then(Value::as_str);
            let pos = remaining.iter().position(|(c, s)| {
                c == exp_code && exp_stmt.is_none_or(|es| s.as_deref() == Some(es))
            });
            if let Some(idx) = pos {
                remaining.remove(idx);
            } else {
                return Err(format!(
                    "[{case_name}] missing expected error {exp} (actual errors: {:?})",
                    actual.errors
                ));
            }
        }
        if !remaining.is_empty() {
            return Err(format!(
                "[{case_name}] unexpected extra errors: {remaining:?} (expected: {exp_errs:?})"
            ));
        }
    }

    // Unresolved & orphans compared as sets.
    for (key, actual_vec) in [
        ("unresolved", &actual.unresolved),
        ("orphans", &actual.orphans),
    ] {
        if let Some(exp_arr) = expected.get(key).and_then(Value::as_array) {
            let mut exp_set: Vec<String> = exp_arr
                .iter()
                .filter_map(Value::as_str)
                .map(ToOwned::to_owned)
                .collect();
            let mut act_set = actual_vec.clone();
            exp_set.sort();
            exp_set.dedup();
            act_set.sort();
            act_set.dedup();
            if exp_set != act_set {
                return Err(format!(
                    "[{case_name}] {key} mismatch: expected {exp_set:?}, got {act_set:?}"
                ));
            }
        }
    }

    if let Some(exp_state) = expected.get("state").and_then(Value::as_object) {
        let mut act_state = serde_json::Map::new();
        for (k, v) in state {
            act_state.insert(k.clone(), summarize_value(v));
        }
        if &act_state != exp_state {
            return Err(format!(
                "[{case_name}] state mismatch:\n  expected: {:?}\n  actual:   {:?}",
                exp_state, act_state
            ));
        }
    }

    if let (Some(exp_stmts), Some(act_stmts)) = (
        expected.get("statements").and_then(Value::as_array),
        merged_statements,
    ) {
        let exp: Vec<String> = exp_stmts
            .iter()
            .filter_map(Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
        if exp != act_stmts {
            return Err(format!(
                "[{case_name}] statements mismatch: expected {exp:?}, got {act_stmts:?}"
            ));
        }
    }

    Ok(())
}

fn find_element_by_statement<'a>(
    el: &'a OpenUiElement,
    target_id: &str,
    enclosing_form: Option<&'a str>,
) -> Option<(&'a OpenUiElement, Option<String>)> {
    let next_form = if el.component == "Form" {
        el.prop_str("name").or(enclosing_form)
    } else {
        enclosing_form
    };
    if el.statement_id.as_deref() == Some(target_id) {
        return Some((el, enclosing_form.map(String::from)));
    }
    for v in el.props.values() {
        if let Some(found) = find_in_value(v, target_id, next_form) {
            return Some(found);
        }
    }
    None
}

fn find_in_value<'a>(
    val: &'a OpenUiValue,
    target_id: &str,
    enclosing_form: Option<&'a str>,
) -> Option<(&'a OpenUiElement, Option<String>)> {
    match val {
        OpenUiValue::Element(child) => find_element_by_statement(child, target_id, enclosing_form),
        OpenUiValue::Array(items) => {
            for item in items {
                if let Some(found) = find_in_value(item, target_id, enclosing_form) {
                    return Some(found);
                }
            }
            None
        }
        _ => None,
    }
}

fn replay_interactions(
    case_name: &str,
    lib: &OpenUiLibrarySpec,
    input: &str,
    interactions_doc: &Value,
) -> Result<(), String> {
    let steps = interactions_doc["interactions"]
        .as_array()
        .ok_or_else(|| format!("[{case_name}] missing interactions array"))?;

    let mut tools: HashMap<String, Value> = HashMap::default();
    let mut first_user_idx = 0;
    while first_user_idx < steps.len() {
        if let Some(tool_name) = steps[first_user_idx].get("tool").and_then(Value::as_str) {
            tools.insert(
                String::from(tool_name),
                steps[first_user_idx]["result"].clone(),
            );
            first_user_idx += 1;
        } else {
            break;
        }
    }

    let mut rt = OpenUiRuntime::new(lib.clone());
    let mut recorded_events: Vec<Value> = Vec::new();
    let mut recorded_tool_calls: Vec<Value> = Vec::new();

    let mut drain_all = |rt: &mut OpenUiRuntime, tools: &HashMap<String, Value>| loop {
        let calls = rt.drain_tool_calls();
        let actions = rt.drain_actions();
        for act in actions {
            let mut ev = serde_json::Map::new();
            ev.insert(String::from("type"), Value::String(act.action_type));
            ev.insert(
                String::from("humanFriendlyMessage"),
                Value::String(act.human_friendly_message),
            );
            if !act.params.is_empty() {
                let mut pm = serde_json::Map::new();
                for (k, v) in &act.params {
                    pm.insert(k.clone(), summarize_value(v));
                }
                ev.insert(String::from("params"), Value::Object(pm));
            }
            if let Some(form) = act.form_name {
                ev.insert(String::from("formName"), Value::String(form));
            }
            let mut fs = serde_json::Map::new();
            for (k, v) in &act.form_state {
                fs.insert(k.clone(), summarize_value(v));
            }
            ev.insert(String::from("formState"), Value::Object(fs));
            recorded_events.push(Value::Object(ev));
        }
        if calls.is_empty() {
            break;
        }
        for call in calls {
            if let Some(res) = tools.get(&call.tool) {
                let entry = json!({
                    "tool": call.tool,
                    "args": summarize_value(&call.args),
                });
                if recorded_tool_calls.last() != Some(&entry) {
                    recorded_tool_calls.push(entry);
                }
                rt.complete_tool_call(call.call_id, Ok(OpenUiValue::from_json(res)));
            } else {
                rt.complete_tool_call(call.call_id, Err(format!("tool not found: {}", call.tool)));
            }
        }
    };

    rt.set_source(input, false);
    drain_all(&mut rt, &tools);

    for step in &steps[first_user_idx..] {
        if let Some(tool_name) = step.get("tool").and_then(Value::as_str) {
            tools.insert(String::from(tool_name), step["result"].clone());
        } else if let Some(pair) = step.get("type").and_then(Value::as_array) {
            let id = pair[0].as_str().unwrap();
            let text = pair[1].as_str().unwrap();
            let found = rt
                .result()
                .root
                .as_ref()
                .and_then(|r| find_element_by_statement(r, id, None))
                .map(|(el, form)| {
                    (
                        el.bindings.get("value").cloned(),
                        el.prop_str("name").map(String::from),
                        form,
                    )
                });
            if let Some((binding, field_name, form_name)) = found {
                let val = OpenUiValue::String(String::from(text));
                if let Some(fname) = field_name {
                    rt.set_form_field(form_name.as_deref(), fname, "input", val.clone());
                }
                if let Some(var) = binding {
                    rt.set_state(&var, val);
                }
            }
            drain_all(&mut rt, &tools);
        } else if let Some(click_id) = step.get("click").and_then(Value::as_str) {
            let found = rt
                .result()
                .root
                .as_ref()
                .and_then(|r| find_element_by_statement(r, click_id, None))
                .map(|(el, form)| {
                    let plan = el
                        .prop("action")
                        .and_then(OpenUiValue::as_action)
                        .cloned()
                        .unwrap_or_else(|| {
                            OpenUiActionPlan::single(OpenUiActionStep::ToAssistant {
                                message: String::from(el.prop_str("label").unwrap_or("")),
                                context: None,
                            })
                        });
                    (plan, form)
                });
            if let Some((plan, form_name)) = found {
                rt.trigger_action(&plan, form_name);
            }
            drain_all(&mut rt, &tools);
        }
    }

    let expected = &interactions_doc["expected"];
    if let Some(exp_events) = expected.get("events").and_then(Value::as_array) {
        if exp_events.len() != recorded_events.len() {
            return Err(format!(
                "[{case_name} interactions] event count mismatch: expected {}, got {}\n  expected: {exp_events:?}\n  actual:   {recorded_events:?}",
                exp_events.len(),
                recorded_events.len()
            ));
        }
        for (idx, (exp, act)) in exp_events.iter().zip(recorded_events.iter()).enumerate() {
            for (k, exp_v) in exp.as_object().unwrap() {
                let act_v = act.get(k);
                if exp_v.is_null() {
                    if act_v.is_some_and(|v| !v.is_null()) {
                        return Err(format!(
                            "[{case_name} interactions event #{idx}] expected {k} null/absent, got {act_v:?}"
                        ));
                    }
                } else if act_v != Some(exp_v) {
                    return Err(format!(
                        "[{case_name} interactions event #{idx}] key `{k}` mismatch:\n  expected: {exp_v}\n  actual:   {act_v:?}"
                    ));
                }
            }
        }
    }
    if let Some(exp_state) = expected.get("state").and_then(Value::as_object) {
        for (k, exp_v) in exp_state {
            let act_v = summarize_value(&rt.get_state(k));
            if &act_v != exp_v {
                return Err(format!(
                    "[{case_name} interactions] state `{k}` mismatch: expected {exp_v}, got {act_v}"
                ));
            }
        }
    }
    if let Some(exp_calls) = expected.get("toolCalls").and_then(Value::as_array)
        && exp_calls != &recorded_tool_calls
    {
        return Err(format!(
            "[{case_name} interactions] toolCalls mismatch:\n  expected: {exp_calls:?}\n  actual:   {recorded_tool_calls:?}"
        ));
    }
    Ok(())
}

#[test]
fn official_openui_1_0_conformance_suite() {
    let Some(root) = fixtures_root() else {
        return; // Fixtures checkout not present on this machine.
    };
    let lib = load_fixture_library(&root);

    let mut areas: Vec<PathBuf> = fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    areas.sort();

    let mut passed = 0usize;
    let mut failures: Vec<String> = Vec::new();

    for area in areas {
        let mut cases: Vec<PathBuf> = fs::read_dir(&area)
            .unwrap()
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.is_dir())
            .collect();
        cases.sort();

        for case_dir in cases {
            let case_name = format!(
                "{}/{}",
                area.file_name().unwrap().to_string_lossy(),
                case_dir.file_name().unwrap().to_string_lossy()
            );

            // Validation fixture
            let val_path = case_dir.join("validation.json");
            if val_path.is_file() {
                let doc: Value =
                    serde_json::from_str(&fs::read_to_string(&val_path).unwrap()).unwrap();
                let mut ok = true;
                for (idx, c) in doc["cases"].as_array().unwrap().iter().enumerate() {
                    let rules = OpenUiValue::from_json(&c["rules"]);
                    let value = OpenUiValue::from_json(&c["value"]);
                    let exp_valid = c["valid"].as_bool().unwrap();
                    let act_valid = validate_field(&value, &rules).is_none();
                    if act_valid != exp_valid {
                        failures.push(format!(
                            "[{case_name} #{idx}] validation mismatch for value={} rules={}: expected valid={exp_valid}, got {act_valid}",
                            c["value"], c["rules"]
                        ));
                        ok = false;
                    }
                }
                if ok {
                    passed += 1;
                }
                continue;
            }

            let expected: Value =
                serde_json::from_str(&fs::read_to_string(case_dir.join("expected.json")).unwrap())
                    .unwrap();

            // Streaming fixture
            let chunks_path = case_dir.join("chunks.json");
            if chunks_path.is_file() {
                let chunks: Vec<String> =
                    serde_json::from_str(&fs::read_to_string(&chunks_path).unwrap()).unwrap();
                let mut rt = OpenUiRuntime::new(lib.clone());
                for chunk in &chunks {
                    rt.push_chunk(chunk);
                }
                rt.finish_stream();
                let stream_res = compare_case(&case_name, &expected, rt.result(), rt.state(), None);
                let joined = chunks.concat();
                let mut batch_rt = OpenUiRuntime::new(lib.clone());
                batch_rt.set_source(&joined, false);
                let batch_res = compare_case(
                    &format!("{case_name} (batch)"),
                    &expected,
                    batch_rt.result(),
                    batch_rt.state(),
                    None,
                );
                match (stream_res, batch_res) {
                    (Ok(()), Ok(())) => passed += 1,
                    (Err(e), _) | (_, Err(e)) => failures.push(e),
                }
                continue;
            }

            // Editing fixture
            let patch_path = case_dir.join("patch.oui");
            let input = fs::read_to_string(case_dir.join("input.oui")).unwrap();
            if patch_path.is_file() {
                let patch = fs::read_to_string(&patch_path).unwrap();
                let merged = merge_patch(&input, &patch);
                let mut rt = OpenUiRuntime::new(lib.clone());
                rt.set_source(&merged, false);
                let stmts: Vec<String> = rt.result().statement_ids.clone();
                match compare_case(&case_name, &expected, rt.result(), rt.state(), Some(&stmts)) {
                    Ok(()) => passed += 1,
                    Err(e) => failures.push(e),
                }
                continue;
            }

            // Standard program fixture
            let mut rt = OpenUiRuntime::new(lib.clone());
            rt.set_source(&input, false);
            if let Err(e) = compare_case(&case_name, &expected, rt.result(), rt.state(), None) {
                failures.push(e);
                continue;
            }
            let interactions_path = case_dir.join("interactions.json");
            if interactions_path.is_file() {
                let doc: Value =
                    serde_json::from_str(&fs::read_to_string(&interactions_path).unwrap()).unwrap();
                match replay_interactions(&case_name, &lib, &input, &doc) {
                    Ok(()) => passed += 1,
                    Err(e) => failures.push(e),
                }
            } else {
                passed += 1;
            }
        }
    }

    assert!(
        failures.is_empty(),
        "OpenUI 1.0 conformance: {passed} passed, {} failed:\n\n{}",
        failures.len(),
        failures.join("\n\n")
    );
}
