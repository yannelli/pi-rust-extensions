mod civil;
mod cron;
mod datetime;
mod duration;
mod lock;
mod posix;
mod trigger;
mod tzif;
mod zone;

use crate::{Civil, Ms, Zone};

/// Epoch milliseconds of a UTC civil time.
fn utc(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Ms {
    Civil::new(year, month, day, hour, minute, 0).to_unix_secs() * 1_000
}

fn new_york_posix() -> Zone {
    Zone::from_posix("EST5EDT,M3.2.0,M11.1.0").expect("valid POSIX TZ")
}

/// The system's TZif zone, or `None` (with a note) when the file is not installed.
fn system_zone(name: &str) -> Option<Zone> {
    if !std::path::Path::new("/usr/share/zoneinfo")
        .join(name)
        .is_file()
    {
        eprintln!("skipping: /usr/share/zoneinfo/{name} not installed");
        return None;
    }
    Some(Zone::named(name).expect("system TZif parses"))
}

/// New York via the POSIX string, plus the system TZif file when present.
fn new_york_zones() -> Vec<Zone> {
    let mut zones = vec![new_york_posix()];
    zones.extend(system_zone("America/New_York"));
    zones
}
