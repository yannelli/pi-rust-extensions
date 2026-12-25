//! Finds the JSON value inside a free-form model answer.

use crate::Json;

/// The JSON value in a model answer: a ```json fenced block, else the whole trimmed text,
/// else the first balanced {...} or [...] that parses.
pub fn extract_json(text: &str) -> Option<Json> {
    fenced(text)
        .or_else(|| serde_json::from_str(text.trim()).ok())
        .or_else(|| balanced(text))
}

fn fenced(text: &str) -> Option<Json> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("```json") {
        let start = from + at + "```json".len();
        let body_start = match text[start..].find('\n') {
            Some(nl) if text[start..start + nl].trim().is_empty() => start + nl + 1,
            _ => start,
        };
        let end = text[body_start..].find("```")?;
        if let Ok(v) = serde_json::from_str(text[body_start..body_start + end].trim()) {
            return Some(v);
        }
        from = body_start + end + 3;
    }
    None
}

/// Byte index just past the bracket that closes the one at `start`, honoring JSON strings.
fn closing(bytes: &[u8], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    for (i, &b) in bytes.iter().enumerate().skip(start) {
        if in_string {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn balanced(text: &str) -> Option<Json> {
    let bytes = text.as_bytes();
    for (start, &b) in bytes.iter().enumerate() {
        if b != b'{' && b != b'[' {
            continue;
        }
        if let Some(end) = closing(bytes, start)
            && let Ok(v) = serde_json::from_str(&text[start..end])
        {
            return Some(v);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::extract_json;
    use serde_json::json;

    #[test]
    fn extraction_order() {
        assert_eq!(
            extract_json("Here:\n```json\n{\"a\": 1}\n```\nthanks"),
            Some(json!({"a": 1}))
        );
        assert_eq!(extract_json("  [1, 2] "), Some(json!([1, 2])));
        assert_eq!(
            extract_json("The answer is {\"ok\": true, \"s\": \"}\"} done"),
            Some(json!({"ok": true, "s": "}"}))
        );
        assert_eq!(extract_json("bad {nope} then [3]"), Some(json!([3])));
        assert_eq!(extract_json("```JSON\n{\"x\":2}```"), Some(json!({"x": 2})));
        assert_eq!(extract_json("no json here"), None);
        assert_eq!(
            extract_json("\"just a string\""),
            Some(json!("just a string"))
        );
    }
}
