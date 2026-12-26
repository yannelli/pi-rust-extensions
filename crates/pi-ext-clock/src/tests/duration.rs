use crate::{format_duration, parse_duration};

#[test]
fn parses_durations() {
    for (text, secs) in [
        ("30s", 30),
        ("15m", 900),
        ("1h30m", 5_400),
        ("1h 30m", 5_400),
        ("1.5h", 5_400),
        ("2d", 172_800),
        ("1w", 604_800),
        ("2 weeks", 1_209_600),
        ("10 minutes", 600),
        ("90", 5_400),
        (" 15M ", 900),
    ] {
        assert_eq!(parse_duration(text), Ok(secs), "{text}");
    }
}

#[test]
fn rejects_bad_durations() {
    for bad in [
        "", "0", "0s", "0.001s", "-5", "-5m", "5x", "m", "1h30", "nan", "inf", "1e400",
    ] {
        assert!(parse_duration(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn formats_durations() {
    assert_eq!(format_duration(0), "0s");
    assert_eq!(format_duration(45), "45s");
    assert_eq!(format_duration(900), "15m");
    assert_eq!(format_duration(5_400), "1h30m");
    assert_eq!(format_duration(183_600), "2d3h");
    assert_eq!(format_duration(90_061), "1d1h1m1s");
}
