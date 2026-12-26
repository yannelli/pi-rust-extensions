use pi_ext_sdk::Theme;

/// SGR open sequences for each Markdown element. Each is closed with the matching specific
/// close (`\x1b[39m` for a foreground color, `\x1b[22m` for bold or dim, and so on).
#[derive(Debug, Clone)]
pub struct Style {
    pub heading: String,
    /// Inline code and code block text.
    pub code: String,
    pub code_block_border: String,
    pub quote: String,
    pub link: String,
    pub bullet: String,
    pub rule: String,
    pub table_border: String,
}

impl Style {
    /// All empty. With every field empty, bold, italic, and strikethrough are dropped too, so
    /// the output contains no escapes at all.
    pub fn plain() -> Style {
        Style {
            heading: String::new(),
            code: String::new(),
            code_block_border: String::new(),
            quote: String::new(),
            link: String::new(),
            bullet: String::new(),
            rule: String::new(),
            table_border: String::new(),
        }
    }

    /// Basic 16-color defaults.
    pub fn ansi() -> Style {
        const GRAY: &str = "\x1b[90m";
        Style {
            heading: "\x1b[36m".to_owned(),
            code: "\x1b[33m".to_owned(),
            code_block_border: GRAY.to_owned(),
            quote: GRAY.to_owned(),
            link: "\x1b[34m".to_owned(),
            bullet: "\x1b[36m".to_owned(),
            rule: GRAY.to_owned(),
            table_border: GRAY.to_owned(),
        }
    }

    /// The `md*` tokens of pi's theme, falling back to `accent`, `muted`, or `dim`, then to
    /// [`Style::ansi`].
    pub fn from_theme(theme: &Theme) -> Style {
        let ansi = Style::ansi();
        let pick = |tokens: &[&str], fallback: String| {
            tokens
                .iter()
                .find_map(|token| theme.fg_open(token))
                .unwrap_or(fallback)
        };
        Style {
            heading: pick(&["mdHeading", "accent"], ansi.heading),
            code: pick(&["mdCode", "accent"], ansi.code),
            code_block_border: pick(
                &["mdCodeBlockBorder", "dim", "muted"],
                ansi.code_block_border,
            ),
            quote: pick(&["mdQuote", "muted", "dim"], ansi.quote),
            link: pick(&["mdLink", "accent"], ansi.link),
            bullet: pick(&["mdListBullet", "accent"], ansi.bullet),
            rule: pick(&["mdHr", "dim", "muted"], ansi.rule),
            table_border: pick(&["borderMuted", "dim", "muted"], ansi.table_border),
        }
    }
}
