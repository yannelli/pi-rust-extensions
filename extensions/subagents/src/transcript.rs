//! A run's conversation from its pi session file, read again only from where the last read
//! stopped, for the observer.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::stream::summarize;

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    User(String),
    Assistant {
        text: String,
        thinking: String,
    },
    Tool(ToolItem),
    /// A custom message, such as a steering letter or a completion notice.
    Note {
        kind: String,
        text: String,
    },
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ToolItem {
    pub id: String,
    pub name: String,
    /// One line for the arguments.
    pub summary: String,
    /// The full arguments, pretty JSON.
    pub args: String,
    pub output: String,
    pub is_error: bool,
    pub done: bool,
}

/// A session file read so far.
#[derive(Debug, Default)]
pub struct Transcript {
    path: PathBuf,
    offset: u64,
    partial: Vec<u8>,
    pub items: Vec<Item>,
    tools: HashMap<String, usize>,
}

impl Transcript {
    pub fn new(path: &Path) -> Transcript {
        Transcript {
            path: path.to_owned(),
            ..Transcript::default()
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Reads the lines added since the last call; `true` when items changed.
    pub fn refresh(&mut self) -> bool {
        let Ok(mut file) = std::fs::File::open(&self.path) else {
            return false;
        };
        let len = file.metadata().map(|m| m.len()).unwrap_or(0);
        if len < self.offset {
            // The file was replaced: read it again from the start.
            *self = Transcript::new(&self.path.clone());
        }
        if len == self.offset {
            return false;
        }
        let mut bytes = Vec::new();
        if file.seek(SeekFrom::Start(self.offset)).is_err() || file.read_to_end(&mut bytes).is_err()
        {
            return false;
        }
        self.offset += bytes.len() as u64;
        self.partial.extend_from_slice(&bytes);
        let before = self.items.len();
        let mut changed = false;
        while let Some(end) = self.partial.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.partial.drain(..=end).collect();
            if let Ok(entry) = serde_json::from_slice::<Value>(&line) {
                changed |= self.apply(&entry);
            }
        }
        changed || self.items.len() != before
    }

    /// Adds one session entry; `true` when it changed the items.
    pub fn apply(&mut self, entry: &Value) -> bool {
        match entry["type"].as_str() {
            Some("message") => self.apply_message(&entry["message"]),
            Some("custom_message") => {
                let text = content_text(&entry["content"]);
                self.items.push(Item::Note {
                    kind: entry["customType"].as_str().unwrap_or("").to_owned(),
                    text,
                });
                true
            }
            _ => false,
        }
    }

    fn apply_message(&mut self, message: &Value) -> bool {
        match message["role"].as_str() {
            Some("user") => {
                self.items
                    .push(Item::User(content_text(&message["content"])));
                true
            }
            Some("assistant") => {
                let mut text = Vec::new();
                let mut thinking = Vec::new();
                let mut calls = Vec::new();
                for block in message["content"].as_array().into_iter().flatten() {
                    match block["type"].as_str() {
                        Some("text") => text.push(block["text"].as_str().unwrap_or("").to_owned()),
                        Some("thinking") => {
                            thinking.push(block["thinking"].as_str().unwrap_or("").to_owned())
                        }
                        Some("toolCall") => calls.push(block.clone()),
                        _ => {}
                    }
                }
                if let Value::String(plain) = &message["content"] {
                    text.push(plain.clone());
                }
                let text = text.join("\n");
                let thinking = thinking.join("\n");
                if !text.trim().is_empty() || !thinking.trim().is_empty() {
                    self.items.push(Item::Assistant { text, thinking });
                }
                for call in calls {
                    let id = call["id"].as_str().unwrap_or("").to_owned();
                    let args = &call["arguments"];
                    self.tools.insert(id.clone(), self.items.len());
                    self.items.push(Item::Tool(ToolItem {
                        id,
                        name: call["name"].as_str().unwrap_or("").to_owned(),
                        summary: summarize(args),
                        args: serde_json::to_string_pretty(args).unwrap_or_default(),
                        ..ToolItem::default()
                    }));
                }
                true
            }
            Some("toolResult") => {
                let id = message["toolCallId"].as_str().unwrap_or("");
                let output = content_text(&message["content"]);
                let is_error = message["isError"].as_bool().unwrap_or(false);
                match self.tools.get(id).and_then(|&i| self.items.get_mut(i)) {
                    Some(Item::Tool(tool)) => {
                        tool.output = output;
                        tool.is_error = is_error;
                        tool.done = true;
                    }
                    _ => self.items.push(Item::Tool(ToolItem {
                        id: id.to_owned(),
                        name: message["toolName"].as_str().unwrap_or("tool").to_owned(),
                        output,
                        is_error,
                        done: true,
                        ..ToolItem::default()
                    })),
                }
                true
            }
            _ => false,
        }
    }

    /// The indexes of tool items.
    pub fn tool_indexes(&self) -> Vec<usize> {
        let tools = self.items.iter().enumerate();
        tools
            .filter(|(_, item)| matches!(item, Item::Tool(_)))
            .map(|(i, _)| i)
            .collect()
    }
}

fn content_text(content: &Value) -> String {
    match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| match block["type"].as_str() {
                Some("text") => block["text"].as_str().map(str::to_owned),
                Some("image") => Some("[image]".to_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Write;

    #[test]
    fn reads_appended_entries_and_pairs_tool_results() {
        let path =
            std::env::temp_dir().join(format!("subagents-transcript-{}.jsonl", std::process::id()));
        let lines = [
            json!({"type": "session", "id": "s"}),
            json!({"type": "message", "message": {"role": "user", "content": "Find main"}}),
            json!({"type": "message", "message": {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "look"},
                {"type": "text", "text": "Searching."},
                {"type": "toolCall", "id": "t1", "name": "grep", "arguments": {"pattern": "fn main"}}
            ]}}),
        ];
        let mut file = std::fs::File::create(&path).unwrap();
        for line in &lines {
            writeln!(file, "{line}").unwrap();
        }
        write!(file, "{{\"type\":\"message\"").unwrap();
        let mut t = Transcript::new(&path);
        assert!(t.refresh());
        assert_eq!(t.items.len(), 3);
        assert!(
            matches!(&t.items[2], Item::Tool(tool) if tool.name == "grep" && !tool.done && tool.summary == "fn main")
        );
        writeln!(file, ",\"message\":{{\"role\":\"toolResult\",\"toolCallId\":\"t1\",\"content\":[{{\"type\":\"text\",\"text\":\"src/main.rs:1\"}}]}}}}").unwrap();
        assert!(t.refresh());
        assert!(
            matches!(&t.items[2], Item::Tool(tool) if tool.done && tool.output == "src/main.rs:1")
        );
        assert_eq!(t.tool_indexes(), [2]);
        assert!(!t.refresh());
        std::fs::remove_file(&path).unwrap();
    }
}
