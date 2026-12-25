use pi_ext_sdk::Key;

use super::{Action, Browser, Caps, Filter, Mode, Page};
use crate::config::Config;
use crate::proto::{Attention, SessionInfo, State};

fn session(id: &str, state: State, at: u64) -> SessionInfo {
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

fn browser(attach: bool, switch_from: Option<&str>) -> Browser {
    let caps = Caps {
        attach,
        switch_from: switch_from.map(str::to_owned),
        prog: "pi-daemon".into(),
    };
    let mut browser = Browser::new(caps, "/work".into(), Config::default());
    browser.set_sessions(vec![
        session("aaa", State::Idle, 10),
        session("bbb", State::Working, 30),
        session("ccc", State::Stopped, 20),
    ]);
    browser
}

fn keys(browser: &mut Browser, keys: &[Key]) -> Vec<Action> {
    keys.iter().map(|key| browser.key(key)).collect()
}

#[test]
fn enter_attaches_the_selected_session_and_v_attaches_read_only() {
    let mut b = browser(true, None);
    let first = b.current().unwrap().id.clone();
    assert_eq!(
        b.key(&Key::Enter),
        Action::Attach {
            id: first.clone(),
            read_only: false
        }
    );
    assert_eq!(
        b.key(&Key::Char('v')),
        Action::Attach {
            id: first,
            read_only: true
        }
    );
}

#[test]
fn in_a_daemon_session_enter_switches_but_not_to_itself() {
    let mut b = browser(false, Some("bbb"));
    b.selected = Some("bbb".into());
    assert_eq!(b.key(&Key::Enter), Action::None);
    assert!(b.note.as_ref().unwrap().1.contains("you are in"));
    b.selected = Some("aaa".into());
    assert_eq!(
        b.key(&Key::Enter),
        Action::Attach {
            id: "aaa".into(),
            read_only: false
        }
    );
    let mut outside = browser(false, None);
    assert_eq!(outside.key(&Key::Enter), Action::None);
    assert!(outside.note.as_ref().unwrap().1.contains("pi-daemon a"));
}

#[test]
fn the_filter_narrows_by_name_and_tab_changes_the_view() {
    let mut b = browser(true, None);
    keys(
        &mut b,
        &[Key::Char('/'), Key::Char('c'), Key::Char('c'), Key::Enter],
    );
    assert_eq!(
        b.visible()
            .iter()
            .map(|s| s.id.as_str())
            .collect::<Vec<_>>(),
        ["ccc"]
    );
    assert_eq!(b.mode, Mode::Normal);
    b.key(&Key::Escape);
    assert_eq!(b.visible().len(), 3);
    b.key(&Key::Tab);
    assert_eq!(b.filter, Filter::Running);
    assert!(b.visible().iter().all(|s| s.state.is_live()));
}

#[test]
fn running_and_ended_sessions_offer_their_own_actions() {
    let mut b = browser(true, None);
    b.selected = Some("bbb".into());
    assert_eq!(b.key(&Key::Char('x')), Action::Stop("bbb".into()));
    assert_eq!(b.key(&Key::Char('a')), Action::Abort("bbb".into()));
    assert_eq!(b.key(&Key::Char('X')), Action::None);
    assert_eq!(b.key(&Key::Char('y')), Action::Kill("bbb".into()));
    assert_eq!(
        b.key(&Key::Char('r')),
        Action::None,
        "a running session is not revived"
    );
    b.selected = Some("ccc".into());
    assert_eq!(b.key(&Key::Char('r')), Action::Revive("ccc".into()));
    assert_eq!(b.key(&Key::Char('d')), Action::None);
    assert_eq!(
        b.key(&Key::Escape),
        Action::None,
        "esc cancels the confirmation"
    );
    assert_eq!(b.key(&Key::Char('x')), Action::None);
}

#[test]
fn a_prompt_sends_its_text() {
    let mut b = browser(true, None);
    b.selected = Some("aaa".into());
    let typed: Vec<Key> = "hi there".chars().map(Key::Char).collect();
    b.key(&Key::Char('s'));
    keys(&mut b, &typed);
    assert_eq!(
        b.key(&Key::Enter),
        Action::Send {
            id: "aaa".into(),
            text: "hi there".into()
        }
    );
}

#[test]
fn the_new_form_creates_with_its_fields_and_skips_the_branch_without_a_worktree() {
    let mut b = browser(true, None);
    b.key(&Key::Char('n'));
    keys(&mut b, &[Key::Char('g'), Key::Char('o'), Key::Up]);
    keys(&mut b, &[Key::Char('w'), Key::Down, Key::Down, Key::Down]);
    let Mode::New(form) = &b.mode else {
        panic!("{:?}", b.mode)
    };
    assert_eq!(form.focus, 4, "the worktree toggle");
    b.key(&Key::Down);
    let Mode::New(form) = &b.mode else { panic!() };
    assert_eq!(form.focus, 6, "the branch is skipped without a worktree");
    let Action::Create(form) = b.key(&Key::Enter) else {
        panic!("no create")
    };
    assert_eq!(
        (form.prompt.text.as_str(), form.name.text.as_str()),
        ("go", "w")
    );
    assert!(!form.worktree);
}

#[test]
fn pages_open_and_close_with_their_keys() {
    let mut b = browser(true, None);
    b.key(&Key::Char(','));
    assert_eq!(b.page, Page::Settings);
    b.key(&Key::Escape);
    assert_eq!(b.page, Page::Sessions);
    b.key(&Key::Char('?'));
    b.key(&Key::Char('z'));
    assert_eq!(b.page, Page::Sessions);
    assert_eq!(b.key(&Key::Char('q')), Action::Quit);
}

#[test]
fn counts_include_sessions_that_need_you() {
    let mut b = browser(true, None);
    let mut asking = session("ddd", State::Asking, 40);
    asking.attention = Some(Attention::Input);
    b.upsert(asking);
    assert_eq!(b.counts(), (3, 1));
    assert_eq!(
        b.visible()[0].id,
        "ddd",
        "sessions that need you come first"
    );
}
