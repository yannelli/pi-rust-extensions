//! The requests of `rpc` and `bridge` connections.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::broadcast::error::RecvError;

use super::conn::{self, Ctx};
use super::session::{Session, StopKind};
use crate::peer::RpcError;
use crate::proto::{
    Control, CreateRequest, Event, Kind, MetaItem, TranscriptItem, codes, methods as m,
};
use crate::util::{self, now_ms};

fn parse<T: DeserializeOwned>(params: Value) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(RpcError::invalid_params)
}

fn to_value<T: serde::Serialize>(value: T) -> Result<Value, RpcError> {
    serde_json::to_value(value).map_err(RpcError::internal)
}

/// The session named by `params.id`. A bridge without an id means its own session.
fn target(ctx: &Ctx, params: &Value) -> Result<Arc<Session>, RpcError> {
    match params.get("id").and_then(Value::as_str) {
        Some(id) => ctx.daemon.find(id),
        None => ctx
            .session
            .clone()
            .ok_or_else(|| RpcError::invalid_params("missing `id`")),
    }
}

pub async fn call(ctx: &Ctx, method: &str, params: Value) -> Result<Value, RpcError> {
    let daemon = &ctx.daemon;
    match method {
        m::DAEMON_INFO => to_value(daemon.info()),
        m::DAEMON_SHUTDOWN => {
            let live = daemon.sessions().iter().filter(|s| s.is_live()).count();
            let stop = daemon.shutdown.clone();
            tokio::spawn(async move {
                // The answer goes out before the listener closes.
                tokio::time::sleep(Duration::from_millis(50)).await;
                stop.cancel();
            });
            Ok(json!({ "stopping": live }))
        }
        m::DAEMON_RELOAD => {
            let warning = daemon.reload_config();
            Ok(json!({ "warning": warning }))
        }
        m::LIST => {
            let sessions: Vec<_> = daemon.sessions().iter().map(|s| s.info()).collect();
            to_value(sessions)
        }
        m::GET => to_value(target(ctx, &params)?.info()),
        m::CREATE => {
            let request: CreateRequest = parse(params)?;
            to_value(daemon.create(request)?)
        }
        m::REVIVE => {
            #[derive(Deserialize)]
            struct Revive {
                id: String,
                #[serde(default)]
                env: BTreeMap<String, String>,
            }
            let request: Revive = parse(params)?;
            let session = daemon.find(&request.id)?;
            to_value(daemon.revive(&session, Some(request.env), None)?)
        }
        m::STOP | m::KILL => {
            let session = target(ctx, &params)?;
            if !session.is_live() {
                return Err(RpcError::new(
                    codes::BAD_STATE,
                    "the session is not running",
                ));
            }
            let kind = if method == m::KILL {
                StopKind::Kill
            } else {
                StopKind::User
            };
            to_value(daemon.stop(&session, kind).await)
        }
        m::REMOVE => {
            #[derive(Deserialize)]
            struct Remove {
                id: String,
                #[serde(default)]
                force: bool,
            }
            let request: Remove = parse(params)?;
            let session = daemon.find(&request.id)?;
            if session.is_live() {
                if !request.force {
                    return Err(RpcError::new(
                        codes::BAD_STATE,
                        "the session is running; stop it first or pass force",
                    ));
                }
                daemon.stop(&session, StopKind::Kill).await;
            }
            daemon.remove(&session.id);
            Ok(json!({ "removed": session.id }))
        }
        m::RENAME => {
            #[derive(Deserialize)]
            struct Rename {
                id: String,
                name: String,
            }
            let request: Rename = parse(params)?;
            let session = daemon.find(&request.id)?;
            let name = util::clean_name(&request.name);
            if name.is_empty() {
                return Err(RpcError::invalid_params("the name is empty"));
            }
            if daemon.name_taken(&name, Some(&session.id)) {
                return Err(RpcError::new(codes::BAD_STATE, format!("{name} is taken")));
            }
            session.lock().info.name = name;
            daemon.updated(&session);
            to_value(session.info())
        }
        m::SEND => send(ctx, params).await,
        m::ABORT => {
            let session = target(ctx, &params)?;
            if let Some(bridge) = session.bridge() {
                return bridge
                    .call_timeout(m::BRIDGE_ABORT, json!({}), Duration::from_secs(5))
                    .await;
            }
            if session.lock().info.kind != Kind::Pty {
                return Err(RpcError::new(codes::NO_BRIDGE, "the session has no bridge"));
            }
            if !session.type_text(b"\x1b".to_vec()) {
                return Err(RpcError::new(
                    codes::BAD_STATE,
                    "the session is not running",
                ));
            }
            Ok(json!({ "via": "keys" }))
        }
        m::TRANSCRIPT => transcript(ctx, params).await,
        m::SET_META => {
            #[derive(Deserialize)]
            struct SetMeta {
                key: String,
                #[serde(default)]
                text: Option<String>,
                #[serde(default)]
                color: Option<String>,
            }
            let session = target(ctx, &params)?;
            let request: SetMeta = parse(params)?;
            if request.key.is_empty() || request.key.len() > 64 {
                return Err(RpcError::invalid_params("key must have 1 to 64 characters"));
            }
            let item = request.text.filter(|t| !t.is_empty()).map(|text| MetaItem {
                text: util::first_line(&text, 80),
                color: request.color,
                at: now_ms(),
            });
            session.set_meta(&request.key, item);
            daemon.updated(&session);
            Ok(json!({}))
        }
        m::DETACH_CLIENTS => {
            let session = target(ctx, &params)?;
            let reason = params
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or("detached by another client");
            let detached = session.detach_clients(reason, None);
            Ok(json!({ "detached": detached }))
        }
        m::SWITCH => {
            #[derive(Deserialize)]
            struct Switch {
                to: String,
            }
            let session = target(ctx, &params)?;
            let request: Switch = parse(params)?;
            let to = daemon.find(&request.to)?;
            if !to.is_live() {
                return Err(RpcError::new(
                    codes::BAD_STATE,
                    "that session is not running",
                ));
            }
            let switched = session.tell_clients(Control::Switch { to: to.id.clone() }, None);
            Ok(json!({ "switched": switched }))
        }
        m::MARK_SEEN => {
            let session = target(ctx, &params)?;
            session.lock().info.attention = None;
            daemon.updated(&session);
            Ok(json!({}))
        }
        m::PIN => {
            let session = target(ctx, &params)?;
            let pinned = params.get("pinned").and_then(Value::as_bool);
            session.lock().info.pinned = pinned.unwrap_or(true);
            daemon.updated(&session);
            to_value(session.info())
        }
        m::RELEASED => {
            target(ctx, &params)?.released.notify_one();
            Ok(json!({}))
        }
        m::SHOW_AGENTS => {
            let shown = target(ctx, &params)?.show_agents();
            Ok(json!({ "shown": shown }))
        }
        m::SUBSCRIBE => subscribe(ctx, params),
        m::PUBLISH => {
            #[derive(Deserialize)]
            struct Publish {
                topic: String,
                #[serde(default)]
                session: Option<String>,
                #[serde(default)]
                data: Value,
            }
            let request: Publish = parse(params)?;
            if !request.topic.starts_with("ext.") || request.topic.len() > 128 {
                return Err(RpcError::invalid_params(
                    "published topics start with `ext.` and have at most 128 characters",
                ));
            }
            let session = request
                .session
                .or_else(|| ctx.session.as_ref().map(|s| s.id.clone()));
            daemon.emit(&request.topic, session.as_deref(), request.data);
            Ok(json!({}))
        }
        _ => Err(RpcError::new(-32601, format!("unknown method {method}"))),
    }
}

/// `sessions.send`: a prompt through the bridge, else typed into the terminal. An ended terminal
/// session starts again with the prompt.
async fn send(ctx: &Ctx, params: Value) -> Result<Value, RpcError> {
    #[derive(Deserialize)]
    struct Send {
        text: String,
        #[serde(default)]
        mode: Option<String>,
        #[serde(default)]
        env: BTreeMap<String, String>,
    }
    let session = target(ctx, &params)?;
    let request: Send = parse(params)?;
    if request.text.trim().is_empty() {
        return Err(RpcError::invalid_params("the text is empty"));
    }
    if !session.is_live() {
        if !session.is_pty() {
            return Err(RpcError::new(
                codes::BAD_STATE,
                "the session is not running",
            ));
        }
        ctx.daemon
            .revive(&session, Some(request.env), Some(request.text))?;
        return Ok(json!({ "via": "start" }));
    }
    let mode = request.mode.unwrap_or_else(|| "auto".into());
    if !matches!(mode.as_str(), "auto" | "steer" | "followUp" | "keys") {
        return Err(RpcError::invalid_params(
            "mode is auto, steer, followUp, or keys",
        ));
    }
    let bridge = session.bridge();
    if mode != "keys"
        && let Some(bridge) = bridge
    {
        let result = bridge
            .call_timeout(
                m::BRIDGE_PROMPT,
                json!({ "text": request.text, "mode": mode }),
                Duration::from_secs(10),
            )
            .await?;
        {
            let mut inner = session.lock();
            inner.info.status.last_prompt = Some(util::first_line(&request.text, 200));
            inner.info.attention = None;
        }
        ctx.daemon.updated(&session);
        return Ok(json!({ "via": "bridge", "result": result }));
    }
    if session.lock().info.kind != Kind::Pty {
        return Err(RpcError::new(codes::NO_BRIDGE, "the session has no bridge"));
    }
    conn::type_into(&session, &request.text).await?;
    Ok(json!({ "via": "keys" }))
}

/// `sessions.transcript`: from the bridge while pi runs, else from the session file.
async fn transcript(ctx: &Ctx, params: Value) -> Result<Value, RpcError> {
    let session = target(ctx, &params)?;
    let limit = params
        .get("limit")
        .and_then(Value::as_u64)
        .unwrap_or(40)
        .clamp(1, 500) as usize;
    if let Some(bridge) = session.bridge() {
        match bridge
            .call_timeout(
                m::BRIDGE_TRANSCRIPT,
                json!({ "limit": limit }),
                Duration::from_secs(5),
            )
            .await
        {
            Ok(items) => return Ok(items),
            Err(err) => super::dlog!("session {}: bridge transcript: {err}", session.id),
        }
    }
    let (file, id) = {
        let inner = session.lock();
        (
            inner.info.pi_session_file.clone(),
            inner.info.pi_session_id.clone(),
        )
    };
    let agent_dir = ctx.daemon.paths.agent_dir.clone();
    let items = tokio::task::spawn_blocking(move || -> std::io::Result<Vec<TranscriptItem>> {
        let path = file
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_file())
            .or_else(|| id.and_then(|id| crate::transcript::find_session_file(&agent_dir, &id)));
        match path {
            Some(path) => crate::transcript::read_file(Path::new(&path), limit),
            None => Ok(Vec::new()),
        }
    })
    .await
    .map_err(RpcError::internal)?
    .map_err(RpcError::internal)?;
    to_value(items)
}

/// `events.subscribe`: forwards daemon events whose topic starts with one of `topics` (all
/// when empty). A later call replaces the topics.
fn subscribe(ctx: &Ctx, params: Value) -> Result<Value, RpcError> {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Subscribe {
        topics: Vec<String>,
    }
    let request: Subscribe = parse(if params.is_null() { json!({}) } else { params })?;
    let peer = ctx
        .peer
        .get()
        .cloned()
        .ok_or_else(|| RpcError::internal("the connection is not ready"))?;
    let stop = ctx.closed.child_token();
    if let Some(previous) = ctx.subscription.lock().unwrap().replace(stop.clone()) {
        previous.cancel();
    }
    let mut events = ctx.daemon.bus.subscribe();
    let topics = request.topics;
    tokio::spawn(async move {
        loop {
            let event = tokio::select! {
                _ = stop.cancelled() => return,
                event = events.recv() => event,
            };
            let event = match event {
                Ok(event) => event,
                Err(RecvError::Lagged(missed)) => Event {
                    topic: "events.lagged".into(),
                    session: None,
                    at: now_ms(),
                    data: json!({ "missed": missed }),
                },
                Err(RecvError::Closed) => return,
            };
            if !topics.is_empty()
                && event.topic != "events.lagged"
                && !topics.iter().any(|t| event.topic.starts_with(t.as_str()))
            {
                continue;
            }
            let Ok(params) = serde_json::to_value(&event) else {
                continue;
            };
            if !peer.notify(m::EVENT, params) {
                return;
            }
        }
    });
    Ok(json!({}))
}
