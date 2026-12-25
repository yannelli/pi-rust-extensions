//! A JSON-RPC 2.0 peer over newline-delimited JSON. Both sides of a connection can send requests,
//! responses, and notifications, as in the native extension protocol.

use std::collections::HashMap;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, watch};

/// Longest accepted line. Session lists and transcripts stay far below it.
const MAX_LINE: usize = 16 << 20;

#[derive(Debug, Clone, PartialEq)]
pub struct RpcError {
    pub code: i64,
    pub message: String,
}

impl RpcError {
    pub fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid_params(err: impl fmt::Display) -> Self {
        Self::new(-32602, err.to_string())
    }

    pub fn internal(err: impl fmt::Display) -> Self {
        Self::new(-32603, err.to_string())
    }

    pub fn closed() -> Self {
        Self::new(-32000, "the connection closed")
    }

    fn from_json(value: &Value) -> Self {
        Self {
            code: value["code"].as_i64().unwrap_or(-32603),
            message: value["message"].as_str().unwrap_or("error").to_owned(),
        }
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for RpcError {}

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;
/// Answers requests of the other side: `(method, params)`.
pub type Handler = Arc<dyn Fn(String, Value) -> BoxFuture<Result<Value, RpcError>> + Send + Sync>;
/// Receives notifications of the other side: `(method, params)`.
pub type Notes = mpsc::UnboundedSender<(String, Value)>;

type Pending = Mutex<HashMap<u64, oneshot::Sender<Result<Value, RpcError>>>>;

#[derive(Clone)]
pub struct Peer {
    inner: Arc<Inner>,
}

struct Inner {
    out: mpsc::UnboundedSender<String>,
    pending: Pending,
    next: AtomicU64,
    closed: watch::Receiver<bool>,
}

impl Peer {
    /// Starts the reader and writer tasks. Requests without a `handler` get `-32601`.
    pub fn start<R, W>(reader: R, writer: W, handler: Option<Handler>, notes: Option<Notes>) -> Peer
    where
        R: AsyncBufRead + Send + Unpin + 'static,
        W: AsyncWrite + Send + Unpin + 'static,
    {
        let (out, out_rx) = mpsc::unbounded_channel::<String>();
        let (closed_tx, closed) = watch::channel(false);
        let inner = Arc::new(Inner {
            out,
            pending: Mutex::new(HashMap::new()),
            next: AtomicU64::new(1),
            closed,
        });
        tokio::spawn(write_loop(writer, out_rx));
        let peer = Peer { inner };
        let reading = peer.clone();
        tokio::spawn(async move {
            reading.read_loop(reader, handler, notes).await;
            let pending: Vec<_> = reading.inner.pending.lock().unwrap().drain().collect();
            for (_, tx) in pending {
                let _ = tx.send(Err(RpcError::closed()));
            }
            let _ = closed_tx.send(true);
        });
        peer
    }

    async fn read_loop<R: AsyncBufRead + Unpin>(
        &self,
        mut reader: R,
        handler: Option<Handler>,
        notes: Option<Notes>,
    ) {
        let mut line = Vec::with_capacity(4096);
        loop {
            line.clear();
            match reader.read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) if line.len() > MAX_LINE => return,
                Ok(_) => {}
            }
            let Ok(message) = serde_json::from_slice::<Value>(&line) else {
                continue;
            };
            self.dispatch(message, handler.as_ref(), notes.as_ref());
        }
    }

    fn dispatch(&self, mut message: Value, handler: Option<&Handler>, notes: Option<&Notes>) {
        let method = message
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let id = message.get("id").cloned().filter(|id| !id.is_null());
        match (method, id) {
            (Some(method), Some(id)) => {
                let params = message
                    .get_mut("params")
                    .map(Value::take)
                    .unwrap_or(Value::Null);
                let out = self.inner.out.clone();
                let Some(handler) = handler.cloned() else {
                    let _ = out.send(error_line(&id, &RpcError::new(-32601, method)));
                    return;
                };
                tokio::spawn(async move {
                    let line = match handler(method, params).await {
                        Ok(result) => {
                            json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string()
                        }
                        Err(err) => error_line(&id, &err),
                    };
                    let _ = out.send(line);
                });
            }
            (Some(method), None) => {
                if let Some(notes) = notes {
                    let params = message
                        .get_mut("params")
                        .map(Value::take)
                        .unwrap_or(Value::Null);
                    let _ = notes.send((method, params));
                }
            }
            (None, Some(id)) => {
                let Some(id) = id.as_u64() else { return };
                let tx = self.inner.pending.lock().unwrap().remove(&id);
                if let Some(tx) = tx {
                    let result = match message.get("error") {
                        Some(error) => Err(RpcError::from_json(error)),
                        None => Ok(message
                            .get_mut("result")
                            .map(Value::take)
                            .unwrap_or(Value::Null)),
                    };
                    let _ = tx.send(result);
                }
            }
            (None, None) => {}
        }
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let id = self.inner.next.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.inner.pending.lock().unwrap().insert(id, tx);
        let line = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        if self.is_closed() || self.inner.out.send(line.to_string()).is_err() {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(RpcError::closed());
        }
        rx.await.unwrap_or_else(|_| Err(RpcError::closed()))
    }

    pub async fn call_timeout(
        &self,
        method: &str,
        params: Value,
        timeout: Duration,
    ) -> Result<Value, RpcError> {
        match tokio::time::timeout(timeout, self.call(method, params)).await {
            Ok(result) => result,
            Err(_) => Err(RpcError::new(-32005, format!("{method} timed out"))),
        }
    }

    pub fn notify(&self, method: &str, params: Value) -> bool {
        let line = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        self.inner.out.send(line.to_string()).is_ok()
    }

    pub fn is_closed(&self) -> bool {
        *self.inner.closed.borrow()
    }

    /// Resolves when the other side closed the connection.
    pub async fn closed(&self) {
        let mut closed = self.inner.closed.clone();
        let _ = closed.wait_for(|closed| *closed).await;
    }
}

fn error_line(id: &Value, err: &RpcError) -> String {
    json!({
        "jsonrpc": "2.0",
        "id": id,
        "error": { "code": err.code, "message": err.message },
    })
    .to_string()
}

async fn write_loop<W: AsyncWrite + Unpin>(mut writer: W, mut rx: mpsc::UnboundedReceiver<String>) {
    let mut buf = Vec::with_capacity(8192);
    while let Some(line) = rx.recv().await {
        buf.clear();
        buf.extend_from_slice(line.as_bytes());
        buf.push(b'\n');
        while let Ok(more) = rx.try_recv() {
            buf.extend_from_slice(more.as_bytes());
            buf.push(b'\n');
        }
        if writer.write_all(&buf).await.is_err() || writer.flush().await.is_err() {
            return;
        }
    }
    let _ = writer.shutdown().await;
}

/// Reads one JSON line before a [`Peer`] takes over the reader, as for `hello`.
pub async fn read_message<R: AsyncBufRead + Unpin>(
    reader: &mut R,
) -> std::io::Result<Option<Value>> {
    let mut line = Vec::new();
    let read = reader.read_until(b'\n', &mut line).await?;
    if read == 0 {
        return Ok(None);
    }
    if line.len() > MAX_LINE {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "line too long",
        ));
    }
    serde_json::from_slice(&line)
        .map(Some)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
}

pub async fn write_message<W: AsyncWrite + Unpin>(
    writer: &mut W,
    message: &Value,
) -> std::io::Result<()> {
    let mut line = message.to_string().into_bytes();
    line.push(b'\n');
    writer.write_all(&line).await?;
    writer.flush().await
}

pub fn response(id: &Value, result: Result<Value, RpcError>) -> Value {
    match result {
        Ok(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
        Err(err) => json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": err.code, "message": err.message },
        }),
    }
}

/// The result of a response message, or its error.
pub fn into_result(mut message: Value) -> Result<Value, RpcError> {
    if let Some(error) = message.get("error") {
        return Err(RpcError::from_json(error));
    }
    Ok(message
        .get_mut("result")
        .map(Value::take)
        .unwrap_or(Value::Null))
}
