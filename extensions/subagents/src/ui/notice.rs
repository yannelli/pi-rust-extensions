//! Completion notices in the chat: each finished run (or workflow) as a small box in its status
//! color with its stats and the start of its answer; expanded, the whole answer.

use pi_ext_sdk::{Theme, style};
use serde_json::Value;

use crate::runs::{Status, format_duration, format_tokens};
use crate::ui::status::{paint, status_token};

const PREVIEW_LINES: usize = 3;
const EXPANDED_LINES: usize = 400;

fn status_of(value: &Value) -> Status {
    serde_json::from_value(value.clone()).unwrap_or(Status::Failed)
}

fn glyph(status: Status) -> &'static str {
    match status {
        Status::Running => "◐",
        other => other.glyph(),
    }
}

/// One box: a title in the border, then the body lines, cut or padded to `width`.
fn boxed(title: &str, body: &[String], token: &str, width: usize, theme: &Theme) -> Vec<String> {
    let width = width.max(12);
    let inner = width - 4;
    let title = style::truncate(title, width.saturating_sub(5));
    let fill = width.saturating_sub(style::visible_width(&title) + 4);
    let mut out = vec![format!(
        "{}{}{}",
        paint(theme, token, "╭ "),
        title,
        paint(theme, token, &format!(" {}╮", "─".repeat(fill)))
    )];
    let side = paint(theme, token, "│");
    for line in body {
        out.push(format!("{side} {} {side}", style::fit(line, inner)));
    }
    out.push(paint(theme, token, &format!("╰{}╯", "─".repeat(width - 2))));
    out
}

fn body_lines(text: &str, inner: usize, expanded: bool, hint: &str) -> Vec<String> {
    let lines = pi_ext_markdown::wrap_plain(text.trim(), inner);
    let limit = if expanded {
        EXPANDED_LINES
    } else {
        PREVIEW_LINES
    };
    let mut out: Vec<String> = lines.iter().take(limit).cloned().collect();
    if out.is_empty() {
        out.push(style::dim("(no output)"));
    }
    if lines.len() > limit {
        out.push(style::dim(&format!(
            "… {} more lines{hint}",
            lines.len() - limit
        )));
    }
    out
}

/// The boxes of a `subagent-notify` message; `None` when its details carry no runs.
pub fn runs_notice(
    details: &Value,
    width: usize,
    expanded: bool,
    theme: &Theme,
) -> Option<Vec<String>> {
    let runs = details["runs"].as_array().filter(|r| !r.is_empty())?;
    let inner = width.max(12) - 4;
    let hint = if expanded { "" } else { " · expand to read" };
    let mut out = Vec::new();
    for run in runs {
        let status = status_of(&run["status"]);
        let token = status_token(status);
        let mut stats = vec![format!(
            "{} {}",
            paint(theme, token, glyph(status)),
            style::bold(run["agent"].as_str().unwrap_or("agent"))
        )];
        if let Some(handle) = run["handle"].as_str() {
            stats.push(paint(theme, "muted", &format!("@{handle}")));
        }
        stats.push(status.as_str().to_owned());
        if let Some(ms) = run["durationMs"].as_u64() {
            stats.push(format_duration(std::time::Duration::from_millis(ms)));
        }
        if let Some(turns) = run["turns"].as_u64() {
            stats.push(format!("{turns} turns"));
        }
        let tools = run["tools"]
            .as_array()
            .map(Vec::len)
            .or_else(|| run["tools"].as_u64().map(|n| n as usize));
        if let Some(tools) = tools {
            stats.push(format!("{tools} tools"));
        }
        let usage = if run["totalUsage"].is_object() {
            &run["totalUsage"]
        } else {
            &run["usage"]
        };
        let tokens: u64 = ["input", "output", "cacheRead", "cacheWrite"]
            .iter()
            .filter_map(|k| usage[*k].as_u64())
            .sum();
        if tokens > 0 {
            stats.push(format!("{} tok", format_tokens(tokens)));
        }
        if let Some(cost) = usage["cost"].as_f64().filter(|c| *c > 0.0) {
            stats.push(format!("${cost:.2}"));
        }
        if let Some(todo) = run["todo"].as_object() {
            let (done, total) = (
                todo.get("done").and_then(Value::as_u64),
                todo.get("total").and_then(Value::as_u64),
            );
            if let (Some(done), Some(total)) = (done, total) {
                stats.push(format!("☑ {done}/{total}"));
            }
        }
        let mut body = Vec::new();
        if let Some(branch) = run["worktree"]["branch"].as_str() {
            body.push(paint(theme, "muted", &format!("branch {branch}")));
        }
        if let Some(verify) = run["verify"].as_object() {
            let passed = verify.get("passed").and_then(Value::as_bool) == Some(true);
            let mark = if passed {
                paint(theme, "success", "✓")
            } else {
                paint(theme, "error", "✗")
            };
            body.push(format!(
                "{mark} {}",
                verify.get("command").and_then(Value::as_str).unwrap_or("")
            ));
        }
        let output = run["output"].as_str().unwrap_or("");
        body.extend(body_lines(output, inner, expanded, hint));
        out.extend(boxed(
            &stats.join(&paint(theme, "muted", " · ")),
            &body,
            token,
            width,
            theme,
        ));
    }
    Some(out)
}

/// The box of a `subagent-workflow` message.
pub fn workflow_notice(
    details: &Value,
    width: usize,
    expanded: bool,
    theme: &Theme,
) -> Option<Vec<String>> {
    let name = details["name"].as_str()?;
    let status = status_of(&details["status"]);
    let token = status_token(status);
    let mut stats = vec![
        format!(
            "{} workflow {}",
            paint(theme, token, glyph(status)),
            style::bold(name)
        ),
        status.as_str().to_owned(),
    ];
    if let Some(ms) = details["durationMs"].as_u64() {
        stats.push(format_duration(std::time::Duration::from_millis(ms)));
    }
    if let Some(runs) = details["runs"].as_array() {
        stats.push(format!("{} runs", runs.len()));
    }
    let text = match (&details["result"], details["error"].as_str()) {
        (_, Some(err)) => err.to_owned(),
        (Value::Null, None) => String::new(),
        (value, None) => serde_json::to_string_pretty(value).unwrap_or_default(),
    };
    let inner = width.max(12) - 4;
    let hint = if expanded { "" } else { " · expand to read" };
    Some(boxed(
        &stats.join(&paint(theme, "muted", " · ")),
        &body_lines(&text, inner, expanded, hint),
        token,
        width,
        theme,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn notices_box_each_run_with_stats_and_a_preview() {
        let details = json!({ "runs": [
            { "agent": "explore", "handle": "explore-1", "status": "completed", "durationMs": 62_000, "turns": 6,
              "tools": [1, 2, 3], "usage": { "input": 20_000, "output": 3_100 }, "output": "a\nb\nc\nd\ne" },
            { "agent": "build", "status": "failed", "output": "boom", "verify": { "command": "cargo test", "passed": false } }
        ]});
        let lines: Vec<String> = runs_notice(&details, 90, false, &Theme::default())
            .unwrap()
            .iter()
            .map(|l| style::strip(l))
            .collect();
        assert!(
            lines[0].starts_with(
                "╭ ✓ explore · @explore-1 · completed · 1m02s · 6 turns · 3 tools · 23.1k tok ─"
            ),
            "{}",
            lines[0]
        );
        assert!(
            lines.iter().all(|l| style::visible_width(l) == 90),
            "{lines:?}"
        );
        let narrow = runs_notice(&details, 40, false, &Theme::default()).unwrap();
        assert!(
            narrow
                .iter()
                .all(|l| style::visible_width(&style::strip(l)) == 40),
            "{narrow:?}"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.contains("… 2 more lines · expand to read"))
        );
        assert!(lines.iter().any(|l| l.contains("✗ cargo test")));
        let open = runs_notice(&details, 60, true, &Theme::default()).unwrap();
        assert!(open.iter().any(|l| style::strip(l).contains("│ e ")));
        assert!(runs_notice(&json!({}), 60, false, &Theme::default()).is_none());
        let flow = workflow_notice(
            &json!({ "name": "review", "status": "completed", "result": { "fixed": 2 } }),
            40,
            false,
            &Theme::default(),
        )
        .unwrap();
        assert!(style::strip(&flow[0]).contains("workflow review"));
    }
}
