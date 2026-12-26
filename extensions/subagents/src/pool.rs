//! Concurrency limits. Foreground runs share a FIFO pool in this process. Background runs share
//! slots per session: `<agentDir>/ext/subagents/slots/<session>/<n>.lock`, held with a file lock
//! by the process that runs the child, so detached runners and pi count against one limit and a
//! crashed holder frees its slot.

use std::collections::VecDeque;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pi_ext_sdk::CancellationToken;
use tokio::sync::Notify;

const POLL: Duration = Duration::from_millis(250);

#[derive(Default)]
struct State {
    running: usize,
    queue: VecDeque<u64>,
    next: u64,
}

/// A FIFO counting pool whose limit is read at each try, so a config change applies at once.
#[derive(Clone, Default)]
pub struct Pool {
    state: Arc<Mutex<State>>,
    freed: Arc<Notify>,
}

pub struct Permit {
    pool: Pool,
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut state = self.pool.lock();
        state.running = state.running.saturating_sub(1);
        drop(state);
        self.pool.freed.notify_waiters();
    }
}

impl Pool {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn running(&self) -> usize {
        self.lock().running
    }

    /// Waits for a place among `limit()`; `None` when `cancel` fires first.
    pub async fn acquire(
        &self,
        limit: impl Fn() -> usize,
        cancel: &CancellationToken,
    ) -> Option<Permit> {
        let ticket = {
            let mut state = self.lock();
            state.next += 1;
            let ticket = state.next;
            state.queue.push_back(ticket);
            ticket
        };
        loop {
            let freed = self.freed.notified();
            {
                let mut state = self.lock();
                if state.queue.front() == Some(&ticket) && state.running < limit().max(1) {
                    state.queue.pop_front();
                    state.running += 1;
                    drop(state);
                    self.freed.notify_waiters();
                    return Some(Permit { pool: self.clone() });
                }
            }
            tokio::select! {
                () = freed => {}
                () = tokio::time::sleep(POLL) => {}
                () = cancel.cancelled() => {
                    self.lock().queue.retain(|t| *t != ticket);
                    self.freed.notify_waiters();
                    return None;
                }
            }
        }
    }
}

/// A held background slot; dropping it frees the slot.
#[derive(Debug)]
pub struct Slot {
    _file: File,
    pub index: usize,
}

pub fn slots_dir(agent_dir: &Path, session: Option<&str>) -> PathBuf {
    let owner = session
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("pid-{}", std::process::id()));
    agent_dir.join("ext/subagents/slots").join(owner)
}

/// Takes a free slot among the first `limit` of `dir`, or `None` when all are held.
pub fn try_slot(dir: &Path, limit: usize) -> std::io::Result<Option<Slot>> {
    std::fs::create_dir_all(dir)?;
    for index in 0..limit.max(1) {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(format!("{index}.lock")))?;
        match file.try_lock() {
            Ok(()) => return Ok(Some(Slot { _file: file, index })),
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(err)) => return Err(err),
        }
    }
    Ok(None)
}

/// Waits for a background slot; `None` when `cancel` fires first. Where files cannot be locked,
/// the run goes on without a slot.
pub async fn acquire_slot(
    dir: &Path,
    limit: impl Fn() -> usize,
    cancel: &CancellationToken,
) -> Option<Option<Slot>> {
    loop {
        match try_slot(dir, limit()) {
            Ok(Some(slot)) => return Some(Some(slot)),
            Ok(None) => {}
            Err(err) => {
                pi_ext_sdk::warn!("subagents: background slots unavailable ({err}); not limiting");
                return Some(None);
            }
        }
        tokio::select! {
            () = tokio::time::sleep(POLL) => {}
            () = cancel.cancelled() => return None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pool_is_fifo_and_follows_the_limit() {
        let pool = Pool::default();
        let cancel = CancellationToken::new();
        let first = pool.acquire(|| 1, &cancel).await.unwrap();
        let order = Arc::new(Mutex::new(Vec::new()));
        let mut waiters = Vec::new();
        for n in 0..3 {
            let (pool, order, cancel) = (pool.clone(), order.clone(), cancel.clone());
            waiters.push(tokio::spawn(async move {
                let permit = pool.acquire(|| 1, &cancel).await.unwrap();
                order.lock().unwrap().push(n);
                tokio::time::sleep(Duration::from_millis(5)).await;
                drop(permit);
            }));
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(pool.running(), 1);
        drop(first);
        for waiter in waiters {
            waiter.await.unwrap();
        }
        assert_eq!(*order.lock().unwrap(), [0, 1, 2]);
        let stop = CancellationToken::new();
        let held = pool.acquire(|| 1, &stop).await.unwrap();
        stop.cancel();
        assert!(pool.acquire(|| 1, &stop).await.is_none());
        drop(held);
        assert_eq!(pool.running(), 0);
    }

    #[tokio::test]
    async fn slots_are_shared_through_file_locks() {
        let dir = std::env::temp_dir().join(format!("subagents-slots-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let a = try_slot(&dir, 2).unwrap().unwrap();
        let b = try_slot(&dir, 2).unwrap().unwrap();
        assert_ne!(a.index, b.index);
        assert!(try_slot(&dir, 2).unwrap().is_none());
        drop(a);
        let cancel = CancellationToken::new();
        let again = acquire_slot(&dir, || 2, &cancel).await.unwrap().unwrap();
        assert_eq!(again.index, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
