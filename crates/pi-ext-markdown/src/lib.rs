//! Markdown to ANSI-styled terminal lines, for live transcripts that re-render streaming text.
//!
//! Every line is balanced: styles open and close within the line, using specific SGR closes
//! rather than a reset, so lines can be truncated or placed independently.

mod block;
mod emphasis;
mod inline;
mod line;
mod out;
mod paint;
mod render;
mod scan;
mod style;
mod table;
mod wrap;

pub use style::Style;

#[derive(Debug, Clone)]
pub struct Options {
    pub width: usize,
    pub style: Style,
    /// Show at most this many lines of each code block, then `… N more lines`.
    pub max_code_lines: Option<usize>,
}

/// Renders `markdown` to lines no wider than `width` visible columns (wrap words; hard-break
/// words longer than the width). Never panics; empty input -> empty Vec.
pub fn render(markdown: &str, options: &Options) -> Vec<String> {
    let lines: Vec<&str> = markdown.lines().collect();
    let blocks = block::parse(&lines);
    let painter = paint::Painter::new(&options.style);
    let mut renderer = render::Renderer::new(&painter, options);
    renderer.blocks(&blocks, false);
    renderer.out.lines
}

/// Plain wrap without Markdown (for the "off" mode): splits on newlines and wraps at width.
pub fn wrap_plain(text: &str, width: usize) -> Vec<String> {
    let style = Style::plain();
    let painter = paint::Painter::new(&style);
    let mut out = out::Out::new(width);
    let mut styled = wrap::Styled::default();
    for line in text.lines() {
        styled.clear();
        if line.contains('\x1b') {
            styled.push_clean(&pi_ext_sdk::style::strip(line), 0);
        } else {
            styled.push_clean(line, 0);
        }
        wrap::wrap(&styled, &mut out, &painter);
    }
    out.lines
}
