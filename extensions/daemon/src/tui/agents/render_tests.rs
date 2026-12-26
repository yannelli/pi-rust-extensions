use pi_ext_sdk::style::{strip, visible_width};

use super::render::render;
use super::tests::session;
use super::{Agents, Mode};
use crate::proto::{Attention, State, TranscriptItem};
use crate::tui::field::Field;
use crate::tui::paint::AnsiPaint;

fn agents(count: usize) -> Agents {
    let mut agents = Agents::new("/work/app".into());
    let mut sessions = Vec::new();
    for i in 0..count {
        let mut info = session(&format!("id{i}"), State::Working, i as u64);
        info.name = format!("a-rather-long-agent-name-{i}");
        info.status.last_prompt = Some("a long prompt that says what this agent does ".repeat(4));
        sessions.push(info);
    }
    agents.set_sessions(sessions);
    agents
}

fn text(agents: &Agents, width: usize, height: usize) -> String {
    let lines = render(agents, &AnsiPaint, width, height);
    lines
        .iter()
        .map(|l| strip(l))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_line_fits_the_width_and_the_screen_fills_the_height() {
    let mut a = agents(30);
    a.input = Field::with(&"words of a long task ".repeat(12));
    for peek in [false, true] {
        a.peek = peek;
        for mode in [Mode::Normal, Mode::Find, Mode::Help] {
            a.mode = mode;
            for (width, height) in [(30, 10), (60, 24), (95, 30), (160, 50)] {
                let lines = render(&a, &AnsiPaint, width, height);
                assert_eq!(lines.len(), height, "{width}x{height} {:?}", a.mode);
                for line in &lines {
                    assert!(visible_width(line) <= width, "{width}: {:?}", strip(line));
                }
            }
        }
    }
}

#[test]
fn the_selected_agent_stays_in_sight() {
    let mut a = agents(30);
    a.key(&pi_ext_sdk::Key::End);
    let shown = text(&a, 100, 14);
    assert!(shown.contains("❯"), "{shown}");
    assert!(shown.contains("a-rather-long-agent-name-0 "), "{shown}");
}

#[test]
fn the_header_counts_and_the_footer_says_where_agents_start() {
    let mut a = agents(2);
    let mut asking = session("ddd", State::Asking, 1);
    asking.attention = Some(Attention::Input);
    asking.status.tool = Some("Which database?".into());
    a.upsert(asking);
    a.target.branch = Some("main".into());
    let shown = text(&a, 120, 20);
    assert!(
        shown.starts_with(" pi agents  1 needs input · 2 working"),
        "{shown}"
    );
    assert!(shown.contains("Which database?"), "{shown}");
    let footer = shown.lines().last().unwrap();
    assert!(footer.starts_with(" /work/app ⎇ main"), "{footer}");
    assert!(footer.trim_end().ends_with("esc leave"), "{footer}");
    a.back = Some("api".into());
    let shown = text(&a, 44, 12);
    assert!(
        shown.lines().last().unwrap().ends_with("esc back"),
        "{shown}"
    );
}

#[test]
fn peek_shows_the_end_of_the_conversation_and_offers_a_reply() {
    let mut a = agents(1);
    a.peek = true;
    let item = |role: &str, text: &str| TranscriptItem {
        role: role.into(),
        text: text.into(),
        tool: None,
        at: None,
    };
    a.transcript = Some((
        "id0".into(),
        vec![item("user", "do it"), item("assistant", "Done.")],
    ));
    let shown = text(&a, 100, 24);
    assert!(shown.contains("› do it\n  Done."), "{shown}");
    assert!(
        shown.contains("reply to a-rather-long-agent-name-0"),
        "{shown}"
    );
}

#[test]
fn an_empty_view_says_what_to_do_and_a_slash_lists_the_commands() {
    let mut a = agents(0);
    assert!(text(&a, 80, 14).contains("Describe a task below"));
    a.input = Field::with("/");
    let shown = text(&a, 80, 14);
    assert!(shown.contains("/worktree [BRANCH|off]"), "{shown}");
}
