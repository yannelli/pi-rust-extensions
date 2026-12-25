use super::{default_target, sort};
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
fn sessions_that_need_you_sort_first_then_the_recent_ones() {
    let mut sessions = vec![
        session("old", State::Idle, None, 1),
        session("ended", State::Stopped, None, 50),
        session("done", State::Idle, Some(Attention::Done), 2),
        session("new", State::Working, None, 40),
        session("asks", State::Asking, Some(Attention::Input), 3),
    ];
    sort(&mut sessions);
    let order: Vec<&str> = sessions.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(order, ["asks", "done", "new", "old", "ended"]);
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
