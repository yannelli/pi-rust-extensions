use pi_ext_sdk::style::{strip, visible_width};

use super::{AnsiPaint, render};
use crate::config::Config;
use crate::proto::{SessionInfo, State};
use crate::tui::model::{Browser, Caps};

fn browser(sessions: usize) -> Browser {
    let caps = Caps {
        attach: true,
        switch_from: None,
        prog: "pi-daemon".into(),
    };
    let mut browser = Browser::new(caps, "/work".into(), Config::default());
    browser.set_sessions(
        (0..sessions)
            .map(|i| SessionInfo {
                id: format!("id{i}"),
                name: format!("a-rather-long-session-name-{i}"),
                cwd: "/home/someone/projects/with/a/deep/path".into(),
                state: State::Idle,
                ..SessionInfo::default()
            })
            .collect(),
    );
    browser
}

#[test]
fn every_line_fits_the_width_and_the_screen_fills_the_height() {
    for (width, height) in [(40, 12), (60, 24), (95, 30), (140, 40)] {
        let lines = render(&browser(30), &AnsiPaint, width, height);
        assert_eq!(lines.len(), height, "{width}x{height}");
        for line in &lines {
            assert!(visible_width(line) <= width, "{width}: {:?}", strip(line));
        }
    }
}

#[test]
fn a_narrow_footer_keeps_the_way_out() {
    let lines = render(&browser(2), &AnsiPaint, 44, 12);
    let footer = strip(lines.last().unwrap());
    assert!(footer.trim_end().ends_with("q quit"), "{footer:?}");
}

#[test]
fn a_wide_screen_shows_the_details_beside_the_list() {
    let mut b = browser(1);
    b.transcript = Some(("id0".into(), Vec::new()));
    let text = render(&b, &AnsiPaint, 120, 20)
        .iter()
        .map(|l| strip(l))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("│ a-rather-long-session-name-0  id0"),
        "{text}"
    );
    assert!(text.contains("No conversation yet."), "{text}");
}

#[test]
fn no_sessions_explains_how_to_start() {
    let text = render(&browser(0), &AnsiPaint, 80, 12)
        .iter()
        .map(|l| strip(l))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(text.contains("Press n to start pi"), "{text}");
}
