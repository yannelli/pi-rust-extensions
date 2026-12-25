//! `@` mentions in the editor: completion of agent types and run handles, and prompts that start
//! with `@name` go to that agent instead of the main chat. A new agent type starts a background
//! run, a running run gets the text as steering, and a finished run continues with it. In model
//! mode the session model first turns the text into a self-contained task, out of the chat.

use pi_ext_sdk::prelude::*;
use pi_ext_sdk::{AutocompleteRequest, CompletionItem, LlmRequest, Suggestions};

use crate::app::App;
use crate::config::Mentions;
use crate::runs::first_line;
use crate::spawn::{self, Caller, Origin, Request, TaskRequest};

const CONTEXT_MESSAGES: usize = 16;
const CONTEXT_CHARS: usize = 1500;

/// What a mention names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Agent(String),
    /// A run, by id.
    Run(String),
}

/// `@name rest` → (name, rest) when the text starts with a mention.
pub fn split_mention(text: &str) -> Option<(&str, &str)> {
    let rest = text.trim_start().strip_prefix('@')?;
    let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
    let (name, task) = rest.split_at(end);
    let valid = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'));
    valid.then(|| (name, task.trim()))
}

/// The run (by handle or id) or the agent type that `name` names exactly, without case.
pub fn target(app: &App, host: &Host, name: &str) -> Option<Target> {
    if let Some(run) = app.runs.find(name) {
        return Some(Target::Run(run.id));
    }
    let config = app.config(host);
    app.agents(host)
        .into_iter()
        .find(|a| a.name.eq_ignore_ascii_case(name) && crate::resolve::enabled(a, &config))
        .map(|a| Target::Agent(a.name))
}

/// Completions for an `@` at the start of the prompt: run handles, then agent types. pi adds its
/// file completions after them.
pub fn suggest(app: &App, host: &Host, request: &AutocompleteRequest) -> Option<Suggestions> {
    if app.config(host).mentions == Mentions::Off || request.cursor_line != 0 {
        return None;
    }
    let before = request.before_cursor();
    let word = before.strip_prefix('@')?;
    if word.contains(char::is_whitespace) {
        return None;
    }
    let lower = word.to_ascii_lowercase();
    let mut items = Vec::new();
    for run in app.runs.all().iter().rev() {
        if !run.handle.to_ascii_lowercase().starts_with(&lower) && !run.id.starts_with(&lower) {
            continue;
        }
        let verb = if run.status.is_active() {
            "steer"
        } else {
            "resume"
        };
        items.push(
            CompletionItem::new(format!("@{} ", run.handle))
                .label(format!("@{}", run.handle))
                .description(format!(
                    "{verb} · {} · {}",
                    run.status.as_str(),
                    first_line(&run.task, 50)
                )),
        );
    }
    let config = app.config(host);
    for agent in app.agents(host) {
        if !crate::resolve::enabled(&agent, &config)
            || !agent.name.to_ascii_lowercase().starts_with(&lower)
        {
            continue;
        }
        items.push(
            CompletionItem::new(format!("@{} ", agent.name))
                .label(format!("@{}", agent.name))
                .description(format!("start · {}", first_line(&agent.description, 60))),
        );
    }
    if items.is_empty() {
        return None;
    }
    let mut suggestions = Suggestions::new(items, before);
    suggestions.merge = true;
    Some(suggestions)
}

/// The `input` handler: `handled` for a mention it routes, else nothing.
pub fn route(app: &App, ev: &EventCtx) -> EventReply {
    let host = ev.host();
    let config = app.config(host);
    if config.mentions == Mentions::Off || ev.event()["source"] == "extension" {
        return EventReply::none();
    }
    let text = ev.event()["text"].as_str().unwrap_or("");
    let Some((name, rest)) = split_mention(text) else {
        return EventReply::none();
    };
    let Some(target) = target(app, host, name) else {
        return EventReply::none();
    };
    if rest.is_empty() {
        let (app, host, target) = (app.clone(), host.clone(), target.clone());
        tokio::spawn(async move {
            if let Target::Run(id) = target {
                let _ = crate::ui::observer::open(app, host, id).await;
            } else {
                let _ = host
                    .notify_info(
                        "Write the task after the agent name: @explore find the config loader",
                    )
                    .await;
            }
        });
        return EventReply::handled();
    }
    let (app, host) = (app.clone(), host.clone());
    let (rest, mode) = (rest.to_owned(), config.mentions);
    tokio::spawn(async move { deliver(&app, &host, target, &rest, mode).await });
    EventReply::handled()
}

async fn deliver(app: &App, host: &Host, target: Target, text: &str, mode: Mentions) {
    let task = match mode {
        Mentions::Model => rewrite(host, &target, app, text).await,
        _ => text.to_owned(),
    };
    let message = match &target {
        Target::Run(id) => match app.runs.get(id) {
            Some(run) if run.status.is_active() => {
                let from = spawn::owner(host);
                match crate::actions::steer(app, host, id, &task, &from) {
                    Ok(text) => text,
                    Err(err) => err,
                }
            }
            _ => resume_in_background(app, host, id, &task).await,
        },
        Target::Agent(agent) => start(app, host, agent, &task).await,
    };
    let _ = host.notify_info(message).await;
}

async fn start(app: &App, host: &Host, agent: &str, task: &str) -> String {
    let request = Request {
        tasks: vec![TaskRequest {
            agent: Some(agent.to_owned()),
            task: task.to_owned(),
            ..TaskRequest::default()
        }],
        background: Some(true),
        mode: "single",
        workflow: None,
    };
    match spawn::spawn(app, Caller::new(host, Origin::User), request).await {
        Ok(outcome) => {
            let handle = outcome
                .runs
                .first()
                .map(|r| r.handle.clone())
                .unwrap_or_default();
            format!(
                "Started @{handle} ({agent}) in the background. Steer it with @{handle} <message>."
            )
        }
        Err(err) => err,
    }
}

/// Continues a finished run with `task` in the background; the result arrives as a message.
pub async fn resume_in_background(app: &App, host: &Host, id: &str, task: &str) -> String {
    let request = Request {
        tasks: vec![TaskRequest {
            task: task.to_owned(),
            resume: Some(id.to_owned()),
            ..TaskRequest::default()
        }],
        background: Some(true),
        mode: "single",
        workflow: None,
    };
    match spawn::spawn(app, Caller::new(host, Origin::User), request).await {
        Ok(outcome) => {
            let handle = outcome
                .runs
                .first()
                .map(|r| r.handle.clone())
                .unwrap_or_default();
            format!("Continuing @{handle} in the background.")
        }
        Err(err) => err,
    }
}

/// The recent conversation as plain text, newest last.
async fn recent_context(host: &Host) -> String {
    let entries = host.branch(None).await.unwrap_or_default();
    let mut lines: Vec<String> = entries
        .iter()
        .filter(|e| e["type"] == "message")
        .filter_map(|e| {
            let message = &e["message"];
            let role = message["role"].as_str()?;
            if role != "user" && role != "assistant" {
                return None;
            }
            let text = crate::stream::message_text(message);
            let text: String = text.chars().take(CONTEXT_CHARS).collect();
            (!text.trim().is_empty()).then(|| format!("{role}: {text}"))
        })
        .collect();
    let skip = lines.len().saturating_sub(CONTEXT_MESSAGES);
    lines.drain(..skip);
    lines.join("\n\n")
}

/// The session model's self-contained version of `text`; `text` itself when the model fails.
async fn rewrite(host: &Host, target: &Target, app: &App, text: &str) -> String {
    let (who, kind) = match target {
        Target::Agent(agent) => (agent.clone(), "a new task for"),
        Target::Run(id) => {
            let run = app.runs.get(id);
            let active = run.as_ref().is_some_and(|r| r.status.is_active());
            let who = run.map_or_else(|| id.clone(), |r| format!("{} ({})", r.handle, r.agent));
            (
                who,
                if active {
                    "a steering message for the running agent"
                } else {
                    "a follow-up task for"
                },
            )
        }
    };
    let context = recent_context(host).await;
    let system = "You turn a user's short request into a message for a coding subagent that cannot see the \
conversation. Keep the user's intent and wording where they are clear; add the file paths, names, decisions, \
and constraints from the conversation that the agent needs. Do not add work the user did not ask for. Answer \
with the message only.";
    let prompt = format!(
        "Conversation so far:\n\n{context}\n\n---\n\nThe user wrote {kind} {who}:\n\n{text}\n\nWrite the message."
    );
    match host
        .complete(LlmRequest::prompt(prompt).system(system).max_tokens(2000))
        .await
    {
        Ok(answer) if !answer.text.trim().is_empty() => answer.text.trim().to_owned(),
        Ok(_) => text.to_owned(),
        Err(err) => {
            pi_ext_sdk::debug!("subagents: mention rewrite failed: {}", err.message());
            text.to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_split_at_the_first_space() {
        assert_eq!(
            split_mention("@explore find main"),
            Some(("explore", "find main"))
        );
        assert_eq!(
            split_mention("  @build-2   fix it "),
            Some(("build-2", "fix it"))
        );
        assert_eq!(split_mention("@explore"), Some(("explore", "")));
        assert_eq!(split_mention("@src/main.rs explain"), None);
        assert_eq!(split_mention("hi @explore"), None);
        assert_eq!(split_mention("@"), None);
    }
}
