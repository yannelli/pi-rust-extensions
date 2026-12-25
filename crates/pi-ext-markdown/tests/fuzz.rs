mod common;

use std::time::Instant;

use common::{assert_balanced, assert_fits, options};
use pi_ext_markdown::{Style, render, wrap_plain};

const ALPHABET: &[&str] = &[
    "*", "_", "~", "`", "[", "]", "(", ")", "<", ">", "!", "#", "-", "+", "|", ":", "\\", "&", ";",
    "1.", " ", " ", " ", "\n", "\n", "\t", "a", "b", "word", "日本", "😀", "```", "> ", "- ", "  ",
    "&amp;", "&#", "http://x", "=", "\x1b",
];

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as usize
    }
}

#[test]
fn random_markdown_never_panics_and_stays_balanced() {
    let mut rng = Lcg(42);
    for _ in 0..2000 {
        let len = rng.next() % 80;
        let text: String = (0..len)
            .map(|_| ALPHABET[rng.next() % ALPHABET.len()])
            .collect();
        let width = 10 + rng.next() % 40;
        let out = render(&text, &options(width, Style::ansi()));
        assert_fits(&out, width);
        assert_balanced(&out);
        assert_fits(&wrap_plain(&text, width), width);
    }
}

#[test]
fn tiny_widths_never_panic() {
    for width in 0..4 {
        render(
            "# a\n\n- b 日本\n\n```x\ny\n```\n\n| a |\n|-|\n| b |\n\n> c",
            &options(width, Style::ansi()),
        );
        wrap_plain("日本 abc", width);
    }
}

#[test]
#[ignore = "benchmark: cargo test -p pi-ext-markdown --release -- --ignored --nocapture"]
fn bench_200kb_document() {
    let section = "## Section heading\n\nA paragraph with **bold**, *italic*, `code`, and a \
        [link](https://example.com) that runs long enough to wrap across lines in the \
        transcript viewer, with snake_case_names and ~~struck~~ text.\n\n\
        - item one\n- item two with `code`\n  - nested item\n\n\
        > quoted text with *emphasis*\n\n\
        ```rust\nfn main() {\n    println!(\"hello\");\n}\n```\n\n\
        | a | b |\n|---|---|\n| 1 | 2 |\n\n";
    let doc = section.repeat(200 * 1024 / section.len() + 1);
    let options = options(100, Style::ansi());
    let start = Instant::now();
    let runs = 20;
    let mut lines = 0;
    for _ in 0..runs {
        lines = render(&doc, &options).len();
    }
    let elapsed = start.elapsed() / runs;
    println!(
        "{} KB -> {lines} lines in {elapsed:?} per render",
        doc.len() / 1024
    );
}
