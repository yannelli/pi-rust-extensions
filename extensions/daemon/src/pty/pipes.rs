//! pi in `rpc` or `acp` mode: JSON lines on plain pipes instead of a terminal. stderr goes to the
//! daemon's log.

use std::io;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
#[cfg(windows)]
use std::sync::atomic::Ordering;

use super::{Control, ExitInfo, Spawned, Spec};

struct PipeControl {
    pid: u32,
    reaped: Arc<AtomicBool>,
}

impl Control for PipeControl {
    fn resize(&self, _cols: u16, _rows: u16) -> io::Result<()> {
        Ok(())
    }

    #[cfg(unix)]
    fn terminate(&self) {
        super::unix::signal(self.pid, rustix::process::Signal::TERM, &self.reaped);
    }

    #[cfg(unix)]
    fn kill(&self) {
        super::unix::signal(self.pid, rustix::process::Signal::KILL, &self.reaped);
    }

    #[cfg(unix)]
    fn hangup(&self) {
        super::unix::signal(self.pid, rustix::process::Signal::HUP, &self.reaped);
    }

    /// Windows has no signal that a detached program without a console receives.
    #[cfg(windows)]
    fn terminate(&self) {
        self.kill();
    }

    #[cfg(windows)]
    fn kill(&self) {
        if !self.reaped.load(Ordering::Acquire) {
            crate::sys::windows::terminate_process(self.pid);
        }
    }

    fn pid(&self) -> u32 {
        self.pid
    }
}

pub fn spawn_pipes(spec: &Spec) -> io::Result<Spawned> {
    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .current_dir(&spec.cwd)
        .env_clear()
        .envs(&spec.env)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    let mut child = command.spawn()?;
    let pid = child.id();
    let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.kill();
        return Err(io::Error::other("no pipes to the program"));
    };
    let reaped = Arc::new(AtomicBool::new(false));
    let control = Arc::new(PipeControl {
        pid,
        reaped: reaped.clone(),
    });
    Ok(Spawned {
        reader: Box::new(stdout),
        writer: Box::new(stdin),
        control,
        wait: Box::new(move || wait(child, &reaped)),
    })
}

#[cfg(unix)]
fn wait(mut child: std::process::Child, reaped: &AtomicBool) -> ExitInfo {
    super::unix::wait_child(&mut child, reaped)
}

#[cfg(windows)]
fn wait(mut child: std::process::Child, reaped: &AtomicBool) -> ExitInfo {
    let code = child.wait().ok().and_then(|status| status.code());
    reaped.store(true, Ordering::Release);
    ExitInfo { code, signal: None }
}
