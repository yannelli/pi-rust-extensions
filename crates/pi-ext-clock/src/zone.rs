//! Time zones: UTC, fixed offsets, TZif files, and POSIX TZ strings.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::Ms;
use crate::civil::{Civil, SECS_PER_DAY};
use crate::posix::Posix;
use crate::tzif::Tzif;

const ZONEINFO_DIRS: [&str; 3] = [
    "/usr/share/zoneinfo",
    "/usr/lib/zoneinfo",
    "/usr/share/lib/zoneinfo",
];

/// A time zone: UTC, a fixed offset, or TZif rules.
#[derive(Debug, Clone)]
pub struct Zone {
    name: String,
    rules: Rules,
}

#[derive(Debug, Clone)]
enum Rules {
    Fixed(i32),
    Tzif(Arc<Tzif>),
    Posix(Arc<Posix>),
}

impl Zone {
    pub fn utc() -> Zone {
        Zone {
            name: "UTC".into(),
            rules: Rules::Fixed(0),
        }
    }

    pub fn fixed(offset_seconds: i32) -> Zone {
        Zone {
            name: format_offset(offset_seconds),
            rules: Rules::Fixed(offset_seconds),
        }
    }

    pub(crate) fn from_tzif(name: &str, bytes: &[u8]) -> Result<Zone, String> {
        let tzif = Tzif::parse(bytes).map_err(|err| format!("time zone {name:?}: {err}"))?;
        Ok(Zone {
            name: name.into(),
            rules: Rules::Tzif(Arc::new(tzif)),
        })
    }

    pub(crate) fn from_posix(spec: &str) -> Result<Zone, String> {
        Ok(Zone {
            name: spec.into(),
            rules: Rules::Posix(Arc::new(Posix::parse(spec)?)),
        })
    }

    /// The local zone: `$TZ` (an IANA name looked up under the zoneinfo directories or
    /// `$TZDIR`, a `:path`, or a POSIX TZ string), else `/etc/localtime`, else UTC.
    pub fn local() -> Zone {
        if let Ok(tz) = std::env::var("TZ")
            && let Some(zone) = from_tz_var(&tz)
        {
            return zone;
        }
        #[cfg(not(windows))]
        if let Ok(zone) = from_etc_localtime() {
            return zone;
        }
        Zone::utc()
    }

    /// IANA name ("Europe/Berlin"), "UTC"/"Z", or a fixed offset ("+02:00", "-0530", "UTC+2").
    pub fn named(name: &str) -> Result<Zone, String> {
        let name = name.trim();
        if name.eq_ignore_ascii_case("UTC") || name.eq_ignore_ascii_case("Z") {
            return Ok(Zone::utc());
        }
        if let Some(offset) = parse_fixed(name) {
            return offset.map(Zone::fixed);
        }
        lookup(name)
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Seconds east of UTC at the instant `utc`.
    pub fn offset_at(&self, utc: Ms) -> i32 {
        let secs = utc.div_euclid(1_000);
        match &self.rules {
            Rules::Fixed(offset) => *offset,
            Rules::Tzif(tzif) => tzif.offset_at(secs),
            Rules::Posix(posix) => posix.offset_at(secs),
        }
    }

    pub fn to_civil(&self, utc: Ms) -> Civil {
        Civil::from_unix_secs(utc.div_euclid(1_000) + i64::from(self.offset_at(utc)))
    }

    /// Civil → UTC. In a gap (spring forward) the time moves forward by the gap's length; in
    /// an overlap (fall back) the earlier instant wins.
    pub fn from_civil(&self, civil: Civil) -> Ms {
        let local = civil.to_unix_secs();
        let before = self.offset_at((local - SECS_PER_DAY) * 1_000);
        let after = self.offset_at((local + SECS_PER_DAY) * 1_000);
        let valid = |offset: i32| {
            let utc = local - i64::from(offset);
            (self.offset_at(utc * 1_000) == offset).then_some(utc)
        };
        let utc = match (valid(before), valid(after)) {
            (Some(a), Some(b)) => a.min(b),
            (Some(utc), None) | (None, Some(utc)) => utc,
            (None, None) => local - i64::from(before),
        };
        utc * 1_000
    }
}

/// The local zone, computed once per process.
pub fn local_cached() -> &'static Zone {
    static LOCAL: OnceLock<Zone> = OnceLock::new();
    LOCAL.get_or_init(Zone::local)
}

/// `+02:00`, `-05:30`, or `+00:19:32` when the offset has seconds.
pub(crate) fn format_offset(offset: i32) -> String {
    let sign = if offset < 0 { '-' } else { '+' };
    let abs = offset.unsigned_abs();
    let (hours, minutes, seconds) = (abs / 3_600, abs / 60 % 60, abs % 60);
    if seconds == 0 {
        format!("{sign}{hours:02}:{minutes:02}")
    } else {
        format!("{sign}{hours:02}:{minutes:02}:{seconds:02}")
    }
}

/// `None` when `text` is not offset-shaped; `Some(Err)` when it is but is out of range.
fn parse_fixed(text: &str) -> Option<Result<i32, String>> {
    let upper = text.to_ascii_uppercase();
    let rest = upper
        .strip_prefix("UTC")
        .or_else(|| upper.strip_prefix("GMT"))
        .unwrap_or(&upper);
    let (sign, digits) = match rest.as_bytes().first()? {
        b'+' => (1, &rest[1..]),
        b'-' => (-1, &rest[1..]),
        _ => return None,
    };
    let invalid = || format!("invalid UTC offset {text:?}");
    let (hours, minutes) = match digits.split_once(':') {
        Some((hours, minutes)) => (hours, minutes),
        None if digits.len() > 2 => digits.split_at(digits.len() - 2),
        None => (digits, "0"),
    };
    let all_digits =
        |s: &str| !s.is_empty() && s.len() <= 2 && s.bytes().all(|b| b.is_ascii_digit());
    if !all_digits(hours) || !all_digits(minutes) {
        return Some(Err(invalid()));
    }
    let (hours, minutes): (i32, i32) = (hours.parse().ok()?, minutes.parse().ok()?);
    if hours > 23 || minutes > 59 {
        return Some(Err(invalid()));
    }
    Some(Ok(sign * (hours * 3_600 + minutes * 60)))
}

fn from_tz_var(tz: &str) -> Option<Zone> {
    if tz.is_empty() {
        return Some(Zone::utc());
    }
    if let Some(path) = tz.strip_prefix(':') {
        return if path.starts_with('/') {
            read_tzif_file(Path::new(path)).ok()
        } else {
            lookup(path).ok()
        };
    }
    if tz.starts_with('/') {
        return read_tzif_file(Path::new(tz)).ok();
    }
    lookup(tz).ok().or_else(|| Zone::from_posix(tz).ok())
}

#[cfg(not(windows))]
fn from_etc_localtime() -> Result<Zone, String> {
    read_tzif_file(Path::new("/etc/localtime"))
}

/// A TZif file named by its IANA name when it resolves into a zoneinfo tree.
fn read_tzif_file(path: &Path) -> Result<Zone, String> {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let resolved = resolved.to_string_lossy();
    let name = match resolved.split_once("zoneinfo/") {
        Some((_, name)) => name.to_string(),
        None => path.display().to_string(),
    };
    read_tzif(&name, path)
}

fn zoneinfo_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("TZDIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .into_iter()
        .collect();
    dirs.extend(ZONEINFO_DIRS.iter().map(PathBuf::from));
    dirs
}

fn lookup(name: &str) -> Result<Zone, String> {
    let unsafe_name = name.is_empty()
        || name.starts_with('/')
        || name.contains('\0')
        || name.split(['/', '\\']).any(|part| part == "..");
    if unsafe_name {
        return Err(format!("invalid time zone name {name:?}"));
    }
    for dir in zoneinfo_dirs() {
        let path = dir.join(name);
        if path.is_file() {
            return read_tzif(name, &path);
        }
    }
    Err(format!("unknown time zone {name:?}"))
}

fn read_tzif(name: &str, path: &Path) -> Result<Zone, String> {
    let bytes = std::fs::read(path).map_err(|err| format!("{}: {err}", path.display()))?;
    Zone::from_tzif(name, &bytes)
}
