//! `pi-rust-ext daemon <command>`: the command line.

mod daemon;
mod sessions;

use std::collections::{BTreeMap, VecDeque};
use std::process::ExitCode;

use crate::paths::Paths;

/// The command that runs this CLI, for hints: `pi-daemon` through `daemon link`.
pub fn prog() -> String {
    std::env::var("PI_DAEMON_PROG")
        .ok()
        .filter(|p| !p.is_empty())
        .unwrap_or_else(|| "pi-rust-ext daemon".into())
}

const HELP: &str = "\
Detachable pi sessions. Agents keep running when the terminal closes or SSH drops.

Usage: {prog} [command]

Without a command, opens the session browser.

Sessions:
  new [-n NAME] [-C DIR] [-p PROMPT] [--worktree [--branch B]] [-d] [-- PI_ARGS]
                          Start pi in the daemon and attach (-d: stay detached)
  attach, a [SESSION] [-r]
                          Attach this terminal (-r: read-only). Detach with ctrl+\\
  ls [--json]             List sessions
  send SESSION TEXT       Send a prompt (--steer, --follow-up, or --keys; - reads stdin)
  tail SESSION [-n N] [-f]
                          Show the conversation (-f: follow)
  wait SESSION [--timeout SECS]
                          Wait until pi is idle, asks a question, or ends
  stop SESSION...         Stop pi; revive brings the conversation back
  kill SESSION...         Stop pi at once
  revive SESSION [-d]     Start an ended session again and attach
  rename SESSION NAME
  rm SESSION... [-f]      Remove ended sessions (-f: running ones too)

Daemon:
  status [--json]         Show the daemon
  doctor                  Check the setup
  start | shutdown | restart
                          restart revives the sessions that ran
  events [TOPIC...]       Print events as JSON lines
  config [path|edit|get KEY|set KEY VALUE]
  install | uninstall     Start the daemon at login (systemd, launchd, or a task)
  link [--dir DIR] [--name NAME]
                          Add the `pi-daemon` command to PATH
  run [--daemon-name N] PI_ARGS
                          Run `pi --mode rpc|acp` in the daemon for Paseo or an
                          editor; a name reconnects to the same pi

SESSION is an id, a name, or the start of either.
";

pub fn main(args: Vec<String>) -> ExitCode {
    let mut args = Args::new(args);
    let command = args.command();
    match command.as_deref() {
        Some(crate::pty::EXEC_COMMAND) => exec(args),
        Some("serve") => daemon::serve(args),
        Some("-h" | "--help" | "help") => {
            print!("{}", HELP.replace("{prog}", &prog()));
            ExitCode::SUCCESS
        }
        Some("-V" | "--version" | "version") => {
            println!("pi daemon {}", crate::VERSION);
            ExitCode::SUCCESS
        }
        None if crate::term::stdin_is_terminal() && crate::term::stdout_is_terminal() => {
            block_on(crate::tui::browse(Paths::from_env()))
        }
        None => {
            print!("{}", HELP.replace("{prog}", &prog()));
            ExitCode::SUCCESS
        }
        Some(name) => {
            let name = name.to_owned();
            block_on(run(name, args))
        }
    }
}

#[cfg(unix)]
fn exec(args: Args) -> ExitCode {
    crate::pty::exec_main(&args.into_vec())
}

#[cfg(windows)]
fn exec(_args: Args) -> ExitCode {
    eprintln!("{} is not used on Windows", crate::pty::EXEC_COMMAND);
    ExitCode::from(2)
}

fn block_on<F: std::future::Future<Output = ExitCode>>(future: F) -> ExitCode {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(future),
        Err(err) => {
            eprintln!("pi daemon: {err}");
            ExitCode::FAILURE
        }
    }
}

async fn run(command: String, args: Args) -> ExitCode {
    let paths = Paths::from_env();
    let result = match command.as_str() {
        "new" => sessions::new(&paths, args).await,
        "attach" | "a" => sessions::attach(&paths, args).await,
        "ls" | "list" => sessions::list(&paths, args).await,
        "send" => sessions::send(&paths, args).await,
        "tail" => sessions::tail(&paths, args).await,
        "wait" => sessions::wait(&paths, args).await,
        "stop" => sessions::stop(&paths, args, false).await,
        "kill" => sessions::stop(&paths, args, true).await,
        "revive" => sessions::revive(&paths, args).await,
        "rename" => sessions::rename(&paths, args).await,
        "rm" | "remove" => sessions::remove(&paths, args).await,
        "status" | "info" => daemon::status(&paths, args).await,
        "doctor" => daemon::doctor(&paths, args).await,
        "start" => daemon::start(&paths, args).await,
        "shutdown" => daemon::shutdown(&paths, args).await,
        "restart" => daemon::restart(&paths, args).await,
        "events" => daemon::events(&paths, args).await,
        "config" => daemon::config(&paths, args).await,
        "install" => daemon::install(&paths, args),
        "uninstall" => daemon::uninstall(&paths, args),
        "link" => daemon::link(&paths, args),
        "run" => crate::proxy::run(&paths, args).await,
        other => Err(format!("unknown command {other:?}; see `{} help`", prog())),
    };
    match result {
        Ok(code) => code,
        Err(message) => {
            eprintln!("{}", error_line(&message));
            ExitCode::FAILURE
        }
    }
}

fn error_line(message: &str) -> String {
    if crate::term::stderr_is_terminal() {
        format!("\x1b[31merror\x1b[0m {message}")
    } else {
        format!("error: {message}")
    }
}

pub type Outcome = Result<ExitCode, String>;

/// Hand-rolled argument parsing: flags may appear anywhere before `--`.
pub struct Args {
    items: VecDeque<String>,
    rest: Vec<String>,
}

impl Args {
    pub fn new(args: Vec<String>) -> Args {
        let mut items = VecDeque::new();
        let mut rest = Vec::new();
        let mut iter = args.into_iter();
        for arg in iter.by_ref() {
            if arg == "--" {
                rest.extend(iter.by_ref());
                break;
            }
            items.push_back(arg);
        }
        Args { items, rest }
    }

    /// The first argument when it is not a flag.
    fn command(&mut self) -> Option<String> {
        const TOP_FLAGS: &[&str] = &["-h", "--help", "-V", "--version"];
        match self.items.front() {
            Some(first) if !first.starts_with('-') || TOP_FLAGS.contains(&first.as_str()) => {
                self.items.pop_front()
            }
            _ => None,
        }
    }

    pub fn flag(&mut self, names: &[&str]) -> bool {
        let before = self.items.len();
        self.items.retain(|item| !names.contains(&item.as_str()));
        self.items.len() != before
    }

    /// `--name VALUE` or `--name=VALUE`.
    pub fn value(&mut self, names: &[&str]) -> Result<Option<String>, String> {
        let mut i = 0;
        while i < self.items.len() {
            let item = &self.items[i];
            if let Some((name, value)) = item.split_once('=')
                && names.contains(&name)
            {
                let value = value.to_owned();
                self.items.remove(i);
                return Ok(Some(value));
            }
            if names.contains(&item.as_str()) {
                let name = item.clone();
                self.items.remove(i);
                return match self.items.remove(i) {
                    Some(value) => Ok(Some(value)),
                    None => Err(format!("{name} needs a value")),
                };
            }
            i += 1;
        }
        Ok(None)
    }

    pub fn number(&mut self, names: &[&str]) -> Result<Option<u64>, String> {
        match self.value(names)? {
            Some(text) => text
                .parse()
                .map(Some)
                .map_err(|_| format!("{} needs a number, not {text:?}", names[0])),
            None => Ok(None),
        }
    }

    /// The remaining arguments that are not flags, after flags were taken.
    pub fn positionals(&mut self) -> Result<Vec<String>, String> {
        if let Some(flag) = self
            .items
            .iter()
            .find(|i| i.starts_with('-') && i.len() > 1)
        {
            return Err(format!("unknown option {flag}; see `{} help`", prog()));
        }
        Ok(self.items.drain(..).collect())
    }

    /// Exactly one positional argument.
    pub fn one(&mut self, what: &str) -> Result<String, String> {
        let mut all = self.positionals()?;
        match all.len() {
            1 => Ok(all.remove(0)),
            0 => Err(format!("which {what}? see `{} help`", prog())),
            _ => Err(format!("expected one {what}, got {}", all.len())),
        }
    }

    /// The arguments after `--`.
    pub fn rest(&mut self) -> Vec<String> {
        std::mem::take(&mut self.rest)
    }

    /// The remaining arguments, those after `--` last and without the `--`.
    pub fn take_all(&mut self) -> Vec<String> {
        let mut out: Vec<String> = self.items.drain(..).collect();
        out.append(&mut self.rest);
        out
    }

    #[cfg(unix)]
    pub fn into_vec(self) -> Vec<String> {
        let mut out: Vec<String> = self.items.into_iter().collect();
        if !self.rest.is_empty() {
            out.push("--".into());
            out.extend(self.rest);
        }
        out
    }
}

/// The environment for pi in new and revived sessions: this process's, without variables that
/// describe another daemon session or a multiplexer between this terminal and pi.
pub fn session_env() -> BTreeMap<String, String> {
    const DROP: &[&str] = &[
        "PI_DAEMON_SESSION",
        "PI_DAEMON_SESSION_TOKEN",
        "PI_DAEMON_SOCKET",
        "PI_DAEMON_PROG",
        "PI_DAEMON_NAME",
        "TMUX",
        "TMUX_PANE",
        "STY",
        "ZELLIJ",
        "ZELLIJ_SESSION_NAME",
    ];
    std::env::vars()
        .filter(|(key, _)| !DROP.contains(&key.as_str()))
        .collect()
}

/// Color helpers that do nothing when stdout is not a terminal.
pub struct Paint {
    on: bool,
}

impl Paint {
    pub fn stdout() -> Paint {
        Paint {
            on: crate::term::stdout_is_terminal() && std::env::var_os("NO_COLOR").is_none(),
        }
    }

    pub fn fg(&self, color: pi_ext_sdk::style::Color, text: &str) -> String {
        if self.on {
            pi_ext_sdk::style::fg(color, text)
        } else {
            text.to_owned()
        }
    }

    pub fn dim(&self, text: &str) -> String {
        if self.on {
            pi_ext_sdk::style::dim(text)
        } else {
            text.to_owned()
        }
    }

    pub fn bold(&self, text: &str) -> String {
        if self.on {
            pi_ext_sdk::style::bold(text)
        } else {
            text.to_owned()
        }
    }
}
