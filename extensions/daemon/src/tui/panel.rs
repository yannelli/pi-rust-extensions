//! The pages as panels in pi.

use std::time::Duration;

use pi_ext_sdk::{Host, PanelEvent};
use serde_json::Value;

use super::View;
use super::agents::{AgentsView, End};
use super::paint::{AnsiPaint, Paint, ThemePaint, Tone};
use super::settings::SettingsView;
use crate::config::Config;

/// Rows pi keeps for itself around a panel.
const HOST_ROWS: usize = 3;

/// The agents view. `Some` is the session the user opened.
pub async fn agents(host: &Host) -> pi_ext_sdk::Result<Option<String>> {
    let paths = crate::bridge::paths(host);
    let (config, warning) = Config::load(&paths.config);
    let cwd = host.cwd().to_string_lossy().into_owned();
    let mut view = AgentsView::open(paths, cwd, &config).await;
    view.state.back = Some("this conversation".into());
    if let Some(warning) = warning {
        view.state.tell(Tone::Bad, warning);
    }
    Ok(match show(host, &mut view).await? {
        Some(End::Open(id)) => Some(id),
        Some(End::Quit { .. }) | None => None,
    })
}

/// `/daemon`: the settings page.
pub async fn settings(host: &Host) -> pi_ext_sdk::Result<()> {
    let mut view = SettingsView::open(crate::bridge::paths(host)).await;
    show(host, &mut view).await.map(drop)
}

/// Shows a page in a panel until it ends; `None` when pi closed the panel.
async fn show<V: View>(host: &Host, view: &mut V) -> pi_ext_sdk::Result<Option<V::End>> {
    let paint: Box<dyn Paint> = match host.theme().await {
        Ok(theme) => Box::new(ThemePaint(theme)),
        Err(_) => Box::new(AnsiPaint),
    };
    let snapshot = host.snapshot();
    let size = |value: Option<u64>, default: usize| value.map_or(default, |v| v as usize);
    let mut width = size(snapshot.as_ref().and_then(|s| s.terminal_width), 100);
    let rows = size(snapshot.as_ref().and_then(|s| s.terminal_height), 30);
    let mut height = rows.saturating_sub(HOST_ROWS).max(10);
    let mut shown = view.lines(paint.as_ref(), width, height);
    let mut panel = host.panel(shown.clone()).open().await?;
    let mut tick = tokio::time::interval(Duration::from_millis(120));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut quiet_ticks = 0u32;
    loop {
        tokio::select! {
            event = panel.next_event() => match event {
                PanelEvent::Closed => return Ok(None),
                PanelEvent::Resize(now) => {
                    width = now;
                    if let Some(rows) = panel.height() {
                        height = rows.saturating_sub(HOST_ROWS).max(10);
                    }
                }
                PanelEvent::Key(key) => {
                    let key = panel.last_input().map_or(key, |input| super::key_of(&input.data));
                    if let Some(end) = view.key(key).await {
                        let _ = panel.close(Value::Null).await;
                        return Ok(Some(end));
                    }
                }
            },
            event = view.next_event() => view.on_event(event).await,
            _ = tick.tick() => {
                quiet_ticks += 1;
                if !view.animating() && quiet_ticks < 8 {
                    continue;
                }
                quiet_ticks = 0;
                view.tick().await;
            }
        }
        let lines = view.lines(paint.as_ref(), width, height);
        if lines != shown {
            panel.set_lines(lines.clone())?;
            shown = lines;
        }
    }
}
