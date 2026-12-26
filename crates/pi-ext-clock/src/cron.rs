//! Five-field cron expressions (`minute hour day-of-month month day-of-week`).

use crate::Ms;
use crate::civil::{Civil, days_from_civil, days_in_month, weekday};
use crate::zone::Zone;

/// Years searched for the next match before giving up (for example on `0 0 30 2 *`).
const SEARCH_YEARS: i32 = 5;

const MONTH_NAMES: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];
const WEEKDAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cron {
    source: String,
    minutes: u64,
    hours: u64,
    days: u64,
    months: u64,
    weekdays: u64,
    any_day: bool,
    any_weekday: bool,
}

impl Cron {
    pub fn parse(expr: &str) -> Result<Cron, String> {
        let source = expr.trim();
        let expanded = match source.to_ascii_lowercase().as_str() {
            "@yearly" | "@annually" => "0 0 1 1 *",
            "@monthly" => "0 0 1 * *",
            "@weekly" => "0 0 * * 0",
            "@daily" | "@midnight" => "0 0 * * *",
            "@hourly" => "0 * * * *",
            macro_name if macro_name.starts_with('@') => {
                return Err(format!("unknown cron macro {source:?}"));
            }
            _ => source,
        };
        let fields: Vec<&str> = expanded.split_whitespace().collect();
        let [minute, hour, day, month, weekday] = fields[..] else {
            return Err(format!(
                "cron {source:?} needs 5 fields: minute hour day-of-month month day-of-week"
            ));
        };
        let mut weekdays = field(weekday, 0, 7, &WEEKDAY_NAMES, 0)?;
        if weekdays & (1 << 7) != 0 {
            weekdays = (weekdays | 1) & !(1 << 7);
        }
        Ok(Cron {
            source: source.to_string(),
            minutes: field(minute, 0, 59, &[], 0)?,
            hours: field(hour, 0, 23, &[], 0)?,
            days: field(day, 1, 31, &[], 0)?,
            months: field(month, 1, 12, &MONTH_NAMES, 1)?,
            weekdays,
            any_day: day.starts_with('*'),
            any_weekday: weekday.starts_with('*'),
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    /// The next matching minute strictly after `after`, evaluated in `zone`. Minutes that do
    /// not exist in `zone` (DST gaps) are skipped; an ambiguous minute fires at its earlier
    /// instant only.
    pub fn next_after(&self, after: Ms, zone: &Zone) -> Option<Ms> {
        let start = zone.to_civil(after);
        let last_year = start.year.saturating_add(SEARCH_YEARS);
        let mut from = minute_after(start);
        loop {
            let civil = self.next_match(from, last_year)?;
            let at = zone.from_civil(civil);
            if at > after && zone.to_civil(at) == civil {
                return Some(at);
            }
            from = minute_after(civil);
        }
    }

    /// When day-of-month and day-of-week are both restricted, either one matching is enough.
    fn day_matches(&self, year: i32, month: u8, day: u8) -> bool {
        let by_day = self.days & (1 << day) != 0;
        let by_weekday = self.weekdays & (1 << weekday(days_from_civil(year, month, day))) != 0;
        if self.any_day || self.any_weekday {
            by_day && by_weekday
        } else {
            by_day || by_weekday
        }
    }

    /// The first matching civil minute at or after `from`, skipping whole months, days, and
    /// hours that cannot match.
    fn next_match(&self, from: Civil, last_year: i32) -> Option<Civil> {
        let Civil {
            mut year,
            mut month,
            mut day,
            mut hour,
            mut minute,
            ..
        } = from;
        loop {
            if year > last_year {
                return None;
            }
            if self.months & (1 << month) == 0 {
                (year, month) = if month == 12 {
                    (year + 1, 1)
                } else {
                    (year, month + 1)
                };
                (day, hour, minute) = (1, 0, 0);
                continue;
            }
            if day > days_in_month(year, month) || !self.day_matches(year, month, day) {
                if day >= days_in_month(year, month) {
                    (year, month) = if month == 12 {
                        (year + 1, 1)
                    } else {
                        (year, month + 1)
                    };
                    day = 1;
                } else {
                    day += 1;
                }
                (hour, minute) = (0, 0);
                continue;
            }
            let Some(next_hour) = next_bit(self.hours, hour) else {
                (day, hour, minute) = (day + 1, 0, 0);
                continue;
            };
            if next_hour != hour {
                (hour, minute) = (next_hour, 0);
            }
            match next_bit(self.minutes, minute) {
                Some(minute) => return Some(Civil::new(year, month, day, hour, minute, 0)),
                None if hour < 23 => (hour, minute) = (hour + 1, 0),
                None => (day, hour, minute) = (day + 1, 0, 0),
            }
        }
    }
}

/// The start of the minute after the one containing `civil`.
fn minute_after(civil: Civil) -> Civil {
    let secs = civil.to_unix_secs();
    Civil::from_unix_secs(secs - secs.rem_euclid(60) + 60)
}

/// The lowest set bit at or above `from`.
fn next_bit(mask: u64, from: u8) -> Option<u8> {
    let rest = mask.checked_shr(u32::from(from))?;
    (rest != 0).then(|| from + rest.trailing_zeros() as u8)
}

/// A bit mask of the values of one field; `names[i]` stands for `names_base + i`.
fn field(text: &str, min: u32, max: u32, names: &[&str], names_base: u32) -> Result<u64, String> {
    let invalid = || format!("invalid cron field {text:?} (allowed {min}-{max})");
    let value = |part: &str| -> Result<u32, String> {
        let lower = part.to_ascii_lowercase();
        match names.iter().position(|name| *name == lower) {
            Some(index) => Ok(names_base + index as u32),
            None => part.parse().map_err(|_| invalid()),
        }
    };
    let mut mask = 0u64;
    for part in text.split(',') {
        let (range, step) = match part.split_once('/') {
            Some((range, step)) => (range, step.parse::<u32>().map_err(|_| invalid())?),
            None => (part, 1),
        };
        let (start, end) = match range {
            "*" => (min, max),
            _ => match range.split_once('-') {
                Some((a, b)) => (value(a)?, value(b)?),
                None => {
                    let start = value(range)?;
                    (start, if part.contains('/') { max } else { start })
                }
            },
        };
        if step == 0 || start < min || end > max || start > end {
            return Err(invalid());
        }
        for value in (start..=end).step_by(step as usize) {
            mask |= 1 << value;
        }
    }
    Ok(mask)
}
