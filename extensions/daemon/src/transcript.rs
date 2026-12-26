//! Short transcripts from pi session entries: the JSONL lines of a session file, or the entries of
//! `session.getBranch`. Both have `{ type: "message", message: { role, content } }`.

use std::io::{self, BufRead, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::proto::TranscriptItem;

const TEXT_MAX: usize = 4000;
/// A session file can be many megabytes; the tail holds the recent messages.
const TAIL_BYTES: u64 = 4 << 20;

/// The items of one entry; most entries give none or one.
pub fn items(entry: &Value) -> Vec<TranscriptItem> {
    if entry["type"] != "message" {
        return Vec::new();
    }
    let message = &entry["message"];
    let at = message["timestamp"].as_u64();
    let role = message["role"].as_str().unwrap_or("");
    let mut out = Vec::new();
    match role {
        "user" => {
            let text = text_of(&message["content"]);
            if !text.trim().is_empty() {
                out.push(item("user", &text, None, at));
            }
        }
        "assistant" => {
            let Some(blocks) = message["content"].as_array() else {
                return out;
            };
            let mut text = String::new();
            for block in blocks {
                match block["type"].as_str() {
                    Some("text") => {
                        if !text.is_empty() {
                            text.push_str("\n\n");
                        }
                        text.push_str(block["text"].as_str().unwrap_or(""));
                    }
                    Some("toolCall") => {
                        let name = block["name"].as_str().unwrap_or("tool");
                        out.push(item(
                            "tool",
                            &tool_summary(&block["arguments"]),
                            Some(name),
                            at,
                        ));
                    }
                    _ => {}
                }
            }
            if !text.trim().is_empty() {
                out.insert(0, item("assistant", &text, None, at));
            }
        }
        _ => {}
    }
    out
}

fn item(role: &str, text: &str, tool: Option<&str>, at: Option<u64>) -> TranscriptItem {
    let text = if text.chars().count() > TEXT_MAX {
        let cut: String = text.chars().take(TEXT_MAX).collect();
        format!("{cut}…")
    } else {
        text.to_owned()
    };
    TranscriptItem {
        role: role.to_owned(),
        text,
        tool: tool.map(str::to_owned),
        at,
    }
}

fn text_of(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b["type"] == "text")
            .filter_map(|b| b["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// `command`, `path`, `pattern`, or the first string argument of a tool call.
fn tool_summary(arguments: &Value) -> String {
    for key in [
        "command",
        "path",
        "file_path",
        "pattern",
        "query",
        "url",
        "task",
        "prompt",
    ] {
        if let Some(text) = arguments[key].as_str() {
            return crate::util::first_line(text, 160);
        }
    }
    arguments
        .as_object()
        .and_then(|map| map.values().find_map(Value::as_str))
        .map(|text| crate::util::first_line(text, 160))
        .unwrap_or_default()
}

/// The last `limit` items of entries in order.
pub fn from_entries<'a>(
    entries: impl Iterator<Item = &'a Value>,
    limit: usize,
) -> Vec<TranscriptItem> {
    let mut all: Vec<TranscriptItem> = entries.flat_map(items).collect();
    let skip = all.len().saturating_sub(limit);
    all.drain(..skip);
    all
}

/// The last `limit` items of a session file.
pub fn read_file(path: &Path, limit: usize) -> io::Result<Vec<TranscriptItem>> {
    let mut file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let start = len.saturating_sub(TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::with_capacity((len - start) as usize);
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    let mut lines = text.lines();
    if start > 0 {
        lines.next();
    }
    let entries: Vec<Value> = lines
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect();
    Ok(from_entries(entries.iter(), limit))
}

/// The first user prompt near the start of a session file.
pub fn first_prompt(path: &Path) -> Option<String> {
    let file = std::fs::File::open(path).ok()?;
    let lines = io::BufReader::new(file).lines().take(50);
    lines
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .flat_map(|entry| items(&entry))
        .find(|item| item.role == "user")
        .map(|item| item.text)
}

/// The file of the pi session with this id: `<agentDir>/sessions/*/*_<id>.jsonl`.
pub fn find_session_file(agent_dir: &Path, session_id: &str) -> Option<PathBuf> {
    let suffix = format!("_{session_id}.jsonl");
    let sessions = agent_dir.join("sessions");
    for dir in std::fs::read_dir(sessions).ok()?.flatten() {
        let Ok(files) = std::fs::read_dir(dir.path()) else {
            continue;
        };
        for file in files.flatten() {
            if file.file_name().to_string_lossy().ends_with(&suffix) {
                return Some(file.path());
            }
        }
    }
    None
}
