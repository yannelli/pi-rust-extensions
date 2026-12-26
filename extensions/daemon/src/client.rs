//! A client of the daemon, for the CLI, the TUI, the bridge, and other extensions.
//!
//! ```no_run
//! # async fn demo() -> std::io::Result<()> {
//! use pi_ext_daemon::{Paths, client::Client};
//! let client = Client::connect(&Paths::from_env(), "my-tool").await?;
//! for session in client.list().await? {
//!     println!("{} {}", session.name, session.state.label());
//! }
//! # Ok(()) }
//! ```

use std::io;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::BufReader;
use tokio::sync::{Mutex, mpsc};

use crate::config::Config;
use crate::ipc::{self, Reader, Writer};
use crate::paths::Paths;
use crate::peer::{self, Peer, RpcError};
use crate::proto::{
    AttachRequest, BridgeHello, ClientHello, ConnMode, CreateRequest, DaemonInfo, Event, Hello,
    HelloReply, PROTOCOL_VERSION, SessionInfo, TranscriptItem, methods,
};

pub use crate::peer::RpcError as Error;

/// A connection in `rpc` mode.
pub struct Client {
    peer: Peer,
    pub daemon: DaemonInfo,
    notes: Mutex<Option<mpsc::UnboundedReceiver<(String, Value)>>>,
}

fn io_err(err: RpcError) -> io::Error {
    io::Error::other(err.message)
}

pub fn client_hello(name: &str) -> ClientHello {
    ClientHello {
        name: name.to_owned(),
        version: crate::VERSION.to_owned(),
        pid: std::process::id(),
        host: hostname(),
        term_program: crate::term::term_program(),
    }
}

fn hostname() -> Option<String> {
    let from_env = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .ok();
    from_env.filter(|h| !h.is_empty()).or_else(|| {
        std::fs::read_to_string("/etc/hostname")
            .ok()
            .map(|h| h.trim().to_owned())
            .filter(|h| !h.is_empty())
    })
}

/// Sends `hello` and reads its answer. The reader keeps bytes that arrive after the answer.
pub async fn handshake(
    reader: &mut BufReader<Reader>,
    writer: &mut Writer,
    hello: &Hello,
) -> io::Result<HelloReply> {
    let request = json!({ "jsonrpc": "2.0", "id": 0, "method": methods::HELLO, "params": hello });
    peer::write_message(writer, &request).await?;
    let Some(answer) = peer::read_message(reader).await? else {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "the daemon closed the connection",
        ));
    };
    let result = peer::into_result(answer).map_err(io_err)?;
    let reply: HelloReply = serde_json::from_value(result)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;
    if reply.protocol != PROTOCOL_VERSION {
        return Err(io::Error::other(format!(
            "the daemon speaks protocol {}, this client {PROTOCOL_VERSION}; {} restarts it",
            reply.protocol,
            crate::cli::daemon_hint("restart")
        )));
    }
    Ok(reply)
}

pub(crate) fn new_hello(paths: &Paths, mode: ConnMode, name: &str) -> Hello {
    Hello {
        protocol: PROTOCOL_VERSION,
        mode,
        client: client_hello(name),
        token: std::fs::read_to_string(&paths.token)
            .ok()
            .map(|t| t.trim().to_owned()),
        attach: None,
        bridge: None,
    }
}

/// Connects and sends `hello`; the answer and the open streams.
pub(crate) async fn open(
    paths: &Paths,
    hello: &Hello,
) -> io::Result<(HelloReply, BufReader<Reader>, Writer)> {
    let conn = ipc::connect(&paths.endpoint).await?;
    let mut reader = BufReader::new(conn.reader);
    let mut writer = conn.writer;
    let reply = handshake(&mut reader, &mut writer, hello).await?;
    Ok((reply, reader, writer))
}

impl Client {
    /// Connects to a running daemon. Fails with `NotFound` or `ConnectionRefused` when none runs.
    pub async fn connect(paths: &Paths, name: &str) -> io::Result<Client> {
        let hello = new_hello(paths, ConnMode::Rpc, name);
        let (reply, reader, writer) = open(paths, &hello).await?;
        let (tx, rx) = mpsc::unbounded_channel();
        let peer = Peer::start(reader, writer, None, Some(tx));
        Ok(Client {
            peer,
            daemon: reply.daemon,
            notes: Mutex::new(Some(rx)),
        })
    }

    /// Connects, and starts the daemon first when none runs.
    pub async fn connect_or_start(paths: &Paths, name: &str) -> io::Result<Client> {
        match Self::connect(paths, name).await {
            Ok(client) => return Ok(client),
            Err(err) if !ipc::not_running(&err) => return Err(err),
            Err(_) => {}
        }
        let (config, _) = Config::load(&paths.config);
        crate::launcher::start(paths, &config)?;
        let deadline = std::time::Instant::now() + Duration::from_secs(8);
        loop {
            tokio::time::sleep(Duration::from_millis(40)).await;
            match Self::connect(paths, name).await {
                Ok(client) => return Ok(client),
                Err(err) if ipc::not_running(&err) && std::time::Instant::now() < deadline => {}
                Err(err) if ipc::not_running(&err) => {
                    return Err(io::Error::other(format!(
                        "the daemon did not start; see {}",
                        paths.log.display()
                    )));
                }
                Err(err) => return Err(err),
            }
        }
    }

    pub async fn call<T: DeserializeOwned>(&self, method: &str, params: Value) -> Result<T, Error> {
        let value = self.peer.call(method, params).await?;
        serde_json::from_value(value).map_err(RpcError::internal)
    }

    pub async fn call_value(&self, method: &str, params: Value) -> Result<Value, Error> {
        self.peer.call(method, params).await
    }

    pub async fn info(&self) -> Result<DaemonInfo, Error> {
        self.call(methods::DAEMON_INFO, json!({})).await
    }

    pub async fn list(&self) -> io::Result<Vec<SessionInfo>> {
        self.call(methods::LIST, json!({})).await.map_err(io_err)
    }

    pub async fn get(&self, session: &str) -> Result<SessionInfo, Error> {
        self.call(methods::GET, json!({ "id": session })).await
    }

    pub async fn create(&self, request: &CreateRequest) -> Result<SessionInfo, Error> {
        let params = serde_json::to_value(request).map_err(RpcError::internal)?;
        self.call(methods::CREATE, params).await
    }

    pub async fn revive(
        &self,
        session: &str,
        env: &std::collections::BTreeMap<String, String>,
    ) -> Result<SessionInfo, Error> {
        self.call(methods::REVIVE, json!({ "id": session, "env": env }))
            .await
    }

    pub async fn stop(&self, session: &str) -> Result<SessionInfo, Error> {
        self.call(methods::STOP, json!({ "id": session })).await
    }

    pub async fn kill(&self, session: &str) -> Result<SessionInfo, Error> {
        self.call(methods::KILL, json!({ "id": session })).await
    }

    pub async fn remove(&self, session: &str) -> Result<Value, Error> {
        self.call_value(methods::REMOVE, json!({ "id": session }))
            .await
    }

    pub async fn rename(&self, session: &str, name: &str) -> Result<SessionInfo, Error> {
        self.call(methods::RENAME, json!({ "id": session, "name": name }))
            .await
    }

    /// Sends `text` as a prompt: `mode` is `auto` (a steering message while pi works), `steer`,
    /// `followUp`, or `keys` (typed into the terminal).
    pub async fn send(&self, session: &str, text: &str, mode: &str) -> Result<Value, Error> {
        self.call_value(
            methods::SEND,
            json!({ "id": session, "text": text, "mode": mode }),
        )
        .await
    }

    /// [`Client::send`], and starts pi again with the prompt when the session ended (`via: start`).
    pub async fn send_or_start(
        &self,
        session: &str,
        text: &str,
        mode: &str,
        env: &std::collections::BTreeMap<String, String>,
    ) -> Result<Value, Error> {
        let params = json!({ "id": session, "text": text, "mode": mode, "env": env });
        self.call_value(methods::SEND, params).await
    }

    /// Sends a request whose result only shows in the events.
    pub fn call_detached(&self, method: &'static str, params: Value) {
        let peer = self.peer.clone();
        tokio::spawn(async move { peer.call(method, params).await });
    }

    pub async fn abort(&self, session: &str) -> Result<Value, Error> {
        self.call_value(methods::ABORT, json!({ "id": session }))
            .await
    }

    pub async fn transcript(
        &self,
        session: &str,
        limit: usize,
    ) -> Result<Vec<TranscriptItem>, Error> {
        self.call(
            methods::TRANSCRIPT,
            json!({ "id": session, "limit": limit }),
        )
        .await
    }

    /// Puts a badge on a session; `None` removes it.
    pub async fn set_meta(
        &self,
        session: &str,
        key: &str,
        text: Option<&str>,
        color: Option<&str>,
    ) -> Result<Value, Error> {
        let params = json!({ "id": session, "key": key, "text": text, "color": color });
        self.call_value(methods::SET_META, params).await
    }

    /// Subscribes to events whose topic starts with one of `topics` (all events when empty).
    /// Returns the events of this connection; call it once.
    pub async fn subscribe(
        &self,
        topics: &[&str],
    ) -> Result<mpsc::UnboundedReceiver<Event>, Error> {
        let mut notes = self
            .notes
            .lock()
            .await
            .take()
            .ok_or_else(|| RpcError::new(-32600, "already subscribed"))?;
        self.call_value(methods::SUBSCRIBE, json!({ "topics": topics }))
            .await?;
        let (tx, rx) = mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Some((method, params)) = notes.recv().await {
                if method == methods::EVENT
                    && let Ok(event) = serde_json::from_value::<Event>(params)
                    && tx.send(event).is_err()
                {
                    return;
                }
            }
        });
        Ok(rx)
    }

    /// Resolves when the daemon closes the connection.
    pub async fn closed(&self) {
        self.peer.closed().await
    }

    pub fn is_closed(&self) -> bool {
        self.peer.is_closed()
    }
}

/// An attach connection after `hello`: frames follow on `reader` and `writer`.
pub struct AttachStream {
    pub reply: HelloReply,
    pub reader: BufReader<Reader>,
    pub writer: Writer,
}

pub async fn attach(paths: &Paths, request: AttachRequest, name: &str) -> io::Result<AttachStream> {
    let mut hello = new_hello(paths, ConnMode::Attach, name);
    hello.attach = Some(request);
    let (reply, reader, writer) = open(paths, &hello).await?;
    Ok(AttachStream {
        reply,
        reader,
        writer,
    })
}

/// A bridge connection: both sides send requests. `handler` answers the daemon's requests.
pub async fn bridge(
    paths: &Paths,
    bridge: BridgeHello,
    handler: peer::Handler,
) -> io::Result<(Peer, HelloReply)> {
    let mut hello = new_hello(paths, ConnMode::Bridge, "pi");
    hello.bridge = Some(bridge);
    let (reply, reader, writer) = open(paths, &hello).await?;
    let peer = Peer::start(reader, writer, Some(handler), None);
    Ok((peer, reply))
}
