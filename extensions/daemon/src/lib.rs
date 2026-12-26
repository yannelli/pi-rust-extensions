//! `daemon`: detachable pi sessions.
//!
//! One small daemon (`pi-rust-ext daemon serve`) owns pi processes in pseudo-terminals. Clients
//! attach and detach over a private local socket, so an agent keeps working when a terminal
//! closes or an SSH connection drops. Inside each pi that the daemon runs, this same extension
//! reports structured status to the daemon and takes remote prompts. Outside the daemon it adds
//! the agents view and the `/daemon` settings, and registers no events.
//!
//! [`client`] and [`proto`] are the public API for other extensions and tools.

mod attach;
mod bridge;
pub(crate) mod cli;
pub mod client;
mod config;
mod control;
#[cfg(test)]
mod describe;
mod ipc;
mod launcher;
mod paths;
mod peer;
pub mod proto;
mod proxy;
mod pty;
mod saved;
mod server;
mod sys;
mod term;
mod transcript;
mod tui;
mod util;
mod view;

use std::process::ExitCode;

pub use config::Config;
pub use paths::Paths;

/// The extension's name, and its first argument of `pi-rust-ext`.
pub const NAME: &str = "daemon";
/// The release of this extension, reported to clients and compared on attach.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `pi-rust-ext daemon [command]`. Without a command it serves the extension protocol when pi
/// starts it (stdin is a pipe), and opens the agents view in a terminal.
pub fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(2).collect();
    if args == ["--describe"] || (args.is_empty() && !term::stdin_is_terminal()) {
        return bridge::extension().run();
    }
    cli::main(args)
}
