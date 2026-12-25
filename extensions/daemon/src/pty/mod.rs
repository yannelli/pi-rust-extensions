//! Programs in pseudo-terminals: `posix_openpt` on Unix, ConPTY on Windows; or with plain pipes for
//! pi's `rpc` and `acp` modes. Reads and writes are blocking; the session runs them on small
//! threads.

use std::collections::BTreeMap;
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

mod pipes;
#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

pub use pipes::spawn_pipes;

#[cfg(unix)]
pub use unix::exec_main;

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

pub struct Spawned {
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
    pub control: Arc<dyn Control>,
    /// Blocks until the program exits.
    pub wait: Box<dyn FnOnce() -> ExitInfo + Send>,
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

/// Reads like `Read`, but treats `EIO` as the end: Linux returns it once the program closed the
/// terminal.
pub fn read_chunk(reader: &mut dyn Read, buf: &mut [u8]) -> io::Result<usize> {
    loop {
        match reader.read(buf) {
            Ok(n) => return Ok(n),
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            #[cfg(unix)]
            Err(err) if err.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) => {
                return Ok(0);
            }
            Err(err) => return Err(err),
        }
    }
}
