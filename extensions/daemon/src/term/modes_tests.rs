use super::ModeTracker;

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap()
}

#[test]
fn modes_are_replayed_for_a_new_terminal_and_undone_for_the_shell() {
    let mut modes = ModeTracker::new();
    modes.feed(b"\x1b[?1049h\x1b[?7l\x1b[?25l\x1b[?2004h\x1b[?1004h\x1b[?1000h\x1b[?1006h");
    modes.feed(b"\x1b[>1u\x1b[>4;2m\x1b[2 q\x1b]2;pi: work\x07\x1b=hello");
    assert!(modes.alt_screen && modes.no_autowrap && modes.cursor_hidden && modes.app_keypad);
    let replay = text(modes.replay());
    for part in [
        "\x1b[?1049h",
        "\x1b[2J",
        "\x1b[?7l",
        "\x1b[?25l",
        "\x1b[?2004h",
        "\x1b[?1004h",
        "\x1b[?1000h\x1b[?1006h",
        "\x1b[>1u",
        "\x1b[>4;2m",
        "\x1b[2 q",
        "\x1b]2;pi: work\x07",
        "\x1b=",
    ] {
        assert!(replay.contains(part), "{part:?} in {replay:?}");
    }
    let reset = text(modes.reset());
    for part in [
        "\x1b[<1u",
        "\x1b[>4;0m",
        "\x1b[?1006l\x1b[?1000l",
        "\x1b[?1004l",
        "\x1b[?2004l",
        "\x1b>",
        "\x1b[0 q",
        "\x1b[?7h",
        "\x1b[?25h",
        "\x1b[?1049l",
    ] {
        assert!(reset.contains(part), "{part:?} in {reset:?}");
    }
    assert!(
        reset.ends_with("\x1b[?1049l"),
        "the alternate screen ends last"
    );
}

#[test]
fn sequences_split_across_reads_still_count() {
    let mut modes = ModeTracker::new();
    modes.feed(b"text \x1b[?10");
    assert!(!modes.at_boundary());
    modes.feed(b"49h more");
    assert!(modes.alt_screen && modes.at_boundary());
    modes.feed(b"\x1b]2;ti");
    modes.feed(b"tle\x1b\\");
    assert_eq!(modes.title.as_deref(), Some("title"));
    modes.feed(b"\x1b[?1049;2004l");
    assert!(!modes.alt_screen && !modes.bracketed_paste);
}

#[test]
fn a_full_reset_forgets_every_mode() {
    let mut modes = ModeTracker::new();
    modes.feed(b"\x1b[?1049h\x1b[?7l\x1b[>1u");
    modes.feed(b"\x1bc");
    assert!(!modes.alt_screen && !modes.no_autowrap && modes.kitty.is_empty());
    assert_eq!(text(modes.reset()), "\x1b[?2026l\x1b[0m\x1b[?25h");
}

#[test]
fn kitty_flags_push_and_pop() {
    let mut modes = ModeTracker::new();
    modes.feed(b"\x1b[>1u\x1b[>3u");
    assert_eq!(modes.kitty, [1, 3]);
    modes.feed(b"\x1b[<u");
    assert_eq!(modes.kitty, [1]);
    modes.feed(b"\x1b[<5u");
    assert!(modes.kitty.is_empty());
}
