use super::{new_york_posix, utc};
use crate::{Trigger, Zone};

fn now() -> crate::Ms {
    utc(2026, 3, 10, 16, 0)
}

fn input(
    at: Option<&str>,
    in_: Option<&str>,
    every: Option<&str>,
    cron: Option<&str>,
) -> Result<Trigger, String> {
    Trigger::from_input(at, in_, every, cron, now(), &new_york_posix())
}

#[test]
fn serde_round_trip() {
    let cases = [
        (Trigger::At { at: 5 }, r#"{"kind":"at","at":5}"#),
        (
            Trigger::Every {
                every_secs: 900,
                anchor: 7,
            },
            r#"{"kind":"every","every_secs":900,"anchor":7}"#,
        ),
        (
            Trigger::Cron {
                expr: "0 9 * * 1-5".into(),
            },
            r#"{"kind":"cron","expr":"0 9 * * 1-5"}"#,
        ),
    ];
    for (trigger, json) in cases {
        assert_eq!(serde_json::to_string(&trigger).unwrap(), json);
        assert_eq!(serde_json::from_str::<Trigger>(json).unwrap(), trigger);
    }
}

#[test]
fn needs_exactly_one_input() {
    assert!(input(None, None, None, None).is_err());
    assert!(input(None, Some("15m"), Some("1h"), None).is_err());
    assert!(input(Some("14:00"), None, None, Some("* * * * *")).is_err());
    assert!(input(Some(" "), Some(""), None, None).is_err());
    assert_eq!(
        input(Some(""), Some("15m"), Some("  "), None),
        Ok(Trigger::At {
            at: now() + 900_000
        })
    );
}

#[test]
fn validates_each_input() {
    assert_eq!(
        input(Some("2026-05-01 09:00"), None, None, None),
        Ok(Trigger::At {
            at: utc(2026, 5, 1, 13, 0)
        })
    );
    assert!(
        input(Some("2026-03-01 09:00"), None, None, None).is_err(),
        "past"
    );
    assert!(input(Some("soon"), None, None, None).is_err());
    assert!(input(None, Some("0s"), None, None).is_err());
    assert!(input(None, None, Some("30s"), None).is_err(), "under 60s");
    assert!(input(None, None, Some("59"), None).is_ok(), "59 minutes");
    assert_eq!(
        input(None, None, Some("1m"), None),
        Ok(Trigger::Every {
            every_secs: 60,
            anchor: now()
        })
    );
    assert!(input(None, None, None, Some("61 * * * *")).is_err());
    assert!(
        input(None, None, None, Some("0 0 30 2 *")).is_err(),
        "never fires"
    );
    assert_eq!(
        input(None, None, None, Some(" 0 9 * * 1-5 ")),
        Ok(Trigger::Cron {
            expr: "0 9 * * 1-5".into()
        })
    );
}

#[test]
fn next_fire_times() {
    let zone = Zone::utc();
    let once = Trigger::At { at: 1_000 };
    assert_eq!(once.next_after(999, &zone), Some(1_000));
    assert_eq!(once.next_after(1_000, &zone), None);
    let every = Trigger::Every {
        every_secs: 60,
        anchor: 10_000,
    };
    assert_eq!(every.next_after(0, &zone), Some(70_000));
    assert_eq!(every.next_after(10_000, &zone), Some(70_000));
    assert_eq!(every.next_after(69_999, &zone), Some(70_000));
    assert_eq!(every.next_after(70_000, &zone), Some(130_000));
    assert_eq!(
        every.next_after(10_000 + 60_000 * 1_000 + 1, &zone),
        Some(10_000 + 60_000 * 1_001)
    );
    let cron = Trigger::Cron {
        expr: "0 9 * * *".into(),
    };
    assert_eq!(
        cron.next_after(utc(2026, 5, 1, 9, 0), &zone),
        Some(utc(2026, 5, 2, 9, 0))
    );
    let broken = Trigger::Cron {
        expr: "nope".into(),
    };
    assert_eq!(broken.next_after(0, &zone), None);
}

#[test]
fn describes_triggers() {
    let zone = new_york_posix();
    let once = Trigger::At {
        at: utc(2026, 5, 1, 13, 0),
    };
    assert_eq!(once.describe(&zone), "once at 2026-05-01 09:00");
    assert!(!once.is_repeating());
    let every = Trigger::Every {
        every_secs: 900,
        anchor: 0,
    };
    assert_eq!(every.describe(&zone), "every 15m");
    assert!(every.is_repeating());
    let cron = Trigger::Cron {
        expr: "0 9 * * 1-5".into(),
    };
    assert_eq!(cron.describe(&zone), "cron 0 9 * * 1-5");
    assert!(cron.is_repeating());
}
