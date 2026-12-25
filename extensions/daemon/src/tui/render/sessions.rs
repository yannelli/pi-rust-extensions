//! The sessions page: the list, and beside it on wide screens the details and the last messages.

use pi_ext_sdk::style::{fit, truncate, visible_width};

use super::{Ink, Paint, ink_of, wrap};
use crate::proto::{SessionInfo, TranscriptItem};
use crate::tui::model::{Browser, Filter, Mode};
use crate::{util, view};

fn filter_tabs(b: &Browser, paint: &dyn Paint) -> String {
    let mut line = String::from(" ");
    for filter in Filter::ALL {
        let count = match filter {
            Filter::All => b.sessions.len(),
            Filter::Running => b.sessions.iter().filter(|s| s.state.is_live()).count(),
            Filter::Attention => b.sessions.iter().filter(|s| s.attention.is_some()).count(),
            Filter::Ended => b.sessions.iter().filter(|s| !s.state.is_live()).count(),
        };
        let label = format!("{} {count}", filter.label());
        line.push_str(&if filter == b.filter {
            paint.bold(&paint.fg(Ink::Accent, &label))
        } else {
            paint.dim(&label)
        });
        line.push_str("   ");
    }
    if !b.query.text.is_empty() && !matches!(b.mode, Mode::Filter) {
        line.push_str(&paint.fg(Ink::Accent, &format!("/{}", b.query.text)));
    }
    line
}

pub(super) fn sessions(b: &Browser, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
    let mut out = vec![filter_tabs(b, paint)];
    let visible = b.visible();
    if visible.is_empty() {
        out.push(String::new());
        let text = if b.sessions.is_empty() {
            "No sessions yet. Press n to start pi in the daemon: it keeps working when this terminal closes or SSH drops."
        } else {
            "No session matches. tab changes the view, esc clears the filter."
        };
        for line in wrap(text, width.saturating_sub(4), 4) {
            out.push(format!("  {}", paint.dim(&line)));
        }
        return out;
    }
    let split = width >= 96;
    let list_width = if split {
        (width * 45 / 100).clamp(40, 64)
    } else {
        width
    };
    let rows = height.saturating_sub(1);
    let list = list(b, &visible, paint, list_width, rows);
    if !split {
        out.extend(list);
        return out;
    }
    let detail_width = width - list_width - 3;
    let detail = match b.current() {
        Some(info) => detail(b, info, paint, detail_width, rows),
        None => Vec::new(),
    };
    for i in 0..rows {
        let left = list.get(i).cloned().unwrap_or_default();
        let right = detail.get(i).cloned().unwrap_or_default();
        out.push(format!(
            "{} {} {right}",
            fit(&left, list_width),
            paint.fg(Ink::Border, "│")
        ));
    }
    out
}

/// Two lines per session: state, name, age; then where and what it does.
fn list(
    b: &Browser,
    visible: &[&SessionInfo],
    paint: &dyn Paint,
    width: usize,
    rows: usize,
) -> Vec<String> {
    let now = util::now_ms();
    let per = 2;
    let fits = (rows / per).max(1);
    let at = visible
        .iter()
        .position(|s| Some(s.id.as_str()) == b.selected.as_deref())
        .unwrap_or(0);
    let start = if at >= fits { at + 1 - fits } else { 0 };
    let mut out = Vec::new();
    for info in visible.iter().skip(start).take(fits) {
        let selected = Some(info.id.as_str()) == b.selected.as_deref();
        let ink = ink_of(info);
        let glyph = paint.fg(ink, view::state_glyph(info, b.frame));
        let state = view::state_label(info);
        let age = view::age(info, now);
        let clients = if info.clients.is_empty() {
            String::new()
        } else {
            format!(" ⇄{}", info.clients.len())
        };
        let right = format!("{state} {age:>3}{clients}");
        let name_room = width.saturating_sub(visible_width(&right) + 6);
        let name = fit(info.label(), name_room);
        let first = format!(" {glyph} {} {}", paint.bold(&name), paint.fg(ink, &right));
        let badges = view::badges(info);
        let doing = view::activity(info);
        let mut second = view::place(info);
        if !doing.is_empty() {
            second = format!("{doing} · {second}");
        }
        if !badges.is_empty() {
            second = format!("{badges} · {second}");
        }
        let second = format!(
            "   {}",
            paint.dim(&truncate(&second, width.saturating_sub(4)))
        );
        if selected {
            out.push(paint.selected(&first, width));
        } else {
            out.push(first);
        }
        out.push(second);
    }
    if visible.len() > fits {
        let shown = format!(
            " {}–{} of {}",
            start + 1,
            (start + fits).min(visible.len()),
            visible.len()
        );
        if out.len() < rows {
            out.push(paint.dim(&shown));
        }
    }
    out
}

fn detail(
    b: &Browser,
    info: &SessionInfo,
    paint: &dyn Paint,
    width: usize,
    rows: usize,
) -> Vec<String> {
    let now = util::now_ms();
    let ink = ink_of(info);
    let mut out = vec![format!(
        "{}  {}",
        paint.bold(info.label()),
        paint.dim(&info.id)
    )];
    let mut state = format!(
        "{} {}",
        paint.fg(ink, view::state_glyph(info, b.frame)),
        paint.fg(ink, view::state_label(info))
    );
    if let Some(started) = info
        .status
        .run_started_at
        .filter(|_| info.state == crate::proto::State::Working)
    {
        state.push_str(&paint.dim(&format!(
            " · {}",
            util::fmt_duration(now.saturating_sub(started))
        )));
    } else {
        state.push_str(&paint.dim(&format!(" · {} ago", view::age(info, now))));
    }
    if !info.clients.is_empty() {
        let names: Vec<String> = info
            .clients
            .iter()
            .map(|c| c.host.clone().unwrap_or_else(|| c.name.clone()))
            .collect();
        state.push_str(&paint.dim(&format!(" · ⇄ {}", names.join(", "))));
    }
    out.push(state);
    out.push(paint.dim(&truncate(&view::place(info), width)));
    let usage = view::usage(info);
    if !usage.is_empty() {
        out.push(paint.dim(&usage));
    }
    let badges = view::badges(info);
    if !badges.is_empty() {
        out.push(paint.fg(Ink::Accent, &truncate(&badges, width)));
    }
    if let Some(error) = &info.status.error {
        for line in wrap(error, width, 2) {
            out.push(paint.fg(Ink::Bad, &line));
        }
    }
    if !info.state.is_live()
        && let Some(reason) = &info.exit_reason
    {
        out.push(paint.dim(reason));
    }
    if let Some(tool) = info.status.tool.as_deref().filter(|_| info.state.is_live()) {
        out.push(paint.fg(Ink::Accent, &truncate(&format!("⚙ {tool}"), width)));
    }
    out.push(paint.fg(Ink::Border, &"╌".repeat(width.min(60))));
    let room = rows.saturating_sub(out.len());
    let items = match &b.transcript {
        Some((id, items)) if id == &info.id => transcript_lines(items, paint, width),
        _ => fallback_preview(info, paint, width),
    };
    let skip = items.len().saturating_sub(room);
    out.extend(items.into_iter().skip(skip));
    out
}

fn transcript_lines(items: &[TranscriptItem], paint: &dyn Paint, width: usize) -> Vec<String> {
    if items.is_empty() {
        return vec![paint.dim("No conversation yet.")];
    }
    let mut out = Vec::new();
    for item in items {
        match item.role.as_str() {
            "user" => {
                for (i, line) in wrap(&item.text, width.saturating_sub(2), 4)
                    .into_iter()
                    .enumerate()
                {
                    let mark = if i == 0 { "› " } else { "  " };
                    out.push(paint.fg(Ink::Accent, &format!("{mark}{line}")));
                }
            }
            "tool" => out.push(paint.dim(&truncate(
                &format!(
                    "  ⚙ {}",
                    if item.text.is_empty() {
                        item.tool.clone().unwrap_or_default()
                    } else {
                        format!("{}: {}", item.tool.as_deref().unwrap_or("tool"), item.text)
                    }
                ),
                width,
            ))),
            _ => {
                for line in wrap(&item.text, width, 8) {
                    out.push(line);
                }
            }
        }
    }
    out
}

fn fallback_preview(info: &SessionInfo, paint: &dyn Paint, width: usize) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(prompt) = &info.status.last_prompt {
        out.push(paint.fg(Ink::Accent, &truncate(&format!("› {prompt}"), width)));
    }
    if let Some(text) = &info.status.last_text {
        out.extend(wrap(text, width, 12));
    }
    if out.is_empty() {
        out.push(paint.dim("No conversation yet."));
    }
    out
}
