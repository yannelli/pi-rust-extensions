use super::utc;
use crate::{Civil, Zone, local_cached};

#[test]
fn utc_zone() {
    let zone = Zone::utc();
    assert_eq!(zone.name(), "UTC");
    assert_eq!(zone.offset_at(0), 0);
    assert_eq!(zone.to_civil(-1), Civil::new(1969, 12, 31, 23, 59, 59));
    assert_eq!(
        zone.from_civil(Civil::new(2026, 5, 1, 9, 0, 0)),
        utc(2026, 5, 1, 9, 0)
    );
}

#[test]
fn fixed_zones() {
    let berlin_summer = Zone::fixed(7_200);
    assert_eq!(berlin_summer.name(), "+02:00");
    assert_eq!(berlin_summer.offset_at(123), 7_200);
    assert_eq!(
        berlin_summer.to_civil(utc(2026, 5, 1, 7, 0)),
        Civil::new(2026, 5, 1, 9, 0, 0)
    );
    assert_eq!(
        berlin_summer.from_civil(Civil::new(2026, 5, 1, 9, 0, 0)),
        utc(2026, 5, 1, 7, 0)
    );
    let india = Zone::fixed(-19_800);
    assert_eq!(india.name(), "-05:30");
    assert_eq!(
        india.to_civil(utc(2026, 1, 1, 3, 0)),
        Civil::new(2025, 12, 31, 21, 30, 0)
    );
    assert_eq!(Zone::fixed(1_172).name(), "+00:19:32");
}

#[test]
fn named_zones() {
    for (name, offset) in [
        ("UTC", 0),
        ("z", 0),
        ("+02:00", 7_200),
        ("-0530", -19_800),
        ("UTC+2", 7_200),
        ("utc-05:30", -19_800),
        ("GMT+1", 3_600),
        ("+5", 18_000),
    ] {
        assert_eq!(
            Zone::named(name).map(|z| z.offset_at(0)),
            Ok(offset),
            "{name}"
        );
    }
    assert_eq!(Zone::named("UTC").unwrap().name(), "UTC");
    assert_eq!(Zone::named("UTC+2").unwrap().name(), "+02:00");
    for bad in [
        "+25:00",
        "+02:75",
        "+",
        "-0x",
        "Nowhere/City",
        "../etc/passwd",
        "/etc/passwd",
        "",
    ] {
        assert!(Zone::named(bad).is_err(), "{bad}");
    }
}

#[test]
fn named_iana_zone() {
    let Some(zone) = super::system_zone("Europe/Berlin") else {
        return;
    };
    assert_eq!(zone.name(), "Europe/Berlin");
    assert_eq!(zone.offset_at(utc(2026, 1, 15, 12, 0)), 3_600);
    assert_eq!(zone.offset_at(utc(2026, 7, 15, 12, 0)), 7_200);
}

#[test]
fn local_zone_is_cached() {
    let first: *const Zone = local_cached();
    let second: *const Zone = local_cached();
    assert_eq!(first, second);
    assert!(!Zone::local().name().is_empty());
}
