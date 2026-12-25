//! Per-keyword validation rules.

use super::{Validator, is_integer, json_eq, type_name};
use crate::Json;
use serde_json::Map;

fn compact(v: &Json) -> String {
    let s = v.to_string();
    if s.chars().count() > 80 {
        let cut: String = s.chars().take(77).collect();
        format!("{cut}...")
    } else {
        s
    }
}

fn type_matches(name: &str, value: &Json) -> bool {
    match name {
        "integer" => is_integer(value),
        "number" => value.is_number(),
        other => type_name(value) == other,
    }
}

fn declared_type_fits(schema: &Json, value: &Json) -> bool {
    match schema.get("type") {
        Some(Json::String(t)) => type_matches(t, value),
        Some(Json::Array(ts)) => ts
            .iter()
            .filter_map(Json::as_str)
            .any(|t| type_matches(t, value)),
        _ => true,
    }
}

impl<'s> Validator<'s> {
    pub(super) fn check_keywords(
        &mut self,
        map: &'s Map<String, Json>,
        value: &Json,
        path: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) {
        if let Some(t) = map.get("type") {
            let names: Vec<&str> = match t {
                Json::String(s) => vec![s.as_str()],
                Json::Array(items) => items.iter().filter_map(Json::as_str).collect(),
                _ => Vec::new(),
            };
            if !names.is_empty() && !names.iter().any(|n| type_matches(n, value)) {
                self.err(path, errors, format!("expected {}", names.join(" or ")));
                return;
            }
        }
        if let Some(Json::Array(options)) = map.get("enum")
            && !options.iter().any(|o| json_eq(o, value))
        {
            let list: Vec<String> = options.iter().map(compact).collect();
            self.err(path, errors, format!("expected one of {}", list.join(", ")));
        }
        if let Some(c) = map.get("const")
            && !json_eq(c, value)
        {
            self.err(path, errors, format!("expected {}", compact(c)));
        }
        match value {
            Json::Number(n) => self.check_number(map, n.as_f64().unwrap_or(f64::NAN), path, errors),
            Json::String(s) => self.check_string(map, s, path, errors),
            Json::Array(items) => self.check_array(map, items, path, errors),
            Json::Object(obj) => self.check_object(map, obj, path, errors),
            _ => {}
        }
        self.check_combinators(map, value, path, errors);
    }

    fn check_number(
        &mut self,
        map: &Map<String, Json>,
        n: f64,
        path: &[String],
        errors: &mut Vec<String>,
    ) {
        let num = |k: &str| map.get(k).and_then(Json::as_f64);
        if let Some(m) = num("minimum")
            && n < m
        {
            self.err(path, errors, format!("expected >= {}", map["minimum"]));
        }
        if let Some(m) = num("maximum")
            && n > m
        {
            self.err(path, errors, format!("expected <= {}", map["maximum"]));
        }
        if let Some(m) = num("exclusiveMinimum")
            && n <= m
        {
            self.err(
                path,
                errors,
                format!("expected > {}", map["exclusiveMinimum"]),
            );
        }
        if let Some(m) = num("exclusiveMaximum")
            && n >= m
        {
            self.err(
                path,
                errors,
                format!("expected < {}", map["exclusiveMaximum"]),
            );
        }
        if let Some(m) = num("multipleOf")
            && m > 0.0
        {
            let q = n / m;
            if !q.is_finite() || (q - q.round()).abs() > 1e-9 {
                self.err(
                    path,
                    errors,
                    format!("expected a multiple of {}", map["multipleOf"]),
                );
            }
        }
    }

    fn check_string(
        &mut self,
        map: &Map<String, Json>,
        s: &str,
        path: &[String],
        errors: &mut Vec<String>,
    ) {
        let len = s.chars().count() as u64;
        if let Some(m) = map.get("minLength").and_then(Json::as_u64)
            && len < m
        {
            self.err(path, errors, format!("expected at least {m} characters"));
        }
        if let Some(m) = map.get("maxLength").and_then(Json::as_u64)
            && len > m
        {
            self.err(path, errors, format!("expected at most {m} characters"));
        }
        if let Some(Json::String(pattern)) = map.get("pattern") {
            let message = match self.regex(pattern) {
                Ok(re) => match re.captures_at(s, 0) {
                    Ok(Some(_)) => None,
                    Ok(None) => Some(format!(
                        "does not match pattern {}",
                        Json::String(pattern.clone())
                    )),
                    Err(e) => Some(e),
                },
                Err(e) => Some(format!("schema pattern is invalid: {e}")),
            };
            if let Some(m) = message {
                self.err(path, errors, m);
            }
        }
    }

    fn check_array(
        &mut self,
        map: &'s Map<String, Json>,
        items: &[Json],
        path: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) {
        let len = items.len() as u64;
        if let Some(m) = map.get("minItems").and_then(Json::as_u64)
            && len < m
        {
            self.err(path, errors, format!("expected at least {m} items"));
        }
        if let Some(m) = map.get("maxItems").and_then(Json::as_u64)
            && len > m
        {
            self.err(path, errors, format!("expected at most {m} items"));
        }
        if map.get("uniqueItems") == Some(&Json::Bool(true)) {
            'outer: for i in 0..items.len() {
                for j in i + 1..items.len() {
                    if json_eq(&items[i], &items[j]) {
                        self.err(path, errors, format!("items {i} and {j} are equal"));
                        break 'outer;
                    }
                }
            }
        }
        let mut start = 0;
        if let Some(Json::Array(prefix)) = map.get("prefixItems") {
            for (i, (schema, item)) in prefix.iter().zip(items).enumerate() {
                path.push(i.to_string());
                self.check(schema, item, path, errors);
                path.pop();
            }
            start = prefix.len();
        }
        if let Some(schema) = map.get("items") {
            for (i, item) in items.iter().enumerate().skip(start) {
                path.push(i.to_string());
                self.check(schema, item, path, errors);
                path.pop();
            }
        }
    }

    fn check_object(
        &mut self,
        map: &'s Map<String, Json>,
        obj: &Map<String, Json>,
        path: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) {
        let len = obj.len() as u64;
        if let Some(m) = map.get("minProperties").and_then(Json::as_u64)
            && len < m
        {
            self.err(path, errors, format!("expected at least {m} properties"));
        }
        if let Some(m) = map.get("maxProperties").and_then(Json::as_u64)
            && len > m
        {
            self.err(path, errors, format!("expected at most {m} properties"));
        }
        if let Some(Json::Array(required)) = map.get("required") {
            for name in required.iter().filter_map(Json::as_str) {
                if !obj.contains_key(name) {
                    self.err(
                        path,
                        errors,
                        format!("missing required property {}", Json::String(name.into())),
                    );
                }
            }
        }
        let props = map.get("properties").and_then(Json::as_object);
        let patterns = map.get("patternProperties").and_then(Json::as_object);
        let additional = map.get("additionalProperties");
        for (key, item) in obj {
            let mut matched = false;
            path.push(key.clone());
            if let Some(schema) = props.and_then(|p| p.get(key)) {
                matched = true;
                self.check(schema, item, path, errors);
            }
            for (pattern, schema) in patterns.into_iter().flatten() {
                let hit = match self.regex(pattern) {
                    Ok(re) => re.captures_at(key, 0).map(|m| m.is_some()),
                    Err(e) => Err(format!("schema pattern is invalid: {e}")),
                };
                match hit {
                    Ok(true) => {
                        matched = true;
                        self.check(schema, item, path, errors);
                    }
                    Ok(false) => {}
                    Err(e) => self.err(path, errors, e),
                }
            }
            if !matched {
                match additional {
                    Some(Json::Bool(false)) => {
                        path.pop();
                        self.err(
                            path,
                            errors,
                            format!("unexpected property {}", Json::String(key.clone())),
                        );
                        path.push(key.clone());
                    }
                    Some(schema) => self.check(schema, item, path, errors),
                    None => {}
                }
            }
            path.pop();
        }
    }

    fn closest(
        &mut self,
        schemas: &'s [Json],
        value: &Json,
        path: &mut Vec<String>,
    ) -> (usize, Vec<String>) {
        let mut valid = 0;
        let mut best: Option<((bool, usize), Vec<String>)> = None;
        for schema in schemas {
            let errs = self.errors_for(schema, value, path);
            if errs.is_empty() {
                valid += 1;
                continue;
            }
            // Prefer branches whose declared type fits: their errors say more about the value.
            let rank = (!declared_type_fits(schema, value), errs.len());
            if best.as_ref().is_none_or(|(r, _)| rank < *r) {
                best = Some((rank, errs));
            }
        }
        (valid, best.map(|(_, e)| e).unwrap_or_default())
    }

    fn check_combinators(
        &mut self,
        map: &'s Map<String, Json>,
        value: &Json,
        path: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) {
        if let Some(Json::Array(all)) = map.get("allOf") {
            for schema in all {
                self.check(schema, value, path, errors);
            }
        }
        if let Some(Json::Array(any)) = map.get("anyOf") {
            let (valid, best) = self.closest(any, value, path);
            if valid == 0 {
                self.err(path, errors, "does not match any schema in anyOf");
                errors.extend(best);
            }
        }
        if let Some(Json::Array(one)) = map.get("oneOf") {
            let (valid, best) = self.closest(one, value, path);
            if valid == 0 {
                self.err(path, errors, "does not match any schema in oneOf");
                errors.extend(best);
            } else if valid > 1 {
                self.err(
                    path,
                    errors,
                    format!("matches {valid} schemas in oneOf, expected exactly one"),
                );
            }
        }
        if let Some(schema) = map.get("not")
            && self.errors_for(schema, value, path).is_empty()
        {
            self.err(path, errors, "must not match the schema in not");
        }
        if let Some(cond) = map.get("if") {
            let branch = if self.errors_for(cond, value, path).is_empty() {
                map.get("then")
            } else {
                map.get("else")
            };
            if let Some(schema) = branch {
                self.check(schema, value, path, errors);
            }
        }
    }
}
