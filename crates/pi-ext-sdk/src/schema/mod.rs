//! The JSON Schema subset of `--describe` settings: a builder, a check that a schema stays in the
//! subset, a validator, and a sample value that tests feed to an extension's own parser.

use serde_json::{Map, Value, json};

mod check;

pub use check::{check, sample, validate};

/// Keywords a host can draw. `pattern` is checked by hosts, not by [`validate`].
pub(crate) const KEYWORDS: &[&str] = &[
    "type",
    "title",
    "description",
    "default",
    "examples",
    "enum",
    "const",
    "minimum",
    "maximum",
    "minLength",
    "maxLength",
    "pattern",
    "items",
    "minItems",
    "maxItems",
    "uniqueItems",
    "properties",
    "required",
    "additionalProperties",
    "anyOf",
    "deprecated",
    "readOnly",
    "x-enumDescriptions",
    "x-suggest",
    "x-multiline",
    "x-secret",
];

pub(crate) const TYPES: &[&str] = &[
    "object", "array", "string", "boolean", "integer", "number", "null",
];

/// What a string field can offer as suggestions: `model` (`provider/id`), `tool`, `skill`,
/// `mcpServer`, `subagent`, `extension`, `path`, `command` (a slash command name), `thinking`.
pub const SUGGESTIONS: &[&str] = &[
    "model",
    "tool",
    "skill",
    "mcpServer",
    "subagent",
    "extension",
    "path",
    "command",
    "thinking",
];

/// A schema under construction. `Value::from(schema)` or [`Schema::into_value`] finishes it.
#[derive(Debug, Clone, PartialEq)]
pub struct Schema(Map<String, Value>);

impl Schema {
    fn of_type(kind: &str) -> Self {
        let mut map = Map::new();
        map.insert("type".into(), json!(kind));
        Self(map)
    }

    /// An object with named properties; add them with [`Schema::prop`]. Unknown keys are allowed
    /// unless [`Schema::closed`] says otherwise, as most parsers ignore them.
    pub fn object() -> Self {
        let mut schema = Self::of_type("object");
        schema.0.insert("properties".into(), json!({}));
        schema
    }

    /// An object whose keys are free and whose values all follow `values`.
    pub fn map(values: Schema) -> Self {
        let mut schema = Self::of_type("object");
        schema
            .0
            .insert("additionalProperties".into(), values.into_value());
        schema
    }

    pub fn string() -> Self {
        Self::of_type("string")
    }

    pub fn boolean() -> Self {
        Self::of_type("boolean")
    }

    pub fn integer() -> Self {
        Self::of_type("integer")
    }

    pub fn number() -> Self {
        Self::of_type("number")
    }

    pub fn null() -> Self {
        Self::of_type("null")
    }

    pub fn array(items: Schema) -> Self {
        let mut schema = Self::of_type("array");
        schema.0.insert("items".into(), items.into_value());
        schema
    }

    /// A string that is one of `values`.
    pub fn choice(values: &[&str]) -> Self {
        Self::string().set("enum", json!(values))
    }

    /// A string that is one of the values, each with a short explanation.
    pub fn choice_described(values: &[(&str, &str)]) -> Self {
        let names: Vec<&str> = values.iter().map(|(value, _)| *value).collect();
        let help: Vec<&str> = values.iter().map(|(_, help)| *help).collect();
        Self::choice(&names).set("x-enumDescriptions", json!(help))
    }

    /// Exactly `value`, for one arm of [`Schema::any_of`] such as `false` for "off".
    pub fn constant(value: impl Into<Value>) -> Self {
        let mut map = Map::new();
        map.insert("const".into(), value.into());
        Self(map)
    }

    /// One of several shapes, such as a number or `false`.
    pub fn any_of(variants: impl IntoIterator<Item = Schema>) -> Self {
        let variants: Vec<Value> = variants.into_iter().map(Schema::into_value).collect();
        let mut map = Map::new();
        map.insert("anyOf".into(), Value::Array(variants));
        Self(map)
    }

    fn set(mut self, key: &str, value: Value) -> Self {
        self.0.insert(key.to_owned(), value);
        self
    }

    pub fn title(self, title: &str) -> Self {
        self.set("title", json!(title))
    }

    pub fn describe(self, description: &str) -> Self {
        self.set("description", json!(description))
    }

    /// The value the extension uses when the key is absent.
    pub fn default(self, value: impl Into<Value>) -> Self {
        self.set("default", value.into())
    }

    /// Valid values to show as hints; [`sample`] uses the first one.
    pub fn examples(self, values: impl IntoIterator<Item = Value>) -> Self {
        self.set("examples", Value::Array(values.into_iter().collect()))
    }

    pub fn min(self, minimum: impl Into<Value>) -> Self {
        self.set("minimum", minimum.into())
    }

    pub fn max(self, maximum: impl Into<Value>) -> Self {
        self.set("maximum", maximum.into())
    }

    pub fn min_length(self, length: u64) -> Self {
        self.set("minLength", json!(length))
    }

    pub fn max_length(self, length: u64) -> Self {
        self.set("maxLength", json!(length))
    }

    /// An ECMAScript regular expression the whole string must match.
    pub fn pattern(self, pattern: &str) -> Self {
        self.set("pattern", json!(pattern))
    }

    pub fn min_items(self, count: u64) -> Self {
        self.set("minItems", json!(count))
    }

    pub fn max_items(self, count: u64) -> Self {
        self.set("maxItems", json!(count))
    }

    pub fn unique(self) -> Self {
        self.set("uniqueItems", json!(true))
    }

    /// Adds a property to an object schema, in order.
    pub fn prop(mut self, name: &str, schema: Schema) -> Self {
        let properties = self
            .0
            .entry("properties")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .expect("properties is an object");
        properties.insert(name.to_owned(), schema.into_value());
        self
    }

    pub fn required(self, names: &[&str]) -> Self {
        self.set("required", json!(names))
    }

    /// Unknown keys are an error.
    pub fn closed(self) -> Self {
        self.set("additionalProperties", json!(false))
    }

    /// Where a host finds suggestions for a string; one of [`SUGGESTIONS`].
    pub fn suggest(self, kind: &str) -> Self {
        self.set("x-suggest", json!(kind))
    }

    /// Long text: a host shows a text area.
    pub fn multiline(self) -> Self {
        self.set("x-multiline", json!(true))
    }

    /// A secret such as an API key: a host hides it until asked.
    pub fn secret(self) -> Self {
        self.set("x-secret", json!(true))
    }

    /// Still read, but replaced by another key.
    pub fn deprecated(self) -> Self {
        self.set("deprecated", json!(true))
    }

    /// The extension writes this key itself; a host shows it without an editor.
    pub fn read_only(self) -> Self {
        self.set("readOnly", json!(true))
    }

    pub fn into_value(self) -> Value {
        Value::Object(self.0)
    }
}

impl From<Schema> for Value {
    fn from(schema: Schema) -> Self {
        schema.into_value()
    }
}
