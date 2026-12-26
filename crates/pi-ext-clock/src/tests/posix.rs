use super::{new_york_posix, new_york_zones, utc};
use crate::posix::Posix;
use crate::{Civil, Zone};

const EST: i32 = -5 * 3_600;
const EDT: i32 = -4 * 3_600;

fn offset(spec: &str, at: crate::Ms) -> i32 {
    Posix::parse(spec).expect(spec).offset_at(at / 1_000)
}

#[test]
fn us_rules_2026() {
    for zone in new_york_zones() {
        let name = zone.name().to_string();
        let check = |at, expected| assert_eq!(zone.offset_at(at), expected, "{name} at {at}");
        check(utc(2026, 1, 15, 12, 0), EST);
        check(utc(2026, 3, 8, 7, 0) - 1_000, EST);
        check(utc(2026, 3, 8, 7, 0), EDT);
        check(utc(2026, 7, 4, 12, 0), EDT);
        check(utc(2026, 11, 1, 6, 0) - 1_000, EDT);
        check(utc(2026, 11, 1, 6, 0), EST);
        assert_eq!(
            zone.to_civil(utc(2026, 3, 8, 7, 0)),
            Civil::new(2026, 3, 8, 3, 0, 0)
        );
    }
}

#[test]
fn from_civil_gap_and_overlap() {
    for zone in new_york_zones() {
        // 02:30 does not exist on 2026-03-08; it moves forward by the one-hour gap.
        let gap = zone.from_civil(Civil::new(2026, 3, 8, 2, 30, 0));
        assert_eq!(gap, utc(2026, 3, 8, 7, 30), "{}", zone.name());
        assert_eq!(zone.to_civil(gap), Civil::new(2026, 3, 8, 3, 30, 0));
        // 01:30 happens twice on 2026-11-01; the earlier (EDT) instant wins.
        let overlap = zone.from_civil(Civil::new(2026, 11, 1, 1, 30, 0));
        assert_eq!(overlap, utc(2026, 11, 1, 5, 30), "{}", zone.name());
        let plain = zone.from_civil(Civil::new(2026, 7, 1, 12, 0, 0));
        assert_eq!(plain, utc(2026, 7, 1, 16, 0));
        let before_gap = zone.from_civil(Civil::new(2026, 3, 8, 1, 59, 0));
        assert_eq!(before_gap, utc(2026, 3, 8, 6, 59));
    }
}

#[test]
fn eu_and_southern_rules() {
    let berlin = "CET-1CEST,M3.5.0,M10.5.0/3";
    assert_eq!(offset(berlin, utc(2026, 3, 29, 1, 0) - 1_000), 3_600);
    assert_eq!(offset(berlin, utc(2026, 3, 29, 1, 0)), 7_200);
    assert_eq!(offset(berlin, utc(2026, 10, 25, 1, 0) - 1_000), 7_200);
    assert_eq!(offset(berlin, utc(2026, 10, 25, 1, 0)), 3_600);

    let sydney = "AEST-10AEDT,M10.1.0,M4.1.0/3";
    assert_eq!(offset(sydney, utc(2026, 1, 15, 0, 0)), 11 * 3_600);
    assert_eq!(offset(sydney, utc(2026, 4, 4, 16, 0) - 1_000), 11 * 3_600);
    assert_eq!(offset(sydney, utc(2026, 4, 4, 16, 0)), 10 * 3_600);
    assert_eq!(offset(sydney, utc(2026, 10, 3, 16, 0) - 1_000), 10 * 3_600);
    assert_eq!(offset(sydney, utc(2026, 10, 3, 16, 0)), 11 * 3_600);
    assert_eq!(offset(sydney, utc(2026, 12, 31, 23, 0)), 11 * 3_600);
}

#[test]
fn julian_and_zero_based_days() {
    // J60 is March 1 in every year; zero-based 59 is February 29 in leap years.
    let julian = "AAA0BBB,J60/0,J300/0";
    assert_eq!(offset(julian, utc(2028, 2, 29, 23, 0)), 0);
    assert_eq!(offset(julian, utc(2028, 3, 1, 0, 0)), 3_600);
    assert_eq!(offset(julian, utc(2026, 3, 1, 0, 0)), 3_600);
    let zero_based = "AAA0BBB,59/0,300/0";
    assert_eq!(offset(zero_based, utc(2028, 2, 29, 0, 0)), 3_600);
    assert_eq!(offset(zero_based, utc(2026, 2, 28, 23, 0)), 0);
    assert_eq!(offset(zero_based, utc(2026, 3, 1, 0, 0)), 3_600);
}

#[test]
fn signed_and_extended_rule_times() {
    // Nuuk: DST starts at -1:00 local standard time on the last Sunday of March.
    let nuuk = "<-02>2<-01>,M3.5.0/-1,M10.5.0/0";
    assert_eq!(offset(nuuk, utc(2026, 3, 29, 1, 0) - 1_000), -7_200);
    assert_eq!(offset(nuuk, utc(2026, 3, 29, 1, 0)), -3_600);
    assert!(Posix::parse("AAA0BBB,M3.2.0/167,M11.1.0").is_ok());
    assert!(Posix::parse("AAA0BBB,M3.2.0/168,M11.1.0").is_err());
    // DST all year round (RFC 8536 section 3.3.1).
    let always = "EST5EDT4,0/0,J365/25";
    for at in [
        utc(2026, 1, 1, 0, 0),
        utc(2026, 7, 1, 0, 0),
        utc(2026, 12, 31, 23, 0),
    ] {
        assert_eq!(offset(always, at), EDT);
    }
}

#[test]
fn defaults_and_fixed_forms() {
    let new_york = new_york_posix();
    let bare = Zone::from_posix("EST5EDT").unwrap();
    for at in [
        utc(2026, 3, 8, 7, 0),
        utc(2026, 11, 1, 6, 0),
        utc(2026, 6, 1, 0, 0),
    ] {
        assert_eq!(bare.offset_at(at), new_york.offset_at(at));
    }
    assert_eq!(offset("<+0530>-5:30", 0), 19_800);
    assert_eq!(offset("JST-9", 0), 9 * 3_600);
    assert_eq!(offset("EST+5", 0), EST);
    let late_start = "EST5EDT,M3.2.0/2:30:15,M11.1.0";
    assert_eq!(offset(late_start, utc(2026, 3, 8, 7, 30)), EST);
    assert_eq!(offset(late_start, utc(2026, 3, 8, 7, 30) + 15_000), EDT);
}

#[test]
fn rejects_malformed_strings() {
    for bad in [
        "",
        "E5",
        "EST",
        "EST5ED",
        "EST25",
        "EST5EDT,M13.1.0,M11.1.0",
        "EST5EDT,M3.0.0,M11.1.0",
        "EST5EDT,M3.6.0,M11.1.0",
        "EST5EDT,M3.2.7,M11.1.0",
        "EST5EDT,M3.2.0",
        "EST5EDT,M3.2.0,M11.1.0x",
        "EST5EDT,J0,J100",
        "EST5EDT,366,100",
        "<EST5",
        "Europe/Berlin",
    ] {
        assert!(Posix::parse(bad).is_err(), "{bad:?}");
    }
}
