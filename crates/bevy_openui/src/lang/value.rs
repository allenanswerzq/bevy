//! Runtime values, component elements, action plans, and ECMA-262 coercion
//! rules defined by the `OpenUI` 1.0 specification (§3.1–§3.2).

use alloc::{boxed::Box, string::String, vec::Vec};

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// One step inside an [`OpenUiActionPlan`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OpenUiActionStep {
    /// `@Set($var, value)` — writes an evaluated value to a `$` state variable.
    Set {
        /// State variable name including leading `$`.
        target: String,
        /// Value to write (evaluated when the action runs).
        value: OpenUiValue,
    },
    /// `@Reset($a, $b, ...)` — restores declared defaults (`null` if none).
    Reset {
        /// State variable names including leading `$`.
        targets: Vec<String>,
    },
    /// `@Run(ref)` — executes a `Mutation` or re-fetches a `Query`.
    Run {
        /// Statement identifier of the query or mutation.
        target: String,
    },
    /// `@ToAssistant(message, context?)` — emits a `continue_conversation` event.
    ToAssistant {
        /// Human-friendly message sent to the host/model.
        message: String,
        /// Optional arbitrary context payload forwarded unchanged.
        context: Option<OpenUiValue>,
    },
    /// `@OpenUrl(url)` — emits an `open_url` event.
    OpenUrl {
        /// Target URL string.
        url: String,
    },
    /// `@CustomAction(args...)` — emits a custom library action event.
    Custom {
        /// Action name without leading `@`.
        name: String,
        /// Named parameter map keyed by schema param names.
        params: IndexMap<String, OpenUiValue>,
    },
}

/// Ordered sequence of action steps executed when a component triggers an action.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OpenUiActionPlan {
    /// Steps executed sequentially.
    pub steps: Vec<OpenUiActionStep>,
}

impl OpenUiActionPlan {
    /// Creates a single-step [`OpenUiActionPlan`].
    #[must_use]
    pub fn single(step: OpenUiActionStep) -> Self {
        Self { steps: vec![step] }
    }
}

/// Materialized `OpenUI` component node ready for rendering or serialization.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenUiElement {
    /// Component type name (for example `"Stack"`, `"Card"`, `"Button"`).
    pub component: String,
    /// Named props mapped from positional arguments in schema order.
    pub props: IndexMap<String, OpenUiValue>,
    /// Originating statement identifier (`"root"`, `"header"`, etc.), if bound.
    pub statement_id: Option<String>,
    /// Two-way state bindings `(prop_name -> $var_name)` attached to this node.
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub bindings: IndexMap<String, String>,
    /// True when any prop depended on `$state`, `Query`, or `Mutation` values.
    #[serde(default)]
    pub has_dynamic_props: bool,
}

impl OpenUiElement {
    /// Creates an [`OpenUiElement`] with the given component name and props.
    #[must_use]
    pub fn new(component: impl Into<String>, props: IndexMap<String, OpenUiValue>) -> Self {
        Self {
            component: component.into(),
            props,
            statement_id: None,
            bindings: IndexMap::new(),
            has_dynamic_props: false,
        }
    }

    /// Looks up a prop by name.
    #[must_use]
    pub fn prop(&self, name: &str) -> Option<&OpenUiValue> {
        self.props.get(name)
    }

    /// Looks up a string prop by name.
    #[must_use]
    pub fn prop_str(&self, name: &str) -> Option<&str> {
        self.props.get(name).and_then(OpenUiValue::as_str)
    }

    /// Looks up a numeric prop by name.
    #[must_use]
    pub fn prop_f64(&self, name: &str) -> Option<f64> {
        self.props.get(name).and_then(OpenUiValue::as_f64)
    }

    /// Looks up a boolean prop by name.
    #[must_use]
    pub fn prop_bool(&self, name: &str) -> Option<bool> {
        self.props.get(name).and_then(OpenUiValue::as_bool)
    }

    /// Looks up an array prop by name.
    #[must_use]
    pub fn prop_array(&self, name: &str) -> Option<&[OpenUiValue]> {
        self.props.get(name).and_then(OpenUiValue::as_array)
    }
}

/// Dynamically typed `OpenUI` Lang runtime value.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum OpenUiValue {
    /// JSON `null` / absent value.
    #[default]
    Null,
    /// Boolean literal (`true` / `false`).
    Bool(bool),
    /// Finite IEEE-754 number.
    Number(f64),
    /// UTF-8 string.
    String(String),
    /// Ordered value list.
    Array(Vec<OpenUiValue>),
    /// Insertion-ordered string-keyed map.
    Object(IndexMap<String, OpenUiValue>),
    /// Materialized UI component node.
    Element(Box<OpenUiElement>),
    /// Executable action plan (`@ToAssistant(...)`, `Action([...])`, etc.).
    Action(OpenUiActionPlan),
}

impl OpenUiValue {
    /// Returns `true` if `self` is [`OpenUiValue::Null`].
    #[must_use]
    pub const fn is_null(&self) -> bool {
        matches!(self, Self::Null)
    }

    /// Borrows string contents if this is [`OpenUiValue::String`].
    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    /// Returns numeric contents if this is [`OpenUiValue::Number`].
    #[must_use]
    pub const fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    /// Returns boolean contents if this is [`OpenUiValue::Bool`].
    #[must_use]
    pub const fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Borrows array elements if this is [`OpenUiValue::Array`].
    #[must_use]
    pub fn as_array(&self) -> Option<&[OpenUiValue]> {
        match self {
            Self::Array(items) => Some(items.as_slice()),
            _ => None,
        }
    }

    /// Borrows object fields if this is [`OpenUiValue::Object`].
    #[must_use]
    pub fn as_object(&self) -> Option<&IndexMap<String, OpenUiValue>> {
        match self {
            Self::Object(map) => Some(map),
            _ => None,
        }
    }

    /// Borrows element node if this is [`OpenUiValue::Element`].
    #[must_use]
    pub fn as_element(&self) -> Option<&OpenUiElement> {
        match self {
            Self::Element(el) => Some(el.as_ref()),
            _ => None,
        }
    }

    /// Borrows action plan if this is [`OpenUiValue::Action`].
    #[must_use]
    pub fn as_action(&self) -> Option<&OpenUiActionPlan> {
        match self {
            Self::Action(plan) => Some(plan),
            _ => None,
        }
    }

    /// `OpenUI` `toNumber` coercion (§3.1): numbers stay numbers, strings parse
    /// per ECMA-262 `ToNumber` (non-finite or invalid becomes `0.0`), `true` is
    /// `1.0`, everything else is `0.0`. `NaN` never appears.
    #[must_use]
    pub fn to_number(&self) -> f64 {
        match self {
            Self::Number(n) if n.is_finite() => {
                if *n == 0.0 {
                    0.0
                } else {
                    *n
                }
            }
            Self::Bool(true) => 1.0,
            Self::String(s) => js_parse_number(s).unwrap_or(0.0),
            _ => 0.0,
        }
    }

    /// `OpenUI` truthiness following ECMA-262 `ToBoolean` (§3.1).
    #[must_use]
    pub fn is_truthy(&self) -> bool {
        match self {
            Self::Null => false,
            Self::Bool(b) => *b,
            Self::Number(n) => *n != 0.0 && !n.is_nan(),
            Self::String(s) => !s.is_empty(),
            Self::Array(_) | Self::Object(_) | Self::Element(_) | Self::Action(_) => true,
        }
    }

    /// Formats a value as text for `+` string concatenation and display (§3.1–3.2).
    #[must_use]
    pub fn to_display_string(&self) -> String {
        match self {
            Self::Null => String::new(),
            Self::Bool(true) => String::from("true"),
            Self::Bool(false) => String::from("false"),
            Self::Number(n) => format_js_number(*n),
            Self::String(s) => s.clone(),
            Self::Array(items) => items
                .iter()
                .map(Self::to_display_string)
                .collect::<Vec<_>>()
                .join(","),
            Self::Object(_) | Self::Element(_) | Self::Action(_) => String::from("[object Object]"),
        }
    }

    /// ECMA-262 `IsLooselyEqual` (`==`) for `OpenUI` values (§3.1–3.2).
    #[must_use]
    pub fn loose_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Null, _) | (_, Self::Null) => false,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Number(a), Self::Number(b)) => a == b,
            (Self::String(a), Self::String(b)) => a == b,
            (Self::Bool(b), other) => Self::Number(if *b { 1.0 } else { 0.0 }).loose_eq(other),
            (other, Self::Bool(b)) => other.loose_eq(&Self::Number(if *b { 1.0 } else { 0.0 })),
            (Self::Number(a), Self::String(s)) | (Self::String(s), Self::Number(a)) => {
                js_parse_number(s).is_some_and(|b| *a == b)
            }
            (Self::Array(a), Self::Array(b)) => a == b,
            (Self::Object(a), Self::Object(b)) => a == b,
            (Self::Element(a), Self::Element(b)) => a == b,
            (Self::Action(a), Self::Action(b)) => a == b,
            _ => false,
        }
    }

    /// Returns `true` when `self` is empty per `OpenUI` §5.4 form validation rules
    /// (`null`, `""`, empty array, or empty object).
    #[must_use]
    pub fn is_empty_for_validation(&self) -> bool {
        match self {
            Self::Null => true,
            Self::String(s) => s.is_empty(),
            Self::Array(a) => a.is_empty(),
            Self::Object(o) => o.is_empty(),
            _ => false,
        }
    }

    /// Converts an [`OpenUiValue`] into a plain [`serde_json::Value`], formatting
    /// elements in the conformance-fixture `{ "type", "props" }` shape.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        match self {
            Self::Null => serde_json::Value::Null,
            Self::Bool(b) => serde_json::Value::Bool(*b),
            Self::Number(n) => {
                if !n.is_finite() {
                    serde_json::Value::Null
                } else if n.fract() == 0.0 && *n >= (i64::MIN as f64) && *n <= (i64::MAX as f64) {
                    serde_json::Value::Number(serde_json::Number::from(*n as i64))
                } else {
                    serde_json::Number::from_f64(*n)
                        .map_or(serde_json::Value::Null, serde_json::Value::Number)
                }
            }
            Self::String(s) => serde_json::Value::String(s.clone()),
            Self::Array(items) => {
                serde_json::Value::Array(items.iter().map(Self::to_json).collect())
            }
            Self::Object(map) => {
                let mut out = serde_json::Map::new();
                for (k, v) in map {
                    out.insert(k.clone(), v.to_json());
                }
                serde_json::Value::Object(out)
            }
            Self::Element(el) => {
                let mut props = serde_json::Map::new();
                for (k, v) in &el.props {
                    props.insert(k.clone(), v.to_json());
                }
                let mut out = serde_json::Map::new();
                out.insert(
                    String::from("type"),
                    serde_json::Value::String(el.component.clone()),
                );
                out.insert(String::from("props"), serde_json::Value::Object(props));
                serde_json::Value::Object(out)
            }
            Self::Action(plan) => serde_json::to_value(plan).unwrap_or(serde_json::Value::Null),
        }
    }

    /// Converts a [`serde_json::Value`] into an [`OpenUiValue`].
    #[must_use]
    pub fn from_json(value: &serde_json::Value) -> Self {
        match value {
            serde_json::Value::Null => Self::Null,
            serde_json::Value::Bool(b) => Self::Bool(*b),
            serde_json::Value::Number(n) => Self::Number(n.as_f64().unwrap_or(0.0)),
            serde_json::Value::String(s) => Self::String(s.clone()),
            serde_json::Value::Array(items) => {
                Self::Array(items.iter().map(Self::from_json).collect())
            }
            serde_json::Value::Object(map) => {
                let mut out = IndexMap::with_capacity(map.len());
                for (k, v) in map {
                    out.insert(k.clone(), Self::from_json(v));
                }
                Self::Object(out)
            }
        }
    }
}

/// Parses a string using ECMA-262 `ToNumber` rules (`""` -> `Some(0.0)`,
/// whitespace trimmed, optional `0x`/`0b`/`0o` or decimal float). Returns
/// `None` if the string is not a valid finite number.
#[must_use]
pub fn js_parse_number(raw: &str) -> Option<f64> {
    let s = raw.trim();
    if s.is_empty() {
        return Some(0.0);
    }
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u64::from_str_radix(hex, 16).ok().map(|v| v as f64);
    }
    if let Some(bin) = s.strip_prefix("0b").or_else(|| s.strip_prefix("0B")) {
        return u64::from_str_radix(bin, 2).ok().map(|v| v as f64);
    }
    if let Some(oct) = s.strip_prefix("0o").or_else(|| s.strip_prefix("0O")) {
        return u64::from_str_radix(oct, 8).ok().map(|v| v as f64);
    }
    let n: f64 = s.parse().ok()?;
    if n.is_finite() {
        Some(if n == 0.0 { 0.0 } else { n })
    } else {
        None
    }
}

/// Formats an `f64` matching JavaScript `Number::toString` for common numbers.
#[must_use]
pub fn format_js_number(n: f64) -> String {
    if !n.is_finite() {
        return String::from("0");
    }
    if n == 0.0 {
        return String::from("0");
    }
    if n.fract() == 0.0 && n.abs() < 1e15 {
        alloc::format!("{}", n as i64)
    } else {
        alloc::format!("{n}")
    }
}
