//! Folds the child's `--mode json` event stream into run progress.

use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub summary: String,
    pub done: bool,
    pub is_error: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
    pub cost: f64,
}

impl Usage {
    pub fn plus(&self, other: &Usage) -> Usage {
        Usage {
            input: self.input + other.input,
            output: self.output + other.output,
            cache_read: self.cache_read + other.cache_read,
            cache_write: self.cache_write + other.cache_write,
            cost: self.cost + other.cost,
        }
    }

    pub fn tokens(&self) -> u64 {
        self.input + self.output + self.cache_read + self.cache_write
    }

    /// The usage of one message (`message.usage`).
    pub fn of_message(usage: &Value) -> Usage {
        let n = |key: &str| usage[key].as_u64().unwrap_or(0);
        Usage {
            input: n("input"),
            output: n("output"),
            cache_read: n("cacheRead"),
            cache_write: n("cacheWrite"),
            cost: usage["cost"]["total"]
                .as_f64()
                .or_else(|| usage["cost"].as_f64())
                .unwrap_or(0.0),
        }
    }

    /// A `usage` object from tool details, with plain token fields.
    pub fn of_details(usage: &Value) -> Usage {
        serde_json::from_value(usage.clone()).unwrap_or_default()
    }
}

/// A subagent the child started, as its `subagent` results report it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChildRun {
    pub id: String,
    pub agent: String,
    pub status: String,
    /// The child's usage including its own children.
    pub usage: Usage,
    pub session_file: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Progress {
    pub turns: u32,
    /// Turns that ended.
    pub turns_done: u32,
    pub tools: Vec<ToolCall>,
    /// Text of the assistant message in progress, or of the last one.
    pub text: String,
    pub final_text: Option<String>,
    pub error: Option<String>,
    pub usage: Usage,
    /// Tokens of the last model call: its prompt and answer.
    pub context_tokens: u64,
    pub model: Option<String>,
    pub settled: bool,
    /// The `details` of the last successful child `todo` or `todo_tree` call.
    pub todo: Option<Value>,
    /// The message of a `run_limit` event.
    pub limit: Option<String>,
    /// The value of the `output` event of `--output-schema`.
    pub structured: Option<Value>,
    pub children: Vec<ChildRun>,
    /// The usage of all children, summed.
    pub nested: Usage,
    pub verify: Option<crate::gates::VerifyResult>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    None,
    Changed,
    /// A successful child `todo` or `todo_tree` call; holds its result `details`.
    Todo(Value),
    /// An assistant message ended; holds its usage.
    Message(Usage),
    /// A turn ended; holds the number of ended turns.
    Turn(u32),
}

impl Progress {
    pub fn apply_line(&mut self, line: &str) -> Effect {
        match serde_json::from_str::<Value>(line.trim()) {
            Ok(event) => self.apply(&event),
            Err(_) => Effect::None,
        }
    }

    pub fn apply(&mut self, event: &Value) -> Effect {
        let kind = event.get("type").and_then(Value::as_str).unwrap_or("");
        match kind {
            "turn_start" => self.turns += 1,
            "turn_end" => {
                self.turns_done += 1;
                return Effect::Turn(self.turns_done);
            }
            "message_start" if role(&event["message"]) == "assistant" => self.text.clear(),
            "message_update" => {
                let update = &event["assistantMessageEvent"];
                if update["type"] != "text_delta" {
                    return Effect::None;
                }
                self.text.push_str(update["delta"].as_str().unwrap_or(""));
            }
            "message_end" if role(&event["message"]) == "assistant" => {
                return Effect::Message(self.end_message(&event["message"]));
            }
            "message_end" if event["message"]["customType"].is_string() => {
                return self.end_custom(&event["message"]);
            }
            "tool_execution_start" => self.tools.push(ToolCall {
                id: str_of(event, "toolCallId"),
                name: str_of(event, "toolName"),
                summary: summarize(&event["args"]),
                done: false,
                is_error: false,
            }),
            "tool_execution_end" => return self.end_tool(event),
            "agent_end" => {
                let messages = event["messages"].as_array().cloned().unwrap_or_default();
                let last = messages.iter().rev().find(|m| role(m) == "assistant");
                if let Some(text) = last.map(message_text).filter(|t| !t.is_empty()) {
                    self.final_text = Some(text);
                }
            }
            "agent_settled" => self.settled = true,
            "run_limit" => {
                let message = event["message"]
                    .as_str()
                    .unwrap_or("stopped at a run limit");
                self.limit = Some(message.to_owned());
            }
            "output" => self.structured = Some(event["value"].clone()),
            _ => return Effect::None,
        }
        Effect::Changed
    }

    fn end_message(&mut self, message: &Value) -> Usage {
        self.text = message_text(message);
        if !self.text.is_empty() {
            self.final_text = Some(self.text.clone());
        }
        let stop = message["stopReason"].as_str().unwrap_or("");
        if stop == "error" || stop == "aborted" {
            let reason = message["errorMessage"].as_str().unwrap_or(stop);
            self.error = Some(reason.to_owned());
        } else {
            self.error = None;
        }
        let usage = Usage::of_message(&message["usage"]);
        self.usage = self.usage.plus(&usage);
        if usage.tokens() > 0 {
            self.context_tokens = usage.tokens();
        }
        if let (Some(provider), Some(model)) =
            (message["provider"].as_str(), message["model"].as_str())
        {
            self.model = Some(format!("{provider}/{model}"));
        }
        usage
    }

    /// A `subagent-notify` message reports the child's background children.
    fn end_custom(&mut self, message: &Value) -> Effect {
        if message["customType"] != crate::actions::NOTIFY_TYPE {
            return Effect::None;
        }
        self.merge_children(&message["details"]["runs"]);
        Effect::Changed
    }

    fn end_tool(&mut self, event: &Value) -> Effect {
        let id = str_of(event, "toolCallId");
        let is_error = event["isError"].as_bool().unwrap_or(false);
        if let Some(call) = self.tools.iter_mut().rev().find(|call| call.id == id) {
            call.done = true;
            call.is_error = is_error;
        }
        let details = &event["result"]["details"];
        match event["toolName"].as_str() {
            Some("todo" | "todo_tree") if !is_error && details.is_object() => {
                self.todo = Some(details.clone());
                return Effect::Todo(details.clone());
            }
            Some("subagent") => self.merge_children(&details["runs"]),
            _ => {}
        }
        Effect::Changed
    }

    /// Adds or updates the child runs in `runs` (the `runs` of `subagent` details) and sums their
    /// usage again.
    fn merge_children(&mut self, runs: &Value) {
        for run in runs.as_array().into_iter().flatten() {
            let Some(id) = run["id"].as_str() else {
                continue;
            };
            let usage = if run["totalUsage"].is_object() {
                Usage::of_details(&run["totalUsage"])
            } else {
                Usage::of_details(&run["usage"])
            };
            let child = ChildRun {
                id: id.to_owned(),
                agent: run["agent"].as_str().unwrap_or("").to_owned(),
                status: run["status"].as_str().unwrap_or("").to_owned(),
                usage,
                session_file: run["sessionFile"].as_str().unwrap_or("").to_owned(),
            };
            match self.children.iter_mut().find(|c| c.id == id) {
                Some(known) => *known = child,
                None => self.children.push(child),
            }
        }
        self.nested = self
            .children
            .iter()
            .fold(Usage::default(), |sum, child| sum.plus(&child.usage));
    }

    /// The answer of the run: the structured output when there is one, else the last text.
    pub fn output(&self) -> String {
        if let Some(value) = &self.structured {
            return serde_json::to_string_pretty(value).unwrap_or_default();
        }
        self.final_text.clone().unwrap_or_else(|| self.text.clone())
    }

    /// The tool call that runs now.
    pub fn current_tool(&self) -> Option<&ToolCall> {
        self.tools.last().filter(|call| !call.done)
    }
}

fn role(message: &Value) -> &str {
    message["role"].as_str().unwrap_or("")
}

fn str_of(event: &Value, key: &str) -> String {
    event[key].as_str().unwrap_or("").to_owned()
}

pub fn message_text(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|block| block["type"] == "text")
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// Done and total tasks of a child's `todo` or `todo_tree` details, and the task in progress.
/// Deleted tasks do not count; with `parentId`s (Todo Tree) only leaves count.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TodoProgress {
    pub done: usize,
    pub total: usize,
    pub current: Option<String>,
}

pub fn todo_progress(details: &Value) -> Option<TodoProgress> {
    let tasks = details["tasks"].as_array()?;
    let live: Vec<&Value> = tasks.iter().filter(|t| t["status"] != "deleted").collect();
    let parents: std::collections::HashSet<u64> =
        live.iter().filter_map(|t| t["parentId"].as_u64()).collect();
    let leaves: Vec<&&Value> = live
        .iter()
        .filter(|t| t["id"].as_u64().is_none_or(|id| !parents.contains(&id)))
        .collect();
    if leaves.is_empty() {
        return None;
    }
    let current = leaves
        .iter()
        .find(|t| t["status"] == "in_progress")
        .and_then(|t| t["subject"].as_str().or_else(|| t["activeForm"].as_str()))
        .map(str::to_owned);
    Some(TodoProgress {
        done: leaves.iter().filter(|t| t["status"] == "completed").count(),
        total: leaves.len(),
        current,
    })
}

/// One short line for tool arguments: the path, command, or pattern when present.
pub fn summarize(args: &Value) -> String {
    let keys = [
        "path",
        "file_path",
        "command",
        "pattern",
        "query",
        "url",
        "task",
        "action",
    ];
    let text = keys
        .iter()
        .find_map(|key| args.get(*key).and_then(Value::as_str))
        .map(str::to_owned)
        .unwrap_or_else(|| match args {
            Value::Object(map) if map.is_empty() => String::new(),
            Value::Null => String::new(),
            other => other.to_string(),
        });
    let line = text.lines().next().unwrap_or("").to_owned();
    if line.chars().count() > 80 {
        let cut: String = line.chars().take(79).collect();
        format!("{cut}\u{2026}")
    } else {
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn usage_context_limits_and_output_fold_in() {
        let mut p = Progress::default();
        let usage = json!({"input": 100, "output": 20, "cacheRead": 900, "cacheWrite": 0, "cost": {"total": 0.01}});
        let effect = p.apply(&json!({"type": "message_end", "message": {"role": "assistant", "content": "hi", "usage": usage}}));
        assert_eq!(
            effect,
            Effect::Message(Usage {
                input: 100,
                output: 20,
                cache_read: 900,
                cache_write: 0,
                cost: 0.01
            })
        );
        assert_eq!(p.context_tokens, 1020);
        assert_eq!(p.apply(&json!({"type": "turn_end"})), Effect::Turn(1));
        p.apply(&json!({"type": "run_limit", "message": "stopped after 3 turns (--max-turns)"}));
        assert_eq!(
            p.limit.as_deref(),
            Some("stopped after 3 turns (--max-turns)")
        );
        p.apply(&json!({"type": "output", "value": {"ok": true}}));
        assert!(p.output().contains("\"ok\": true"));
    }

    #[test]
    fn todo_progress_counts_leaves_and_names_the_current_task() {
        let flat = json!({ "tasks": [
            { "id": 1, "subject": "Scan", "status": "completed" },
            { "id": 2, "subject": "Fix", "status": "in_progress" },
            { "id": 3, "subject": "Old", "status": "deleted" }
        ]});
        assert_eq!(
            todo_progress(&flat),
            Some(TodoProgress {
                done: 1,
                total: 2,
                current: Some("Fix".into())
            })
        );
        let tree = json!({ "tasks": [
            { "id": 1, "subject": "Feature", "status": "in_progress" },
            { "id": 2, "parentId": 1, "subject": "CLI", "status": "completed" },
            { "id": 3, "parentId": 1, "subject": "UI", "status": "pending" }
        ]});
        assert_eq!(
            todo_progress(&tree).map(|p| (p.done, p.total)),
            Some((1, 2))
        );
        assert_eq!(todo_progress(&json!({ "tasks": [] })), None);
    }

    #[test]
    fn nested_subagent_results_roll_up() {
        let mut p = Progress::default();
        let details = json!({"runs": [
            {"id": "c1", "agent": "explore", "status": "completed", "usage": {"input": 10, "output": 5, "cost": 0.5}},
            {"id": "c2", "agent": "build", "status": "running", "totalUsage": {"input": 7, "output": 3, "cost": 0.25}}
        ]});
        p.apply(&json!({"type": "tool_execution_end", "toolName": "subagent", "toolCallId": "t", "result": {"details": details}}));
        assert_eq!(p.children.len(), 2);
        assert_eq!(p.nested.input, 17);
        let notify = json!({"type": "message_end", "message": {"role": "custom", "customType": "subagent-notify",
            "details": {"runs": [{"id": "c2", "agent": "build", "status": "completed", "totalUsage": {"input": 9, "output": 4, "cost": 0.5}}]}}});
        p.apply(&notify);
        assert_eq!(p.children[1].status, "completed");
        assert_eq!(p.nested.input, 19);
        assert!((p.nested.cost - 1.0).abs() < 1e-9);
    }
}
