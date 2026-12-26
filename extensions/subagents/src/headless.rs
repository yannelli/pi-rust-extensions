//! Print mode: before pi ends the run, it waits for the session's background runs and their
//! completion notice, so the agent can read their results. `headlessWaitMinutes` limits the
//! wait; 0 waits until they end.

use std::time::{Duration, Instant};

use pi_ext_sdk::prelude::*;

use crate::app::App;

const POLL: Duration = Duration::from_millis(250);

pub async fn before_settle(app: &App, ev: &EventCtx) -> EventReply {
    let host = ev.host();
    if host.has_ui() {
        return EventReply::none();
    }
    let waiting = |app: &App| {
        app.runs.any_background_active() || !app.outbox.is_empty() || app.detached_waiting() > 0
    };
    if !waiting(app) {
        return EventReply::none();
    }
    let minutes = app.config(host).headless_wait_minutes;
    let deadline = (minutes > 0).then(|| Instant::now() + Duration::from_secs(minutes * 60));
    pi_ext_sdk::info!("subagents: waiting for background runs before the run ends");
    while waiting(app) {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            pi_ext_sdk::warn!(
                "subagents: stopped waiting for background runs after {minutes} minutes"
            );
            break;
        }
        tokio::time::sleep(POLL).await;
    }
    EventReply::none()
}
