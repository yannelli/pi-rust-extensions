//! Raw mode and size of the local terminal.

use std::io;

/// Raw mode on stdin until dropped.
pub struct RawTerminal {
    #[cfg(unix)]
    saved: rustix::termios::Termios,
    #[cfg(windows)]
    _console: crate::sys::windows::RawConsole,
}

impl RawTerminal {
    #[cfg(unix)]
    pub fn enable() -> io::Result<RawTerminal> {
        use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};
        let stdin = rustix::stdio::stdin();
        let saved = tcgetattr(stdin)?;
        let mut raw = saved.clone();
        raw.make_raw();
        tcsetattr(stdin, OptionalActions::Now, &raw)?;
        Ok(RawTerminal { saved })
    }

    #[cfg(windows)]
    pub fn enable() -> io::Result<RawTerminal> {
        Ok(RawTerminal {
            _console: crate::sys::windows::RawConsole::enable()?,
        })
    }
}

#[cfg(unix)]
impl Drop for RawTerminal {
    fn drop(&mut self) {
        use rustix::termios::{OptionalActions, tcsetattr};
        let _ = tcsetattr(rustix::stdio::stdin(), OptionalActions::Now, &self.saved);
    }
}

/// Columns and rows of the terminal on stdout (or stdin), or 80 by 24.
pub fn size() -> (u16, u16) {
    #[cfg(unix)]
    {
        let size = rustix::termios::tcgetwinsize(rustix::stdio::stdout())
            .or_else(|_| rustix::termios::tcgetwinsize(rustix::stdio::stdin()));
        match size {
            Ok(ws) if ws.ws_col > 0 && ws.ws_row > 0 => (ws.ws_col, ws.ws_row),
            _ => (80, 24),
        }
    }
    #[cfg(windows)]
    {
        crate::sys::windows::console_size().unwrap_or((80, 24))
    }
}
