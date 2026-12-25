//! Scheduling primitives without external date crates: civil dates, time zones (UTC, fixed
//! offsets, TZif files, POSIX TZ strings), cron expressions, durations, triggers, and
//! advisory file locks.

mod civil;
mod cron;
mod datetime;
mod duration;
pub mod lock;
mod posix;
mod trigger;
mod tzif;
mod zone;

#[cfg(test)]
mod tests;

pub use civil::Civil;
pub use cron::Cron;
pub use datetime::{format_local, format_rfc3339, parse_at};
pub use duration::{format_duration, parse_duration};
pub use trigger::Trigger;
pub use zone::{Zone, local_cached};

/// Milliseconds since the Unix epoch, UTC.
pub type Ms = i64;

pub fn now_ms() -> Ms {
    let now = std::time::SystemTime::now();
    match now.duration_since(std::time::UNIX_EPOCH) {
        Ok(since) => since.as_millis() as Ms,
        Err(before) => -(before.duration().as_millis() as Ms),
    }
}
