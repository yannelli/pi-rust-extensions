//! Operating system calls. Unix code goes through rustix and is safe; `windows.rs` holds every
//! FFI call of the crate.

#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub use unix::*;

#[cfg(windows)]
pub mod windows;
#[cfg(windows)]
pub use windows::{fill_random, memory_bytes, parent_pid, process_alive};
