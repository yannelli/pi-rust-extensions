use super::{new_york_posix, utc};
use crate::{Zone, format_local, format_rfc3339, parse_at};

/// 2026-03-10 12:00 EDT.
fn now() -> crate::Ms {
    utc(2026, 3, 10, 16, 0)
}

#[test]
fn parses_local_date_times() {
    let zone = new_york_posix();
    let nine = utc(2026, 5, 1, 13, 0);
    for text in [
        "2026-05-01 09:00",
        "2026-05-01T09:00:00",
        "2026-05-01t09:00",
        " 2026-05-01 9:00 ",
    ] {
        assert_eq!(parse_at(text, now(), &zone), Ok(nine), "{text}");
    }
    assert_eq!(
        parse_at("2026-05-01 09:00:30", now(), &zone),
        Ok(nine + 30_000)
    );
    assert_eq!(
        parse_at("2026-03-08 02:30", now(), &zone),
        Ok(utc(2026, 3, 8, 7, 30)),
        "a time in the spring gap moves forward"
    );
}

#[test]
fn parses_times_of_day() {
    let zone = new_york_posix();
    assert_eq!(
        parse_at("14:30", now(), &zone),
        Ok(utc(2026, 3, 10, 18, 30))
    );
    assert_eq!(parse_at("11:00", now(), &zone), Ok(utc(2026, 3, 11, 15, 0)));
    assert_eq!(parse_at("12:00", now(), &zone), Ok(utc(2026, 3, 11, 16, 0)));
    assert_eq!(parse_at("12:00:01", now(), &zone), Ok(now() + 1_000));
    assert_eq!(parse_at("9:05", now(), &zone), Ok(utc(2026, 3, 11, 13, 5)));
}

#[test]
fn parses_rfc3339_and_epoch() {
    let zone = new_york_posix();
    let cases = [
        ("2026-05-01T09:00:00Z", utc(2026, 5, 1, 9, 0)),
        ("2026-05-01T09:00:00+02:00", utc(2026, 5, 1, 7, 0)),
        ("2026-05-01 09:00:00z", utc(2026, 5, 1, 9, 0)),
        (
            "2026-05-01T09:00:00.250-0530",
            utc(2026, 5, 1, 14, 30) + 250,
        ),
        ("1777626000000", 1_777_626_000_000),
    ];
    for (text, expected) in cases {
        assert_eq!(parse_at(text, now(), &zone), Ok(expected), "{text}");
    }
}

#[test]
fn rejects_bad_times() {
    let zone = Zone::utc();
    for bad in [
        "",
        "tomorrow",
        "2026-05-01",
        "2026-13-01 09:00",
        "2026-02-30 09:00",
        "2026-05-01 25:00",
        "2026-05-01 09:00 extra",
        "2026-05-01T09:00:00+25:00",
        "26-05-01 09:00",
        "25:00",
        "12:60",
        "12:00Z",
        "-5",
    ] {
        assert!(parse_at(bad, now(), &zone).is_err(), "{bad:?}");
    }
}

#[test]
fn formats_times() {
    let zone = new_york_posix();
    let at = utc(2026, 5, 1, 13, 0);
    assert_eq!(format_local(at, &zone), "2026-05-01 09:00");
    assert_eq!(format_rfc3339(at, &zone), "2026-05-01T09:00:00-04:00");
    assert_eq!(
        format_rfc3339(at, &Zone::fixed(7_200)),
        "2026-05-01T15:00:00+02:00"
    );
    assert_eq!(
        format_rfc3339(at + 999, &Zone::utc()),
        "2026-05-01T13:00:00Z"
    );
    assert_eq!(
        format_rfc3339(0, &Zone::fixed(1_172)),
        "1970-01-01T00:00:00Z"
    );
    assert_eq!(format_local(-1, &Zone::utc()), "1969-12-31 23:59");
    let back = parse_at(&format_rfc3339(at, &zone), now(), &zone);
    assert_eq!(back, Ok(at));
}
