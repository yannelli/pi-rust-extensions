//! Programs in pseudo-terminals: `posix_openpt` on Unix, ConPTY on Windows; or with plain pipes for
//! pi's `rpc` and `acp` modes. On Unix, [`pump`] moves the bytes and can freeze for a handover;
//! on Windows, small threads make blocking reads and writes.

use std::collections::BTreeMap;
use std::io;
#[cfg(windows)]
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

#[cfg(any(windows, test))]
mod cmdline;
mod pipes;
#[cfg(unix)]
pub mod pump;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
pub use pipes::adopt_pipes;
pub use pipes::spawn_pipes;
#[cfg(unix)]
pub use unix::adopt as adopt_pty;

#[cfg(unix)]
pub use unix::exec_main;

/// Whether Windows runs `program` through cmd.exe. Windows drops trailing dots and spaces from a
/// file name, so `pi.cmd. ` is a batch file too (CVE-2024-43402).
pub fn is_batch_file(program: &str) -> bool {
    let name = program.trim_end_matches(['.', ' ']).to_ascii_lowercase();
    name.ends_with(".cmd") || name.ends_with(".bat")
}

/// The hidden command that starts a program as the leader of a new terminal session.
pub const EXEC_COMMAND: &str = "__pty-exec";

pub struct Spec {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// The whole environment of the program.
    pub env: BTreeMap<String, String>,
    pub cols: u16,
    pub rows: u16,
}

/// How the Unix child becomes a session leader with the terminal as its controlling terminal:
/// `exe args... __pty-exec -- program args...`. Windows does not need it.
#[derive(Clone, Debug)]
#[cfg_attr(windows, allow(dead_code))]
pub struct Trampoline {
    pub exe: PathBuf,
    pub args: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

impl ExitInfo {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    pub fn describe(&self) -> String {
        match (self.code, self.signal) {
            (Some(0), _) => "exited".into(),
            (Some(code), _) => format!("exited with code {code}"),
            (None, Some(signal)) => format!("killed by signal {}", signal_name(signal)),
            (None, None) => "ended".into(),
        }
    }
}

fn signal_name(signal: i32) -> String {
    match signal {
        1 => "SIGHUP".into(),
        2 => "SIGINT".into(),
        9 => "SIGKILL".into(),
        15 => "SIGTERM".into(),
        other => other.to_string(),
    }
}

/// Size changes and signals for the program of a terminal.
pub trait Control: Send + Sync {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()>;
    /// Asks the program to end: SIGTERM to its process group, or closing the console on Windows.
    fn terminate(&self);
    /// Ends the program and its process group at once.
    fn kill(&self);
    /// After the program exited: hangs up the terminal for the processes it left behind, as a
    /// closed terminal window does.
    fn hangup(&self) {}
    fn pid(&self) -> u32;
}

#[cfg(unix)]
pub struct Spawned {
    pub io: pump::Io,
    pub control: Arc<dyn Control>,
}

#[cfg(windows)]
pub struct Spawned {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub control: Arc<dyn Control>,
    /// Blocks until the program exits.
    pub wait: Box<dyn FnOnce() -> ExitInfo + Send>,
}

/// The input queue of a running program.
#[cfg(unix)]
pub use pump::Input;

/// The input queue of a running program: chunks for its writer thread.
#[cfg(windows)]
pub struct Input(pub std::sync::mpsc::Sender<Vec<u8>>);

#[cfg(windows)]
impl Input {
    /// Queues bytes for the program. False once it stopped reading.
    pub fn send(&self, bytes: Vec<u8>) -> bool {
        self.0.send(bytes).is_ok()
    }
}

pub fn spawn(spec: &Spec, trampoline: &Trampoline) -> io::Result<Spawned> {
    #[cfg(unix)]
    {
        unix::spawn(spec, trampoline)
    }
    #[cfg(windows)]
    {
        let _ = trampoline;
        windows::spawn(spec)
    }
}

/// Reads like `Read`, retrying interruptions.
#[cfg(windows)]
pub fn read_chunk(reader: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match reader.read(buf) {
            Ok(n) => return Ok(n),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err),
        }
    }
}
