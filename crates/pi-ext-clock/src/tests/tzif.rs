use super::{system_zone, utc};
use crate::tzif::Tzif;
use crate::{Civil, Zone};

/// One header plus data block; `wide` selects 64-bit transition times.
fn block(version: u8, transitions: &[(i64, u8)], offsets: &[i32], wide: bool) -> Vec<u8> {
    let chars = b"ZZZ\0";
    let mut bytes = b"TZif".to_vec();
    bytes.push(version);
    bytes.extend([0; 15]);
    for count in [0, 0, 0, transitions.len(), offsets.len(), chars.len()] {
        bytes.extend((count as u32).to_be_bytes());
    }
    for (at, _) in transitions {
        if wide {
            bytes.extend(at.to_be_bytes());
        } else {
            bytes.extend((*at as i32).to_be_bytes());
        }
    }
    bytes.extend(transitions.iter().map(|(_, index)| *index));
    for offset in offsets {
        bytes.extend(offset.to_be_bytes());
        bytes.extend([u8::from(*offset != 0), 0]);
    }
    bytes.extend(chars);
    bytes
}

/// A version 2+ file: a v1 block, a v2 block, and the footer line.
fn tzif(version: u8, transitions: &[(i64, u8)], offsets: &[i32], footer: &str) -> Vec<u8> {
    let mut bytes = block(version, transitions, offsets, false);
    bytes.extend(block(version, transitions, offsets, true));
    bytes.extend(format!("\n{footer}\n").bytes());
    bytes
}

fn minimal() -> Vec<u8> {
    tzif(b'2', &[(0, 1), (1_000_000, 0)], &[0, 3_600], "BBB-2")
}

#[test]
fn parses_hand_built_v2() {
    let parsed = Tzif::parse(&minimal()).unwrap();
    assert_eq!(
        parsed.offset_at(-1),
        0,
        "type 0 before the first transition"
    );
    assert_eq!(parsed.offset_at(0), 3_600);
    assert_eq!(parsed.offset_at(999_999), 3_600);
    assert_eq!(
        parsed.offset_at(1_000_000),
        7_200,
        "footer after the last transition"
    );
    let zone = Zone::from_tzif("Test/Zone", &minimal()).unwrap();
    assert_eq!(zone.name(), "Test/Zone");
    assert_eq!(zone.to_civil(0), Civil::new(1970, 1, 1, 1, 0, 0));
}

#[test]
fn without_footer_last_type_holds() {
    let bytes = tzif(b'3', &[(0, 1)], &[0, 3_600], "");
    assert_eq!(Tzif::parse(&bytes).unwrap().offset_at(i64::MAX / 2), 3_600);
    let bytes = tzif(b'4', &[(0, 1)], &[0, 3_600], "");
    assert!(Tzif::parse(&bytes).is_ok());
}

#[test]
fn parses_v1_only() {
    let bytes = block(0, &[(-100, 1), (100, 0)], &[0, -18_000], false);
    let parsed = Tzif::parse(&bytes).unwrap();
    assert_eq!(parsed.offset_at(-101), 0);
    assert_eq!(parsed.offset_at(-100), -18_000);
    assert_eq!(parsed.offset_at(100), 0);
}

#[test]
fn no_transitions() {
    let footer_only = tzif(b'2', &[], &[-18_000], "<-05>5");
    assert_eq!(Tzif::parse(&footer_only).unwrap().offset_at(0), -18_000);
    let type_only = tzif(b'2', &[], &[19_800], "");
    assert_eq!(Tzif::parse(&type_only).unwrap().offset_at(1 << 40), 19_800);
}

#[test]
fn rejects_malformed_files() {
    let mut cases = vec![
        Vec::new(),
        b"TZif".to_vec(),
        b"NOPE2".iter().copied().chain([0; 50]).collect(),
        tzif(b'9', &[], &[0], ""),
        tzif(b'2', &[(0, 2)], &[0, 3_600], ""),
        tzif(b'2', &[], &[], ""),
        tzif(b'2', &[(5, 0), (5, 0)], &[0], ""),
        tzif(b'2', &[], &[200_000], ""),
        tzif(b'2', &[], &[0], "not posix"),
    ];
    let mut no_footer = tzif(b'2', &[], &[0], "");
    no_footer.truncate(no_footer.len() - 2);
    cases.push(no_footer);
    let mut huge_counts = minimal();
    huge_counts[32..36].copy_from_slice(&u32::MAX.to_be_bytes());
    cases.push(huge_counts);
    for (index, bytes) in cases.iter().enumerate() {
        assert!(Tzif::parse(bytes).is_err(), "case {index}");
    }
}

#[test]
fn never_panics_on_corruption() {
    let valid = minimal();
    for len in 0..valid.len() {
        assert!(Tzif::parse(&valid[..len]).is_err(), "prefix {len}");
    }
    for at in 0..valid.len() {
        for flip in [0x01, 0x80, 0xff] {
            let mut bytes = valid.clone();
            bytes[at] ^= flip;
            let _ = Tzif::parse(&bytes);
        }
    }
}

#[test]
fn real_new_york() {
    let Some(zone) = system_zone("America/New_York") else {
        return;
    };
    assert_eq!(zone.offset_at(utc(1990, 4, 1, 7, 0) - 1_000), -18_000);
    assert_eq!(zone.offset_at(utc(1990, 4, 1, 7, 0)), -14_400);
    assert_eq!(zone.offset_at(utc(2026, 3, 8, 7, 0)), -14_400);
    assert_eq!(
        zone.offset_at(utc(2060, 1, 15, 0, 0)),
        -18_000,
        "footer rules"
    );
    assert_eq!(
        zone.offset_at(utc(2060, 7, 15, 0, 0)),
        -14_400,
        "footer rules"
    );
    assert_eq!(
        zone.offset_at(utc(1850, 1, 1, 0, 0)),
        -17_762,
        "local mean time"
    );
}

#[test]
fn real_berlin() {
    let Some(zone) = system_zone("Europe/Berlin") else {
        return;
    };
    assert_eq!(zone.offset_at(utc(2026, 3, 29, 1, 0) - 1_000), 3_600);
    assert_eq!(zone.offset_at(utc(2026, 3, 29, 1, 0)), 7_200);
    assert_eq!(zone.offset_at(utc(2026, 10, 25, 1, 0)), 3_600);
    assert_eq!(
        zone.from_civil(Civil::new(2026, 3, 29, 2, 30, 0)),
        utc(2026, 3, 29, 1, 30)
    );
}
