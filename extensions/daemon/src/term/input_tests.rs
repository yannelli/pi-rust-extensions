use super::{DetachKey, split_keys};

#[test]
fn detach_keys_parse_ctrl_keys_that_pi_does_not_need() {
    assert_eq!(DetachKey::parse("ctrl+\\").unwrap().label(), "ctrl+\\");
    assert_eq!(DetachKey::parse(" Ctrl+B ").unwrap().label(), "ctrl+b");
    for bad in ["alt+x", "ctrl+bd", "ctrl+1", "ctrl+c", "ctrl+m", ""] {
        assert!(DetachKey::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn detach_keys_are_found_in_legacy_kitty_and_modify_other_keys_input() {
    let key = DetachKey::parse("ctrl+\\").unwrap();
    assert_eq!(key.find(b"ab\x1ccd"), Some((2, 3)));
    assert_eq!(key.find(b"x\x1b[92;5u"), Some((1, 8)));
    assert_eq!(key.find(b"\x1b[92;5:1u"), Some((0, 9)));
    assert_eq!(key.find(b"\x1b[92;5:3u"), None, "a release does not detach");
    assert_eq!(key.find(b"\x1b[92;6u"), None, "ctrl+shift is another key");
    assert_eq!(key.find(b"\x1b[27;5;92~"), Some((0, 10)));
    assert_eq!(key.find(b"\x1b[A\x1c"), Some((3, 4)));
    assert_eq!(key.find(b"plain text"), None);
    assert_eq!(key.find(b"\x1b[92;5"), None, "an unfinished sequence waits");
}

#[test]
fn input_splits_into_keys_and_pastes() {
    assert_eq!(
        split_keys("aé\x1b[A\x1bOP\x1bx"),
        ["a", "é", "\x1b[A", "\x1bOP", "\x1bx"]
    );
    assert_eq!(split_keys("\x1b[200~one\ntwo\x1b[201~z"), ["one two", "z"]);
    assert_eq!(split_keys("\x1b[1;5"), ["\x1b[1;5"]);
    assert_eq!(split_keys("\x1b"), ["\x1b"]);
}
