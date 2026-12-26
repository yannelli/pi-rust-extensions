//! `attach`: this terminal shows a session's terminal until the detach key.

use std::io::{self, Write};

use crate::client;
use crate::config::{Config, TerminalNotify};
use crate::paths::Paths;
use crate::proto::{AttachRequest, Control, SessionInfo, frame};
use crate::term::{self, DetachKey, ModeTracker, RawTerminal, StdinReader};

/// How an attach ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    /// The user pressed a detach key.
    Detached,
    /// pi exited.
    Exited(String),
    /// Another client asked this one to attach to another session.
    Switch(String),
    /// The user asked pi for the agents view.
    Agents,
    /// The daemon or another client detached this one.
    Kicked(String),
    /// The connection to the daemon ended.
    Lost,
}

/// Attaches the terminal until the session ends or the user detaches. Returns the session as it
/// was at attach.
pub async fn run(
    paths: &Paths,
    config: &Config,
    session: &str,
    read_only: bool,
    stdin: &mut StdinReader,
) -> io::Result<(SessionInfo, End)> {
    if !term::stdin_is_terminal() || !term::stdout_is_terminal() {
        return Err(io::Error::other("attach needs a terminal"));
    }
    let mut detach = vec![
        DetachKey::parse(&config.detach_key)
            .or_else(|_| DetachKey::parse("ctrl+\\"))
            .map_err(io::Error::other)?,
    ];
    if cfg!(unix) {
        // pi would suspend itself, and no shell is left to continue it.
        detach.push(DetachKey::parse("ctrl+z").map_err(io::Error::other)?);
    }
    let (cols, rows) = term::size();
    let request = AttachRequest {
        session: session.to_owned(),
        cols,
        rows,
        read_only,
    };
    let stream = client::attach(paths, request, "terminal").await?;
    let info = stream.reply.session.clone().unwrap_or_default();
    let notices = Notices::new(config.notify.terminal);
    let raw = RawTerminal::enable()?;
    let mut tracker = ModeTracker::new();
    let end = pump(stream, stdin, &detach, &mut tracker, notices, (cols, rows)).await;
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(&tracker.reset());
    let _ = stdout.flush();
    drop(stdout);
    drop(raw);
    Ok((info, end))
}

/// Notices of other sessions, written to the terminal between pi's escape sequences.
struct Notices {
    mode: TerminalNotify,
    osc9: bool,
    queued: Vec<u8>,
}

impl Notices {
    fn new(mode: TerminalNotify) -> Notices {
        let program = term::term_program();
        Notices {
            mode,
            osc9: term::shows_osc9(program.as_deref()),
            queued: Vec::new(),
        }
    }

    fn push(&mut self, name: &str, kind: crate::proto::Attention, text: &str) {
        let use_osc = match self.mode {
            TerminalNotify::Off => return,
            TerminalNotify::Bell => false,
            TerminalNotify::Osc => true,
            TerminalNotify::Auto => self.osc9,
        };
        if use_osc {
            let body = format!(
                "pi · {name}: {} {}",
                kind.label(),
                crate::util::first_line(text, 120)
            );
            let body: String = body.chars().filter(|c| !c.is_control()).collect();
            self.queued
                .extend_from_slice(format!("\x1b]9;{body}\x07").as_bytes());
        } else if self.mode == TerminalNotify::Bell {
            self.queued.push(0x07);
        }
    }
}

#[cfg(unix)]
struct Resizes(tokio::signal::unix::Signal);

#[cfg(unix)]
impl Resizes {
    fn new() -> io::Result<Resizes> {
        use tokio::signal::unix::{SignalKind, signal};
        signal(SignalKind::window_change()).map(Resizes)
    }

    async fn next(&mut self) {
        if self.0.recv().await.is_none() {
            std::future::pending::<()>().await;
        }
    }
}

/// Windows sends no signal for a console resize, so the size is checked four times a second.
#[cfg(windows)]
struct Resizes(tokio::time::Interval);

#[cfg(windows)]
impl Resizes {
    fn new() -> io::Result<Resizes> {
        Ok(Resizes(tokio::time::interval(
            std::time::Duration::from_millis(250),
        )))
    }

    async fn next(&mut self) {
        self.0.tick().await;
    }
}

async fn pump(
    stream: client::AttachStream,
    stdin: &mut StdinReader,
    detach: &[DetachKey],
    tracker: &mut ModeTracker,
    mut notices: Notices,
    mut size: (u16, u16),
) -> End {
    let client::AttachStream {
        reader, mut writer, ..
    } = stream;
    let mut reader = frame::Reader::new(reader);
    let mut resizes = Resizes::new().ok();
    let stdout = io::stdout();
    loop {
        tokio::select! {
            frame = reader.next() => match frame {
                Ok(Some((frame::OUTPUT, data))) => {
                    tracker.feed(&data);
                    let mut out = stdout.lock();
                    let _ = out.write_all(&data);
                    if tracker.at_boundary() && !notices.queued.is_empty() {
                        let _ = out.write_all(&std::mem::take(&mut notices.queued));
                    }
                    let _ = out.flush();
                }
                Ok(Some((frame::CONTROL, data))) => match serde_json::from_slice::<Control>(&data) {
                    Ok(Control::Exited { reason, .. }) => return End::Exited(reason),
                    Ok(Control::Switch { to }) => return End::Switch(to),
                    Ok(Control::Agents) => return End::Agents,
                    Ok(Control::Detached { reason }) => return End::Kicked(reason),
                    Ok(Control::Notice { name, kind, text, .. }) => {
                        notices.push(&name, kind, &text);
                        if tracker.at_boundary() && !notices.queued.is_empty() {
                            let mut out = stdout.lock();
                            let _ = out.write_all(&std::mem::take(&mut notices.queued));
                            let _ = out.flush();
                        }
                    }
                    Ok(Control::Detach) | Err(_) => {}
                },
                Ok(Some(_)) => {}
                Ok(None) | Err(_) => return End::Lost,
            },
            input = stdin.recv() => {
                let Some(bytes) = input else {
                    return End::Lost;
                };
                if let Some((start, _)) = detach.iter().filter_map(|key| key.find(&bytes)).min() {
                    if start > 0 {
                        let _ = frame::write(&mut writer, frame::INPUT, &bytes[..start]).await;
                    }
                    let payload = serde_json::to_vec(&Control::Detach).unwrap_or_default();
                    let _ = frame::write(&mut writer, frame::CONTROL, &payload).await;
                    let _ = tokio::io::AsyncWriteExt::flush(&mut writer).await;
                    return End::Detached;
                }
                if frame::write(&mut writer, frame::INPUT, &bytes).await.is_err() {
                    return End::Lost;
                }
            }
            _ = async {
                match resizes.as_mut() {
                    Some(resizes) => resizes.next().await,
                    None => std::future::pending().await,
                }
            } => {
                let now = term::size();
                if now != size {
                    size = now;
                    let payload = frame::resize(now.0, now.1);
                    if frame::write(&mut writer, frame::RESIZE, &payload).await.is_err() {
                        return End::Lost;
                    }
                }
            }
        }
    }
}
