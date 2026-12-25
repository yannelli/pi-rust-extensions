use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, ExitCode, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};

use super::{Control, ExitInfo, Spawned, Spec, Trampoline};

struct UnixControl {
    master: OwnedFd,
    pid: u32,
    reaped: Arc<AtomicBool>,
}

impl Control for UnixControl {
    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        tcsetwinsize(&self.master, winsize(cols, rows)).map_err(io::Error::from)
    }

    fn terminate(&self) {
        signal(self.pid, rustix::process::Signal::TERM, &self.reaped);
    }

    fn kill(&self) {
        signal(self.pid, rustix::process::Signal::KILL, &self.reaped);
    }

    fn hangup(&self) {
        signal(self.pid, rustix::process::Signal::HUP, &self.reaped);
    }

    fn pid(&self) -> u32 {
        self.pid
    }
}

/// Signals the process group that the program leads, else the process while it is not reaped:
/// a reaped pid may belong to another program.
pub(super) fn signal(pid: u32, sig: rustix::process::Signal, reaped: &AtomicBool) {
    let Some(pid) = rustix::process::Pid::from_raw(pid as i32) else {
        return;
    };
    if rustix::process::kill_process_group(pid, sig).is_err() && !reaped.load(Ordering::Acquire) {
        let _ = rustix::process::kill_process(pid, sig);
    }
}

fn winsize(cols: u16, rows: u16) -> Winsize {
    Winsize {
        ws_row: rows.max(1),
        ws_col: cols.max(1),
        ws_xpixel: 0,
        ws_ypixel: 0,
    }
}

fn cloexec(fd: &OwnedFd) -> io::Result<()> {
    rustix::io::fcntl_setfd(fd, rustix::io::FdFlags::CLOEXEC).map_err(io::Error::from)
}

pub fn spawn(spec: &Spec, trampoline: &Trampoline) -> io::Result<Spawned> {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY)?;
    cloexec(&master)?;
    grantpt(&master)?;
    unlockpt(&master)?;
    let name = ptsname(&master, Vec::new())?;
    let slave: File = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(
            rustix::fs::OFlags::NOCTTY.bits() as i32 | rustix::fs::OFlags::CLOEXEC.bits() as i32,
        )
        .open(std::ffi::OsStr::new(
            std::str::from_utf8(name.as_bytes()).map_err(io::Error::other)?,
        ))?;
    tcsetwinsize(&master, winsize(spec.cols, spec.rows))?;

    let mut command = Command::new(&trampoline.exe);
    command
        .args(&trampoline.args)
        .arg(super::EXEC_COMMAND)
        .arg("--")
        .arg(&spec.program)
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(&spec.env)
        .stdin(Stdio::from(slave.try_clone()?))
        .stdout(Stdio::from(slave.try_clone()?))
        .stderr(Stdio::from(slave));
    let mut child = command.spawn()?;
    let pid = child.id();

    let reader = File::from(master.try_clone()?);
    let writer = File::from(master.try_clone()?);
    let reaped = Arc::new(AtomicBool::new(false));
    let control = Arc::new(UnixControl {
        master,
        pid,
        reaped: reaped.clone(),
    });
    let wait = Box::new(move || wait_child(&mut child, &reaped));
    Ok(Spawned {
        reader: Box::new(reader),
        writer: Box::new(writer),
        control,
        wait,
    })
}

pub(super) fn wait_child(child: &mut std::process::Child, reaped: &AtomicBool) -> ExitInfo {
    let status = child.wait();
    reaped.store(true, Ordering::Release);
    match status {
        Ok(status) => ExitInfo {
            code: status.code(),
            signal: status.signal(),
        },
        Err(_) => ExitInfo {
            code: None,
            signal: None,
        },
    }
}

/// `__pty-exec -- program args...`: becomes the leader of a new session with stdin (the
/// terminal) as the controlling terminal, then runs the program in this process.
pub fn exec_main(args: &[String]) -> ExitCode {
    let args = args.strip_prefix(&["--".to_owned()]).unwrap_or(args);
    let Some((program, rest)) = args.split_first() else {
        eprintln!("usage: {} -- <program> [args...]", super::EXEC_COMMAND);
        return ExitCode::from(2);
    };
    if let Err(err) = rustix::process::setsid() {
        eprintln!("pi daemon: setsid: {err}");
        return ExitCode::from(126);
    }
    let stdin = std::io::stdin();
    if let Err(err) = rustix::process::ioctl_tiocsctty(stdin.as_fd()) {
        eprintln!("pi daemon: cannot take the terminal: {err}");
        return ExitCode::from(126);
    }
    let err = Command::new(program).args(rest).exec();
    eprintln!("pi daemon: cannot run {program}: {err}");
    ExitCode::from(127)
}
