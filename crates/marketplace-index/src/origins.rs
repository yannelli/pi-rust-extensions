//! The packages that an extension was ported from or inspired by.

use serde_json::{Map, Value, json};

use crate::about::{checked_author, is_https_url};
use crate::catalog::{
    as_object, exact_npm_spec, is_version, optional_string, reject_unknown_keys, required_string,
};

const PORT_KEYS: [&str; 4] = ["package", "version", "author", "url"];
const INSPIRATION_KEYS: [&str; 3] = ["package", "author", "url"];

/// Adds `portedFrom` and `inspiredBy` to `extension`, each origin with the web page of its package.
pub fn add_origins(
    extension: &mut Value,
    entry: &Map<String, Value>,
    context: &str,
) -> Result<(), String> {
    for (key, known) in [
        ("portedFrom", &PORT_KEYS[..]),
        ("inspiredBy", &INSPIRATION_KEYS[..]),
    ] {
        let Some(origins) = entry.get(key) else {
            continue;
        };
        let context = format!("{context}: {key}");
        let origins = origins
            .as_array()
            .filter(|origins| !origins.is_empty())
            .ok_or_else(|| format!("{context} must be a non-empty array"))?;
        let origins: Result<Vec<Value>, String> = origins
            .iter()
            .map(|origin| checked_origin(origin, known, &context))
            .collect();
        extension[key] = Value::Array(origins?);
    }
    Ok(())
}

fn checked_origin(origin: &Value, known: &[&str], context: &str) -> Result<Value, String> {
    let fields = as_object(origin, context)?;
    reject_unknown_keys(fields, known, context)?;
    let package = required_string(fields, "package", context)?;
    if !exact_npm_spec(&format!("{package}@0.0.0")) {
        return Err(format!("{context}: invalid package {package:?}"));
    }
    let version = optional_string(fields, "version", context)?;
    if let Some(version) = version.filter(|version| !is_version(version)) {
        return Err(format!("{context}: invalid version {version:?}"));
    }
    let author = checked_author(fields.get("author").unwrap_or(&Value::Null), context)?;
    let url = match optional_string(fields, "url", context)? {
        Some(url) if is_https_url(url) => url.to_string(),
        Some(url) => return Err(format!("{context}: invalid url {url:?}")),
        None => npm_url(package, version),
    };
    let mut checked = json!({ "package": package, "author": author, "url": url });
    if let Some(version) = version {
        checked["version"] = json!(version);
    }
    Ok(checked)
}

fn npm_url(package: &str, version: Option<&str>) -> String {
    let page = format!("https://www.npmjs.com/package/{package}");
    version.map_or(page.clone(), |version| format!("{page}/v/{version}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn origins(entry: Value) -> Result<Value, String> {
        let mut extension = json!({});
        add_origins(&mut extension, entry.as_object().unwrap(), "goal")?;
        Ok(extension)
    }

    #[test]
    fn origins_link_the_npm_page_of_the_ported_version() {
        let ada = json!({ "name": "Ada", "handle": "ada" });
        let entry = json!({
            "portedFrom": [
                { "package": "@ada/goal", "version": "1.2.3", "author": ada },
                { "package": "old-goal", "author": ada, "url": "https://ada.dev/goal" },
            ],
            "inspiredBy": [{ "package": "pi-plan", "author": ada }],
        });
        assert_eq!(
            origins(entry).unwrap(),
            json!({
                "portedFrom": [
                    {
                        "package": "@ada/goal", "version": "1.2.3", "author": ada,
                        "url": "https://www.npmjs.com/package/@ada/goal/v/1.2.3",
                    },
                    { "package": "old-goal", "author": ada, "url": "https://ada.dev/goal" },
                ],
                "inspiredBy": [{
                    "package": "pi-plan", "author": ada,
                    "url": "https://www.npmjs.com/package/pi-plan",
                }],
            })
        );
        assert_eq!(origins(json!({})).unwrap(), json!({}));
    }

    #[test]
    fn rejects_incomplete_origins_and_parity_with_an_inspiration() {
        let ada = json!({ "name": "Ada" });
        for (key, origin, expected) in [
            (
                "portedFrom",
                json!({ "author": ada }),
                "package is required",
            ),
            (
                "portedFrom",
                json!({ "package": "goal" }),
                "author: expected a JSON object",
            ),
            (
                "portedFrom",
                json!({ "package": "a b", "author": ada }),
                "invalid package",
            ),
            (
                "portedFrom",
                json!({ "package": "goal", "version": "^1", "author": ada }),
                "invalid version",
            ),
            (
                "portedFrom",
                json!({ "package": "goal", "url": "http://x.dev", "author": ada }),
                "invalid url",
            ),
            (
                "portedFrom",
                json!({ "package": "goal", "url": "https://:1.2", "author": ada }),
                "invalid url",
            ),
            (
                "portedFrom",
                json!({ "package": "goal", "url": "https://x.dev:99999", "author": ada }),
                "invalid url",
            ),
            (
                "inspiredBy",
                json!({ "package": "goal", "author": { "name": "Ada", "handle": "a--b" } }),
                "invalid handle",
            ),
            (
                "inspiredBy",
                json!({ "package": "goal", "version": "1.0.0", "author": ada }),
                "unknown field \"version\"",
            ),
        ] {
            let error = origins(json!({ key: [origin] })).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        assert!(origins(json!({ "portedFrom": [] })).is_err());
    }
}
