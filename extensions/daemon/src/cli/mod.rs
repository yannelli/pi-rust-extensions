//! The command line: `pi agents ...` and its shortcuts (`pi attach`, `pi --bg`), and
//! `pi daemon ...`. pi starts it as `pi-rust-ext daemon [agents] <command>`.

/// `println!` that ends the program when the reader of its output is gone, as with `| head`.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write;
        if writeln!(std::io::stdout(), $($arg)*).is_err() {
            std::process::exit(0);
        }
    }};
}
mod agents;
mod daemon;
mod program;

use std::collections::{BTreeMap, VecDeque};
use std::process::ExitCode;

pub use program::{
    agents_hint, daemon_hint, host_runs_commands, pi_file, pi_program, service_pi, started_by_pi,
};

use crate::paths::Paths;
use crate::tui::terminal;

const AGENTS_HELP: &str = "\
Background agents: pi sessions that keep running when the terminal closes or SSH drops.

  pi agents                 Show the agents; type a task to start one
  pi --bg \"TASK\"            Start an agent in the background
  pi attach [AGENT]         Open an agent in this terminal (-r: read-only)
                            {leave} leaves it running; ← on an empty prompt shows all agents
  pi logs AGENT             Show the conversation (-n N messages, -f follows)
  pi stop AGENT...          Stop agents (--now kills them)
  pi respawn AGENT...       Start agents again with their conversations (--all: the running ones)
  pi rm AGENT...            Remove ended agents from the list (-f: running ones too)

  pi agents ls [--json] [--cwd DIR]
  pi agents new [TASK] [-n NAME] [-C DIR] [--worktree[=BRANCH]] [-d] [-- PI_ARGS]
                            Start an agent and open it (-d: stay in the background)
  pi agents send AGENT TEXT
                            Send a prompt (--steer, --follow-up, --keys, --wait; - reads stdin)
  pi agents wait AGENT [--timeout SECS]
                            Wait until pi is idle (exit 0), asks a question (3), or failed (1)
  pi agents rename AGENT NAME
  pi agents pin | unpin AGENT

AGENT is an id, a name, or the start of either.
";

const DAEMON_HELP: &str = "\
The daemon that runs the background agents. It starts when an agent needs it.

  pi daemon                 Show the settings
  pi daemon status [--json]
  pi daemon logs [-n N] [-f]
  pi daemon start | stop | restart
                            restart starts the running agents again
  pi daemon run             Run the daemon in this terminal
  pi daemon install | uninstall
                            Start the daemon at login (systemd, launchd, or a task)
  pi daemon config [path | edit | get KEY | set KEY VALUE | unset KEY]
  pi daemon doctor          Check the setup
  pi daemon events [TOPIC...]
                            Print events as JSON lines

  pi --mode rpc|acp --daemon[=NAME] [PI_ARGS]
                            Run pi in the daemon for Paseo or an editor; NAME reconnects
                            to the same pi
";

/// The help with the commands as this program was started.
fn help(text: &str) -> String {
    let leave = if cfg!(unix) { "ctrl+z" } else { "ctrl+\\" };
    let text = text.replace("{leave}", leave);
    if started_by_pi() {
        return text;
    }
    let lines = text.lines().map(|line| {
        let Some(command) = line.strip_prefix("  pi ") else {
            return format!("{line}\n");
        };
        match command.split(' ').next().unwrap_or_default() {
            "daemon" => format!("  pi-rust-ext {command}\n"),
            "agents" => format!("  pi-rust-ext daemon {command}\n"),
            "attach" | "logs" | "stop" | "respawn" | "rm" => {
                format!("  pi-rust-ext daemon agents {command}\n")
            }
            // Flags of pi itself.
            _ => String::new(),
        }
    });
    lines.collect()
}

fn print_help(text: &str) -> ExitCode {
    say!("{}", help(text).trim_end());
    ExitCode::SUCCESS
}

pub fn main(args: Vec<String>) -> ExitCode {
    let mut args = Args::new(args);
    if let Err(message) = args.state_dir() {
        return report(Err(message));
    }
    let interactive = crate::term::stdin_is_terminal() && crate::term::stdout_is_terminal();
    match args.command().as_deref() {
        Some(crate::pty::EXEC_COMMAND) => exec(args),
        Some("run" | "serve") => daemon::serve(args),
        Some("agents") => match args.command().as_deref() {
            Some("-h" | "--help" | "help") => print_help(AGENTS_HELP),
            command => {
                let command = command.map(str::to_owned);
                block_on(async { report(run_agents(command, args, interactive).await) })
            }
        },
        Some("-h" | "--help" | "help") => print_help(DAEMON_HELP),
        Some("-V" | "--version" | "version") => {
            say!("pi daemon {}", crate::VERSION);
            ExitCode::SUCCESS
        }
        None if interactive => block_on(terminal::settings(Paths::from_env())),
        command => {
            let command = command.unwrap_or("status").to_owned();
            block_on(async { report(run_daemon(&command, args).await) })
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

async fn run_agents(command: Option<String>, args: Args, interactive: bool) -> Outcome {
    let paths = Paths::from_env();
    let Some(command) = command else {
        if interactive && !args.has("--json") {
            return agents::view(paths, args).await;
        }
        return agents::list(&paths, args).await;
    };
    match command.as_str() {
        "new" => agents::new(&paths, args).await,
        "bg" => agents::background(&paths, args).await,
        "attach" => agents::attach(&paths, args).await,
        "ls" | "list" => agents::list(&paths, args).await,
        "send" => agents::send(&paths, args).await,
        "logs" => agents::logs(&paths, args).await,
        "wait" => agents::wait(&paths, args).await,
        "stop" => agents::stop(&paths, args).await,
        "respawn" => agents::respawn(&paths, args).await,
        "rename" => agents::rename(&paths, args).await,
        "pin" => agents::pin(&paths, args, true).await,
        "unpin" => agents::pin(&paths, args, false).await,
        "rm" | "remove" => agents::remove(&paths, args).await,
        "open" => agents::open(paths, args).await,
        "moved" => agents::moved(&paths, args).await,
        "proxy" => crate::proxy::run(&paths, args).await,
        other => Err(format!(
            "unknown command {other:?}; see `{}`",
            agents_hint("help")
        )),
    }
}

async fn run_daemon(command: &str, args: Args) -> Outcome {
    let paths = Paths::from_env();
    match command {
        "status" => daemon::status(&paths, args).await,
        "logs" => daemon::logs(&paths, args).await,
        "doctor" => daemon::doctor(&paths, args).await,
        "start" => daemon::start(&paths, args).await,
        "stop" => daemon::stop(&paths, args).await,
        "restart" => daemon::restart(&paths, args).await,
        "events" => daemon::events(&paths, args).await,
        "config" => daemon::config(&paths, args).await,
        "install" => daemon::install(&paths, args),
        "uninstall" => daemon::uninstall(&paths, args),
        other => Err(format!(
            "unknown command {other:?}; see `{}`",
            daemon_hint("help")
        )),
    }
}

fn report(result: Outcome) -> ExitCode {
    result.unwrap_or_else(|message| {
        eprintln!("{}", error_line(&message));
        ExitCode::FAILURE
    })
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

    /// `--state-dir DIR` stands for `PI_DAEMON_DIR` where the environment cannot be set, as in a
    /// Windows task.
    fn state_dir(&mut self) -> Result<(), String> {
        if let Some(dir) = self.value(&["--state-dir"])? {
            crate::paths::set_state_dir(dir.into());
        }
        Ok(())
    }

    fn has(&self, name: &str) -> bool {
        self.items.iter().any(|item| item == name)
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

    /// `--name`, `--name=VALUE`, or neither.
    pub fn optional_value(&mut self, name: &str) -> Option<Option<String>> {
        let found = |item: &String| match item.strip_prefix(name) {
            Some("") => Some(None),
            Some(rest) => rest.strip_prefix('=').map(|value| Some(value.to_owned())),
            None => None,
        };
        let at = self.items.iter().position(|item| found(item).is_some())?;
        self.items.remove(at).as_ref().and_then(found)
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
            return Err(format!(
                "unknown option {flag}; see `{}`",
                agents_hint("help")
            ));
        }
        Ok(self.items.drain(..).collect())
    }

    /// Exactly one positional argument.
    pub fn one(&mut self, what: &str) -> Result<String, String> {
        let mut all = self.positionals()?;
        match all.len() {
            1 => Ok(all.remove(0)),
            0 => Err(format!("which {what}? see `{}`", agents_hint("ls"))),
            _ => Err(format!("expected one {what}, got {}", all.len())),
        }
    }

    /// The arguments after `--`.
    pub fn rest(&mut self) -> Vec<String> {
        std::mem::take(&mut self.rest)
    }

    /// The remaining arguments before `--`.
    pub fn options(&mut self) -> Vec<String> {
        self.items.drain(..).collect()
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
        "PI_DAEMON_NAME",
        "PI_CLI_PROGRAM",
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
