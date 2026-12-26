use pi_ext_sdk::Snapshot;
use serde_json::{Value, json};

use super::{Totals, for_event, tool_line};
use crate::proto::{State, StatusUpdate};

fn event(
    name: &str,
    payload: Value,
    totals: &mut Totals,
    asking: &mut bool,
) -> Option<StatusUpdate> {
    for_event(name, &payload, &Snapshot::default(), totals, asking)
}

#[test]
fn a_run_goes_from_working_to_idle_and_clears_the_tool() {
    let (mut totals, mut asking) = (Totals::default(), false);
    let start = event("agent_start", json!({}), &mut totals, &mut asking).unwrap();
    assert_eq!(start.state, Some(State::Working));
    assert!(start.status.run_started_at.is_some());
    let tool = event(
        "tool_execution_start",
        json!({"toolName": "bash", "args": {"command": "cargo test\nmore"}}),
        &mut totals,
        &mut asking,
    )
    .unwrap();
    assert_eq!(tool.status.tool.as_deref(), Some("bash: cargo test"));
    assert_eq!(tool.state, None);
    let settled = event(
        "agent_settled",
        json!({"aborted": false}),
        &mut totals,
        &mut asking,
    )
    .unwrap();
    assert_eq!(settled.state, Some(State::Idle));
    assert!(settled.clear_tool);
}

#[test]
fn a_question_tool_asks_until_it_ends() {
    let (mut totals, mut asking) = (Totals::default(), false);
    let ask = event(
        "tool_execution_start",
        json!({"toolName": "ask_user_question", "args": {}}),
        &mut totals,
        &mut asking,
    )
    .unwrap();
    assert_eq!(ask.state, Some(State::Asking));
    assert!(asking);
    let end = event(
        "tool_execution_end",
        json!({"toolName": "ask_user_question"}),
        &mut totals,
        &mut asking,
    )
    .unwrap();
    assert_eq!(end.state, Some(State::Working));
    assert!(!asking);
    let other = event(
        "tool_execution_end",
        json!({"toolName": "bash"}),
        &mut totals,
        &mut asking,
    )
    .unwrap();
    assert_eq!(other.state, None);
}

#[test]
fn messages_give_the_last_texts_the_error_and_totals() {
    let (mut totals, mut asking) = (Totals::default(), false);
    let user = event(
        "message_end",
        json!({"message": {"role": "user", "content": "fix the test"}}),
        &mut totals,
        &mut asking,
    )
    .unwrap();
    assert_eq!(user.status.last_prompt.as_deref(), Some("fix the test"));
    let reply = json!({"message": {
        "role": "assistant",
        "content": [{"type": "text", "text": "done"}, {"type": "toolCall", "name": "bash"}],
        "usage": {"totalTokens": 120, "cost": {"total": 0.25}},
    }});
    let first = event("message_end", reply.clone(), &mut totals, &mut asking).unwrap();
    assert_eq!(first.status.last_text.as_deref(), Some("done"));
    assert_eq!(first.status.cost, Some(0.25));
    let second = event("message_end", reply, &mut totals, &mut asking).unwrap();
    assert_eq!(second.status.cost, Some(0.5));
    assert_eq!(second.status.tokens, Some(240));
    let failed = event(
        "message_end",
        json!({"message": {"role": "assistant", "content": [], "stopReason": "error", "errorMessage": "rate limited"}}),
        &mut totals,
        &mut asking,
    )
    .unwrap();
    assert_eq!(failed.status.error.as_deref(), Some("rate limited"));
    assert_eq!(failed.status.last_text, None);
    let tool_result = json!({"message": {"role": "toolResult", "content": "x"}});
    assert!(event("message_end", tool_result, &mut totals, &mut asking).is_none());
    assert!(event("turn_end", json!({}), &mut totals, &mut asking).is_none());
}

#[test]
fn the_snapshot_gives_model_context_and_footer() {
    let snapshot = Snapshot {
        model: serde_json::from_value(json!({"provider": "openai", "id": "gpt"})).ok(),
        context_usage: Some(json!({"tokens": 50, "contextWindow": 200})),
        footer: Some(
            json!({"gitBranch": "main", "sessionStats": {"cost": 1.5, "tokens": {"total": 9}}}),
        ),
        session_id: Some("abc".into()),
        ..Snapshot::default()
    };
    let update = for_event(
        "session_start",
        &json!({}),
        &snapshot,
        &mut Totals::default(),
        &mut false,
    )
    .unwrap();
    assert_eq!(update.status.model.as_deref(), Some("openai/gpt"));
    assert_eq!(update.status.context_percent, Some(25.0));
    assert_eq!(update.status.git_branch.as_deref(), Some("main"));
    assert_eq!(update.status.cost, Some(1.5));
    assert_eq!(update.status.tokens, Some(9));
    assert_eq!(update.pi_session_id.as_deref(), Some("abc"));
}

#[test]
fn tool_lines_name_the_main_argument() {
    assert_eq!(
        tool_line("read", &json!({"path": "src/main.rs"})),
        "read: src/main.rs"
    );
    assert_eq!(tool_line("todo", &json!({"action": "list"})), "todo");
    assert_eq!(tool_line("grep", &json!({"pattern": ""})), "grep");
    assert_eq!(
        tool_line(
            "ask_user_question",
            &json!({"questions": [{"question": "Which database?"}]})
        ),
        "Which database?"
    );
}
