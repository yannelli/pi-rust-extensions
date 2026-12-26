use super::{activity, default_target, name_for, sort};
use crate::proto::{Attention, SessionInfo, State};

fn session(id: &str, state: State, attention: Option<Attention>, at: u64) -> SessionInfo {
    SessionInfo {
        id: id.into(),
        state,
        attention,
        last_activity_at: at,
        created_at: at,
        ended_at: (!state.is_live()).then_some(at),
        ..SessionInfo::default()
    }
}

#[test]
fn sessions_sort_by_need_then_news_then_recent_activity() {
    let mut sessions = vec![
        session("old", State::Idle, None, 1),
        session("ended", State::Stopped, None, 50),
        session("done", State::Idle, Some(Attention::Done), 2),
        session("new", State::Working, None, 40),
        session("asks", State::Asking, Some(Attention::Input), 3),
    ];
    sort(&mut sessions);
    let order: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(order, ["asks", "new", "done", "old", "ended"]);
}

#[test]
fn the_default_target_is_live() {
    let sessions = vec![
        session("ended", State::Failed, Some(Attention::Error), 99),
        session("quiet", State::Idle, None, 5),
        session("busy", State::Working, None, 9),
    ];
    assert_eq!(default_target(&sessions).unwrap().id, "busy");
    assert!(default_target(&sessions[..1]).is_none());
}

#[test]
fn names_come_from_the_words_of_the_prompt() {
    let name = |prompt| name_for(prompt).unwrap_or_default();
    assert_eq!(
        name("Please fix the failing tests in auth.rs"),
        "fix-failing-tests-auth"
    );
    assert_eq!(name("/review the diff"), "review-diff");
    assert_eq!(
        name("Überprüfe die Übersetzung"),
        "überprüfe-die-übersetzung"
    );
    assert_eq!(name("  ...  "), "");
    assert!(name(&"longword".repeat(9)).chars().count() <= 28);
}

#[test]
fn activity_says_what_matters_in_each_state() {
    let mut info = session("a", State::Working, None, 1);
    info.bridge = true;
    info.status.last_text = Some("from the turn before".into());
    info.status.last_prompt = Some("fix it".into());
    assert_eq!(activity(&info), "› fix it");
    info.status.tool = Some("bash: cargo test".into());
    assert_eq!(activity(&info), "bash: cargo test");
    info.state = State::Idle;
    assert_eq!(activity(&info), "from the turn before");
    info.state = State::Stopped;
    info.exit_reason = Some("stopped".into());
    assert_eq!(activity(&info), "from the turn before");
    info.state = State::Failed;
    info.exit_reason = Some("exit code 1".into());
    assert_eq!(activity(&info), "exit code 1 · from the turn before");
}
