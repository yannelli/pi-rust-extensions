//! Carries out the actions of the agents view and keeps its sessions current.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use pi_ext_sdk::Key;
use serde_json::json;

use super::{Action, Agents, Mode, Tone, Worktree, render};
use crate::client::Client;
use crate::config::Config;
use crate::paths::Paths;
use crate::proto::{CreateRequest, Event, Kind, SessionInfo, WorktreeRequest, methods as m};
use crate::term::DetachKey;
use crate::tui::View;
use crate::tui::link::Link;
use crate::tui::paint::Paint;
use crate::{util, view};

/// How the view ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum End {
    Quit {
        back: bool,
    },
    /// Attach to this session.
    Open(String),
}

pub struct AgentsView {
    pub state: Agents,
    link: Link,
    /// The pi program of new agents; `None` lets the daemon choose.
    program: Option<String>,
    /// The peeked session changed since its conversation was fetched.
    stale: bool,
    fetched: Instant,
}

impl AgentsView {
    pub async fn open(paths: Paths, cwd: String, config: &Config) -> AgentsView {
        let (link, sessions) = Link::open(paths).await;
        let mut state = Agents::new(cwd);
        state.target.branch = git_branch(Path::new(&state.target.cwd));
        state.leave_key = match DetachKey::parse(&config.detach_key) {
            Ok(key) if cfg!(windows) => key.label(),
            _ => "ctrl+z".into(),
        };
        match sessions {
            Ok(sessions) => state.set_sessions(sessions),
            Err(err) => state.tell(Tone::Bad, err),
        }
        AgentsView {
            state,
            link,
            program: crate::cli::pi_program(config),
            stale: false,
            fetched: Instant::now(),
        }
    }

    /// Fetches the conversation of the peeked session when it changed, at most once a second.
    async fn refresh_peek(&mut self, now: bool) {
        if !self.state.peek || !(now || self.stale && self.fetched.elapsed().as_millis() > 900) {
            return;
        }
        let (Some(info), Ok(client)) = (self.state.current(), self.link.client()) else {
            return;
        };
        let id = info.id.clone();
        let fetch = client.transcript(&id, 30);
        if let Ok(Ok(items)) = tokio::time::timeout(Duration::from_millis(1500), fetch).await {
            self.state.transcript = Some((id, items));
        }
        self.stale = false;
        self.fetched = Instant::now();
    }

    fn label(&self, id: &str) -> String {
        let session = self.state.sessions.iter().find(|s| s.id == id);
        session.map_or(id, SessionInfo::label).to_owned()
    }

    /// The daemon, started when none runs.
    async fn daemon(&mut self) -> Result<&Client, String> {
        let (client, sessions) = self.link.ensure().await?;
        if let Some(sessions) = sessions {
            self.state.set_sessions(sessions);
        }
        Ok(client)
    }

    async fn call(&mut self, method: &str, params: serde_json::Value) -> Result<(), String> {
        let reply = self.daemon().await?.call_value(method, params).await;
        reply.map(drop).map_err(|err| err.message)
    }

    async fn run(&mut self, action: Action) -> Result<Option<End>, String> {
        match action {
            Action::None => {}
            Action::Quit { back } => return Ok(Some(End::Quit { back })),
            Action::Open(id) => return self.attach(id).await.map(Some),
            Action::Peek(id) => {
                self.call(m::MARK_SEEN, json!({ "id": id })).await?;
                self.refresh_peek(true).await;
            }
            Action::Start { dir, text, open } => return self.start(dir, text, open).await,
            Action::SetCwd(dir) => {
                let cwd = directory(&self.state.target.cwd, &dir)
                    .ok_or_else(|| format!("{dir} is not a directory"))?;
                self.state.target.branch = git_branch(&cwd);
                self.state.target.cwd = cwd.to_string_lossy().into_owned();
                let text = format!(
                    "new agents start in {}",
                    util::tilde(&self.state.target.cwd)
                );
                self.state.tell(Tone::Good, text);
            }
            Action::Reply { id, text } => {
                let env = crate::cli::session_env();
                let daemon = self.daemon().await?;
                let reply = daemon.send_or_start(&id, &text, "auto", &env).await;
                let reply = reply.map_err(|err| err.message)?;
                let how = match reply["result"]["delivered"].as_str() {
                    Some("steer") => "steered",
                    _ if reply["via"] == "start" => "started",
                    _ => "sent to",
                };
                let text = format!("{how} {}", self.label(&id));
                self.state.tell(Tone::Good, text);
            }
            Action::Abort(id) => {
                self.call(m::ABORT, json!({ "id": id })).await?;
                let text = format!("aborted the run of {}", self.label(&id));
                self.state.tell(Tone::Good, text);
            }
            // pi may take seconds to end; the event shows the result.
            Action::Stop(id) => {
                let params = json!({ "id": id });
                self.daemon().await?.call_detached(m::STOP, params);
            }
            Action::Remove(id) => {
                let label = self.label(&id);
                self.call(m::REMOVE, json!({ "id": id, "force": true }))
                    .await?;
                self.state.tell(Tone::Good, format!("removed {label}"));
            }
            Action::Rename { id, name } => {
                self.call(m::RENAME, json!({ "id": id, "name": name }))
                    .await?;
            }
            Action::Pin { id, pinned } => {
                self.call(m::PIN, json!({ "id": id, "pinned": pinned }))
                    .await?;
            }
        }
        Ok(None)
    }

    async fn attach(&mut self, id: String) -> Result<End, String> {
        let client = self.daemon().await?;
        let info = client.get(&id).await.map_err(|err| err.message)?;
        if info.kind != Kind::Pty {
            return Err(format!(
                "{} belongs to an editor or Paseo and has no terminal; space shows it",
                info.label()
            ));
        }
        if !info.state.is_live() {
            let env = crate::cli::session_env();
            client.revive(&id, &env).await.map_err(|err| err.message)?;
        }
        Ok(End::Open(id))
    }

    async fn start(
        &mut self,
        dir: Option<String>,
        text: String,
        open: bool,
    ) -> Result<Option<End>, String> {
        let target = &self.state.target;
        let (cwd, prompt) = match dir {
            None => (PathBuf::from(&target.cwd), text),
            Some(dir) => match directory(&target.cwd, &dir) {
                Some(cwd) => (cwd, text),
                // `@file` is a file reference for pi.
                None => (PathBuf::from(&target.cwd), format!("@{dir} {text}")),
            },
        };
        let mut args = target.args.clone();
        if let Some(model) = &target.model {
            args.extend(["--model".to_owned(), model.clone()]);
        }
        let (cols, rows) = crate::term::size();
        let request = CreateRequest {
            cwd: cwd.to_string_lossy().into_owned(),
            name: view::name_for(&prompt),
            program: self.program.clone(),
            args,
            env: crate::cli::session_env(),
            prompt: Some(prompt),
            cols: Some(cols),
            rows: Some(rows),
            worktree: match &target.worktree {
                Worktree::Off => None,
                Worktree::Auto => Some(WorktreeRequest { branch: None }),
                Worktree::Branch(branch) => Some(WorktreeRequest {
                    branch: Some(branch.clone()),
                }),
            },
            ..CreateRequest::default()
        };
        let created = self.daemon().await?.create(&request).await;
        let info = created.map_err(|err| err.message)?;
        let id = info.id.clone();
        self.state
            .tell(Tone::Good, format!("started {}", info.label()));
        self.state.upsert(info);
        self.state.selected = Some(id.clone());
        Ok(open.then_some(End::Open(id)))
    }
}

impl View for AgentsView {
    type End = End;

    fn lines(&self, paint: &dyn Paint, width: usize, height: usize) -> Vec<String> {
        render::render(&self.state, paint, width, height)
    }

    async fn key(&mut self, key: Key) -> Option<End> {
        let typed = self.state.input.clone();
        let action = self.state.key(&key);
        // A failed start or reply gives the text back.
        let restore = matches!(action, Action::Start { .. } | Action::Reply { .. });
        match self.run(action).await {
            Ok(end) => end,
            Err(message) => {
                if restore && self.state.mode == Mode::Normal {
                    self.state.input = typed;
                }
                self.state.tell(Tone::Bad, message);
                None
            }
        }
    }

    async fn next_event(&mut self) -> Option<Event> {
        self.link.next().await
    }

    async fn on_event(&mut self, event: Option<Event>) {
        let Some(event) = event else {
            self.link.close();
            match crate::saved::read(&self.link.paths.registry) {
                Ok(saved) => {
                    self.state.set_sessions(saved);
                    self.state.tell(Tone::Info, "The daemon stopped.");
                }
                Err(err) => {
                    self.state.set_sessions(Vec::new());
                    self.state
                        .tell(Tone::Bad, format!("The daemon stopped. {err}"));
                }
            }
            return;
        };
        let peeked = event.session.is_some() && event.session == self.state.selected;
        match event.topic.as_str() {
            "session.removed" => self
                .state
                .remove(event.session.as_deref().unwrap_or_default()),
            "events.lagged" => {
                if let Ok(client) = self.link.client()
                    && let Ok(sessions) = client.list().await
                {
                    self.state.set_sessions(sessions);
                }
            }
            topic if topic.starts_with("session.") => {
                if let Ok(info) = serde_json::from_value(event.data) {
                    self.state.upsert(info);
                }
            }
            _ => {}
        }
        self.stale |= peeked;
        self.refresh_peek(false).await;
    }

    async fn tick(&mut self) {
        self.state.frame = self.state.frame.wrapping_add(1);
        self.refresh_peek(false).await;
    }

    fn animating(&self) -> bool {
        self.state.animating()
    }
}

/// The directory `dir` names, relative to `base`; `~` is the home directory.
fn directory(base: &str, dir: &str) -> Option<PathBuf> {
    let home = pi_ext_sdk::paths::home_dir;
    let path = match dir.strip_prefix("~/").or_else(|| dir.strip_prefix("~\\")) {
        Some(rest) => home().join(rest),
        None if dir == "~" => home(),
        None => Path::new(base).join(dir),
    };
    util::canonical(path).ok().filter(|path| path.is_dir())
}

/// The branch that `.git/HEAD` names in `dir` or a parent, read without starting git.
fn git_branch(dir: &Path) -> Option<String> {
    let dot_git = dir
        .ancestors()
        .map(|d| d.join(".git"))
        .find(|p| p.exists())?;
    let git_dir = if dot_git.is_dir() {
        dot_git
    } else {
        // A worktree: `.git` is a file with the path of its git directory.
        let text = std::fs::read_to_string(&dot_git).ok()?;
        dot_git
            .parent()?
            .join(text.trim().strip_prefix("gitdir: ")?)
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    head.trim()
        .strip_prefix("ref: refs/heads/")
        .map(str::to_owned)
}
