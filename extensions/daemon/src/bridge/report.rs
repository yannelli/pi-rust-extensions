//! pi events to [`StatusUpdate`]s for the daemon.

use pi_ext_sdk::Snapshot;
use serde_json::Value;

use crate::proto::{SessionStatus, State, StatusUpdate, TranscriptItem};
use crate::util::{self, now_ms};

/// Tools that wait for the user's answer: the session then counts as asking.
const ASKING_TOOLS: &[&str] = &["ask_user_question", "ask_user", "question"];

pub fn is_asking_tool(name: &str) -> bool {
    ASKING_TOOLS.contains(&name)
}

/// What every report carries from the snapshot: model, context, cost, branch, session.
pub fn from_snapshot(snapshot: &Snapshot) -> StatusUpdate {
    let mut status = SessionStatus {
        model: snapshot
            .model
            .as_ref()
            .map(|m| format!("{}/{}", m.provider, m.id)),
        thinking: snapshot.thinking_level.clone(),
        session_name: snapshot.session_name.clone(),
        ..SessionStatus::default()
    };
    if let Some(usage) = &snapshot.context_usage {
        status.context_percent = usage["percent"].as_f64().or_else(|| {
            let tokens = usage["tokens"].as_f64()?;
            let window = usage["contextWindow"].as_f64().filter(|w| *w > 0.0)?;
            Some(tokens * 100.0 / window)
        });
    }
    if let Some(footer) = &snapshot.footer {
        status.git_branch = footer["gitBranch"].as_str().map(str::to_owned);
        let stats = &footer["sessionStats"];
        status.cost = stats["cost"].as_f64();
        status.tokens = stats["tokens"]["total"].as_u64();
    }
    StatusUpdate {
        pi_session_id: snapshot.session_id.clone(),
        pi_session_file: snapshot.session_file.clone(),
        status,
        ..StatusUpdate::default()
    }
}

/// `bash: cargo test`, `read: src/main.rs`, or the question of a tool that asks the user.
pub fn tool_line(name: &str, args: &Value) -> String {
    if is_asking_tool(name) {
        let question = [&args["question"], &args["questions"][0]["question"]]
            .into_iter()
            .find_map(Value::as_str);
        if let Some(question) = question {
            return util::first_line(question, 200);
        }
    }
    const KEYS: &[&str] = &[
        "command",
        "path",
        "file_path",
        "pattern",
        "query",
        "url",
        "description",
        "prompt",
        "task",
    ];
    let detail = KEYS
        .iter()
        .find_map(|key| args[*key].as_str())
        .map(|text| util::first_line(text, 120));
    match detail {
        Some(detail) if !detail.is_empty() => format!("{name}: {detail}"),
        _ => name.to_owned(),
    }
}

/// The text parts of a message, joined.
pub fn message_text(message: &Value) -> String {
    match &message["content"] {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts
            .iter()
            .filter(|p| p["type"] == "text")
            .filter_map(|p| p["text"].as_str())
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    }
}

/// The last answer of a conversation, when it came at `since` or later.
pub fn answer(items: &[TranscriptItem], since: u64) -> Option<String> {
    let last = items.iter().rev().find(|item| item.role == "assistant")?;
    (since == 0 || last.at.is_some_and(|at| at >= since)).then(|| cut(&last.text, 600))
}

pub fn cut(text: &str, max: usize) -> String {
    let text = text.trim();
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Running totals for hosts without footer data (`rpc` and `acp` modes).
#[derive(Default)]
pub struct Totals {
    pub cost: f64,
    pub tokens: u64,
}

/// The update for the pi event `name`, or `None` for events that change nothing.
pub fn for_event(
    name: &str,
    event: &Value,
    snapshot: &Snapshot,
    totals: &mut Totals,
    asking: &mut bool,
) -> Option<StatusUpdate> {
    let mut update = from_snapshot(snapshot);
    match name {
        "agent_start" => {
            update.state = Some(State::Working);
            update.status.run_started_at = Some(now_ms());
        }
        "agent_settled" => {
            update.state = Some(State::Idle);
            update.clear_tool = true;
            *asking = false;
        }
        "tool_execution_start" => {
            let name = event["toolName"].as_str().unwrap_or("tool");
            update.status.tool = Some(tool_line(name, &event["args"]));
            if is_asking_tool(name) {
                *asking = true;
                update.state = Some(State::Asking);
            }
        }
        "tool_execution_end" => {
            update.clear_tool = true;
            if *asking {
                *asking = false;
                update.state = Some(State::Working);
            }
        }
        "message_end" => {
            let message = &event["message"];
            match message["role"].as_str() {
                Some("assistant") => {
                    let text = message_text(message);
                    if !text.trim().is_empty() {
                        update.status.last_text = Some(cut(&text, 600));
                    }
                    if message["stopReason"] == "error" {
                        let error = message["errorMessage"]
                            .as_str()
                            .unwrap_or("the model request failed");
                        update.status.error = Some(cut(error, 300));
                    }
                    totals.cost += message["usage"]["cost"]["total"].as_f64().unwrap_or(0.0);
                    totals.tokens += message["usage"]["totalTokens"].as_u64().unwrap_or(0);
                    if update.status.cost.is_none() && totals.cost > 0.0 {
                        update.status.cost = Some(totals.cost);
                    }
                    if update.status.tokens.is_none() && totals.tokens > 0 {
                        update.status.tokens = Some(totals.tokens);
                    }
                }
                Some("user") => {
                    let text = message_text(message);
                    if !text.trim().is_empty() {
                        update.status.last_prompt = Some(cut(&text, 200));
                    }
                }
                _ => return None,
            }
        }
        "session_start" => {}
        _ => return None,
    }
    Some(update)
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
