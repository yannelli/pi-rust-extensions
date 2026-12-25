//! The local terminal: raw mode, size, key matching, and the modes of attached programs.

mod input;
mod modes;
mod raw;
mod stdin;

pub use input::{DetachKey, split_keys};
pub use modes::ModeTracker;
pub use raw::{RawTerminal, size};
pub use stdin::StdinReader;

use std::io::IsTerminal;

pub fn stdin_is_terminal() -> bool {
    std::io::stdin().is_terminal()
}

pub fn stdout_is_terminal() -> bool {
    std::io::stdout().is_terminal()
}

pub fn stderr_is_terminal() -> bool {
    std::io::stderr().is_terminal()
}

/// The name of the terminal program, for terminal features such as OSC 9 notifications.
pub fn term_program() -> Option<String> {
    let program = std::env::var("TERM_PROGRAM").ok().filter(|p| !p.is_empty());
    program.or_else(|| {
        let term = std::env::var("TERM").unwrap_or_default();
        if term.contains("kitty") {
            Some("kitty".into())
        } else if term.contains("ghostty") {
            Some("ghostty".into())
        } else if std::env::var_os("WT_SESSION").is_some() {
            Some("WindowsTerminal".into())
        } else {
            None
        }
    })
}

/// Whether the terminal shows OSC 9 sequences as desktop notifications.
pub fn shows_osc9(term_program: Option<&str>) -> bool {
    matches!(
        term_program,
        Some("iTerm.app" | "WezTerm" | "ghostty" | "kitty" | "WindowsTerminal" | "vscode")
    )
}
