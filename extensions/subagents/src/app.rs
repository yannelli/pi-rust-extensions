//! Shared extension state: runs, pools, config and agent loading, the bus, the completion outbox,
//! and the widgets.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use pi_ext_sdk::prelude::*;

use crate::agent::{AgentDef, Source};
use crate::config::{self, Config};
use crate::registry::{self, Layers};
use crate::resolve::Available;
use crate::runs::{Run, Runs};

pub const WIDGET: &str = "subagents";
pub const FLEET_WIDGET: &str = "subagents-fleet";
const MODELS_TTL: Duration = Duration::from_secs(30);
const TICK: Duration = Duration::from_millis(400);

type CachedModels = (Instant, Vec<Available>);
type Notice = (Instant, Vec<Run>, &'static str);

#[derive(Clone, Default)]
pub struct App {
    pub runs: Runs,
    pub published: crate::active_work::Published,
    pub offered: crate::context::Offered,
    /// The `pi-rust-ext` binary that starts detached runners; `None` keeps every run in this
    /// process.
    pub runner: Option<PathBuf>,
    pub bus: crate::bus::Bus,
    pub outbox: Outbox,
    pub foreground: crate::pool::Pool,
    pub foreground_calls: ForegroundCalls,
    pub workflows: crate::workflow::Workflows,
    pub schedules: crate::schedule::Schedules,
    children: Arc<AtomicUsize>,
    models: Arc<Mutex<Option<CachedModels>>>,
    agent_dir: Arc<Mutex<Option<PathBuf>>>,
    widget_ticking: Arc<AtomicBool>,
    widget_shown: Arc<AtomicBool>,
    fleet_shown: Arc<AtomicBool>,
    frame: Arc<AtomicUsize>,
    warned_untrusted: Arc<AtomicBool>,
    pub theme: Arc<Mutex<Option<pi_ext_sdk::Theme>>>,
    flag_done: Arc<AtomicBool>,
    /// Finished detached calls of the session whose notice is not sent yet.
    detached_waiting: Arc<AtomicUsize>,
}

/// `isProjectTrusted` from the ctx snapshot; `false` when pi does not send it.
pub fn project_trusted(host: &Host) -> bool {
    host.snapshot()
        .and_then(|s| s.extra.get("isProjectTrusted").and_then(Value::as_bool))
        .or_else(|| host.snapshot().map(|s| s.is_project_trusted))
        .unwrap_or(false)
}

/// The run ids of the foreground calls that wait now, newest last.
#[derive(Clone, Default)]
pub struct ForegroundCalls(Arc<Mutex<Vec<Vec<String>>>>);

impl ForegroundCalls {
    pub fn add(&self, ids: &[String]) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(ids.to_vec());
    }

    pub fn remove(&self, ids: &[String]) {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .retain(|call| call != ids);
    }

    /// The runs of the newest waiting call.
    pub fn newest(&self) -> Option<Vec<String>> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last()
            .cloned()
    }
}

/// Finished background calls that wait for their notice; notices that arrive within the batch
/// window go out as one message.
#[derive(Clone, Default)]
pub struct Outbox(Arc<Mutex<Vec<Notice>>>);

impl Outbox {
    pub fn push(&self, runs: Vec<Run>, mode: &'static str) {
        if runs.is_empty() {
            return;
        }
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((Instant::now(), runs, mode));
    }

    pub fn is_empty(&self) -> bool {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).is_empty()
    }

    /// When each waiting notice arrived.
    pub fn ages(&self) -> Vec<Instant> {
        let queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        queue.iter().map(|(at, _, _)| *at).collect()
    }

    /// All waiting notices, once the newest is `window` old or `force` is set.
    pub fn take_ready(&self, window: Duration, force: bool) -> Option<(Vec<Run>, &'static str)> {
        let mut queue = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let newest = queue.iter().map(|(at, _, _)| *at).max()?;
        if !force && newest.elapsed() < window {
            return None;
        }
        let taken: Vec<_> = queue.drain(..).collect();
        let mode = match taken.as_slice() {
            [(_, runs, mode)] if runs.len() == 1 => *mode,
            _ => "parallel",
        };
        let runs = taken.into_iter().flat_map(|(_, runs, _)| runs).collect();
        Some((runs, mode))
    }
}

impl App {
    /// An app whose `async` calls run detached through `runner`, the `pi-rust-ext` binary.
    pub fn with_runner(runner: PathBuf) -> App {
        App {
            runner: Some(runner),
            ..App::default()
        }
    }

    pub fn remember(&self, host: &Host) {
        *self.agent_dir.lock().unwrap_or_else(|e| e.into_inner()) = Some(host.agent_dir());
    }

    pub fn agent_dir(&self) -> Option<PathBuf> {
        self.agent_dir
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn workflows_flag_done(&self) -> bool {
        self.flag_done.load(Ordering::SeqCst)
    }

    pub fn mark_workflows_flag_done(&self) {
        self.flag_done.store(true, Ordering::SeqCst);
    }

    pub fn detached_waiting(&self) -> usize {
        self.detached_waiting.load(Ordering::SeqCst)
    }

    pub fn set_detached_waiting(&self, n: usize) {
        self.detached_waiting.store(n, Ordering::SeqCst);
    }

    pub fn children_started(&self) -> usize {
        self.children.load(Ordering::SeqCst)
    }

    pub fn count_children(&self, n: usize) {
        self.children.fetch_add(n, Ordering::SeqCst);
    }

    pub fn layers(&self, host: &Host) -> Layers {
        let trusted = project_trusted(host);
        let project = host.project_dir();
        let mut layers = Layers::new(&host.agent_dir(), trusted.then_some(project.as_path()));
        let config = self.config(host);
        if config.package_agents {
            let dirs = crate::packages::package_dirs(&host.agent_dir(), &host.cwd(), trusted);
            layers.packages = crate::packages::files(&dirs, crate::packages::Kind::Agents);
        }
        layers
    }

    /// Every agent, with package agents outside `packageAllow` left out.
    pub fn agents(&self, host: &Host) -> Vec<AgentDef> {
        let layers = self.layers(host);
        if layers.project.is_none() && registry::has_project_agents(&host.project_dir()) {
            self.warn_untrusted(
                host,
                "project agents in .pi/agents or .pi/ext/subagents/agents",
            );
        }
        let config = self.config(host);
        let mut agents = registry::load(&layers);
        agents.retain(|agent| {
            agent.source != Source::Package
                || agent.package.as_deref().is_none_or(|package| {
                    crate::packages::allowed(&config.package_allow, package, &agent.name)
                })
        });
        agents
    }

    pub fn config(&self, host: &Host) -> Config {
        let loaded = config::load(
            &host.agent_dir(),
            &host.project_dir(),
            project_trusted(host),
        );
        if !loaded.ignored.is_empty() {
            let keys = loaded.ignored.join(", ");
            self.warn_untrusted(host, &format!("project subagents.json keys {keys}"));
        }
        loaded.config
    }

    /// The models pi can use now, cached for half a minute.
    pub async fn available_models(&self, host: &Host) -> Vec<Available> {
        if let Some((at, models)) = self
            .models
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            && at.elapsed() < MODELS_TTL
        {
            return models.clone();
        }
        let answer = host
            .pi_call("ctx.modelRegistry", "getAvailable", Vec::new())
            .await
            .unwrap_or_default();
        let models = Available::from_json(&answer);
        *self.models.lock().unwrap_or_else(|e| e.into_inner()) =
            Some((Instant::now(), models.clone()));
        models
    }

    /// The context window of `reference` among the cached models.
    pub fn context_window(&self, reference: &str) -> Option<u64> {
        let cache = self.models.lock().unwrap_or_else(|e| e.into_inner());
        let models = &cache.as_ref()?.1;
        models
            .iter()
            .find(|m| m.reference().eq_ignore_ascii_case(reference))
            .and_then(|m| m.context_window)
    }

    fn warn_untrusted(&self, host: &Host, what: &str) {
        if self.warned_untrusted.swap(true, Ordering::Relaxed) {
            return;
        }
        let message = format!("subagents: the project is not trusted; ignoring {what}");
        pi_ext_sdk::warn!("{message}");
        let host = host.clone();
        tokio::spawn(async move {
            if host.has_ui() {
                let _ = host.notify_warning(message).await;
            }
        });
    }

    /// Redraws the widgets while runs are active, so the spinners and clocks move.
    pub fn start_widget(&self, host: &Host) {
        if !host.has_ui() {
            return;
        }
        if self.widget_ticking.swap(true, Ordering::SeqCst) {
            return;
        }
        let app = self.clone();
        let host = host.clone();
        tokio::spawn(async move {
            let _ = app.available_models(&host).await;
            loop {
                let shown = app.draw_widget(&host).await;
                if !shown {
                    break;
                }
                tokio::time::sleep(TICK).await;
            }
            app.widget_ticking.store(false, Ordering::SeqCst);
            if app.runs.all().iter().any(|r| r.status.is_active()) {
                app.start_widget(&host);
            }
        });
    }

    /// Draws the status bar and the fleet; `false` (after clearing them) when nothing is left
    /// to show.
    pub async fn draw_widget(&self, host: &Host) -> bool {
        let config = self.config(host);
        let theme = self.theme(host).await;
        let frame = self.frame.fetch_add(1, Ordering::Relaxed);
        let runs = self.runs.all();
        let width = host
            .surface_width(&format!("widget:{WIDGET}"))
            .unwrap_or(100);
        let options = crate::ui::status::Options {
            mode: config.widget,
            show_cost: config.show_cost,
            show_model: config.show_model,
            frame,
            width,
        };
        let windows = |reference: &str| self.context_window(reference);
        let lines = crate::ui::status::lines(&runs, &options, &theme, &windows);
        let shown = !lines.is_empty();
        if shown {
            self.widget_shown.store(true, Ordering::SeqCst);
            let _ = host.set_widget(WIDGET, lines, Placement::AboveEditor).await;
        } else if self.widget_shown.swap(false, Ordering::SeqCst) {
            let _ = host.clear_widget(WIDGET).await;
        }
        let fleet_width = host
            .surface_width(&format!("widget:{FLEET_WIDGET}"))
            .unwrap_or(width);
        let fleet = if config.fleet {
            crate::ui::fleet::roster_line(
                &runs,
                None,
                &theme,
                frame,
                fleet_width,
                config.show_model,
            )
        } else {
            None
        };
        match fleet {
            Some(line) => {
                self.fleet_shown.store(true, Ordering::SeqCst);
                let _ = host
                    .set_widget(FLEET_WIDGET, vec![line], Placement::BelowEditor)
                    .await;
            }
            None if self.fleet_shown.swap(false, Ordering::SeqCst) => {
                let _ = host.clear_widget(FLEET_WIDGET).await;
            }
            None => {}
        }
        shown
            || self.fleet_shown.load(Ordering::SeqCst)
            || runs.iter().any(|r| r.status.is_active())
    }

    /// pi's theme, asked once.
    pub async fn theme(&self, host: &Host) -> pi_ext_sdk::Theme {
        if let Some(theme) = self.theme.lock().unwrap_or_else(|e| e.into_inner()).clone() {
            return theme;
        }
        let theme = host.theme().await.unwrap_or_default();
        *self.theme.lock().unwrap_or_else(|e| e.into_inner()) = Some(theme.clone());
        theme
    }
}
