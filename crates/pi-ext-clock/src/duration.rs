//! Human durations: `30s`, `15m`, `1h30m`, `2d`, `1w`; a bare number means minutes.

/// Seconds in `text`. Rejects zero, negative, and unparseable durations.
pub fn parse_duration(text: &str) -> Result<u64, String> {
    let text = text.trim().to_ascii_lowercase();
    let invalid = || format!("invalid duration {text:?}; use forms like 30s, 15m, 1h30m, 2d, 1w");
    let total = match text.parse::<f64>() {
        Ok(minutes) => minutes * 60.0,
        Err(_) => sum_units(&text).ok_or_else(invalid)?,
    };
    if total.is_finite() && total >= 1.0 && total <= u64::MAX as f64 {
        Ok(total.round() as u64)
    } else {
        Err(invalid())
    }
}

fn sum_units(text: &str) -> Option<f64> {
    let mut total = 0.0;
    let mut rest = text.trim_start();
    if rest.is_empty() {
        return None;
    }
    while !rest.is_empty() {
        let number_end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let number: f64 = rest[..number_end].parse().ok()?;
        rest = rest[number_end..].trim_start();
        let unit_end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        let scale = match &rest[..unit_end] {
            "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
            "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
            "h" | "hr" | "hrs" | "hour" | "hours" => 3_600.0,
            "d" | "day" | "days" => 86_400.0,
            "w" | "wk" | "wks" | "week" | "weeks" => 604_800.0,
            _ => return None,
        };
        total += number * scale;
        rest = rest[unit_end..].trim_start();
    }
    Some(total)
}

/// `1h30m`, `45s`, `2d3h`; `0s` for zero.
pub fn format_duration(secs: u64) -> String {
    if secs == 0 {
        return "0s".into();
    }
    let mut rest = secs;
    let mut text = String::new();
    for (size, unit) in [(86_400, "d"), (3_600, "h"), (60, "m"), (1, "s")] {
        if rest >= size {
            text.push_str(&format!("{}{unit}", rest / size));
            rest %= size;
        }
    }
    text
}
