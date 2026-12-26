//! Advisory file locks and locked read-modify-write of JSON files.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(10);

/// An exclusive advisory lock on a file (created if missing), held until drop.
#[derive(Debug)]
pub struct FileLock {
    file: File,
}

impl FileLock {
    /// Waits up to `timeout` for the lock, polling; fails with `TimedOut` after that.
    pub fn acquire(path: &Path, timeout: Duration) -> io::Result<FileLock> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(lock) = FileLock::try_acquire(path)? {
                return Ok(lock);
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("timed out waiting for lock {}", path.display()),
                ));
            }
            std::thread::sleep(POLL_INTERVAL.min(deadline - now));
        }
    }

    /// The lock, or `None` when another holder has it.
    pub fn try_acquire(path: &Path) -> io::Result<Option<FileLock>> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(FileLock { file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) => Err(err),
        }
    }
}

impl Drop for FileLock {
    fn drop(&mut self) {
        // Closing the file releases the lock too, so a failed unlock loses nothing.
        let _ = self.file.unlock();
    }
}

/// Read-modify-write of the JSON file at `path` under `<path>.lock`: reads `T` (default when
/// missing), runs `f`, and writes atomically when `f` returns true. A file that exists but does
/// not parse is an error and stays as it is, so a damaged file is never replaced unseen.
pub fn update_json<T, R>(
    path: &Path,
    timeout: Duration,
    f: impl FnOnce(&mut T) -> (bool, R),
) -> io::Result<R>
where
    T: serde::de::DeserializeOwned + serde::Serialize + Default,
{
    let _lock = FileLock::acquire(&sibling(path, ".lock", "")?, timeout)?;
    let mut value: T = load_json(path)?;
    let (changed, output) = f(&mut value);
    if changed {
        write_atomic(path, &serde_json::to_vec_pretty(&value)?)?;
    }
    Ok(output)
}

/// The JSON value at `path`; the default when the file is missing, an `InvalidData` error that
/// names the file when it does not parse.
pub fn load_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(T::default()),
        Err(err) => return Err(err),
    };
    serde_json::from_slice(&bytes).map_err(|err| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{} is not valid JSON ({err}); fix or remove it",
                path.display()
            ),
        )
    })
}

/// The JSON value at `path`, or the default when the file is missing or invalid.
pub fn read_json<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = sibling(path, &format!(".{}.tmp", std::process::id()), ".")?;
    let written = File::create(&temp).and_then(|mut file| {
        file.write_all(bytes)?;
        file.sync_all()
    });
    match written.and_then(|()| std::fs::rename(&temp, path)) {
        Ok(()) => Ok(()),
        Err(err) => {
            // The temp file is garbage either way; the write error is what matters.
            let _ = std::fs::remove_file(&temp);
            Err(err)
        }
    }
}

/// `path` with its file name wrapped as `<prefix><name><suffix>`.
fn sibling(path: &Path, suffix: &str, prefix: &str) -> io::Result<PathBuf> {
    let name = path.file_name().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} has no file name", path.display()),
        )
    })?;
    let mut sibling_name = std::ffi::OsString::from(prefix);
    sibling_name.push(name);
    sibling_name.push(suffix);
    Ok(path.with_file_name(sibling_name))
}
