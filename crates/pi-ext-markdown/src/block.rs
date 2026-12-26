//! Block structure: splits lines into blocks, parsing container contents recursively.

use crate::line::{self, Fence, Kind, Marker};
use crate::table::{self, Table};

#[derive(Debug)]
pub(crate) enum Block<'a> {
    Paragraph(Vec<&'a str>),
    Heading(Vec<&'a str>),
    Code { info: &'a str, lines: Vec<&'a str> },
    Html(Vec<&'a str>),
    Quote(Vec<Block<'a>>),
    List(List<'a>),
    Rule,
    Table(Table<'a>),
}

#[derive(Debug)]
pub(crate) struct List<'a> {
    pub(crate) kind: Kind,
    pub(crate) start: u64,
    pub(crate) loose: bool,
    pub(crate) items: Vec<Item<'a>>,
}

#[derive(Debug)]
pub(crate) struct Item<'a> {
    pub(crate) task: Option<bool>,
    pub(crate) blocks: Vec<Block<'a>>,
}

/// Containers nested deeper than this parse as paragraphs, bounding recursion.
const MAX_DEPTH: usize = 32;

pub(crate) fn parse<'a>(lines: &[&'a str]) -> Vec<Block<'a>> {
    parse_nested(lines, 0)
}

fn parse_nested<'a>(lines: &[&'a str], depth: usize) -> Vec<Block<'a>> {
    let nest = depth < MAX_DEPTH;
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let line = lines[i];
        i = if line::is_blank(line) {
            i + 1
        } else if let Some(fence) = line::fence_open(line) {
            fenced(lines, i, fence, &mut blocks)
        } else if let Some(text) = line::atx(line) {
            blocks.push(Block::Heading(vec![text]));
            i + 1
        } else if line::is_rule(line) {
            blocks.push(Block::Rule);
            i + 1
        } else if nest && line::quote(line).is_some() {
            quote(lines, i, depth, &mut blocks)
        } else if let Some(marker) = line::list_marker(line).filter(|_| nest) {
            list(lines, i, marker, depth, &mut blocks)
        } else if line::indent(line).0 >= 4 {
            indented(lines, i, &mut blocks)
        } else if line::html_start(line) {
            html(lines, i, &mut blocks)
        } else if let Some(aligns) = table::delimiter_after(lines, i) {
            table::parse(lines, i, aligns, &mut blocks)
        } else {
            paragraph(lines, i, &mut blocks)
        };
    }
    blocks
}

fn fenced<'a>(
    lines: &[&'a str],
    start: usize,
    fence: Fence<'a>,
    blocks: &mut Vec<Block<'a>>,
) -> usize {
    let mut body = Vec::new();
    let mut i = start + 1;
    while i < lines.len() {
        let line = lines[i];
        i += 1;
        if line::fence_close(line, &fence) {
            break;
        }
        body.push(line::strip_cols(line, fence.indent));
    }
    blocks.push(Block::Code {
        info: fence.info,
        lines: body,
    });
    i
}

fn indented<'a>(lines: &[&'a str], start: usize, blocks: &mut Vec<Block<'a>>) -> usize {
    let mut body = Vec::new();
    let mut i = start;
    while i < lines.len() && (line::is_blank(lines[i]) || line::indent(lines[i]).0 >= 4) {
        body.push(line::strip_cols(lines[i], 4));
        i += 1;
    }
    while body.last().is_some_and(|l| line::is_blank(l)) {
        body.pop();
    }
    blocks.push(Block::Code {
        info: "",
        lines: body,
    });
    i
}

fn html<'a>(lines: &[&'a str], start: usize, blocks: &mut Vec<Block<'a>>) -> usize {
    let end = (start..lines.len())
        .find(|&i| line::is_blank(lines[i]))
        .unwrap_or(lines.len());
    blocks.push(Block::Html(lines[start..end].to_vec()));
    end
}

fn paragraph<'a>(lines: &[&'a str], start: usize, blocks: &mut Vec<Block<'a>>) -> usize {
    let mut end = start + 1;
    while end < lines.len() {
        let line = lines[end];
        if line::is_blank(line) {
            break;
        }
        if line::setext(line) {
            blocks.push(Block::Heading(lines[start..end].to_vec()));
            return end + 1;
        }
        if line::interrupts(line) || table::delimiter_after(lines, end).is_some() {
            break;
        }
        end += 1;
    }
    blocks.push(Block::Paragraph(lines[start..end].to_vec()));
    end
}

/// Whether `line` continues the paragraph that ends `content` without a marker.
fn lazy(content: &[&str], line: &str) -> bool {
    content.last().is_some_and(|last| !line::is_blank(last)) && !line::interrupts(line)
}

fn quote<'a>(lines: &[&'a str], start: usize, depth: usize, blocks: &mut Vec<Block<'a>>) -> usize {
    let mut content = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let line = lines[i];
        if let Some(rest) = line::quote(line) {
            content.push(rest);
        } else if !line::is_blank(line) && lazy(&content, line) {
            content.push(line);
        } else {
            break;
        }
        i += 1;
    }
    blocks.push(Block::Quote(parse_nested(&content, depth + 1)));
    i
}

fn list<'a>(
    lines: &[&'a str],
    start: usize,
    first: Marker<'a>,
    depth: usize,
    blocks: &mut Vec<Block<'a>>,
) -> usize {
    let mut items = Vec::new();
    let mut loose = false;
    let mut i = start;
    let mut marker = first;
    loop {
        let (task, text) = task(marker.rest);
        let mut content = vec![text];
        let mut j = i + 1;
        while j < lines.len() {
            let line = lines[j];
            if line::is_blank(line) {
                let next = (j..lines.len()).find(|&k| !line::is_blank(lines[k]));
                match next {
                    Some(k) if line::indent(lines[k]).0 >= marker.content_indent => {
                        content.extend(std::iter::repeat_n("", k - j));
                        loose |= content.len() > 1;
                        j = k;
                        continue;
                    }
                    _ => break,
                }
            }
            let cols = line::indent(line).0;
            if cols >= marker.content_indent {
                content.push(line::strip_cols(line, marker.content_indent));
            } else if cols > marker.indent && line::list_marker(line).is_some() {
                content.push(line::strip_cols(line, cols));
            } else if lazy(&content, line) && line::list_marker(line).is_none() {
                content.push(line.trim_start());
            } else {
                break;
            }
            j += 1;
        }
        items.push(Item {
            task,
            blocks: parse_nested(&content, depth + 1),
        });
        let gap = (j..lines.len()).find(|&k| !line::is_blank(lines[k]));
        let next = gap.and_then(|k| line::list_marker(lines[k]).map(|m| (k, m)));
        match next {
            Some((k, m)) if m.kind == first.kind && !line::is_rule(lines[k]) => {
                loose |= k > j;
                i = k;
                marker = m;
            }
            _ => {
                i = j;
                break;
            }
        }
    }
    blocks.push(Block::List(List {
        kind: first.kind,
        start: first.number,
        loose,
        items,
    }));
    i
}

fn task(text: &str) -> (Option<bool>, &str) {
    let checked = match text.get(..3) {
        Some("[ ]") => false,
        Some("[x]" | "[X]") => true,
        _ => return (None, text),
    };
    let rest = &text[3..];
    match rest.strip_prefix([' ', '\t']) {
        Some(rest) => (Some(checked), rest.trim_start()),
        None if rest.is_empty() => (Some(checked), ""),
        None => (None, text),
    }
}
