use pi_ext_sdk::Key;

use super::{Action, Agents, Mode, Row, Worktree};
use crate::proto::{Attention, SessionInfo, State};
use crate::tui::NEWLINE;

pub(super) fn session(id: &str, state: State, at: u64) -> SessionInfo {
    SessionInfo {
        id: id.into(),
        name: format!("{id}-name"),
        cwd: format!("/work/{id}"),
        state,
        last_activity_at: at,
        created_at: at,
        ..SessionInfo::default()
    }
}

/// `bbb` works, `aaa` is idle, `ccc` ended.
fn agents() -> Agents {
    let mut agents = Agents::new("/work".into());
    agents.set_sessions(vec![
        session("aaa", State::Idle, 10),
        session("bbb", State::Working, 30),
        session("ccc", State::Stopped, 20),
    ]);
    agents
}

fn typed(agents: &mut Agents, text: &str) {
    for c in text.chars() {
        assert_eq!(agents.key(&Key::Char(c)), Action::None, "{text}: {c}");
    }
}

fn enter(agents: &mut Agents, text: &str) -> Action {
    typed(agents, text);
    agents.key(&Key::Enter)
}

fn headings(agents: &Agents) -> Vec<String> {
    let rows = agents.rows();
    let headings = rows.iter().filter_map(|row| match row {
        Row::Heading(text) => Some((*text).to_owned()),
        _ => None,
    });
    headings.collect()
}

#[test]
fn agents_are_grouped_by_what_they_need() {
    let mut a = agents();
    assert_eq!(headings(&a), ["Working", "Completed"]);
    let mut asking = session("ddd", State::Asking, 1);
    asking.attention = Some(Attention::Input);
    a.upsert(asking);
    let mut pinned = session("ccc", State::Stopped, 20);
    pinned.pinned = true;
    a.upsert(pinned);
    assert_eq!(
        headings(&a),
        ["Pinned", "Needs input", "Working", "Completed"]
    );
    a.key(&Key::Ctrl('s'));
    assert_eq!(
        headings(&a),
        ["/work/ccc", "/work/ddd", "/work/bbb", "/work/aaa"]
    );
}

#[test]
fn a_task_starts_an_agent_and_an_empty_enter_opens_the_selected_one() {
    let mut a = agents();
    assert_eq!(a.key(&Key::Enter), Action::Open("bbb".into()));
    a.key(&Key::Down);
    assert_eq!(a.key(&Key::Right), Action::Open("aaa".into()));
    let start = |text: &str, dir: Option<&str>, open| Action::Start {
        dir: dir.map(str::to_owned),
        text: text.into(),
        open,
    };
    assert_eq!(enter(&mut a, "fix it"), start("fix it", None, false));
    assert!(a.input.is_empty());
    assert_eq!(
        enter(&mut a, "@../api fix it"),
        start("fix it", Some("../api"), false)
    );
    typed(&mut a, "/review it");
    assert_eq!(a.key(&Key::Ctrl('o')), start("/review it", None, true));
}

#[test]
fn enter_after_a_backslash_adds_a_line() {
    let mut a = agents();
    assert_eq!(enter(&mut a, "one\\"), Action::None);
    typed(&mut a, "two");
    a.key(&Key::Unknown(NEWLINE.into()));
    typed(&mut a, "three");
    assert_eq!(a.input.text, "one\ntwo\nthree");
}

#[test]
fn space_peeks_and_text_then_goes_to_the_peeked_agent() {
    let mut a = agents();
    assert_eq!(a.key(&Key::Char(' ')), Action::Peek("bbb".into()));
    assert_eq!(a.key(&Key::Down), Action::Peek("aaa".into()));
    let reply = |text: &str| Action::Reply {
        id: "aaa".into(),
        text: text.into(),
    };
    assert_eq!(enter(&mut a, "go on"), reply("go on"));
    assert_eq!(enter(&mut a, "/stop"), Action::Stop("aaa".into()));
    assert_eq!(enter(&mut a, "/abort"), Action::Abort("aaa".into()));
    assert_eq!(a.key(&Key::Enter), Action::Open("aaa".into()));
    assert_eq!(a.key(&Key::Escape), Action::None);
    assert!(!a.peek);
    assert_eq!(a.key(&Key::Escape), Action::Quit { back: true });
}

#[test]
fn ctrl_x_stops_and_a_second_press_removes() {
    let mut a = agents();
    assert_eq!(a.key(&Key::Ctrl('x')), Action::Stop("bbb".into()));
    assert_eq!(a.key(&Key::Ctrl('x')), Action::Remove("bbb".into()));
    assert_eq!(a.key(&Key::Ctrl('x')), Action::Stop("bbb".into()));
    a.key(&Key::End);
    assert_eq!(
        a.key(&Key::Ctrl('x')),
        Action::None,
        "the other agent waits for its own second press"
    );
    assert!(
        a.note
            .as_ref()
            .unwrap()
            .text
            .contains("again removes ccc-name")
    );
    assert_eq!(a.key(&Key::Ctrl('x')), Action::Remove("ccc".into()));
}

#[test]
fn ctrl_c_clears_the_input_and_leaves_on_the_second_press() {
    let mut a = agents();
    typed(&mut a, "draft");
    assert_eq!(a.key(&Key::Ctrl('c')), Action::None);
    assert!(a.input.is_empty());
    assert_eq!(a.key(&Key::Ctrl('c')), Action::None);
    assert_eq!(a.key(&Key::Up), Action::None, "another key disarms it");
    assert_eq!(a.key(&Key::Ctrl('c')), Action::None);
    assert_eq!(a.key(&Key::Ctrl('c')), Action::Quit { back: false });
}

#[test]
fn commands_set_up_new_agents() {
    let mut a = agents();
    typed(&mut a, "/mo");
    a.key(&Key::Tab);
    assert_eq!(a.input.text, "/model ");
    assert_eq!(enter(&mut a, "openai/gpt"), Action::None);
    assert_eq!(a.target.model.as_deref(), Some("openai/gpt"));
    enter(&mut a, "/worktree");
    assert_eq!(a.target.worktree, Worktree::Auto);
    enter(&mut a, "/worktree fix/login");
    assert_eq!(a.target.worktree, Worktree::Branch("fix/login".into()));
    enter(&mut a, "/worktree off");
    assert_eq!(a.target.worktree, Worktree::Off);
    enter(&mut a, "/args -e 'my ext'");
    assert_eq!(a.target.args, ["-e", "my ext"]);
    assert_eq!(enter(&mut a, "/cwd ~/src"), Action::SetCwd("~/src".into()));
    assert_eq!(enter(&mut a, "/cwd"), Action::None);
    assert_eq!(a.input.text, "/cwd", "a mistake stays for editing");
}

#[test]
fn find_narrows_the_list_and_rename_keeps_the_draft_out() {
    let mut a = agents();
    a.key(&Key::Ctrl('f'));
    typed(&mut a, "CCC");
    assert_eq!(headings(&a), ["Completed"]);
    assert_eq!(a.key(&Key::Enter), Action::Open("ccc".into()));
    assert_eq!(a.key(&Key::Escape), Action::None);
    assert_eq!(headings(&a).len(), 2);
    a.key(&Key::Ctrl('r'));
    assert_eq!(a.input.text, "ccc-name");
    a.key(&Key::Ctrl('u'));
    let renamed = enter(&mut a, "docs");
    assert_eq!(
        renamed,
        Action::Rename {
            id: "ccc".into(),
            name: "docs".into()
        }
    );
    assert_eq!(a.mode, Mode::Normal);
    assert_eq!(
        a.key(&Key::Ctrl('t')),
        Action::Pin {
            id: "ccc".into(),
            pinned: true
        }
    );
}

#[test]
fn old_completed_agents_fold_and_the_row_unfolds_them() {
    let mut a = Agents::new("/work".into());
    let ended = |i: u64| session(&format!("s{i:02}"), State::Exited, i);
    a.set_sessions((0..20).map(ended).collect());
    assert_eq!(a.rows().len(), 10, "a heading, 8 agents, and the rest");
    a.key(&Key::End);
    assert_eq!(a.key(&Key::Enter), Action::None);
    assert_eq!(a.rows().len(), 21);
    assert_eq!(
        a.current().unwrap().id,
        "s11",
        "the selection moves to the first unfolded one"
    );
}

#[test]
fn the_selection_moves_to_the_neighbor_of_a_removed_agent() {
    let mut a = agents();
    a.key(&Key::Down);
    assert_eq!(a.current().unwrap().id, "aaa");
    a.remove("aaa");
    assert_eq!(a.current().unwrap().id, "ccc");
    a.remove("ccc");
    a.remove("bbb");
    assert!(a.current().is_none());
    assert_eq!(a.key(&Key::Enter), Action::None);
}
