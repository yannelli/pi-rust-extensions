use pi_ext_sdk::Key;
use pi_ext_sdk::style::{strip, visible_width};
use serde_json::{Value, json};

use super::render::render;
use super::{Action, Mode, Settings};
use crate::config::Config;
use crate::proto::DaemonInfo;
use crate::tui::paint::AnsiPaint;

fn page(live: Option<usize>) -> Settings {
    Settings {
        daemon: live.map(|live| DaemonInfo {
            version: crate::VERSION.into(),
            live,
            ..DaemonInfo::default()
        }),
        config: Config::default(),
        config_path: "~/daemon.json".into(),
        log_path: "~/daemon.log".into(),
        login: false,
        note: None,
        frame: 0,
        selected: 0,
        mode: Mode::Normal,
    }
}

fn down(page: &mut Settings, times: usize) {
    for _ in 0..times {
        page.key(&Key::Down);
    }
}

#[test]
fn the_first_row_starts_stops_and_restarts_the_daemon() {
    assert_eq!(page(None).key(&Key::Enter), Action::Start);
    let mut p = page(Some(2));
    assert_eq!(p.key(&Key::Enter), Action::None);
    let Mode::Confirm { text, .. } = &p.mode else {
        panic!("{:?}", p.mode)
    };
    assert!(text.contains("2 running agents stop"), "{text}");
    assert_eq!(p.key(&Key::Escape), Action::None);
    p.key(&Key::Enter);
    assert_eq!(p.key(&Key::Char('y')), Action::Stop);
    p.key(&Key::Char('r'));
    assert_eq!(p.key(&Key::Char('y')), Action::Restart);
    p.key(&Key::Down);
    assert_eq!(p.key(&Key::Enter), Action::Login(true));
    assert_eq!(p.key(&Key::Escape), Action::Quit);
}

#[test]
fn settings_change_by_kind() {
    let mut p = page(None);
    down(&mut p, 2);
    let set = |key, value: Value| Action::Set { key, value };
    assert_eq!(p.key(&Key::Enter), set("launcher", json!("systemd")));
    p.key(&Key::Down);
    p.key(&Key::Enter);
    p.key(&Key::Ctrl('u'));
    p.key(&Key::Char('x'));
    assert_eq!(p.key(&Key::Enter), Action::None);
    assert!(p.note.is_some(), "x is no number");
    p.key(&Key::Backspace);
    p.key(&Key::Char('5'));
    assert_eq!(p.key(&Key::Enter), set("idleExitMinutes", json!(5)));
    assert_eq!(p.key(&Key::Backspace), set("idleExitMinutes", Value::Null));
}

#[test]
fn the_page_fits_every_size_and_keeps_the_selected_row_in_sight() {
    for (width, height) in [(36, 10), (60, 16), (120, 40)] {
        let mut p = page(Some(1));
        for _ in 0..20 {
            let lines = render(&p, &AnsiPaint, width, height);
            assert_eq!(lines.len(), height);
            assert!(lines.iter().all(|line| visible_width(line) <= width));
            assert!(
                lines.iter().any(|line| strip(line).contains('❯')),
                "{width}x{height}"
            );
            p.key(&Key::Down);
        }
    }
}
