//! GFM tables: boxed when they fit, otherwise one `header: value` line per cell.

use crate::block::Block;
use crate::line;
use crate::paint::{BOLD, Slot};
use crate::render::Renderer;
use crate::wrap::{self, Styled};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug)]
pub(crate) struct Table<'a> {
    aligns: Vec<Align>,
    header: Vec<&'a str>,
    rows: Vec<Vec<&'a str>>,
}

/// The alignments when `lines[i]` is a table header followed by its delimiter row.
pub(crate) fn delimiter_after(lines: &[&str], i: usize) -> Option<Vec<Align>> {
    let header = lines[i];
    let delimiter = lines.get(i + 1)?;
    if !header.contains('|') || !delimiter.contains('|') || line::indent(header).0 > 3 {
        return None;
    }
    let aligns = split_cells(delimiter)
        .iter()
        .map(|cell| {
            let left = cell.starts_with(':');
            let right = cell.ends_with(':');
            let dashes = cell.trim_matches(':');
            if dashes.is_empty() || !dashes.bytes().all(|b| b == b'-') {
                return None;
            }
            Some(match (left, right) {
                (true, true) => Align::Center,
                (false, true) => Align::Right,
                _ => Align::Left,
            })
        })
        .collect::<Option<Vec<_>>>()?;
    (aligns.len() == split_cells(header).len()).then_some(aligns)
}

pub(crate) fn parse<'a>(
    lines: &[&'a str],
    start: usize,
    aligns: Vec<Align>,
    blocks: &mut Vec<Block<'a>>,
) -> usize {
    let mut i = start + 2;
    let mut rows = Vec::new();
    while i < lines.len() && lines[i].contains('|') && !line::is_blank(lines[i]) {
        rows.push(split_cells(lines[i]));
        i += 1;
    }
    blocks.push(Block::Table(Table {
        aligns,
        header: split_cells(lines[start]),
        rows,
    }));
    i
}

/// Cells between unescaped pipes, trimmed, without the outer pipes.
fn split_cells(row: &str) -> Vec<&str> {
    let mut row = row.trim();
    row = row.strip_prefix('|').unwrap_or(row);
    if row.ends_with('|') && !row.ends_with("\\|") {
        row = &row[..row.len() - 1];
    }
    let mut cells = Vec::new();
    let mut start = 0;
    let bytes = row.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'|' => {
                cells.push(row[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    cells.push(row[start.min(row.len())..].trim());
    cells
}

pub(crate) fn render(r: &mut Renderer, table: &Table) {
    let cols = table.aligns.len();
    let mut cells: Vec<Styled> = Vec::with_capacity(cols * (table.rows.len() + 1));
    for (n, row) in std::iter::once(&table.header)
        .chain(&table.rows)
        .enumerate()
    {
        let base = if n == 0 { BOLD } else { 0 };
        for c in 0..cols {
            let mut cell = Styled::default();
            let src = row.get(c).copied().unwrap_or("");
            // GFM unescapes pipes before inline parsing, so `\|` is a pipe even in code.
            if src.contains("\\|") {
                r.inline.parse(&src.replace("\\|", "|"), base, &mut cell);
            } else {
                r.inline.parse(src, base, &mut cell);
            }
            cells.push(cell);
        }
    }
    let widths: Vec<usize> = (0..cols)
        .map(|c| {
            cells
                .iter()
                .skip(c)
                .step_by(cols)
                .map(Styled::width)
                .max()
                .unwrap_or(0)
                .max(1)
        })
        .collect();
    let total = widths.iter().sum::<usize>() + 3 * cols + 1;
    if total <= r.out.content_width() {
        boxed(r, &table.aligns, &cells, &widths);
    } else {
        stacked(r, &cells, cols);
    }
}

fn boxed(r: &mut Renderer, aligns: &[Align], cells: &[Styled], widths: &[usize]) {
    let border = |r: &mut Renderer, left: &str, mid: &str, right: &str| {
        let mut line = r.out.begin();
        r.paint.open(&mut line, Slot::TableBorder);
        line.push_str(left);
        for (c, width) in widths.iter().enumerate() {
            if c > 0 {
                line.push_str(mid);
            }
            line.extend(std::iter::repeat_n('─', width + 2));
        }
        line.push_str(right);
        r.paint.close(&mut line, Slot::TableBorder);
        r.out.push(line);
    };
    border(r, "┌", "┬", "┐");
    for (n, row) in cells.chunks(widths.len()).enumerate() {
        if n == 1 {
            border(r, "├", "┼", "┤");
        }
        let mut line = r.out.begin();
        r.paint.paint(&mut line, Slot::TableBorder, "│");
        for ((cell, &width), align) in row.iter().zip(widths).zip(aligns) {
            let pad = width - cell.width();
            let left = match align {
                Align::Left => 0,
                Align::Center => pad / 2,
                Align::Right => pad,
            };
            line.extend(std::iter::repeat_n(' ', left + 1));
            wrap::paint_styled(&mut line, cell, r.paint);
            line.extend(std::iter::repeat_n(' ', pad - left + 1));
            r.paint.paint(&mut line, Slot::TableBorder, "│");
        }
        r.out.push(line);
    }
    border(r, "└", "┴", "┘");
}

fn stacked(r: &mut Renderer, cells: &[Styled], cols: usize) {
    let (header, body) = cells.split_at(cols);
    if body.is_empty() {
        for cell in header {
            r.wrap(cell);
        }
        return;
    }
    let mut entry = Styled::default();
    for (n, row) in body.chunks(cols).enumerate() {
        if n > 0 {
            r.out.blank();
        }
        for (key, value) in header.iter().zip(row) {
            entry.clear();
            entry.append(key);
            entry.push(":", BOLD);
            entry.push(" ", 0);
            entry.append(value);
            r.wrap(&entry);
        }
    }
}
