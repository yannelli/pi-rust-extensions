//! The daemon's local endpoint: a Unix socket that accepts only this user (peer credentials), or
//! a Windows named pipe with an owner-only ACL whose clients also present the token.

use std::io;

use tokio::io::{AsyncRead, AsyncWrite};

use crate::paths::Paths;

pub type Reader = Box<dyn AsyncRead + Send + Unpin>;
pub type Writer = Box<dyn AsyncWrite + Send + Unpin>;

pub struct Conn {
    pub reader: Reader,
    pub writer: Writer,
    /// The operating system confirmed that the peer runs as this user.
    pub same_user: bool,
}

/// Whether an error from [`connect`] means that no daemon listens.
pub fn not_running(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::ConnectionRefused
            | io::ErrorKind::AddrNotAvailable
    )
}

#[cfg(unix)]
pub async fn connect(endpoint: &str) -> io::Result<Conn> {
    let stream = tokio::net::UnixStream::connect(endpoint).await?;
    let (reader, writer) = stream.into_split();
    Ok(Conn {
        reader: Box::new(reader),
        writer: Box::new(writer),
        same_user: true,
    })
}

#[cfg(windows)]
pub async fn connect(endpoint: &str) -> io::Result<Conn> {
    use tokio::net::windows::named_pipe::ClientOptions;
    const ERROR_PIPE_BUSY: i32 = 231;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let client = loop {
        match ClientOptions::new().open(endpoint) {
            Ok(client) => break client,
            Err(err)
                if err.raw_os_error() == Some(ERROR_PIPE_BUSY)
                    && std::time::Instant::now() < deadline =>
            {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(err) => return Err(err),
        }
    };
    let (reader, writer) = tokio::io::split(client);
    Ok(Conn {
        reader: Box::new(reader),
        writer: Box::new(writer),
        same_user: false,
    })
}

pub struct Listener {
    #[cfg(unix)]
    inner: tokio::net::UnixListener,
    #[cfg(windows)]
    name: String,
    #[cfg(windows)]
    next: tokio::net::windows::named_pipe::NamedPipeServer,
}

impl Listener {
    /// Binds the endpoint. The caller holds the daemon lock, so an existing socket is stale.
    #[cfg(unix)]
    pub fn bind(paths: &Paths) -> io::Result<Listener> {
        use std::os::unix::fs::PermissionsExt;
        let path = std::path::Path::new(&paths.endpoint);
        if let Some(parent) = path.parent() {
            crate::paths::ensure_private_dir(parent)?;
        }
        match std::fs::remove_file(path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let inner = tokio::net::UnixListener::bind(path)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        Ok(Listener { inner })
    }

    #[cfg(windows)]
    pub fn bind(paths: &Paths) -> io::Result<Listener> {
        let next = crate::sys::windows::create_pipe_server(&paths.endpoint, true)?;
        Ok(Listener {
            name: paths.endpoint.clone(),
            next,
        })
    }

    #[cfg(unix)]
    pub async fn accept(&mut self) -> io::Result<Conn> {
        let me = rustix::process::getuid().as_raw();
        loop {
            let (stream, _) = self.inner.accept().await?;
            match stream.peer_cred() {
                Ok(cred) if cred.uid() == me => {
                    let (reader, writer) = stream.into_split();
                    return Ok(Conn {
                        reader: Box::new(reader),
                        writer: Box::new(writer),
                        same_user: true,
                    });
                }
                _ => continue,
            }
        }
    }

    #[cfg(windows)]
    pub async fn accept(&mut self) -> io::Result<Conn> {
        self.next.connect().await?;
        let fresh = crate::sys::windows::create_pipe_server(&self.name, false)?;
        let server = std::mem::replace(&mut self.next, fresh);
        let (reader, writer) = tokio::io::split(server);
        Ok(Conn {
            reader: Box::new(reader),
            writer: Box::new(writer),
            same_user: false,
        })
    }

    /// Removes the socket file at shutdown.
    pub fn cleanup(paths: &Paths) {
        #[cfg(unix)]
        {
            let _ = std::fs::remove_file(&paths.endpoint);
        }
        #[cfg(windows)]
        {
            let _ = paths;
        }
    }
}
