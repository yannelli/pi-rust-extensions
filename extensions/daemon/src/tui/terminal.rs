//! The browser as a full-screen terminal program. Enter attaches the terminal to a session;
//! detaching returns to the browser.

use std::io::{self, Write};
use std::process::ExitCode;
use std::time::Duration;

use pi_ext_sdk::Key;
use pi_ext_sdk::style::visible_width;

use super::driver::{Driver, Outcome};
use super::model::{Browser, Caps, Tone};
use super::render::{AnsiPaint, render};
use crate::attach::{self, End};
use crate::config::Config;
use crate::paths::Paths;
use crate::term::{self, RawTerminal, StdinReader};

const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?2004h";
const LEAVE: &[u8] = b"\x1b[?2004l\x1b[?25h\x1b[?1049l";

pub async fn browse(paths: Paths) -> ExitCode {
    let (config, warning) = Config::load(&paths.config);
    let caps = Caps {
        attach: true,
        switch_from: None,
        prog: crate::cli::prog(),
    };
    let cwd = std::env::current_dir()
        .map(|d| d.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut browser = Browser::new(caps, cwd, config);
    if let Some(warning) = warning {
        browser.tell(Tone::Bad, warning);
    }
    let mut driver = Driver::open(paths, browser).await;
    let mut stdin = StdinReader::start();
    loop {
        let raw = match RawTerminal::enable() {
            Ok(raw) => raw,
            Err(err) => {
                eprintln!("pi daemon: {err}");
                return ExitCode::FAILURE;
            }
        };
        let _ = io::stdout().write_all(ENTER);
        let outcome = screen(&mut driver, &mut stdin).await;
        let _ = io::stdout().write_all(LEAVE);
        let _ = io::stdout().flush();
        match outcome {
            Outcome::Quit | Outcome::Continue => {
                drop(raw);
                return ExitCode::SUCCESS;
            }
            Outcome::Attach { id, read_only } => {
                drop(raw);
                let mut target = id;
                loop {
                    let config = driver.browser.config.clone();
                    match attach::run(&driver.paths, &config, &target, read_only, &mut stdin).await
                    {
                        Ok((info, End::Switch(to))) => {
                            let _ = info;
                            target = to;
                            continue;
                        }
                        Ok((info, end)) => {
                            let text = match end {
                                End::Detached => format!("detached from {}", info.label()),
                                End::Exited(reason) => format!("{} {reason}", info.label()),
                                End::Kicked(reason) => format!("detached: {reason}"),
                                End::Lost => "lost the connection to the daemon".into(),
                                End::Switch(_) => String::new(),
                            };
                            driver.browser.tell(Tone::Info, text);
                        }
                        Err(err) => driver.browser.tell(Tone::Bad, err.to_string()),
                    }
                    break;
                }
            }
        }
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

fn draw(driver: &Driver, size: (u16, u16)) {
    let lines = render(
        &driver.browser,
        &AnsiPaint,
        size.0 as usize,
        size.1 as usize,
    );
    let mut frame = String::with_capacity(lines.len() * (size.0 as usize + 8));
    frame.push_str("\x1b[?2026h\x1b[H");
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            frame.push_str("\r\n");
        }
        frame.push_str(line);
        frame.push_str("\x1b[0m");
        // After a full-width line the cursor sits on the last column, where erasing would
        // remove that column's character.
        if visible_width(line) < size.0 as usize {
            frame.push_str("\x1b[K");
        }
    }
    frame.push_str("\x1b[J\x1b[?2026l");
    let mut stdout = io::stdout().lock();
    let _ = stdout.write_all(frame.as_bytes());
    let _ = stdout.flush();
}

async fn screen(driver: &mut Driver, stdin: &mut StdinReader) -> Outcome {
    let mut size = term::size();
    let mut resizes = Resizes::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut quiet_ticks = 0u32;
    driver.refresh_preview(true).await;
    draw(driver, size);
    loop {
        tokio::select! {
            input = stdin.recv() => {
                let Some(bytes) = input else {
                    return Outcome::Quit;
                };
                let text = String::from_utf8_lossy(&bytes).into_owned();
                for raw in term::split_keys(&text) {
                    let key = paste_or_key(&raw);
                    let action = driver.browser.key(&key);
                    match driver.run(action).await {
                        Outcome::Continue => {}
                        other => return other,
                    }
                }
                draw(driver, size);
            }
            event = driver.next_event() => {
                driver.on_event(event).await;
                driver.refresh_preview(false).await;
                draw(driver, size);
            }
            _ = resizes.next() => {
                let now = term::size();
                if now != size {
                    size = now;
                    draw(driver, size);
                }
            }
            _ = tick.tick() => {
                // Spinners move ten times a second while a session works; otherwise the clock
                // in the ages moves once a second.
                quiet_ticks += 1;
                if driver.browser.animating() || quiet_ticks >= 10 {
                    quiet_ticks = 0;
                    driver.browser.frame = driver.browser.frame.wrapping_add(1);
                    driver.refresh_preview(false).await;
                    draw(driver, size);
                }
            }
        }
    }
}

/// A bracketed paste arrives as one key; it becomes text.
fn paste_or_key(raw: &str) -> Key {
    if let Some(inner) = raw
        .strip_prefix("\x1b[200~")
        .map(|rest| rest.strip_suffix("\x1b[201~").unwrap_or(rest))
    {
        return Key::Text(inner.to_owned());
    }
    Key::parse(raw)
}
