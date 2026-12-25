//! Renders blocks into lines.

use crate::block::{Block, List};
use crate::inline::Inline;
use crate::line::Kind;
use crate::out::Out;
use crate::paint::{BOLD, HEADING, Painter, Slot};
use crate::wrap::{self, Styled};
use crate::{Options, table};

pub(crate) struct Renderer<'p> {
    pub(crate) out: Out,
    pub(crate) paint: &'p Painter<'p>,
    pub(crate) inline: Inline,
    styled: Styled,
    joined: String,
    max_code_lines: Option<usize>,
}

impl<'p> Renderer<'p> {
    pub(crate) fn new(paint: &'p Painter<'p>, options: &Options) -> Self {
        Renderer {
            out: Out::new(options.width),
            paint,
            inline: Inline::default(),
            styled: Styled::default(),
            joined: String::new(),
            max_code_lines: options.max_code_lines,
        }
    }

    /// Renders `blocks`, separated by blank lines unless `tight`.
    pub(crate) fn blocks(&mut self, blocks: &[Block], tight: bool) {
        for (n, block) in blocks.iter().enumerate() {
            if n > 0 && !tight {
                self.out.blank();
            }
            self.block(block);
        }
    }

    fn block(&mut self, block: &Block) {
        match block {
            Block::Paragraph(lines) => self.text(lines, 0),
            Block::Heading(lines) => self.text(lines, BOLD | HEADING),
            Block::Code { info, lines } => self.code(info, lines),
            Block::Html(lines) => self.html(lines),
            Block::Quote(inner) => {
                self.out.push_prefix(self.paint, Slot::Quote, "▌ ", "▌ ");
                if inner.is_empty() {
                    self.out.blank();
                } else {
                    self.blocks(inner, false);
                }
                self.out.pop_prefix();
            }
            Block::List(list) => self.list(list),
            Block::Rule => {
                let mut line = self.out.begin();
                self.paint.open(&mut line, Slot::Rule);
                line.extend(std::iter::repeat_n('─', self.out.content_width()));
                self.paint.close(&mut line, Slot::Rule);
                self.out.push(line);
            }
            Block::Table(t) => table::render(self, t),
        }
    }

    /// Wraps `styled` at the current content width.
    pub(crate) fn wrap(&mut self, styled: &Styled) {
        wrap::wrap(styled, &mut self.out, self.paint);
    }

    fn text(&mut self, lines: &[&str], base: u8) {
        self.joined.clear();
        for (n, line) in lines.iter().enumerate() {
            if n > 0 {
                self.joined.push('\n');
            }
            self.joined.push_str(line.trim_start());
        }
        self.joined.truncate(self.joined.trim_end().len());
        self.styled.clear();
        self.inline.parse(&self.joined, base, &mut self.styled);
        wrap::wrap(&self.styled, &mut self.out, self.paint);
    }

    fn html(&mut self, lines: &[&str]) {
        self.styled.clear();
        for (n, line) in lines.iter().enumerate() {
            if n > 0 {
                self.styled.push("\n", 0);
            }
            self.styled.push_clean(line.trim_end(), 0);
        }
        wrap::wrap(&self.styled, &mut self.out, self.paint);
    }

    fn code(&mut self, info: &str, lines: &[&str]) {
        let width = self.out.content_width();
        let budget = width.saturating_sub(2);
        if !info.is_empty() {
            let mut line = self.out.begin();
            self.paint.open(&mut line, Slot::CodeBorder);
            wrap::push_code(&mut line, &format!("┌─ {info}"), width);
            self.paint.close(&mut line, Slot::CodeBorder);
            self.out.push(line);
        }
        let shown = self
            .max_code_lines
            .map_or(lines.len(), |max| max.min(lines.len()));
        for text in &lines[..shown] {
            let text = text.trim_end();
            let mut line = self.out.begin();
            if text.is_empty() {
                self.paint.paint(&mut line, Slot::CodeBorder, "│");
            } else {
                self.paint.paint(&mut line, Slot::CodeBorder, "│ ");
                self.paint.open(&mut line, Slot::Code);
                wrap::push_code(&mut line, text, budget);
                self.paint.close(&mut line, Slot::Code);
            }
            self.out.push(line);
        }
        let hidden = lines.len() - shown;
        if hidden > 0 {
            let plural = if hidden == 1 { "" } else { "s" };
            let mut line = self.out.begin();
            self.paint.open(&mut line, Slot::CodeBorder);
            wrap::push_code(&mut line, &format!("│ … {hidden} more line{plural}"), width);
            self.paint.close(&mut line, Slot::CodeBorder);
            self.out.push(line);
        }
        if lines.is_empty() && info.is_empty() {
            let mut line = self.out.begin();
            self.paint.paint(&mut line, Slot::CodeBorder, "│");
            self.out.push(line);
        }
    }

    fn list(&mut self, list: &List) {
        let marker = |n: usize, task: Option<bool>| match (task, list.kind) {
            (Some(true), _) => "☑".to_owned(),
            (Some(false), _) => "☐".to_owned(),
            (None, Kind::Bullet(_)) => "•".to_owned(),
            (None, Kind::Ordered(delim)) => {
                format!("{}{}", list.start.saturating_add(n as u64), delim as char)
            }
        };
        let width = (0..list.items.len())
            .map(|n| marker(n, list.items[n].task).chars().count())
            .max()
            .unwrap_or(1);
        let rest = " ".repeat(width + 1);
        for (n, item) in list.items.iter().enumerate() {
            if n > 0 && list.loose {
                self.out.blank();
            }
            let first = format!("{:>width$} ", marker(n, item.task));
            self.out
                .push_prefix(self.paint, Slot::Bullet, &first, &rest);
            if item.blocks.is_empty() {
                let line = self.out.begin();
                self.out.push(line.trim_end().to_owned());
            } else {
                self.blocks(&item.blocks, !list.loose);
            }
            self.out.pop_prefix();
        }
    }
}
