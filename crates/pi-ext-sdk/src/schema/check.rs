//! [`check`], [`validate`], and [`sample`] of the schema subset.

use serde_json::{Value, json};

use super::{KEYWORDS, SUGGESTIONS, TYPES};

/// Checks that `schema` uses only the subset hosts draw, and that each `default` and `examples`
/// entry is valid for its own schema.
pub fn check(schema: &Value) -> Result<(), String> {
    check_at(schema, "")
}

fn check_at(schema: &Value, path: &str) -> Result<(), String> {
    let at = |message: String| format!("{}: {message}", if path.is_empty() { "/" } else { path });
    let map = schema
        .as_object()
        .ok_or_else(|| at("a schema must be an object".into()))?;
    for key in map.keys() {
        if !KEYWORDS.contains(&key.as_str()) {
            return Err(at(format!("unsupported keyword {key}")));
        }
    }
    match map.get("type") {
        None => {
            if !map.contains_key("anyOf") && !map.contains_key("const") && !map.contains_key("enum")
            {
                return Err(at("needs type, anyOf, const, or enum".into()));
            }
        }
        Some(Value::String(kind)) if TYPES.contains(&kind.as_str()) => {}
        Some(other) => return Err(at(format!("unsupported type {other}"))),
    }
    if let Some(help) = map.get("x-enumDescriptions") {
        let count = map.get("enum").and_then(Value::as_array).map(Vec::len);
        if help.as_array().map(Vec::len) != count {
            return Err(at(
                "x-enumDescriptions needs one entry per enum value".into()
            ));
        }
    }
    if let Some(kind) = map.get("x-suggest") {
        if !kind
            .as_str()
            .is_some_and(|kind| SUGGESTIONS.contains(&kind))
        {
            return Err(at(format!("unknown x-suggest {kind}")));
        }
    }
    if let Some(properties) = map.get("properties") {
        let properties = properties
            .as_object()
            .ok_or_else(|| at("properties must be an object".into()))?;
        for (name, child) in properties {
            check_at(child, &format!("{path}/{name}"))?;
        }
        if let Some(required) = map.get("required").and_then(Value::as_array) {
            for name in required {
                if !name
                    .as_str()
                    .is_some_and(|name| properties.contains_key(name))
                {
                    return Err(at(format!("required {name} is not a property")));
                }
            }
        }
    }
    if let Some(extra) = map.get("additionalProperties").filter(|v| v.is_object()) {
        check_at(extra, &format!("{path}/*"))?;
    }
    if let Some(items) = map.get("items") {
        check_at(items, &format!("{path}/[]"))?;
    }
    if let Some(variants) = map.get("anyOf") {
        let variants = variants
            .as_array()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| at("anyOf must be a non-empty array".into()))?;
        for (index, variant) in variants.iter().enumerate() {
            check_at(variant, &format!("{path}/anyOf{index}"))?;
        }
    }
    let mut known = Vec::new();
    if let Some(default) = map.get("default") {
        known.push(("default", default));
    }
    if let Some(examples) = map.get("examples").and_then(Value::as_array) {
        known.extend(examples.iter().map(|example| ("example", example)));
    }
    for (label, value) in known {
        if let Some(problem) = validate(schema, value).into_iter().next() {
            return Err(at(format!("{label} {value} is invalid: {problem}")));
        }
    }
    Ok(())
}

/// The problems of `value` against `schema`, each with a JSON pointer; empty when it is valid.
pub fn validate(schema: &Value, value: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    validate_at(schema, value, "", &mut problems);
    problems
}

fn type_matches(kind: &str, value: &Value) -> bool {
    match kind {
        "object" => value.is_object(),
        "array" => value.is_array(),
        "string" => value.is_string(),
        "boolean" => value.is_boolean(),
        "integer" => value.as_f64().is_some_and(|n| n.fract() == 0.0),
        "number" => value.is_number(),
        "null" => value.is_null(),
        _ => false,
    }
}

fn validate_at(schema: &Value, value: &Value, path: &str, problems: &mut Vec<String>) {
    let at = if path.is_empty() { "/" } else { path };
    let Some(map) = schema.as_object() else {
        return;
    };
    if let Some(variants) = map.get("anyOf").and_then(Value::as_array) {
        if !variants
            .iter()
            .any(|variant| validate(variant, value).is_empty())
        {
            problems.push(format!("{at}: matches none of the allowed shapes"));
            return;
        }
    }
    if let Some(kind) = map.get("type").and_then(Value::as_str) {
        if !type_matches(kind, value) {
            problems.push(format!("{at}: expected {kind}"));
            return;
        }
    }
    if let Some(constant) = map.get("const") {
        if constant != value {
            problems.push(format!("{at}: must be {constant}"));
        }
    }
    if let Some(choices) = map.get("enum").and_then(Value::as_array) {
        if !choices.contains(value) {
            let list: Vec<String> = choices.iter().map(Value::to_string).collect();
            problems.push(format!("{at}: must be one of {}", list.join(", ")));
        }
    }
    if let Some(number) = value.as_f64() {
        if let Some(min) = map.get("minimum").and_then(Value::as_f64) {
            if number < min {
                problems.push(format!("{at}: must be at least {min}"));
            }
        }
        if let Some(max) = map.get("maximum").and_then(Value::as_f64) {
            if number > max {
                problems.push(format!("{at}: must be at most {max}"));
            }
        }
    }
    if let Some(text) = value.as_str() {
        let length = text.chars().count() as u64;
        if let Some(min) = map.get("minLength").and_then(Value::as_u64) {
            if length < min {
                problems.push(format!("{at}: needs at least {min} characters"));
            }
        }
        if let Some(max) = map.get("maxLength").and_then(Value::as_u64) {
            if length > max {
                problems.push(format!("{at}: allows at most {max} characters"));
            }
        }
    }
    if let Some(items) = value.as_array() {
        if let Some(min) = map.get("minItems").and_then(Value::as_u64) {
            if (items.len() as u64) < min {
                problems.push(format!("{at}: needs at least {min} items"));
            }
        }
        if let Some(max) = map.get("maxItems").and_then(Value::as_u64) {
            if (items.len() as u64) > max {
                problems.push(format!("{at}: allows at most {max} items"));
            }
        }
        if map.get("uniqueItems") == Some(&Value::Bool(true)) {
            for (index, item) in items.iter().enumerate() {
                if items[..index].contains(item) {
                    problems.push(format!("{at}: {item} appears twice"));
                }
            }
        }
        if let Some(item_schema) = map.get("items") {
            for (index, item) in items.iter().enumerate() {
                validate_at(item_schema, item, &format!("{path}/{index}"), problems);
            }
        }
    }
    if let Some(object) = value.as_object() {
        let properties = map.get("properties").and_then(Value::as_object);
        if let Some(required) = map.get("required").and_then(Value::as_array) {
            for name in required.iter().filter_map(Value::as_str) {
                if !object.contains_key(name) {
                    problems.push(format!("{at}: {name} is required"));
                }
            }
        }
        for (key, child) in object {
            let child_path = format!("{path}/{key}");
            match properties.and_then(|p| p.get(key)) {
                Some(child_schema) => validate_at(child_schema, child, &child_path, problems),
                None => match map.get("additionalProperties") {
                    Some(Value::Bool(false)) => {
                        problems.push(format!("{child_path}: unknown key"));
                    }
                    Some(extra @ Value::Object(_)) => {
                        validate_at(extra, child, &child_path, problems);
                    }
                    _ => {}
                },
            }
        }
    }
}

/// A value with every property set: its `default`, else its first example, `const`, or enum
/// value. Feed it to the extension's parser to prove the schema and the parser agree. A string
/// with none of those is an error, because no generic text is valid for every parser. A map
/// without examples samples as `{}`.
pub fn sample(schema: &Value) -> Result<Value, String> {
    sample_at(schema, "")
}

fn sample_at(schema: &Value, path: &str) -> Result<Value, String> {
    let at = if path.is_empty() { "/" } else { path };
    let map = schema
        .as_object()
        .ok_or_else(|| format!("{at}: not a schema"))?;
    let given = map
        .get("default")
        .or_else(|| {
            map.get("examples")
                .and_then(Value::as_array)
                .and_then(|e| e.first())
        })
        .or_else(|| map.get("const"))
        .or_else(|| {
            map.get("enum")
                .and_then(Value::as_array)
                .and_then(|e| e.first())
        });
    let kind = map.get("type").and_then(Value::as_str);
    if kind == Some("object") && map.contains_key("properties") {
        // Properties sample even when the object has a default, so each one is exercised.
        let mut object = given
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        let properties = map
            .get("properties")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        for (name, child) in &properties {
            object.insert(name.clone(), sample_at(child, &format!("{path}/{name}"))?);
        }
        return Ok(Value::Object(object));
    }
    if let Some(value) = given {
        return Ok(value.clone());
    }
    if let Some(variants) = map.get("anyOf").and_then(Value::as_array) {
        let first = variants
            .first()
            .ok_or_else(|| format!("{at}: empty anyOf"))?;
        return sample_at(first, &format!("{path}/anyOf0"));
    }
    match kind {
        Some("object") => Ok(json!({})),
        Some("array") => {
            let items = map
                .get("items")
                .ok_or_else(|| format!("{at}: array without items"))?;
            Ok(json!([sample_at(items, &format!("{path}/[]"))?]))
        }
        Some("boolean") => Ok(json!(false)),
        Some("integer") | Some("number") => Ok(map.get("minimum").cloned().unwrap_or(json!(0))),
        Some("null") => Ok(Value::Null),
        _ => Err(format!(
            "{at}: a string needs a default, examples, or enum to sample"
        )),
    }
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
