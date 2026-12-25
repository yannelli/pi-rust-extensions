//! `/daemon` in pi: the browser in a panel. In a session that the daemon runs, Enter moves the
//! attached terminal to another session.

use std::sync::Arc;
use std::time::Duration;

use pi_ext_sdk::{Host, PanelEvent};
use serde_json::Value;

use super::driver::{Driver, Outcome};
use super::model::{Browser, Caps, Tone};
use super::render::{AnsiPaint, Paint, ThemePaint, render};
use crate::bridge::Bridge;
use crate::config::Config;

/// Rows pi keeps for itself around a panel.
const HOST_ROWS: usize = 3;

pub async fn run(bridge: Arc<Bridge>, host: Host, args: String) -> pi_ext_sdk::Result<()> {
    if !host.has_ui() {
        return host
            .notify_error("/daemon needs pi's terminal interface.")
            .await;
    }
    let paths = crate::bridge::paths(&host);
    let (config, warning) = Config::load(&paths.config);
    let caps = Caps {
        attach: false,
        switch_from: bridge.session.get().cloned(),
        prog: crate::cli::prog(),
    };
    let mut browser = Browser::new(caps, host.cwd().to_string_lossy().into_owned(), config);
    if let Some(warning) = warning {
        browser.tell(Tone::Bad, warning);
    }
    let mut driver = Driver::open(paths, browser).await;
    driver.program = crate::bridge::pi_program().map(|p| p.to_string_lossy().into_owned());
    if args.trim() == "new" {
        let _ = driver.browser.key(&pi_ext_sdk::Key::Char('n'));
    }
    let paint: Box<dyn Paint + Send + Sync> = match host.theme().await {
        Ok(theme) => Box::new(ThemePaint(theme)),
        Err(_) => Box::new(AnsiPaint),
    };
    let snapshot = host.snapshot();
    let mut width = snapshot
        .as_ref()
        .and_then(|s| s.terminal_width)
        .map_or(100, |w| w as usize);
    let mut height = snapshot
        .as_ref()
        .and_then(|s| s.terminal_height)
        .map_or(30, |h| (h as usize).saturating_sub(HOST_ROWS).max(10));
    driver.refresh_preview(true).await;
    let mut panel = host
        .panel(render(&driver.browser, paint.as_ref(), width, height))
        .open()
        .await?;
    width = panel.width().unwrap_or(width);
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut quiet = 0u32;
    loop {
        tokio::select! {
            event = panel.next_event() => match event {
                PanelEvent::Closed => return Ok(()),
                PanelEvent::Resize(w) => {
                    width = w;
                    if let Some(rows) = panel.height() {
                        height = rows.saturating_sub(HOST_ROWS).max(10);
                    }
                }
                PanelEvent::Key(key) => {
                    let action = driver.browser.key(&key);
                    match driver.run(action).await {
                        Outcome::Continue => {}
                        Outcome::Quit | Outcome::Attach { .. } => {
                            let _ = panel.close(Value::Null).await;
                            return Ok(());
                        }
                    }
                }
            },
            event = driver.next_event() => {
                driver.on_event(event).await;
                driver.refresh_preview(false).await;
            }
            _ = tick.tick() => {
                quiet += 1;
                if !driver.browser.animating() && quiet < 8 {
                    continue;
                }
                quiet = 0;
                driver.browser.frame = driver.browser.frame.wrapping_add(1);
                driver.refresh_preview(false).await;
            }
        }
        panel.set_lines(render(&driver.browser, paint.as_ref(), width, height))?;
    }
}
