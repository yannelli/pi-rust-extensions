//! The new-session form and the settings, daemon, and help pages.

use pi_ext_sdk::style::{fit, truncate};

use super::{Ink, Paint, field_text, wrap};
use crate::tui::model::{Browser, NewForm};
use crate::tui::settings::{self, FIELDS};
use crate::util;

pub(super) fn new_form(
    form: &NewForm,
    paint: &dyn Paint,
    width: usize,
    height: usize,
) -> Vec<String> {
    let mut out = vec![format!(" {}", paint.bold("New session")), String::new()];
    let row = |index: usize, label: &str, value: String, hint: &str| -> String {
        let focused = form.focus == index;
        let marker = if focused {
            paint.fg(Ink::Accent, "›")
        } else {
            " ".into()
        };
        let value = if value.is_empty() && !focused {
            paint.dim(hint)
        } else {
            value
        };
        format!(" {marker} {}  {value}", paint.dim(&fit(label, 14)))
    };
    out.push(row(
        0,
        "Directory",
        field_text(&form.cwd, form.focus == 0),
        "",
    ));
    out.push(row(
        1,
        "Name",
        field_text(&form.name, form.focus == 1),
        "the directory name",
    ));
    out.push(row(
        2,
        "First prompt",
        field_text(&form.prompt, form.focus == 2),
        "optional",
    ));
    out.push(row(
        3,
        "pi arguments",
        field_text(&form.args, form.focus == 3),
        "optional, such as --model provider/id",
    ));
    let check = if form.worktree {
        paint.fg(Ink::Good, "[x]")
    } else {
        "[ ]".into()
    };
    out.push(row(
        4,
        "Git worktree",
        format!("{check} {}", paint.dim("its own branch and directory")),
        "",
    ));
    if form.worktree {
        out.push(row(
            5,
            "Branch",
            field_text(&form.branch, form.focus == 5),
            "pi/<name>",
        ));
    }
    out.push(String::new());
    let start = if form.focus == NewForm::FIELDS - 1 {
        paint.selected(" ▶ Start ", 9)
    } else {
        paint.fg(Ink::Accent, " ▶ Start ")
    };
    out.push(format!("   {start}"));
    out.push(String::new());
    for line in wrap(
        "pi starts in the daemon and this terminal attaches. Detach any time; pi keeps working, also when the terminal closes.",
        width.saturating_sub(4),
        3,
    ) {
        out.push(format!("   {}", paint.dim(&line)));
    }
    out.truncate(height);
    out
}

pub(super) fn settings_page(
    b: &Browser,
    paint: &dyn Paint,
    width: usize,
    height: usize,
) -> Vec<String> {
    let mut out = vec![format!(
        " {}  {}",
        paint.bold("Settings"),
        paint.dim(
            &b.daemon
                .as_ref()
                .map(|d| util::tilde(&d.config_path))
                .unwrap_or_default()
        )
    )];
    out.push(String::new());
    let label_width = FIELDS.iter().map(|f| f.label.len()).max().unwrap_or(10) + 2;
    for (i, field) in FIELDS.iter().enumerate() {
        let value = settings::display(&b.config, field);
        let value = if value.is_empty() {
            paint.dim("default")
        } else {
            paint.fg(Ink::Accent, &value)
        };
        let line = format!("   {}{value}", fit(field.label, label_width));
        if i == b.setting {
            out.push(paint.selected(&line, width));
        } else {
            out.push(line);
        }
    }
    out.push(String::new());
    let help = FIELDS.get(b.setting).map(|f| f.help).unwrap_or_default();
    for line in wrap(help, width.saturating_sub(6), 4) {
        out.push(format!("   {}", paint.dim(&line)));
    }
    if let Some(warning) = b.daemon.as_ref().and_then(|d| d.config_warning.as_ref()) {
        out.push(format!(
            "   {}",
            paint.fg(Ink::Warn, &truncate(warning, width.saturating_sub(4)))
        ));
    }
    out.truncate(height);
    out
}

pub(super) fn daemon_page(b: &Browser, paint: &dyn Paint, width: usize) -> Vec<String> {
    let mut out = vec![format!(" {}", paint.bold("Daemon")), String::new()];
    let Some(info) = &b.daemon else {
        out.push(format!(
            "   {}",
            paint.dim("No daemon runs. A new session starts one.")
        ));
        return out;
    };
    let row = |key: &str, value: String| format!("   {}{value}", paint.dim(&fit(key, 14)));
    out.push(row(
        "version",
        format!("{} · protocol {}", info.version, info.protocol),
    ));
    out.push(row("pid", format!("{} · {}", info.pid, info.platform)));
    out.push(row(
        "up",
        util::fmt_duration(util::now_ms().saturating_sub(info.started_at)),
    ));
    if let Some(memory) = info.memory_bytes {
        out.push(row("memory", util::fmt_bytes(memory)));
    }
    out.push(row(
        "started by",
        match info.launched_by.as_str() {
            "systemd" => "systemd-run --user".into(),
            "service" => "the login service".into(),
            "detach" => "a client (detached process)".into(),
            other => other.to_owned(),
        },
    ));
    out.push(row(
        "sessions",
        format!("{} · {} running", info.sessions, info.live),
    ));
    out.push(row(
        "socket",
        truncate(&util::tilde(&info.endpoint), width.saturating_sub(20)),
    ));
    out.push(row(
        "state",
        truncate(&util::tilde(&info.state_dir), width.saturating_sub(20)),
    ));
    out.push(row(
        "login service",
        if b.service_installed {
            "installed".into()
        } else {
            "not installed".into()
        },
    ));
    if info.idle_exit_minutes > 0 && info.launched_by != "service" {
        out.push(row(
            "idle exit",
            format!("after {} min without sessions", info.idle_exit_minutes),
        ));
    }
    if info.version != crate::VERSION {
        out.push(String::new());
        out.push(format!(
            "   {}",
            paint.fg(
                Ink::Warn,
                &format!(
                    "The daemon runs {}; this is {}. `{} restart` updates it.",
                    info.version,
                    crate::VERSION,
                    b.caps.prog
                )
            )
        ));
    }
    out
}

pub(super) fn help_page(b: &Browser, paint: &dyn Paint, width: usize) -> Vec<String> {
    let keys: &[(&str, &str)] = &[
        ("enter", "attach this terminal (revives an ended session)"),
        ("v", "attach read-only"),
        ("n", "new session, optionally in its own git worktree"),
        ("s", "send a prompt; while pi works it steers the run"),
        ("a", "abort pi's run"),
        ("x / X", "stop (revivable) / kill"),
        ("r", "revive an ended session with its conversation"),
        ("R", "rename"),
        ("d", "remove an ended session from the list"),
        ("m", "mark as seen"),
        ("/", "filter by name, id, or directory"),
        ("tab", "all · running · needs you · ended"),
        (",", "settings"),
        ("i", "daemon"),
    ];
    let mut out = vec![format!(" {}", paint.bold("Keys")), String::new()];
    for (key, text) in keys {
        out.push(format!(
            "   {}{}",
            paint.fg(Ink::Accent, &fit(key, 9)),
            truncate(text, width.saturating_sub(13))
        ));
    }
    out.push(String::new());
    let detach = crate::term::DetachKey::parse(&b.config.detach_key)
        .map(|k| k.label())
        .unwrap_or_else(|_| b.config.detach_key.clone());
    for line in wrap(
        &format!(
            "In an attached terminal, {detach} detaches. From a shell: {} new, {} a NAME, {} ls.",
            b.caps.prog, b.caps.prog, b.caps.prog
        ),
        width.saturating_sub(6),
        3,
    ) {
        out.push(format!("   {}", paint.dim(&line)));
    }
    out
}
