//! Starting a child with the parent's conversation: a copy of the parent's session file with a
//! new header, without the parent's unanswered tool call (the `subagent` call that starts the
//! child), as pi's `--fork` writes it.

use std::collections::HashSet;
use std::hash::{BuildHasher, Hasher};
use std::path::Path;

use serde_json::{Value, json};

pub fn fork_session(parent: &Path, target: &Path, cwd: &Path) -> std::io::Result<()> {
    let text = std::fs::read_to_string(parent)?;
    let mut entries: Vec<Value> = text
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] != "session")
        .collect();
    if entries.is_empty() {
        return Err(std::io::Error::other(format!(
            "the parent session {} has no entries",
            parent.display()
        )));
    }
    drop_unanswered_tail(&mut entries);
    let header = json!({
        "type": "session",
        "version": 3,
        "id": new_session_id(),
        "timestamp": iso_now(),
        "cwd": cwd.display().to_string(),
        "parentSession": parent.display().to_string(),
    });
    let mut out = header.to_string();
    out.push('\n');
    for entry in entries {
        out.push_str(&entry.to_string());
        out.push('\n');
    }
    if let Some(dir) = target.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(target, out)
}

/// Cuts the entries from the last assistant message whose tool calls have no results.
fn drop_unanswered_tail(entries: &mut Vec<Value>) {
    let answered: HashSet<String> = entries
        .iter()
        .filter(|e| e["message"]["role"] == "toolResult")
        .filter_map(|e| e["message"]["toolCallId"].as_str().map(str::to_owned))
        .collect();
    let cut = entries.iter().rposition(|entry| {
        let message = &entry["message"];
        message["role"] == "assistant"
            && message["content"].as_array().is_some_and(|blocks| {
                blocks.iter().any(|b| {
                    b["type"] == "toolCall"
                        && b["id"].as_str().is_some_and(|id| !answered.contains(id))
                })
            })
    });
    if let Some(cut) = cut {
        entries.truncate(cut);
    }
}

/// A session id in the shape of a UUID, from the clock and a random hasher seed.
pub fn new_session_id() -> String {
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    let a = hasher.finish();
    hasher.write_u64(a);
    let b = hasher.finish();
    let millis = (nanos / 1_000_000) as u64;
    format!(
        "{:08x}-{:04x}-7{:03x}-{:04x}-{:012x}",
        (millis >> 16) as u32,
        (millis & 0xffff) as u16,
        a & 0xfff,
        0x8000 | ((a >> 12) & 0x3fff),
        b & 0xffff_ffff_ffff
    )
}

/// The current UTC time as `2026-01-02T03:04:05.678Z`.
pub fn iso_now() -> String {
    let millis = crate::runs::now_ms() as i64;
    let seconds = millis.div_euclid(1000);
    let (days, rest) = (seconds.div_euclid(86_400), seconds.rem_euclid(86_400));
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60,
        millis.rem_euclid(1000)
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fork_copies_history_without_the_open_tool_call() {
        let dir = std::env::temp_dir().join(format!("subagents-fork-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let parent = dir.join("parent.jsonl");
        let lines = [
            json!({"type": "session", "id": "p", "cwd": "/w"}),
            json!({"type": "message", "id": "1", "message": {"role": "user", "content": "Fix it"}}),
            json!({"type": "message", "id": "2", "message": {"role": "assistant", "content": [{"type": "toolCall", "id": "a", "name": "read"}]}}),
            json!({"type": "message", "id": "3", "message": {"role": "toolResult", "toolCallId": "a", "content": "x"}}),
            json!({"type": "message", "id": "4", "message": {"role": "assistant", "content": [{"type": "toolCall", "id": "b", "name": "subagent"}]}}),
        ];
        let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
        std::fs::write(&parent, text).unwrap();
        let child = dir.join("child/session.jsonl");
        fork_session(&parent, &child, Path::new("/w")).unwrap();
        let out: Vec<Value> = std::fs::read_to_string(&child)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(out.len(), 4);
        assert_eq!(out[0]["type"], "session");
        assert_eq!(out[0]["parentSession"], parent.display().to_string());
        assert_ne!(out[0]["id"], "p");
        assert_eq!(out[3]["id"], "3");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ids_and_times_have_the_expected_shape() {
        let id = new_session_id();
        assert_eq!(id.len(), 36);
        assert!(id.chars().all(|c| c.is_ascii_hexdigit() || c == '-'));
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert!(iso_now().ends_with('Z'));
    }
}
