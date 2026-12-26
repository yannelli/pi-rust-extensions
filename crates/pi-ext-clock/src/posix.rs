//! POSIX TZ strings such as `EST5EDT,M3.2.0,M11.1.0`, including the RFC 8536 extensions
//! (signed rule times up to 167 hours).

use crate::civil::{Civil, SECS_PER_DAY, days_from_civil, days_in_month, is_leap, weekday};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posix {
    /// Seconds east of UTC (POSIX writes them west, so the sign is flipped on parse).
    std_offset: i32,
    dst: Option<Dst>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Dst {
    offset: i32,
    start: Rule,
    start_time: i32,
    end: Rule,
    end_time: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rule {
    /// `Jn`: day 1..=365, February 29 never counted.
    Julian(u16),
    /// `n`: zero-based day 0..=365, February 29 counted.
    ZeroBased(u16),
    /// `Mm.w.d`: weekday `d` of week `w` (5 = last) of month `m`.
    MonthWeek { month: u8, week: u8, weekday: u8 },
}

const DEFAULT_RULE_TIME: i32 = 7_200;

impl Posix {
    pub fn parse(text: &str) -> Result<Posix, String> {
        let invalid = || format!("invalid POSIX TZ string {text:?}");
        let mut cursor = Cursor { rest: text };
        cursor.name().ok_or_else(invalid)?;
        let std_offset = -cursor.offset(24).ok_or_else(invalid)?;
        if cursor.rest.is_empty() {
            return Ok(Posix {
                std_offset,
                dst: None,
            });
        }
        cursor.name().ok_or_else(invalid)?;
        let dst_offset = match cursor.rest.chars().next() {
            Some(',') | None => std_offset + 3_600,
            Some(_) => -cursor.offset(24).ok_or_else(invalid)?,
        };
        // A DST name without rules gets the US rules, as glibc does.
        let rules = if cursor.rest.is_empty() {
            ",M3.2.0,M11.1.0"
        } else {
            cursor.rest
        };
        let mut cursor = Cursor { rest: rules };
        let (start, start_time) = cursor.rule().ok_or_else(invalid)?;
        let (end, end_time) = cursor.rule().ok_or_else(invalid)?;
        if !cursor.rest.is_empty() {
            return Err(invalid());
        }
        Ok(Posix {
            std_offset,
            dst: Some(Dst {
                offset: dst_offset,
                start,
                start_time,
                end,
                end_time,
            }),
        })
    }

    pub fn offset_at(&self, utc_secs: i64) -> i32 {
        let Some(dst) = &self.dst else {
            return self.std_offset;
        };
        let year = Civil::from_unix_secs(utc_secs + i64::from(self.std_offset)).year;
        let start = dst.start.day(year) * SECS_PER_DAY + i64::from(dst.start_time)
            - i64::from(self.std_offset);
        let end =
            dst.end.day(year) * SECS_PER_DAY + i64::from(dst.end_time) - i64::from(dst.offset);
        let in_dst = if start < end {
            start <= utc_secs && utc_secs < end
        } else {
            !(end <= utc_secs && utc_secs < start)
        };
        if in_dst { dst.offset } else { self.std_offset }
    }
}

impl Rule {
    /// The rule's date in `year`, as days since the epoch.
    fn day(self, year: i32) -> i64 {
        let jan1 = days_from_civil(year, 1, 1);
        match self {
            Rule::Julian(n) => {
                let n = i64::from(n);
                jan1 + n - 1 + i64::from(is_leap(year) && n >= 60)
            }
            Rule::ZeroBased(n) => jan1 + i64::from(n),
            Rule::MonthWeek {
                month,
                week,
                weekday: wanted,
            } => {
                let first = days_from_civil(year, month, 1);
                let first_match = i64::from((wanted + 7 - weekday(first)) % 7);
                let mut offset = first_match + 7 * i64::from(week - 1);
                if offset >= i64::from(days_in_month(year, month)) {
                    offset -= 7;
                }
                first + offset
            }
        }
    }
}

struct Cursor<'a> {
    rest: &'a str,
}

impl Cursor<'_> {
    fn eat(&mut self, c: char) -> bool {
        match self.rest.strip_prefix(c) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    fn take_while(&mut self, keep: impl Fn(char) -> bool) -> &str {
        let end = self.rest.find(|c| !keep(c)).unwrap_or(self.rest.len());
        let (taken, rest) = self.rest.split_at(end);
        self.rest = rest;
        taken
    }

    fn name(&mut self) -> Option<()> {
        if self.eat('<') {
            let name = self.take_while(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-');
            return (name.len() >= 3 && self.eat('>')).then_some(());
        }
        (self.take_while(|c| c.is_ascii_alphabetic()).len() >= 3).then_some(())
    }

    fn number(&mut self, max: u32) -> Option<u32> {
        let digits = self.take_while(|c| c.is_ascii_digit());
        if digits.is_empty() || digits.len() > 3 {
            return None;
        }
        digits.parse().ok().filter(|value| *value <= max)
    }

    /// `[+-]hh[:mm[:ss]]` in seconds, as written (west-positive for zone offsets).
    fn offset(&mut self, max_hours: u32) -> Option<i32> {
        let sign = if self.eat('-') {
            -1
        } else {
            self.eat('+');
            1
        };
        let mut secs = self.number(max_hours)? * 3_600;
        if self.eat(':') {
            secs += self.number(59)? * 60;
            if self.eat(':') {
                secs += self.number(59)?;
            }
        }
        Some(sign * secs as i32)
    }

    fn rule(&mut self) -> Option<(Rule, i32)> {
        if !self.eat(',') {
            return None;
        }
        let rule = if self.eat('J') {
            Rule::Julian(self.number(365).filter(|n| *n >= 1)? as u16)
        } else if self.eat('M') {
            let month = self.number(12).filter(|n| *n >= 1)? as u8;
            let week = (self.eat('.').then_some(())).and_then(|()| self.number(5))?;
            let weekday = (self.eat('.').then_some(())).and_then(|()| self.number(6))?;
            if week == 0 {
                return None;
            }
            Rule::MonthWeek {
                month,
                week: week as u8,
                weekday: weekday as u8,
            }
        } else {
            Rule::ZeroBased(self.number(365)? as u16)
        };
        let time = if self.eat('/') {
            self.offset(167)?
        } else {
            DEFAULT_RULE_TIME
        };
        Some((rule, time))
    }
}
