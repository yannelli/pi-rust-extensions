//! The pages as full-screen terminal programs. An opened agent takes the terminal over; when it
//! lets go, the agents view comes back or the program ends.

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::Duration;

use pi_ext_sdk::style::visible_width;

use super::View;
use super::agents::{self, AgentsView};
use super::paint::{AnsiPaint, Tone};
use super::settings::SettingsView;
use crate::attach::{self, End};
use crate::cli::{self, Paint};
use crate::config::Config;
use crate::paths::Paths;
use crate::term::{self, KeyBuffer, RawTerminal, StdinReader};

/// The alternate screen without a cursor, with bracketed paste, and with the kitty keyboard
/// protocol where the terminal has it, which tells Shift+Enter and Ctrl+Enter from Enter.
const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?2004h\x1b[>1u";
const LEAVE: &[u8] = b"\x1b[<u\x1b[?2004l\x1b[?25h\x1b[?1049l";

/// What `agents` starts with.
#[derive(Debug, Default)]
pub struct Start {
    /// Opens this session first. Leaving it ends the program.
    pub open: Option<String>,
    /// Leaving the first session shows the view instead.
    pub view_after: bool,
    pub read_only: bool,
    /// The view shows only sessions that match this.
    pub find: Option<String>,
    pub cwd: Option<String>,
}

fn fail(err: impl std::fmt::Display) -> ExitCode {
    eprintln!("pi: {err}");
    ExitCode::FAILURE
}

/// Runs the agents view and the agents opened from it.
pub async fn agents(paths: Paths, start: Start) -> ExitCode {
    let (config, warning) = Config::load(&paths.config);
    let cwd = start.cwd.unwrap_or_else(|| {
        std::env::current_dir()
            .map(|dir| dir.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let mut stdin = StdinReader::start();
    let mut view: Option<AgentsView> = None;
    let from_shell = start.open.is_some() && !start.view_after;
    let mut target = start.open;
    // The session that Esc returns to, after its pi asked for the view.
    let mut back: Option<String> = None;
    loop {
        if let Some(id) = target.take() {
            let ended = attach::run(&paths, &config, &id, start.read_only, &mut stdin).await;
            let (info, end) = match ended {
                Ok(ended) => ended,
                Err(err) if from_shell && view.is_none() => return fail(err),
                Err(err) => {
                    let shown = open_view(&mut view, &paths, &cwd, &config).await;
                    shown.state.back = None;
                    shown.state.tell(Tone::Bad, err.to_string());
                    continue;
                }
            };
            let name = info.label().to_owned();
            let text = match end {
                End::Switch(to) => {
                    target = Some(to);
                    continue;
                }
                End::Agents => None,
                End::Detached => Some(format!("left {name} running")),
                End::Exited(reason) => Some(format!("{name}: {reason}")),
                End::Kicked(reason) => Some(format!("left {name}: {reason}")),
                End::Lost => Some("lost the connection to the daemon".to_owned()),
            };
            if let Some(text) = &text
                && from_shell
            {
                let paint = Paint::stdout();
                println!("{}", paint.dim(text));
                let back = cli::agents_hint(&format!("attach {name}"));
                println!("{}", paint.dim(&format!("back: {back}")));
                return ExitCode::SUCCESS;
            }
            let shown = open_view(&mut view, &paths, &cwd, &config).await;
            shown.state.selected = Some(info.id.clone());
            back = text.is_none().then(|| info.id.clone());
            shown.state.back = back.is_some().then(|| name.clone());
            if let Some(text) = text {
                shown.state.tell(Tone::Info, text);
            }
            continue;
        }
        let first = view.is_none();
        let shown = open_view(&mut view, &paths, &cwd, &config).await;
        if first {
            if let Some(find) = &start.find {
                shown.state.find(find);
            }
            if let Some(warning) = &warning {
                shown.state.tell(Tone::Bad, warning.clone());
            }
        }
        match show(shown, &mut stdin).await {
            Err(err) => return fail(err),
            Ok(None | Some(agents::End::Quit { back: false })) => return ExitCode::SUCCESS,
            Ok(Some(agents::End::Quit { back: true })) => match back.take() {
                Some(id) => target = Some(id),
                None => return ExitCode::SUCCESS,
            },
            Ok(Some(agents::End::Open(id))) => target = Some(id),
        }
    }
}

async fn open_view<'a>(
    view: &'a mut Option<AgentsView>,
    paths: &Paths,
    cwd: &str,
    config: &Config,
) -> &'a mut AgentsView {
    let shown = match view.take() {
        Some(shown) => shown,
        None => AgentsView::open(paths.clone(), cwd.to_owned(), config).await,
    };
    view.insert(shown)
}

/// `pi daemon`: the settings page.
pub async fn settings(paths: Paths) -> ExitCode {
    let mut view = SettingsView::open(paths).await;
    match show(&mut view, &mut StdinReader::start()).await {
        Ok(_) => ExitCode::SUCCESS,
        Err(err) => fail(err),
    }
}

#[cfg(unix)]
struct Resizes(Option<tokio::signal::unix::Signal>);

#[cfg(unix)]
impl Resizes {
    fn new() -> Resizes {
        use tokio::signal::unix::{SignalKind, signal};
        Resizes(signal(SignalKind::window_change()).ok())
    }

    async fn next(&mut self) {
        match self.0.as_mut() {
            Some(signal) => {
                signal.recv().await;
            }
            None => std::future::pending().await,
        }
    }
}

#[cfg(windows)]
struct Resizes(tokio::time::Interval);

#[cfg(windows)]
impl Resizes {
    fn new() -> Resizes {
        Resizes(tokio::time::interval(Duration::from_millis(250)))
    }

    async fn next(&mut self) {
        self.0.tick().await;
    }
}

/// The alternate screen in raw mode, left on drop.
struct Screen {
    _raw: RawTerminal,
}

impl Screen {
    fn enter() -> io::Result<Screen> {
        let raw = RawTerminal::enable()?;
        io::stdout().write_all(ENTER)?;
        Ok(Screen { _raw: raw })
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        let mut stdout = io::stdout();
        let _ = stdout.write_all(LEAVE);
        let _ = stdout.flush();
    }
}

fn draw(lines: &[String], width: usize) {
    let mut frame = String::with_capacity(lines.len() * (width + 8));
    frame.push_str("\x1b[?2026h\x1b[H");
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            frame.push_str("\r\n");
        }
        frame.push_str(line);
        frame.push_str("\x1b[0m");
        // After a full-width line the cursor sits on the last column, where erasing would
        // remove that column's character.
        if visible_width(line) < width {
            frame.push_str("\x1b[K");
        }
    }
    frame.push_str("\x1b[J\x1b[?2026l");
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(frame.as_bytes());
    let _ = stdout.flush();
}

/// Shows a page until it ends; `None` when the terminal closed.
async fn show<V: View>(view: &mut V, stdin: &mut StdinReader) -> io::Result<Option<V::End>> {
    let _screen = Screen::enter()?;
    let mut size = term::size();
    let mut resizes = Resizes::new();
    let mut keys = KeyBuffer::default();
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut quiet_ticks = 0u32;
    let mut shown: Vec<String> = Vec::new();
    loop {
        let lines = view.lines(&AnsiPaint, size.0 as usize, size.1 as usize);
        if lines != shown {
            draw(&lines, size.0 as usize);
            shown = lines;
        }
        tokio::select! {
            input = stdin.recv() => {
                let Some(bytes) = input else {
                    return Ok(None);
                };
                for raw in keys.feed(&bytes) {
                    if let Some(end) = view.key(super::key_of(&raw)).await {
                        return Ok(Some(end));
                    }
                }
            }
            event = view.next_event() => view.on_event(event).await,
            _ = resizes.next() => {
                let now = term::size();
                if now != size {
                    size = now;
                    shown.clear();
                }
            }
            _ = tick.tick() => {
                // Working marks move with each tick; otherwise the ages move once a second.
                quiet_ticks += 1;
                if view.animating() || quiet_ticks >= 8 {
                    quiet_ticks = 0;
                    view.tick().await;
                }
            }
        }
    }
}
