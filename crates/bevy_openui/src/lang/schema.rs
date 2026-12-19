//! Component library schema (`OpenUiLibrarySpec`), prop contracts, custom
//! function/action declarations, and JSON Schema (`library.json`) loader.

use alloc::{boxed::Box, format, string::String, sync::Arc, vec::Vec};
use core::fmt;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use crate::lang::value::OpenUiValue;

/// Reserved `OpenUI` keywords, statement calls, built-ins, and built-in actions (§1.3).
pub const RESERVED_NAMES: &[&str] = &[
    "true",
    "false",
    "null",
    "Query",
    "Mutation",
    "Action",
    "Count",
    "First",
    "Last",
    "Sum",
    "Avg",
    "Min",
    "Max",
    "Filter",
    "Sort",
    "Round",
    "Abs",
    "Floor",
    "Ceil",
    "Each",
    "Set",
    "Reset",
    "Run",
    "ToAssistant",
    "OpenUrl",
];

/// Expected runtime type for one positional prop or function/action parameter.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum OpenUiPropType {
    /// Accepts any value.
    Any,
    /// Accepts string values.
    String,
    /// Accepts numeric values.
    Number,
    /// Accepts boolean values.
    Bool,
    /// Accepts one of a fixed set of string literals.
    Enum(Vec<String>),
    /// Accepts an array whose elements match `inner`.
    Array(Box<OpenUiPropType>),
    /// Accepts an object map.
    Object,
    /// Accepts component instances (empty vec = any registered component).
    ComponentSlot(Vec<String>),
    /// Accepts an action expression (`@ToAssistant(...)`, `Action([...])`, etc.).
    Action,
    /// Two-way state-bindable prop (`$binding<T>`).
    Binding(Box<OpenUiPropType>),
}

impl OpenUiPropType {
    /// Formats a terse human/LLM-readable type signature for system prompts.
    #[must_use]
    pub fn signature(&self) -> String {
        match self {
            Self::Any => String::from("any"),
            Self::String => String::from("string"),
            Self::Number => String::from("number"),
            Self::Bool => String::from("boolean"),
            Self::Enum(vals) => vals
                .iter()
                .map(|v| format!("\"{v}\""))
                .collect::<Vec<_>>()
                .join(" | "),
            Self::Array(inner) => format!("{}[]", inner.signature()),
            Self::Object => String::from("object"),
            Self::ComponentSlot(allowed) if allowed.is_empty() => String::from("Component"),
            Self::ComponentSlot(allowed) if allowed.len() <= 3 => allowed.join(" | "),
            Self::ComponentSlot(_) => String::from("Component"),
            Self::Action => String::from("Action"),
            Self::Binding(inner) => format!("$binding<{}>", inner.signature()),
        }
    }

    /// Returns `true` if this prop accepts two-way `$var` binding.
    #[must_use]
    pub const fn is_bindable(&self) -> bool {
        matches!(self, Self::Binding(_))
    }

    /// Unwraps [`Self::Binding`] to the underlying value type.
    #[must_use]
    pub fn unwrapped(&self) -> &Self {
        match self {
            Self::Binding(inner) => inner.as_ref(),
            other => other,
        }
    }
}

/// Positional parameter specification for a component, function, or action.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenUiParamSpec {
    /// Prop name mapped from positional index.
    pub name: String,
    /// Expected value type.
    pub ty: OpenUiPropType,
    /// Whether the prop must be provided (and non-null unless defaulted).
    pub required: bool,
    /// Default value filled when absent or invalid.
    pub default: Option<OpenUiValue>,
    /// Optional short description for system prompt generation.
    pub description: Option<String>,
}

impl OpenUiParamSpec {
    /// Creates a required positional parameter.
    #[must_use]
    pub fn required(name: impl Into<String>, ty: OpenUiPropType) -> Self {
        Self {
            name: name.into(),
            ty,
            required: true,
            default: None,
            description: None,
        }
    }

    /// Creates an optional positional parameter.
    #[must_use]
    pub fn optional(name: impl Into<String>, ty: OpenUiPropType) -> Self {
        Self {
            name: name.into(),
            ty,
            required: false,
            default: None,
            description: None,
        }
    }

    /// Attaches a schema default value.
    #[must_use]
    pub fn with_default(mut self, default: OpenUiValue) -> Self {
        self.default = Some(default);
        self
    }

    /// Attaches a description for system prompt generation.
    #[must_use]
    pub fn with_description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }
}

/// Schema definition of one `OpenUI` component.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenUiComponentSpec {
    /// Component identifier (uppercase start, e.g. `"Card"`, `"Button"`).
    pub name: String,
    /// Ordered positional props (never reorder or remove for stored-UI compat).
    pub params: Vec<OpenUiParamSpec>,
    /// Optional description emitted into the system prompt.
    pub description: Option<String>,
    /// Optional UI category group name for prompt organization.
    pub group: Option<String>,
}

impl OpenUiComponentSpec {
    /// Creates a component spec with ordered positional parameters.
    #[must_use]
    pub fn new(name: impl Into<String>, params: Vec<OpenUiParamSpec>) -> Self {
        Self {
            name: name.into(),
            params,
            description: None,
            group: None,
        }
    }

    /// Adds a prompt description.
    #[must_use]
    pub fn with_description(mut self, desc: impl Into<String>) -> Self {
        self.description = Some(desc.into());
        self
    }

    /// Assigns a prompt grouping category (e.g. `"Layout"`, `"Controls"`).
    #[must_use]
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Formats the typed signature for LLM system prompts.
    #[must_use]
    pub fn prompt_signature(&self) -> String {
        let args = self
            .params
            .iter()
            .map(|p| {
                let opt = if p.required { "" } else { "?" };
                format!("{}{opt}: {}", p.name, p.ty.signature())
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("{}({args})", self.name)
    }

    /// Formats the terse diagnostic hint (`Signature: Name(a*, b). * marks required`).
    #[must_use]
    pub fn error_hint(&self) -> String {
        let args = self
            .params
            .iter()
            .map(|p| {
                if p.required {
                    format!("{}*", p.name)
                } else {
                    p.name.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        format!("Signature: {}({args}). * marks required", self.name)
    }
}

/// Pure synchronous custom `@Function` callback registered on a library (§3.6).
pub type OpenUiFunctionImpl =
    Arc<dyn Fn(&IndexMap<String, OpenUiValue>) -> Result<OpenUiValue, String> + Send + Sync>;

/// Schema + pure implementation of a custom library `@Function`.
#[derive(Clone)]
pub struct OpenUiFunctionSpec {
    /// Function name without leading `@`.
    pub name: String,
    /// Ordered positional parameters.
    pub params: Vec<OpenUiParamSpec>,
    /// Expected return value type.
    pub returns: OpenUiPropType,
    /// Optional description for prompt generation.
    pub description: Option<String>,
    /// Pure synchronous implementation.
    pub implementation: OpenUiFunctionImpl,
}

impl fmt::Debug for OpenUiFunctionSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OpenUiFunctionSpec")
            .field("name", &self.name)
            .field("params", &self.params)
            .field("returns", &self.returns)
            .finish()
    }
}

/// Schema of a custom host-handled `@Action` (§6.3).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenUiActionSpec {
    /// Action name without leading `@`.
    pub name: String,
    /// Ordered positional parameters.
    pub params: Vec<OpenUiParamSpec>,
    /// Optional description for prompt generation.
    pub description: Option<String>,
}

/// Schema of a host tool callable via `Query(...)` or `Mutation(...)`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenUiToolSpec {
    /// Case-sensitive tool name.
    pub name: String,
    /// Optional human/LLM description.
    pub description: Option<String>,
    /// Optional JSON schema of input arguments.
    pub input_schema: Option<serde_json::Value>,
    /// Optional JSON schema of return payload.
    pub output_schema: Option<serde_json::Value>,
    /// `true` when safe to invoke from `Query(...)` (read-only).
    pub read_only: bool,
}

/// Complete component, function, and action specification for an `OpenUI` library.
#[derive(Clone, Debug, Default)]
pub struct OpenUiLibrarySpec {
    /// Library identifier metadata (e.g. `"default"`).
    pub id: String,
    /// Semantic version metadata (e.g. `"1.0.0"`).
    pub version: String,
    /// Root component name used as fallback entry when `root` statement is absent (§2.2).
    pub root: Option<String>,
    /// Registered components keyed by component name in registration order.
    pub components: IndexMap<String, OpenUiComponentSpec>,
    /// Custom library `@` functions keyed by name without `@`.
    pub functions: IndexMap<String, OpenUiFunctionSpec>,
    /// Custom library `@` actions keyed by name without `@`.
    pub actions: IndexMap<String, OpenUiActionSpec>,
}

impl OpenUiLibrarySpec {
    /// Creates a new empty [`OpenUiLibrarySpec`].
    #[must_use]
    pub fn new(
        id: impl Into<String>,
        version: impl Into<String>,
        root: impl Into<Option<String>>,
    ) -> Self {
        Self {
            id: id.into(),
            version: version.into(),
            root: root.into(),
            components: IndexMap::new(),
            functions: IndexMap::new(),
            actions: IndexMap::new(),
        }
    }

    /// Adds or replaces a component specification.
    #[must_use]
    pub fn with_component(mut self, spec: OpenUiComponentSpec) -> Self {
        self.components.insert(spec.name.clone(), spec);
        self
    }

    /// Adds or replaces a custom `@Function`.
    #[must_use]
    pub fn with_function(mut self, spec: OpenUiFunctionSpec) -> Self {
        self.functions.insert(spec.name.clone(), spec);
        self
    }

    /// Adds or replaces a custom `@Action`.
    #[must_use]
    pub fn with_action(mut self, spec: OpenUiActionSpec) -> Self {
        self.actions.insert(spec.name.clone(), spec);
        self
    }

    /// Derives an extended library with added/replaced components and optional removals.
    #[must_use]
    pub fn extend(
        &self,
        add_components: impl IntoIterator<Item = OpenUiComponentSpec>,
        remove_components: &[&str],
    ) -> Self {
        let mut next = self.clone();
        for name in remove_components {
            next.components.shift_remove(*name);
        }
        for spec in add_components {
            next.components.insert(spec.name.clone(), spec);
        }
        next
    }

    /// Lists registered component names for diagnostic hints.
    #[must_use]
    pub fn available_components_hint(&self) -> String {
        let names = self
            .components
            .keys()
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        format!("Available components: {names}")
    }

    /// Loads an `OpenUI` 1.0 JSON `LibrarySpec` (such as `spec/fixtures/1.0/library.json`).
    pub fn from_library_json(raw: &str) -> Result<Self, String> {
        let doc: serde_json::Value =
            serde_json::from_str(raw).map_err(|err| format!("invalid library JSON: {err}"))?;
        let id = doc
            .get("id")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("library")
            .to_owned();
        let version = doc
            .get("version")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("1.0.0")
            .to_owned();
        let root = doc
            .get("root")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned);

        let mut lib = Self::new(id, version, root);
        let schema = doc.get("schema").unwrap_or(&doc);
        let defs = schema
            .get("$defs")
            .and_then(serde_json::Value::as_object)
            .cloned()
            .unwrap_or_default();

        if let Some(props) = schema
            .get("properties")
            .and_then(serde_json::Value::as_object)
        {
            for (comp_name, entry) in props {
                let def = resolve_def(entry, &defs).unwrap_or(entry);
                let spec = parse_component_schema(comp_name, def);
                lib.components.insert(spec.name.clone(), spec);
            }
        }
        Ok(lib)
    }
}

fn resolve_def<'a>(
    node: &'a serde_json::Value,
    defs: &'a serde_json::Map<String, serde_json::Value>,
) -> Option<&'a serde_json::Value> {
    let reference = node.get("$ref")?.as_str()?;
    let key = reference.strip_prefix("#/$defs/")?;
    defs.get(key)
}

fn parse_component_schema(name: &str, def: &serde_json::Value) -> OpenUiComponentSpec {
    let required_set: Vec<String> = def
        .get("required")
        .and_then(serde_json::Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(serde_json::Value::as_str)
                .map(ToOwned::to_owned)
                .collect()
        })
        .unwrap_or_default();

    let mut params = Vec::new();
    if let Some(props) = def.get("properties").and_then(serde_json::Value::as_object) {
        for (prop_name, prop_schema) in props {
            let ty = parse_prop_type(prop_schema);
            let required = required_set.iter().any(|r| r == prop_name);
            let default = prop_schema.get("default").map(OpenUiValue::from_json);
            let description = prop_schema
                .get("description")
                .and_then(serde_json::Value::as_str)
                .map(ToOwned::to_owned);
            params.push(OpenUiParamSpec {
                name: prop_name.clone(),
                ty,
                required,
                default,
                description,
            });
        }
    }

    OpenUiComponentSpec {
        name: name.to_owned(),
        params,
        description: def
            .get("description")
            .and_then(serde_json::Value::as_str)
            .map(ToOwned::to_owned),
        group: None,
    }
}

fn parse_prop_type(schema: &serde_json::Value) -> OpenUiPropType {
    if let Some(reference) = schema.get("$ref").and_then(serde_json::Value::as_str)
        && let Some(key) = reference.strip_prefix("#/$defs/")
    {
        if key == "ActionExpression" || key.ends_with("Action") {
            return OpenUiPropType::Action;
        }
        return OpenUiPropType::ComponentSlot(vec![key.to_owned()]);
    }
    if schema.get("x-openui-binding").is_some()
        || schema
            .get("x-reactive")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
    {
        let mut inner_schema = schema.clone();
        if let Some(obj) = inner_schema.as_object_mut() {
            obj.remove("x-openui-binding");
            obj.remove("x-reactive");
        }
        return OpenUiPropType::Binding(Box::new(parse_prop_type(&inner_schema)));
    }
    if let Some(any_of) = schema.get("anyOf").and_then(serde_json::Value::as_array) {
        let mut comp_refs = Vec::new();
        let mut all_refs = !any_of.is_empty();
        let mut has_action = false;
        for opt in any_of {
            if let Some(r) = opt.get("$ref").and_then(serde_json::Value::as_str)
                && let Some(key) = r.strip_prefix("#/$defs/")
            {
                if key == "ActionExpression" || key.ends_with("Action") {
                    has_action = true;
                } else {
                    comp_refs.push(key.to_owned());
                }
            } else {
                all_refs = false;
            }
        }
        if has_action && comp_refs.is_empty() {
            return OpenUiPropType::Action;
        }
        if all_refs && !comp_refs.is_empty() {
            return OpenUiPropType::ComponentSlot(comp_refs);
        }
    }
    if let Some(enum_vals) = schema.get("enum").and_then(serde_json::Value::as_array) {
        let vals: Vec<String> = enum_vals
            .iter()
            .filter_map(serde_json::Value::as_str)
            .map(ToOwned::to_owned)
            .collect();
        if !vals.is_empty() {
            return OpenUiPropType::Enum(vals);
        }
    }
    match schema.get("type").and_then(serde_json::Value::as_str) {
        Some("string") => OpenUiPropType::String,
        Some("number" | "integer") => OpenUiPropType::Number,
        Some("boolean") => OpenUiPropType::Bool,
        Some("array") => {
            let inner = schema
                .get("items")
                .map_or(OpenUiPropType::Any, parse_prop_type);
            OpenUiPropType::Array(Box::new(inner))
        }
        Some("object") => OpenUiPropType::Object,
        _ => OpenUiPropType::Any,
    }
}
