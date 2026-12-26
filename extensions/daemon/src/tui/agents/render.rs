//! Lines of the agents view for a width and height.

use pi_ext_sdk::style::{fit, truncate, visible_width};

use super::{Agents, GroupBy, MORE, Mode, Row, Worktree, input};
use crate::proto::{Kind, SessionInfo, State, TranscriptItem};
use crate::tui::paint::{Ink, Paint, hints, ink_of, spread, wrap};
use crate::view::Group;
use crate::{util, view};

/// Lines the input grows to.
const INPUT_LINES: usize = 6;

pub fn render(a: &Agents, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
    let width = width.max(20);
    let height = height.max(8);
    let input = input_box(a, paint, width);
    let menu = menu(a, paint, width);
    let room = height.saturating_sub(3 + input.len() + menu.len());
    let peek = match a.current() {
        Some(info) if a.peek && a.mode != Mode::Help => {
            let lines = (room * 3 / 5).clamp(5, 24).min(room.saturating_sub(3));
            peek(a, info, paint, width, lines)
        }
        _ => Vec::new(),
    };
    let mut out = Vec::with_capacity(height);
    out.push(header(a, paint, width));
    out.push(String::new());
    let list_room = room - peek.len();
    let mut list = if a.mode == Mode::Help {
        help(paint, &a.leave_key, width)
    } else {
        list(a, paint, width, list_room)
    };
    list.resize(list_room, String::new());
    out.extend(list);
    out.extend(peek);
    out.extend(menu);
    out.extend(input);
    out.push(footer(a, paint, width));
    out.truncate(height);
    out.into_iter().map(|line| truncate(&line, width)).collect()
}

fn header(a: &Agents, paint: &dyn Paint, width: usize) -> String {
    let mut left = format!(" {}", paint.accent("pi agents"));
    let counts = view::counts(a.sessions.iter());
    for (i, (group, count)) in counts.iter().enumerate() {
        let text = format!("{count} {}", group.label().to_lowercase());
        let ink = match group {
            Group::NeedsInput => Ink::Warn,
            Group::Working => Ink::Accent,
            _ => Ink::Muted,
        };
        left.push_str(&paint.dim(if i == 0 { "  " } else { " · " }));
        left.push_str(&paint.fg(ink, &text));
    }
    let right = match (&a.back, &a.query.text) {
        (_, query) if !query.is_empty() && a.mode != Mode::Find => {
            paint.fg(Ink::Accent, &format!("find: {query} "))
        }
        (Some(name), _) => paint.dim(&format!("esc returns to {name} ")),
        _ => String::new(),
    };
    spread(&left, &right, width)
}

fn list(a: &Agents, paint: &dyn Paint, width: usize, room: usize) -> Vec<String> {
    let rows = a.rows();
    if rows.is_empty() {
        let text = if a.sessions.is_empty() {
            "No agents run in the background. Describe a task below and press enter: the agent keeps working when this terminal closes."
        } else {
            "No agent matches. esc shows all."
        };
        return wrap(text, width.saturating_sub(4).min(76), 4)
            .iter()
            .map(|line| format!("  {}", paint.dim(line)))
            .collect();
    }
    let now = util::now_ms();
    let labels = a.sessions.iter().map(|s| visible_width(s.label()));
    let name_width = labels.max().unwrap_or(0).clamp(8, 28).min(width / 3);
    let mut lines = Vec::new();
    let mut at = 0;
    for row in rows {
        match row {
            Row::Heading(label) => {
                if !lines.is_empty() {
                    lines.push(String::new());
                }
                let label = match a.group_by {
                    GroupBy::State => label.to_owned(),
                    GroupBy::Directory => util::tilde(label),
                };
                lines.push(format!(" {}", paint.dim(&label)));
            }
            Row::Agent(info) => {
                let selected = a.selected.as_deref() == Some(info.id.as_str());
                if selected {
                    at = lines.len();
                }
                lines.push(agent(a, info, selected, paint, name_width, width, now));
            }
            Row::More(count) => {
                let selected = a.selected.as_deref() == Some(MORE);
                if selected {
                    at = lines.len();
                }
                let text = paint.dim(&format!("… {count} more"));
                lines.push(mark(selected, &text, paint, width));
            }
        }
    }
    // The selected row stays in sight, with its heading when it is the first of its group.
    let start = (at + 2)
        .saturating_sub(room)
        .min(lines.len().saturating_sub(room));
    lines.into_iter().skip(start).take(room).collect()
}

fn mark(selected: bool, text: &str, paint: &dyn Paint, width: usize) -> String {
    if selected {
        paint.selected(&format!(" {} {text}", paint.fg(Ink::Accent, "❯")), width)
    } else {
        format!("   {text}")
    }
}

/// `❯ ✻ name   what it does   2m`
fn agent(
    a: &Agents,
    info: &SessionInfo,
    selected: bool,
    paint: &dyn Paint,
    name_width: usize,
    width: usize,
    now: u64,
) -> String {
    let glyph = paint.fg(ink_of(info), view::state_glyph(info, a.frame));
    let name = fit(info.label(), name_width);
    let name = if selected {
        paint.accent(&name)
    } else if info.state.is_live() || info.attention.is_some() {
        name
    } else {
        paint.dim(&name)
    };
    let mut age = match (info.state, info.status.run_started_at) {
        (State::Working, Some(started)) => util::fmt_age(now.saturating_sub(started)),
        _ => view::age(info, now),
    };
    if !info.clients.is_empty() {
        age = format!("⇄ {age}");
    }
    let room = width.saturating_sub(name_width + visible_width(&age) + 10);
    let mut doing = view::badges(info);
    for part in [
        match info.kind {
            Kind::Pty => String::new(),
            Kind::Rpc => "rpc".into(),
            Kind::Acp => "acp".into(),
        },
        view::activity(info),
    ] {
        if !doing.is_empty() && !part.is_empty() {
            doing.push_str(" · ");
        }
        doing.push_str(&part);
    }
    let doing = fit(&truncate(&doing, room), room);
    let doing = if view::state_group(info) == Group::NeedsInput {
        doing
    } else {
        paint.dim(&doing)
    };
    let text = format!("{glyph} {name}  {doing}  {}", paint.dim(&age));
    mark(selected, &text, paint, width)
}

/// The selected agent's details and the end of its conversation, `room` lines.
fn peek(
    a: &Agents,
    info: &SessionInfo,
    paint: &dyn Paint,
    width: usize,
    room: usize,
) -> Vec<String> {
    let now = util::now_ms();
    let state = format!("{} · {}", view::state_label(info), view::age(info, now));
    let title = format!(
        "{} {} {} {} ",
        paint.fg(Ink::Border, "──"),
        paint.accent(info.label()),
        paint.fg(ink_of(info), &state),
        paint.dim(&info.id),
    );
    let rest = width.saturating_sub(visible_width(&title));
    let mut out = vec![format!("{title}{}", paint.rule(rest))];
    let inner = width.saturating_sub(4);
    let mut facts = vec![view::place(info)];
    facts.extend(Some(view::usage(info)).filter(|u| !u.is_empty()));
    if !info.clients.is_empty() {
        let hosts = info
            .clients
            .iter()
            .map(|c| c.host.as_deref().unwrap_or(&c.name));
        facts.push(format!("⇄ {}", hosts.collect::<Vec<_>>().join(", ")));
    }
    out.push(format!(
        "  {}",
        paint.dim(&truncate(&facts.join(" · "), inner))
    ));
    if let Some(error) = info
        .status
        .error
        .as_deref()
        .filter(|_| info.attention.is_some())
    {
        out.extend(
            wrap(error, inner, 2)
                .iter()
                .map(|l| format!("  {}", paint.fg(Ink::Bad, l))),
        );
    }
    let mut items = match &a.transcript {
        Some((id, items)) if id == &info.id => transcript(items, paint, inner),
        _ => Vec::new(),
    };
    if let Some(tool) = info.status.tool.as_deref().filter(|_| info.state.is_live()) {
        items.push(paint.fg(Ink::Accent, &truncate(&format!("⚙ {tool}"), inner)));
    }
    if let Some(reason) = info
        .exit_reason
        .as_deref()
        .filter(|_| !info.state.is_live())
    {
        items.push(paint.dim(reason));
    }
    if items.is_empty() {
        items.push(paint.dim("No conversation yet."));
    }
    let skip = items.len().saturating_sub(room.saturating_sub(out.len()));
    out.extend(items.into_iter().skip(skip).map(|line| format!("  {line}")));
    out.truncate(room);
    out
}

fn transcript(items: &[TranscriptItem], paint: &dyn Paint, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        match item.role.as_str() {
            "user" => {
                for (i, line) in wrap(&item.text, width.saturating_sub(2), 4)
                    .iter()
                    .enumerate()
                {
                    let mark = if i == 0 { "› " } else { "  " };
                    out.push(paint.fg(Ink::Accent, &format!("{mark}{line}")));
                }
            }
            "tool" => {
                let tool = item.tool.as_deref().unwrap_or("tool");
                let text = match item.text.as_str() {
                    "" => format!("  ⚙ {tool}"),
                    text => format!("  ⚙ {tool}: {text}"),
                };
                out.push(paint.dim(&truncate(&text, width)));
            }
            _ => out.extend(wrap(&item.text, width, 12)),
        }
    }
    out
}

/// The `/commands` that match the start of the input.
fn menu(a: &Agents, paint: &dyn Paint, width: usize) -> Vec<String> {
    if a.mode != Mode::Normal || a.peek {
        return Vec::new();
    }
    input::matching(&a.input.text)
        .iter()
        .map(|command| {
            let usage = format!("{} {}", command.name, command.usage);
            let line = format!(
                "   {}{}",
                paint.fg(Ink::Accent, &fit(&usage, 24)),
                paint.dim(command.help)
            );
            truncate(&line, width)
        })
        .collect()
}

fn input_box(a: &Agents, paint: &dyn Paint, width: usize) -> Vec<String> {
    let reply = a.peek && a.current().is_some();
    let (field, label, placeholder) = match &a.mode {
        Mode::Find => (
            &a.query,
            "find",
            "name, directory, branch, or prompt".to_owned(),
        ),
        Mode::Rename { .. } => (&a.input, "name", String::new()),
        _ if reply => {
            let name = a.current().map(SessionInfo::label).unwrap_or_default();
            (&a.input, "", format!("reply to {name}"))
        }
        _ => (&a.input, "", "describe a task for a new agent".to_owned()),
    };
    let mark = if label.is_empty() {
        paint.fg(Ink::Accent, "❯")
    } else {
        paint.fg(Ink::Accent, &format!("{label} ❯"))
    };
    let indent = visible_width(&mark) + 2;
    let mut out = vec![paint.rule(width)];
    if field.is_empty() {
        out.push(format!(
            " {mark} \x1b[7m \x1b[27m{}",
            paint.dim(&placeholder)
        ));
    } else {
        let (lines, cursor) = field.lines(width.saturating_sub(indent + 1), true);
        let start = (cursor + 1).saturating_sub(INPUT_LINES);
        for (i, line) in lines.iter().enumerate().skip(start).take(INPUT_LINES) {
            out.push(if i == start {
                format!(" {mark} {line}")
            } else {
                format!("{}{line}", " ".repeat(indent))
            });
        }
    }
    out.push(paint.rule(width));
    out
}

fn footer(a: &Agents, paint: &dyn Paint, width: usize) -> String {
    let typed = !a.input.is_empty();
    let quit = if a.back.is_some() { "back" } else { "leave" };
    let pairs: Vec<(&str, &str)> = match &a.mode {
        Mode::Help => vec![("any key", "back")],
        Mode::Find => vec![("enter", "open"), ("esc", "show all")],
        Mode::Rename { .. } => vec![("enter", "rename"), ("esc", "cancel")],
        Mode::Normal if a.peek && typed => vec![("enter", "send"), ("esc", "clear")],
        Mode::Normal if a.peek => vec![
            ("enter", "open"),
            ("type", "reply"),
            ("ctrl+x", "stop"),
            ("esc", "close"),
        ],
        Mode::Normal if typed => vec![
            ("enter", "start"),
            ("ctrl+o", "start and open"),
            ("esc", "clear"),
        ],
        Mode::Normal if a.current().is_some() => vec![
            ("enter", "open"),
            ("space", "peek"),
            ("ctrl+x", "stop"),
            ("?", "keys"),
            ("esc", quit),
        ],
        Mode::Normal => vec![("?", "keys"), ("esc", quit)],
    };
    if let Some(note) = &a.note {
        return format!(" {}", note.line(paint, a.frame));
    }
    let hints = hints(&pairs, paint, width.saturating_sub(2));
    let target = format!(" {}", target(a, paint));
    if visible_width(&target) + visible_width(&hints) + 3 > width {
        return format!(" {hints}");
    }
    spread(&target, &format!("{hints} "), width)
}

/// Where new agents start: `~/src/app ⎇ main · worktree · model`.
fn target(a: &Agents, paint: &dyn Paint) -> String {
    let target = &a.target;
    let mut parts = vec![match &target.branch {
        Some(branch) => format!("{} ⎇ {branch}", util::tilde(&target.cwd)),
        None => util::tilde(&target.cwd),
    }];
    match &target.worktree {
        Worktree::Off => {}
        Worktree::Auto => parts.push("own worktree".into()),
        Worktree::Branch(branch) => parts.push(format!("worktree {branch}")),
    }
    parts.extend(target.model.clone());
    if !target.args.is_empty() {
        parts.push(target.args.join(" "));
    }
    paint.dim(&parts.join(" · "))
}

fn help(paint: &dyn Paint, leave_key: &str, width: usize) -> Vec<String> {
    const KEYS: &[(&str, &str)] = &[
        ("enter, →", "Open; with text, start"),
        ("ctrl+o", "Start and open"),
        ("space", "Peek and reply"),
        ("ctrl+x", "Stop; again, remove"),
        ("ctrl+r", "Rename"),
        ("ctrl+t", "Pin to the top"),
        ("ctrl+s", "Group by directory"),
        ("ctrl+f", "Find"),
        ("ctrl+j, \\ enter", "New line"),
        ("@DIR task", "Start in a directory"),
        ("/cwd /model", "Set for new agents"),
        ("/worktree /args", "Set for new agents"),
        ("/stop /abort", "In a reply: stop it"),
    ];
    let key_width = 17;
    let mut out: Vec<String> = KEYS
        .iter()
        .map(|(key, text)| {
            format!(
                "   {}{}",
                paint.fg(Ink::Accent, &fit(key, key_width)),
                truncate(text, width.saturating_sub(key_width + 4))
            )
        })
        .collect();
    out.push(String::new());
    let text =
        format!("In an open agent, ← shows this view. {leave_key} leaves the agent running.");
    out.extend(
        wrap(&text, width.saturating_sub(6), 3)
            .iter()
            .map(|l| format!("   {}", paint.dim(l))),
    );
    out
}
