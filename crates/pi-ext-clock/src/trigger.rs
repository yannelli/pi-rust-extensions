//! When a scheduled job fires: once, every interval, or on a cron expression.

use serde::{Deserialize, Serialize};

use crate::Ms;
use crate::cron::Cron;
use crate::datetime::{format_local, parse_at};
use crate::duration::{format_duration, parse_duration};
use crate::zone::Zone;

pub const MIN_EVERY_SECS: u64 = 60;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Trigger {
    /// One-shot at an absolute time.
    At {
        at: Ms,
    },
    /// Repeats at `anchor + k * every_secs` for k >= 1.
    Every {
        every_secs: u64,
        anchor: Ms,
    },
    Cron {
        expr: String,
    },
}

impl Trigger {
    /// Builds a trigger from exactly one of `at` (absolute time), `in_` (delay), `every`
    /// (interval of at least 60s), or `cron`. Blank strings count as absent.
    pub fn from_input(
        at: Option<&str>,
        in_: Option<&str>,
        every: Option<&str>,
        cron: Option<&str>,
        now: Ms,
        zone: &Zone,
    ) -> Result<Trigger, String> {
        fn given(value: Option<&str>) -> Option<&str> {
            value.map(str::trim).filter(|text| !text.is_empty())
        }
        let (at, in_, every, cron) = (given(at), given(in_), given(every), given(cron));
        let count = [at, in_, every, cron]
            .iter()
            .filter(|v| v.is_some())
            .count();
        if count != 1 {
            return Err("give exactly one of at, in, every, or cron".into());
        }
        if let Some(text) = at {
            let at = parse_at(text, now, zone)?;
            if at <= now {
                return Err(format!("at {} is in the past", format_local(at, zone)));
            }
            return Ok(Trigger::At { at });
        }
        if let Some(text) = in_ {
            let secs = parse_duration(text)?;
            let delay = i64::try_from(secs)
                .ok()
                .and_then(|secs| secs.checked_mul(1_000))
                .and_then(|ms| now.checked_add(ms))
                .ok_or_else(|| format!("in {text:?} is too far away"))?;
            return Ok(Trigger::At { at: delay });
        }
        if let Some(text) = every {
            let every_secs = parse_duration(text)?;
            if every_secs < MIN_EVERY_SECS {
                return Err(format!(
                    "every must be at least {}",
                    format_duration(MIN_EVERY_SECS)
                ));
            }
            return Ok(Trigger::Every {
                every_secs,
                anchor: now,
            });
        }
        let cron = Cron::parse(cron.unwrap_or_default())?;
        if cron.next_after(now, zone).is_none() {
            return Err(format!("cron {:?} never fires", cron.source()));
        }
        Ok(Trigger::Cron {
            expr: cron.source().to_string(),
        })
    }

    /// The first fire time strictly after `now`; `None` once a one-shot has passed or when
    /// the cron expression is invalid or has no match within five years.
    pub fn next_after(&self, now: Ms, zone: &Zone) -> Option<Ms> {
        match self {
            Trigger::At { at } => (*at > now).then_some(*at),
            Trigger::Every { every_secs, anchor } => {
                let every = i64::try_from(*every_secs).ok()?.checked_mul(1_000)?.max(1);
                let periods = if now < *anchor {
                    1
                } else {
                    (now - anchor) / every + 1
                };
                anchor.checked_add(periods.checked_mul(every)?)
            }
            Trigger::Cron { expr } => Cron::parse(expr).ok()?.next_after(now, zone),
        }
    }

    pub fn is_repeating(&self) -> bool {
        !matches!(self, Trigger::At { .. })
    }

    /// `once at 2026-05-01 09:00`, `every 15m`, or `cron 0 9 * * 1-5`.
    pub fn describe(&self, zone: &Zone) -> String {
        match self {
            Trigger::At { at } => format!("once at {}", format_local(*at, zone)),
            Trigger::Every { every_secs, .. } => format!("every {}", format_duration(*every_secs)),
            Trigger::Cron { expr } => format!("cron {expr}"),
        }
    }
}
