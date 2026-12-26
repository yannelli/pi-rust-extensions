//! Validation of a schema document itself.

use super::{pointer, resolve_ref};
use crate::Json;
use crate::regex::Regex;

const TYPES: [&str; 7] = [
    "null", "boolean", "object", "array", "number", "string", "integer",
];
const SUBSCHEMA: [&str; 9] = [
    "items",
    "additionalProperties",
    "not",
    "if",
    "then",
    "else",
    "contains",
    "propertyNames",
    "unevaluatedProperties",
];
const SCHEMA_MAPS: [&str; 4] = ["properties", "$defs", "definitions", "dependentSchemas"];
const SCHEMA_LISTS: [&str; 4] = ["prefixItems", "allOf", "anyOf", "oneOf"];
const COUNTS: [&str; 6] = [
    "minLength",
    "maxLength",
    "minItems",
    "maxItems",
    "minProperties",
    "maxProperties",
];
const BOUNDS: [&str; 4] = ["minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum"];
const MAX_DEPTH: usize = 256;

/// Errors in the schema itself (unknown type names, bad $ref, invalid regex pattern), as "<schema pointer>: <message>".
pub fn check_schema(schema: &Json) -> Vec<String> {
    let mut errors = Vec::new();
    let mut path = Vec::new();
    walk(schema, schema, &mut path, &mut errors);
    errors
}

fn push(errors: &mut Vec<String>, path: &[String], message: impl AsRef<str>) {
    errors.push(format!("{}: {}", pointer(path), message.as_ref()));
}

fn with<F: FnOnce(&mut Vec<String>)>(path: &mut Vec<String>, seg: &str, f: F) {
    path.push(seg.to_string());
    f(path);
    path.pop();
}

fn walk(root: &Json, schema: &Json, path: &mut Vec<String>, errors: &mut Vec<String>) {
    let map = match schema {
        Json::Bool(_) => return,
        Json::Object(map) => map,
        _ => return push(errors, path, "schema must be an object or boolean"),
    };
    if path.len() > MAX_DEPTH {
        return push(errors, path, "schema nesting too deep");
    }
    for (key, value) in map {
        path.push(key.clone());
        check_keyword(root, key, value, path, errors);
        path.pop();
    }
}

fn check_keyword(
    root: &Json,
    key: &str,
    value: &Json,
    path: &mut Vec<String>,
    errors: &mut Vec<String>,
) {
    match key {
        "type" => {
            let names: Vec<&Json> = match value {
                Json::Array(items) => items.iter().collect(),
                other => vec![other],
            };
            for name in names {
                match name.as_str() {
                    Some(n) if TYPES.contains(&n) => {}
                    Some(n) => push(
                        errors,
                        path,
                        format!("unknown type {}", Json::String(n.into())),
                    ),
                    None => push(errors, path, "type must be a string or array of strings"),
                }
            }
        }
        "$ref" => match value.as_str() {
            Some(r) if resolve_ref(root, r).is_some() => {}
            Some(r) => push(
                errors,
                path,
                format!("cannot resolve $ref {}", Json::String(r.into())),
            ),
            None => push(errors, path, "$ref must be a string"),
        },
        "pattern" => match value.as_str() {
            Some(p) => {
                if let Err(e) = Regex::with_flags(p, "u") {
                    push(errors, path, format!("invalid pattern: {e}"));
                }
            }
            None => push(errors, path, "pattern must be a string"),
        },
        "patternProperties" => match value.as_object() {
            Some(map) => {
                for (p, sub) in map {
                    with(path, p, |path| {
                        if let Err(e) = Regex::with_flags(p, "u") {
                            push(errors, path, format!("invalid pattern: {e}"));
                        }
                        walk(root, sub, path, errors);
                    });
                }
            }
            None => push(errors, path, "patternProperties must be an object"),
        },
        "required" => {
            if !value
                .as_array()
                .is_some_and(|a| a.iter().all(Json::is_string))
            {
                push(errors, path, "required must be an array of strings");
            }
        }
        "enum" => {
            if !value.is_array() {
                push(errors, path, "enum must be an array");
            }
        }
        "multipleOf" => {
            if !value.as_f64().is_some_and(|n| n > 0.0) {
                push(errors, path, "multipleOf must be a number greater than 0");
            }
        }
        k if SUBSCHEMA.contains(&k) => walk(root, value, path, errors),
        k if SCHEMA_MAPS.contains(&k) => match value.as_object() {
            Some(map) => {
                for (name, sub) in map {
                    with(path, name, |path| walk(root, sub, path, errors));
                }
            }
            None => push(errors, path, format!("{k} must be an object")),
        },
        k if SCHEMA_LISTS.contains(&k) => match value.as_array() {
            Some(list) if !list.is_empty() || k == "prefixItems" => {
                for (i, sub) in list.iter().enumerate() {
                    with(path, &i.to_string(), |path| walk(root, sub, path, errors));
                }
            }
            _ => push(errors, path, format!("{k} must be a non-empty array")),
        },
        k if COUNTS.contains(&k) => {
            if value.as_u64().is_none() {
                push(errors, path, format!("{k} must be a non-negative integer"));
            }
        }
        k if BOUNDS.contains(&k) && !value.is_number() => {
            push(errors, path, format!("{k} must be a number"))
        }
        _ => {}
    }
}
