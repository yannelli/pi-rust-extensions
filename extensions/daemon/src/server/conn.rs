//! One connection: `hello` and its check, then `rpc`, `bridge`, or `attach`.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use serde_json::{Value, json};
use tokio::io::{AsyncWriteExt, BufReader};

use super::methods;
use super::session::{Out, Session};
use super::{Daemon, dlog};
use crate::ipc::{Conn, Reader, Writer};
use crate::peer::{self, Handler, Peer, RpcError};
use crate::proto::{
    ConnMode, Control, Hello, HelloReply, PROTOCOL_VERSION, StatusUpdate, codes, frame,
    methods as m,
};
use crate::util;

/// Largest output frame; queued chunks are joined up to it.
const FRAME_JOIN: usize = 64 * 1024;

static NEXT_CONN: AtomicU64 = AtomicU64::new(1);

/// What the methods of one connection know about it.
pub struct Ctx {
    pub daemon: Arc<Daemon>,
    pub peer: OnceLock<Peer>,
    /// Cancelled when the connection closes; ends its event subscription.
    pub closed: CancellationToken,
    pub subscription: std::sync::Mutex<Option<CancellationToken>>,
    /// The session of a bridge connection.
    pub session: Option<Arc<Session>>,
}

/// Counts a connected client while it lives.
struct ClientGuard(Arc<Daemon>);

impl ClientGuard {
    fn new(daemon: &Arc<Daemon>) -> ClientGuard {
        daemon.clients.fetch_add(1, Ordering::Relaxed);
        ClientGuard(daemon.clone())
    }
}

impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.clients.fetch_sub(1, Ordering::Relaxed);
    }
}

pub async fn handle(daemon: Arc<Daemon>, conn: Conn) {
    let mut reader = BufReader::new(conn.reader);
    let mut writer = conn.writer;
    let message =
        match tokio::time::timeout(Duration::from_secs(5), peer::read_message(&mut reader)).await {
            Ok(Ok(Some(message))) => message,
            _ => return,
        };
    let id = message.get("id").cloned().unwrap_or(json!(0));
    let hello = match check_hello(&daemon, &message, conn.same_user) {
        Ok(hello) => hello,
        Err(err) => {
            let _ = peer::write_message(&mut writer, &peer::response(&id, Err(err))).await;
            return;
        }
    };
    match hello.mode {
        ConnMode::Rpc => serve_rpc(daemon, hello, id, reader, writer).await,
        ConnMode::Bridge => serve_bridge(daemon, hello, id, reader, writer).await,
        ConnMode::Attach => serve_attach(daemon, hello, id, reader, writer).await,
    }
}

fn check_hello(daemon: &Daemon, message: &Value, same_user: bool) -> Result<Hello, RpcError> {
    if message.get("method").and_then(Value::as_str) != Some(m::HELLO) {
        return Err(RpcError::new(
            codes::PROTOCOL,
            "the first request must be hello",
        ));
    }
    let hello: Hello = serde_json::from_value(message.get("params").cloned().unwrap_or_default())
        .map_err(RpcError::invalid_params)?;
    if hello.protocol != PROTOCOL_VERSION {
        return Err(RpcError::new(
            codes::PROTOCOL,
            format!(
                "the daemon speaks protocol {PROTOCOL_VERSION}, the client {}; restart the daemon with `pi-rust-ext daemon restart`",
                hello.protocol
            ),
        ));
    }
    let token_ok = hello
        .token
        .as_deref()
        .is_some_and(|token| util::constant_time_eq(token.as_bytes(), daemon.token.as_bytes()));
    if !same_user && !token_ok {
        return Err(RpcError::new(
            codes::UNAUTHORIZED,
            "a valid daemon token is required",
        ));
    }
    Ok(hello)
}

fn handler(ctx: Arc<Ctx>) -> Handler {
    Arc::new(move |method: String, params: Value| {
        let ctx = ctx.clone();
        Box::pin(async move { methods::call(&ctx, &method, params).await })
    })
}

async fn reply(writer: &mut Writer, id: &Value, reply: &HelloReply) -> bool {
    let result = serde_json::to_value(reply).map_err(RpcError::internal);
    peer::write_message(writer, &peer::response(id, result))
        .await
        .is_ok()
}

async fn serve_rpc(
    daemon: Arc<Daemon>,
    _hello: Hello,
    id: Value,
    reader: BufReader<Reader>,
    mut writer: Writer,
) {
    let answer = HelloReply {
        protocol: PROTOCOL_VERSION,
        daemon: daemon.info(),
        session: None,
    };
    if !reply(&mut writer, &id, &answer).await {
        return;
    }
    let _guard = ClientGuard::new(&daemon);
    let ctx = Arc::new(Ctx {
        daemon,
        peer: OnceLock::new(),
        closed: CancellationToken::new(),
        subscription: std::sync::Mutex::new(None),
        session: None,
    });
    let peer = Peer::start(reader, writer, Some(handler(ctx.clone())), None);
    let _ = ctx.peer.set(peer.clone());
    peer.closed().await;
    ctx.closed.cancel();
}

/// The extension inside a session's pi. It reports status (`bridge.status`) and answers prompts,
/// aborts, notices, and transcripts.
async fn serve_bridge(
    daemon: Arc<Daemon>,
    hello: Hello,
    id: Value,
    reader: BufReader<Reader>,
    mut writer: Writer,
) {
    let Some(request) = hello.bridge.clone() else {
        let err = RpcError::invalid_params("bridge mode needs `bridge`");
        let _ = peer::write_message(&mut writer, &peer::response(&id, Err(err))).await;
        return;
    };
    let session = match accept_bridge(&daemon, &request) {
        Ok(session) => session,
        Err(err) => {
            let _ = peer::write_message(&mut writer, &peer::response(&id, Err(err))).await;
            return;
        }
    };
    let conn_id = NEXT_CONN.fetch_add(1, Ordering::Relaxed);
    let ctx = Arc::new(Ctx {
        daemon: daemon.clone(),
        peer: OnceLock::new(),
        closed: CancellationToken::new(),
        subscription: std::sync::Mutex::new(None),
        session: Some(session.clone()),
    });
    let (notes_tx, mut notes_rx) = tokio::sync::mpsc::unbounded_channel::<(String, Value)>();
    let answer = HelloReply {
        protocol: PROTOCOL_VERSION,
        daemon: daemon.info(),
        session: Some(session.info()),
    };
    if !reply(&mut writer, &id, &answer).await {
        return;
    }
    let peer = Peer::start(reader, writer, Some(handler(ctx.clone())), Some(notes_tx));
    let _ = ctx.peer.set(peer.clone());
    {
        let mut inner = session.lock();
        inner.bridge = Some(peer.clone());
        inner.bridge_conn = conn_id;
        inner.info.bridge = true;
    }
    daemon.updated(&session);
    loop {
        tokio::select! {
            note = notes_rx.recv() => match note {
                Some((method, params)) if method == m::BRIDGE_STATUS => {
                    match serde_json::from_value::<StatusUpdate>(params) {
                        Ok(update) => on_status(&daemon, &session, update),
                        Err(err) => dlog!("session {}: bad bridge.status: {err}", session.id),
                    }
                }
                Some(_) => {}
                None => break,
            },
            _ = peer.closed() => break,
        }
    }
    ctx.closed.cancel();
    let mut inner = session.lock();
    if inner.bridge_conn == conn_id {
        inner.bridge = None;
        inner.info.bridge = false;
        drop(inner);
        daemon.updated(&session);
    }
}

/// The session of a bridge `hello`. The token proves the environment; the parent pid tells the
/// session's own pi from nested pi processes (subagents) that inherited it. A wrapper script may
/// stand between the daemon and pi, so while no bridge is connected, the first one is accepted.
fn accept_bridge(
    daemon: &Daemon,
    request: &crate::proto::BridgeHello,
) -> Result<Arc<Session>, RpcError> {
    let session = daemon
        .sessions()
        .into_iter()
        .find(|s| s.id == request.session)
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such session"))?;
    let inner = session.lock();
    if inner.token.is_empty()
        || !util::constant_time_eq(inner.token.as_bytes(), request.token.as_bytes())
    {
        return Err(RpcError::new(codes::UNAUTHORIZED, "wrong session token"));
    }
    if inner.live.is_none() {
        return Err(RpcError::new(
            codes::BAD_STATE,
            "the session is not running",
        ));
    }
    let own = inner.info.pid == Some(request.parent_pid);
    let free = inner.bridge.as_ref().is_none_or(Peer::is_closed);
    if !own && !free {
        return Err(RpcError::new(
            codes::BAD_STATE,
            "another pi of this session reports to the daemon",
        ));
    }
    drop(inner);
    Ok(session)
}

fn on_status(daemon: &Arc<Daemon>, session: &Arc<Session>, update: StatusUpdate) {
    let raised = session.apply_status(update);
    daemon.updated(session);
    if let Some((kind, text)) = raised {
        let info = session.info();
        daemon.emit(
            "attention",
            Some(&session.id),
            json!({ "kind": kind, "name": info.label(), "text": text, "cwd": info.cwd, "state": info.state }),
        );
    }
}

async fn serve_attach(
    daemon: Arc<Daemon>,
    hello: Hello,
    id: Value,
    reader: BufReader<Reader>,
    mut writer: Writer,
) {
    let fail = |err: RpcError| peer::response(&id, Err(err));
    let Some(request) = hello.attach.clone() else {
        let _ = peer::write_message(
            &mut writer,
            &fail(RpcError::invalid_params("attach mode needs `attach`")),
        )
        .await;
        return;
    };
    let session = match daemon.find(&request.session) {
        Ok(session) => session,
        Err(err) => {
            let _ = peer::write_message(&mut writer, &fail(err)).await;
            return;
        }
    };
    let policy = daemon.config().size_policy;
    // A session created with `waitPid` starts once the old pi exited.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(16);
    while !session.is_live()
        && session.lock().info.state == crate::proto::State::Starting
        && tokio::time::Instant::now() < deadline
    {
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let Some(new_client) =
        session.add_client(&hello.client, request.cols, request.rows, request.read_only)
    else {
        let info = session.info();
        let err = RpcError::new(
            codes::BAD_STATE,
            format!(
                "{} is {}; revive it to attach",
                info.label(),
                info.state.label()
            ),
        );
        let _ = peer::write_message(&mut writer, &fail(err)).await;
        return;
    };
    let client = new_client.id;
    let answer = HelloReply {
        protocol: PROTOCOL_VERSION,
        daemon: daemon.info(),
        session: Some(session.info()),
    };
    if !reply(&mut writer, &id, &answer).await {
        session.remove_client(client, policy);
        return;
    }
    let _guard = ClientGuard::new(&daemon);
    // Two writers would mix their messages on pi's stdin, so the newest connection replaces an
    // older one, such as one left behind by a dropped SSH connection.
    if !session.is_pty() {
        session.detach_clients("another connection took over", Some(client));
    }
    daemon.updated(&session);
    daemon.emit(
        "client.attached",
        Some(&session.id),
        json!({ "client": client, "name": hello.client.name, "readOnly": request.read_only }),
    );
    session.redraw(policy);

    let sending = session.clone();
    let mut send = tokio::spawn(write_frames(
        sending,
        client,
        new_client.rx,
        new_client.lagged,
        writer,
        daemon.clone(),
    ));
    let receiving = session.clone();
    let mut receive = tokio::spawn(read_frames(receiving, client, reader, daemon.clone()));
    // The writer ends when pi exits or the daemon detaches the client, after its last message;
    // the reader ends when the client detaches or leaves, and then nothing is left to send.
    tokio::select! {
        _ = &mut send => receive.abort(),
        _ = &mut receive => send.abort(),
        _ = new_client.kick.notified() => {
            // The writer gets a moment to deliver the reason; a stalled client loses it.
            if tokio::time::timeout(Duration::from_secs(2), &mut send).await.is_err() {
                send.abort();
            }
            receive.abort();
        }
    }
    session.remove_client(client, daemon.config().size_policy);
    daemon.updated(&session);
    daemon.emit(
        "client.detached",
        Some(&session.id),
        json!({ "client": client }),
    );
    daemon.stop_if_left(&session);
}

async fn write_frames(
    session: Arc<Session>,
    client: u64,
    mut rx: tokio::sync::mpsc::Receiver<Out>,
    lagged: Arc<std::sync::atomic::AtomicBool>,
    mut writer: Writer,
    daemon: Arc<Daemon>,
) {
    let mut buf: Vec<u8> = Vec::with_capacity(FRAME_JOIN);
    let mut pending: Option<Out> = None;
    loop {
        let out = match pending.take() {
            Some(out) => out,
            None => match rx.recv().await {
                Some(out) => out,
                None => break,
            },
        };
        let result = match out {
            Out::Data(chunk) => {
                buf.clear();
                buf.extend_from_slice(&chunk);
                while buf.len() < FRAME_JOIN {
                    match rx.try_recv() {
                        Ok(Out::Data(more)) => buf.extend_from_slice(&more),
                        Ok(other) => {
                            pending = Some(other);
                            break;
                        }
                        Err(_) => break,
                    }
                }
                frame::write(&mut writer, frame::OUTPUT, &buf).await
            }
            Out::Control(control) => match serde_json::to_vec(&control) {
                Ok(payload) => frame::write(&mut writer, frame::CONTROL, &payload).await,
                Err(_) => Ok(()),
            },
            Out::Close => break,
        };
        if result.is_err() {
            break;
        }
        if lagged.load(Ordering::Relaxed) && rx.is_empty() && pending.is_none() {
            lagged.store(false, Ordering::Relaxed);
            session.resync(client, daemon.config().size_policy);
        }
    }
    let _ = writer.flush().await;
    let _ = writer.shutdown().await;
}

async fn read_frames(
    session: Arc<Session>,
    client: u64,
    reader: BufReader<Reader>,
    daemon: Arc<Daemon>,
) {
    let mut reader = frame::Reader::new(reader);
    loop {
        let (kind, payload) = match reader.next().await {
            Ok(Some(frame)) => frame,
            Ok(None) | Err(_) => return,
        };
        match kind {
            frame::INPUT => session.input(client, payload, daemon.config().size_policy),
            frame::RESIZE => {
                if let Some((cols, rows)) = frame::parse_resize(&payload) {
                    session.resize_client(client, cols, rows, daemon.config().size_policy);
                }
            }
            frame::CONTROL => {
                if let Ok(Control::Detach) = serde_json::from_slice::<Control>(&payload) {
                    return;
                }
            }
            _ => {}
        }
    }
}

/// `sessions.send` without a bridge, or with `mode: keys`: types the text, then Enter apart from
/// it, so the TUI does not take the Enter as part of a paste.
pub async fn type_into(session: &Session, text: &str) -> Result<(), RpcError> {
    let text = text.trim_end_matches(['\r', '\n']);
    let mut bytes = Vec::with_capacity(text.len() + 12);
    if text.contains('\n') && session.bracketed_paste() {
        bytes.extend_from_slice(b"\x1b[200~");
        bytes.extend_from_slice(text.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
    } else {
        bytes.extend_from_slice(text.as_bytes());
    }
    let not_running = || RpcError::new(codes::BAD_STATE, "the session is not running");
    if !bytes.is_empty() && !session.type_text(bytes) {
        return Err(not_running());
    }
    tokio::time::sleep(Duration::from_millis(40)).await;
    if session.type_text(b"\r".to_vec()) {
        Ok(())
    } else {
        Err(not_running())
    }
}
