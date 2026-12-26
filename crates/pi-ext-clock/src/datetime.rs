//! Parsing and formatting of absolute times.

use crate::Ms;
use crate::civil::{Civil, SECS_PER_DAY};
use crate::zone::{Zone, format_offset};

/// `2026-05-01 09:00[:00]` or with `T` (in `zone`), `14:30[:00]` (today in `zone`, else
/// tomorrow), RFC 3339 with `Z` or an offset, or a bare epoch-milliseconds integer.
pub fn parse_at(text: &str, now: Ms, zone: &Zone) -> Result<Ms, String> {
    let text = text.trim();
    let invalid = || {
        format!(
            "invalid time {text:?}; use YYYY-MM-DD HH:MM, HH:MM, RFC 3339, or epoch milliseconds"
        )
    };
    if !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()) {
        return text.parse::<Ms>().map_err(|_| invalid());
    }
    let mut scan = Scanner {
        bytes: text.as_bytes(),
        at: 0,
    };
    if let Some((year, month, day)) = scan.date() {
        if !scan.eat_any(b"Tt ") {
            return Err(invalid());
        }
        let (hour, minute, second, millis) = scan.time().ok_or_else(invalid)?;
        let offset = scan.offset();
        if !scan.done() {
            return Err(invalid());
        }
        let civil = Civil::new(year, month, day, hour, minute, second);
        if !civil.is_valid() {
            return Err(invalid());
        }
        return Ok(match offset {
            Some(offset) => (civil.to_unix_secs() - i64::from(offset)) * 1_000 + millis,
            None => zone.from_civil(civil) + millis,
        });
    }
    let (hour, minute, second, millis) = scan.time().ok_or_else(invalid)?;
    if !scan.done() || millis != 0 {
        return Err(invalid());
    }
    let today = zone.to_civil(now);
    let at_day = |day_secs: i64| {
        let date = Civil::from_unix_secs(day_secs);
        zone.from_civil(Civil::new(
            date.year, date.month, date.day, hour, minute, second,
        ))
    };
    let midnight = Civil::new(today.year, today.month, today.day, 0, 0, 0).to_unix_secs();
    let at = at_day(midnight);
    Ok(if at > now {
        at
    } else {
        at_day(midnight + SECS_PER_DAY)
    })
}

/// `2026-05-01 09:00` in `zone`.
pub fn format_local(ms: Ms, zone: &Zone) -> String {
    let c = zone.to_civil(ms);
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}",
        c.year, c.month, c.day, c.hour, c.minute
    )
}

/// `2026-05-01T09:00:00+02:00`, or `...Z` at offset zero. Offsets with seconds, which RFC
/// 3339 cannot express, are written in UTC.
pub fn format_rfc3339(ms: Ms, zone: &Zone) -> String {
    let offset = zone.offset_at(ms);
    let (c, suffix) = if offset == 0 || offset % 60 != 0 {
        (Zone::utc().to_civil(ms), "Z".to_string())
    } else {
        (zone.to_civil(ms), format_offset(offset))
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}{suffix}",
        c.year, c.month, c.day, c.hour, c.minute, c.second
    )
}

struct Scanner<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Scanner<'_> {
    fn done(&self) -> bool {
        self.at == self.bytes.len()
    }

    fn eat_any(&mut self, options: &[u8]) -> bool {
        let hit = self.bytes.get(self.at).is_some_and(|b| options.contains(b));
        self.at += usize::from(hit);
        hit
    }

    /// Between `min` and `max` digits.
    fn number(&mut self, min: usize, max: usize) -> Option<u32> {
        let start = self.at;
        while self.at - start < max && self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
            self.at += 1;
        }
        if self.at - start < min {
            self.at = start;
            return None;
        }
        std::str::from_utf8(&self.bytes[start..self.at])
            .ok()?
            .parse()
            .ok()
    }

    fn date(&mut self) -> Option<(i32, u8, u8)> {
        let start = self.at;
        let date = (|| {
            let year = self.number(4, 4)?;
            self.eat_any(b"-").then_some(())?;
            let month = self.number(2, 2)?;
            self.eat_any(b"-").then_some(())?;
            Some((year as i32, month as u8, self.number(2, 2)? as u8))
        })();
        if date.is_none() {
            self.at = start;
        }
        date
    }

    /// `H[H]:MM[:SS[.fff]]` as hour, minute, second, and milliseconds.
    fn time(&mut self) -> Option<(u8, u8, u8, i64)> {
        let hour = self.number(1, 2)?;
        self.eat_any(b":").then_some(())?;
        let minute = self.number(2, 2)?;
        let (mut second, mut millis) = (0, 0);
        if self.eat_any(b":") {
            second = self.number(2, 2)?;
            if self.eat_any(b".,") {
                let start = self.at;
                self.number(1, 9)?;
                let digits = &self.bytes[start..self.at];
                millis = digits
                    .iter()
                    .chain(b"000")
                    .take(3)
                    .fold(0, |sum, digit| sum * 10 + i64::from(digit - b'0'));
            }
        }
        (hour < 24 && minute < 60 && second < 60).then_some((
            hour as u8,
            minute as u8,
            second as u8,
            millis,
        ))
    }

    /// `Z` or `±HH[:]MM`, in seconds east of UTC. Consumes nothing when there is none, so a
    /// malformed offset is left over and rejected.
    fn offset(&mut self) -> Option<i32> {
        let start = self.at;
        let offset = self.offset_inner();
        if offset.is_none() {
            self.at = start;
        }
        offset
    }

    fn offset_inner(&mut self) -> Option<i32> {
        if self.eat_any(b"Zz") {
            return Some(0);
        }
        let sign = match self.bytes.get(self.at)? {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
        };
        self.at += 1;
        let hours = self.number(2, 2)?;
        self.eat_any(b":");
        let minutes = self.number(2, 2)?;
        (hours < 24 && minutes < 60).then_some(sign * (hours as i32 * 3_600 + minutes as i32 * 60))
    }
}
