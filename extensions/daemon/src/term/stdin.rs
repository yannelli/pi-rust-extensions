//! Keyboard input on a thread that can stop. It waits for input with a timeout instead of a
//! blocking read, so after a detach no thread is left to swallow the next key.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::sync::mpsc;

const WAIT: Duration = Duration::from_millis(50);

pub struct StdinReader {
    stop: Arc<AtomicBool>,
    rx: mpsc::Receiver<Vec<u8>>,
}

impl StdinReader {
    pub fn start() -> StdinReader {
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = mpsc::channel(64);
        let stopping = stop.clone();
        let _ = std::thread::Builder::new()
            .name("pi-daemon-stdin".into())
            .spawn(move || read_loop(&stopping, &tx));
        StdinReader { stop, rx }
    }

    /// The next input, or `None` when stdin ended.
    pub async fn recv(&mut self) -> Option<Vec<u8>> {
        self.rx.recv().await
    }
}

impl Drop for StdinReader {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn read_loop(stop: &AtomicBool, tx: &mpsc::Sender<Vec<u8>>) {
    let mut buf = vec![0u8; 16 * 1024];
    while !stop.load(Ordering::Relaxed) {
        match ready() {
            Ok(false) => continue,
            Ok(true) => {}
            Err(_) => return,
        }
        if stop.load(Ordering::Relaxed) {
            return;
        }
        match read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => {
                if tx.blocking_send(buf[..n].to_vec()).is_err() {
                    return;
                }
            }
        }
    }
}

#[cfg(unix)]
fn ready() -> std::io::Result<bool> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    use std::os::fd::AsFd;
    let stdin = std::io::stdin();
    let fd = stdin.as_fd();
    let mut fds = [PollFd::new(&fd, PollFlags::IN)];
    let timeout = Timespec {
        tv_sec: 0,
        tv_nsec: WAIT.as_nanos() as _,
    };
    match poll(&mut fds, Some(&timeout)) {
        Ok(0) => Ok(false),
        Ok(_) => Ok(true),
        Err(rustix::io::Errno::INTR) => Ok(false),
        Err(err) => Err(err.into()),
    }
}

#[cfg(unix)]
fn read(buf: &mut [u8]) -> std::io::Result<usize> {
    use std::os::fd::AsFd;
    loop {
        match rustix::io::read(std::io::stdin().as_fd(), &mut *buf) {
            Ok(n) => return Ok(n),
            Err(rustix::io::Errno::INTR | rustix::io::Errno::AGAIN) => continue,
            Err(err) => return Err(err.into()),
        }
    }
}

#[cfg(windows)]
fn ready() -> std::io::Result<bool> {
    Ok(crate::sys::windows::stdin_ready(WAIT.as_millis() as u32))
}

#[cfg(windows)]
fn read(buf: &mut [u8]) -> std::io::Result<usize> {
    crate::sys::windows::read_console(buf)
}
