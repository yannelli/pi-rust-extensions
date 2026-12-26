use super::{new_york_zones, utc};
use crate::{Civil, Cron, Zone};

/// The next match strictly after a UTC civil time, as a UTC civil time.
fn next(expr: &str, after: (i32, u8, u8, u8, u8)) -> Option<Civil> {
    let (year, month, day, hour, minute) = after;
    let zone = Zone::utc();
    let cron = Cron::parse(expr).unwrap_or_else(|err| panic!("{expr}: {err}"));
    cron.next_after(utc(year, month, day, hour, minute), &zone)
        .map(|at| zone.to_civil(at))
}

fn civil(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Option<Civil> {
    Some(Civil::new(year, month, day, hour, minute, 0))
}

const TUESDAY: (i32, u8, u8, u8, u8) = (2026, 3, 10, 12, 7);

#[test]
fn rejects_bad_expressions() {
    for bad in [
        "",
        "* * * *",
        "* * * * * *",
        "60 * * * *",
        "* 24 * * *",
        "* * 0 * *",
        "* * 32 * *",
        "* * * 13 *",
        "* * * * 8",
        "*/0 * * * *",
        "a * * * *",
        "5-1 * * * *",
        "1,,2 * * * *",
        "* * * * mon-",
        "* * * foo *",
        "* * * * jan",
        "0 0 1 mon *",
        "@reboot",
        "@every",
    ] {
        assert!(Cron::parse(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn every_minute_and_steps() {
    let zone = Zone::utc();
    let cron = Cron::parse("* * * * *").unwrap();
    let after = utc(2026, 3, 10, 12, 7) + 30_000;
    assert_eq!(cron.next_after(after, &zone), Some(utc(2026, 3, 10, 12, 8)));
    assert_eq!(next("* * * * *", TUESDAY), civil(2026, 3, 10, 12, 8));
    assert_eq!(next("*/15 * * * *", TUESDAY), civil(2026, 3, 10, 12, 15));
    assert_eq!(
        next("*/15 * * * *", (2026, 3, 10, 12, 15)),
        civil(2026, 3, 10, 12, 30)
    );
    assert_eq!(
        next("*/15 * * * *", (2026, 3, 10, 23, 45)),
        civil(2026, 3, 11, 0, 0)
    );
    assert_eq!(next("5/20 * * * *", TUESDAY), civil(2026, 3, 10, 12, 25));
    assert_eq!(next("0 9-17/4 * * *", TUESDAY), civil(2026, 3, 10, 13, 0));
    assert_eq!(next("0,30 8,20 * * *", TUESDAY), civil(2026, 3, 10, 20, 0));
    assert_eq!(next("59 23 31 12 *", TUESDAY), civil(2026, 12, 31, 23, 59));
}

#[test]
fn names_are_case_insensitive() {
    let weekdays = next("0 9 * * 1-5", (2026, 3, 13, 10, 0));
    assert_eq!(weekdays, civil(2026, 3, 16, 9, 0));
    assert_eq!(next("0 9 * * MON-fri", (2026, 3, 13, 10, 0)), weekdays);
    assert_eq!(next("0 9 * * sun", TUESDAY), civil(2026, 3, 15, 9, 0));
    assert_eq!(next("0 9 * * 0", TUESDAY), civil(2026, 3, 15, 9, 0));
    assert_eq!(next("0 9 * * 7", TUESDAY), civil(2026, 3, 15, 9, 0));
    assert_eq!(next("0 9 * * Sat,Sun", TUESDAY), civil(2026, 3, 14, 9, 0));
    assert_eq!(next("0 0 1 JAN *", TUESDAY), civil(2027, 1, 1, 0, 0));
    assert_eq!(next("0 0 1 jun-aug/2 *", TUESDAY), civil(2026, 6, 1, 0, 0));
}

#[test]
fn day_of_month_or_day_of_week() {
    // Both restricted: the 15th or any Friday.
    assert_eq!(next("0 0 15 * 5", TUESDAY), civil(2026, 3, 13, 0, 0));
    assert_eq!(
        next("0 0 15 * 5", (2026, 3, 14, 0, 0)),
        civil(2026, 3, 15, 0, 0)
    );
    // A star in either field means both must match.
    assert_eq!(next("0 0 */1 * 5", TUESDAY), civil(2026, 3, 13, 0, 0));
    assert_eq!(next("0 0 15 * *", TUESDAY), civil(2026, 3, 15, 0, 0));
    assert_eq!(next("0 0 13 * 5", TUESDAY), civil(2026, 3, 13, 0, 0));
}

#[test]
fn rare_and_impossible_dates() {
    assert_eq!(next("0 0 29 2 *", TUESDAY), civil(2028, 2, 29, 0, 0));
    assert_eq!(
        next("0 0 31 * *", (2026, 4, 1, 0, 0)),
        civil(2026, 5, 31, 0, 0)
    );
    assert_eq!(next("0 0 30 2 *", TUESDAY), None);
    assert_eq!(next("0 0 31 4,6,9,11 *", TUESDAY), None);
}

#[test]
fn macros() {
    assert_eq!(next("@weekly", TUESDAY), civil(2026, 3, 15, 0, 0));
    assert_eq!(next("@hourly", TUESDAY), civil(2026, 3, 10, 13, 0));
    assert_eq!(next("@daily", TUESDAY), civil(2026, 3, 11, 0, 0));
    assert_eq!(next("@midnight", TUESDAY), civil(2026, 3, 11, 0, 0));
    assert_eq!(next("@monthly", TUESDAY), civil(2026, 4, 1, 0, 0));
    assert_eq!(next("@yearly", TUESDAY), civil(2027, 1, 1, 0, 0));
    assert_eq!(next("@ANNUALLY", TUESDAY), civil(2027, 1, 1, 0, 0));
    assert_eq!(Cron::parse("  @weekly ").unwrap().source(), "@weekly");
    assert_eq!(Cron::parse("0 9 * * 1-5").unwrap().source(), "0 9 * * 1-5");
}

#[test]
fn evaluates_in_zone() {
    let cron = Cron::parse("0 9 * * *").unwrap();
    let berlin_summer = Zone::fixed(7_200);
    let next = cron.next_after(utc(2026, 5, 1, 6, 0), &berlin_summer);
    assert_eq!(next, Some(utc(2026, 5, 1, 7, 0)));
}

#[test]
fn crosses_new_york_dst() {
    for zone in new_york_zones() {
        let name = zone.name().to_string();
        let next = |expr: &str, after| Cron::parse(expr).unwrap().next_after(after, &zone);
        // Same wall-clock time across the spring change: 14:00Z, then 13:00Z.
        let daily = next("0 9 * * *", utc(2026, 3, 7, 15, 0));
        assert_eq!(daily, Some(utc(2026, 3, 8, 13, 0)), "{name}");
        // 02:30 does not exist on 2026-03-08 and is skipped.
        let skipped = next("30 2 * * *", utc(2026, 3, 7, 17, 0));
        assert_eq!(skipped, Some(utc(2026, 3, 9, 6, 30)), "{name}");
        // The minute after 01:59 EST is 03:00 EDT.
        let minute = next("* * * * *", utc(2026, 3, 8, 6, 59));
        assert_eq!(minute, Some(utc(2026, 3, 8, 7, 0)), "{name}");
        // 01:30 happens twice on 2026-11-01 and fires once, at the EDT instant.
        let first = next("30 1 * * *", utc(2026, 10, 31, 16, 0));
        assert_eq!(first, Some(utc(2026, 11, 1, 5, 30)), "{name}");
        let second = next("30 1 * * *", utc(2026, 11, 1, 5, 30));
        assert_eq!(second, Some(utc(2026, 11, 2, 6, 30)), "{name}");
    }
}

#[test]
fn search_is_bounded_and_fast() {
    let zone = super::new_york_posix();
    let impossible = Cron::parse("0 0 30 2 *").unwrap();
    let leap = Cron::parse("0 0 29 2 *").unwrap();
    let started = std::time::Instant::now();
    for step in 0..50 {
        let after = utc(2026, 1, 1, 0, 0) + step * 86_400_000;
        assert_eq!(impossible.next_after(after, &zone), None);
        assert!(leap.next_after(after, &zone).is_some());
    }
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}
