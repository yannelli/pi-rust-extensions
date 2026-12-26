use crate::Civil;
use crate::civil::{civil_from_days, days_from_civil, days_in_month, is_leap, weekday};

#[test]
fn epoch_start() {
    assert_eq!(Civil::new(1970, 1, 1, 0, 0, 0).to_unix_secs(), 0);
    assert_eq!(Civil::from_unix_secs(0), Civil::new(1970, 1, 1, 0, 0, 0));
    assert_eq!(days_from_civil(1970, 1, 1), 0);
}

#[test]
fn leap_years() {
    assert!(is_leap(2000));
    assert!(is_leap(2024));
    assert!(!is_leap(1900));
    assert!(!is_leap(2100));
    assert!(!is_leap(2026));
    assert_eq!(days_in_month(2000, 2), 29);
    assert_eq!(days_in_month(2100, 2), 28);
    assert_eq!(days_in_month(2028, 2), 29);
    assert!(Civil::new(2028, 2, 29, 0, 0, 0).is_valid());
    assert!(!Civil::new(2026, 2, 29, 0, 0, 0).is_valid());
    assert!(!Civil::new(2026, 4, 31, 0, 0, 0).is_valid());
    assert!(!Civil::new(2026, 1, 1, 24, 0, 0).is_valid());
}

#[test]
fn known_instants() {
    let cases = [
        (Civil::new(2000, 2, 29, 0, 0, 0), 951_782_400),
        (Civil::new(2000, 3, 1, 0, 0, 0), 951_868_800),
        (Civil::new(2100, 1, 1, 0, 0, 0), 4_102_444_800),
        (Civil::new(2100, 3, 1, 0, 0, 0), 4_107_542_400),
        (Civil::new(2026, 5, 1, 9, 30, 15), 1_777_627_815),
        (Civil::new(1969, 12, 31, 23, 59, 59), -1),
        (Civil::new(1900, 1, 1, 0, 0, 0), -2_208_988_800),
    ];
    for (civil, secs) in cases {
        assert_eq!(civil.to_unix_secs(), secs, "{civil:?}");
        assert_eq!(Civil::from_unix_secs(secs), civil, "{secs}");
    }
}

#[test]
fn day_round_trip() {
    for days in (-1_000_000..1_000_000).step_by(37) {
        let (year, month, day) = civil_from_days(days);
        assert_eq!(
            days_from_civil(year, month, day),
            days,
            "{year}-{month}-{day}"
        );
        assert!(Civil::new(year, month, day, 0, 0, 0).is_valid());
    }
}

#[test]
fn weekdays() {
    assert_eq!(weekday(0), 4, "1970-01-01 was a Thursday");
    assert_eq!(weekday(days_from_civil(2026, 3, 10)), 2);
    assert_eq!(weekday(days_from_civil(2026, 3, 15)), 0);
    assert_eq!(weekday(days_from_civil(1969, 12, 28)), 0);
}
