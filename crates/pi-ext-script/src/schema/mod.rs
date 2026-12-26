//! JSON Schema (draft 2020-12 subset) validation and JSON extraction from model answers.

mod check;
mod extract;
mod keywords;

pub use check::check_schema;
pub use extract::extract_json;

use crate::Json;
use crate::regex::Regex;
use std::collections::{HashMap, HashSet};

const MAX_DEPTH: usize = 256;

/// JSON Schema check; each error is "<json pointer>: <message>"; the root pointer is "/". Empty = valid.
pub fn validate(schema: &Json, value: &Json) -> Vec<String> {
    let mut v = Validator {
        root: schema,
        regexes: HashMap::new(),
        active_refs: HashSet::new(),
        depth: 0,
    };
    let mut path = Vec::new();
    let mut errors = Vec::new();
    v.check(schema, value, &mut path, &mut errors);
    errors
}

pub(crate) struct Validator<'s> {
    root: &'s Json,
    regexes: HashMap<String, Result<Regex, String>>,
    active_refs: HashSet<(String, String)>,
    depth: usize,
}

pub(crate) fn pointer(path: &[String]) -> String {
    let mut out = String::new();
    for seg in path {
        out.push('/');
        out.push_str(&seg.replace('~', "~0").replace('/', "~1"));
    }
    if out.is_empty() { "/".to_string() } else { out }
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(b) = u8::from_str_radix(s.get(i + 1..i + 3).unwrap_or(""), 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Resolves a local `$ref` (`#`, `#/$defs/x`, any JSON pointer into the root).
pub(crate) fn resolve_ref<'s>(root: &'s Json, reference: &str) -> Option<&'s Json> {
    let fragment = reference.strip_prefix('#')?;
    if fragment.is_empty() {
        return Some(root);
    }
    let fragment = percent_decode(fragment);
    if !fragment.starts_with('/') {
        return None;
    }
    let mut node = root;
    for seg in fragment[1..].split('/') {
        let key = seg.replace("~1", "/").replace("~0", "~");
        node = match node {
            Json::Object(map) => map.get(&key)?,
            Json::Array(items) => items.get(key.parse::<usize>().ok()?)?,
            _ => return None,
        };
    }
    Some(node)
}

pub(crate) fn json_eq(a: &Json, b: &Json) -> bool {
    match (a, b) {
        (Json::Number(x), Json::Number(y)) => x.as_f64() == y.as_f64(),
        (Json::Array(x), Json::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| json_eq(p, q))
        }
        (Json::Object(x), Json::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

pub(crate) fn type_name(v: &Json) -> &'static str {
    match v {
        Json::Null => "null",
        Json::Bool(_) => "boolean",
        Json::Number(_) => "number",
        Json::String(_) => "string",
        Json::Array(_) => "array",
        Json::Object(_) => "object",
    }
}

pub(crate) fn is_integer(v: &Json) -> bool {
    match v {
        Json::Number(n) => {
            n.is_i64()
                || n.is_u64()
                || n.as_f64()
                    .is_some_and(|f| f.is_finite() && f.fract() == 0.0)
        }
        _ => false,
    }
}

impl<'s> Validator<'s> {
    pub(crate) fn err(&self, path: &[String], errors: &mut Vec<String>, message: impl AsRef<str>) {
        errors.push(format!("{}: {}", pointer(path), message.as_ref()));
    }

    pub(crate) fn regex(&mut self, pattern: &str) -> &Result<Regex, String> {
        self.regexes
            .entry(pattern.to_string())
            .or_insert_with(|| Regex::with_flags(pattern, "u"))
    }

    pub(crate) fn check(
        &mut self,
        schema: &'s Json,
        value: &Json,
        path: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) {
        let map = match schema {
            Json::Bool(true) => return,
            Json::Bool(false) => return self.err(path, errors, "not allowed"),
            Json::Object(map) => map,
            _ => return,
        };
        if self.depth >= MAX_DEPTH {
            return self.err(path, errors, "schema nesting too deep");
        }
        self.depth += 1;
        if let Some(Json::String(reference)) = map.get("$ref") {
            self.check_ref(reference, value, path, errors);
        }
        self.check_keywords(map, value, path, errors);
        self.depth -= 1;
    }

    fn check_ref(
        &mut self,
        reference: &str,
        value: &Json,
        path: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) {
        let Some(target) = resolve_ref(self.root, reference) else {
            return self.err(path, errors, format!("cannot resolve $ref \"{reference}\""));
        };
        let key = (reference.to_string(), pointer(path));
        if !self.active_refs.insert(key.clone()) {
            return;
        }
        self.check(target, value, path, errors);
        self.active_refs.remove(&key);
    }

    /// Errors from `schema` against `value`, without touching the caller's list.
    pub(crate) fn errors_for(
        &mut self,
        schema: &'s Json,
        value: &Json,
        path: &mut Vec<String>,
    ) -> Vec<String> {
        let mut out = Vec::new();
        self.check(schema, value, path, &mut out);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pointer_rendering() {
        assert_eq!(pointer(&[]), "/");
        assert_eq!(pointer(&["a/b".into(), "0".into()]), "/a~1b/0");
        assert_eq!(percent_decode("a%20b"), "a b");
    }

    #[test]
    fn resolves_refs() {
        let root = json!({"$defs": {"a": {"type": "string"}}, "items": [1, 2]});
        assert_eq!(
            resolve_ref(&root, "#/$defs/a"),
            Some(&json!({"type": "string"}))
        );
        assert_eq!(resolve_ref(&root, "#/items/1"), Some(&json!(2)));
        assert_eq!(resolve_ref(&root, "#"), Some(&root));
        assert!(resolve_ref(&root, "#/nope").is_none());
        assert!(resolve_ref(&root, "http://x").is_none());
    }
}
