//! Classifies single lines: which block, if any, each one starts.

/// Columns of leading whitespace (tabs stop every 4) and the byte offset after it.
pub(crate) fn indent(line: &str) -> (usize, usize) {
    let mut cols = 0;
    for (i, b) in line.bytes().enumerate() {
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4 - cols % 4,
            _ => return (cols, i),
        }
    }
    (cols, line.len())
}

/// `line` without up to `n` columns of leading whitespace.
pub(crate) fn strip_cols(line: &str, n: usize) -> &str {
    let mut cols = 0;
    for (i, b) in line.bytes().enumerate() {
        if cols >= n {
            return &line[i..];
        }
        match b {
            b' ' => cols += 1,
            b'\t' => cols += 4 - cols % 4,
            _ => return &line[i..],
        }
    }
    ""
}

pub(crate) fn is_blank(line: &str) -> bool {
    line.bytes().all(|b| b == b' ' || b == b'\t')
}

/// The line after its indentation, when that is at most 3 columns.
fn body(line: &str) -> Option<&str> {
    let (cols, offset) = indent(line);
    (cols < 4).then(|| &line[offset..])
}

fn run_len(text: &str, byte: u8) -> usize {
    text.bytes().take_while(|&b| b == byte).count()
}

pub(crate) fn atx(line: &str) -> Option<&str> {
    let rest = body(line)?;
    let level = run_len(rest, b'#');
    if level == 0 || level > 6 {
        return None;
    }
    let after = &rest[level..];
    if !after.is_empty() && !after.starts_with([' ', '\t']) {
        return None;
    }
    let text = after.trim();
    let unclosed = text.trim_end_matches('#');
    Some(if unclosed.is_empty() {
        ""
    } else if unclosed.ends_with([' ', '\t']) {
        unclosed.trim_end()
    } else {
        text
    })
}

pub(crate) fn setext(line: &str) -> bool {
    let Some(rest) = body(line) else {
        return false;
    };
    let rest = rest.trim_end();
    match rest.as_bytes().first() {
        Some(&b @ (b'=' | b'-')) => rest.bytes().all(|c| c == b),
        _ => false,
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Fence<'a> {
    pub(crate) indent: usize,
    pub(crate) byte: u8,
    pub(crate) len: usize,
    pub(crate) info: &'a str,
}

pub(crate) fn fence_open(line: &str) -> Option<Fence<'_>> {
    let (cols, offset) = indent(line);
    let rest = &line[offset..];
    let byte = *rest.as_bytes().first()?;
    if cols > 3 || (byte != b'`' && byte != b'~') {
        return None;
    }
    let len = run_len(rest, byte);
    let info = rest[len..].trim();
    if len < 3 || (byte == b'`' && info.contains('`')) {
        return None;
    }
    let info = info.split_whitespace().next().unwrap_or("");
    Some(Fence {
        indent: cols,
        byte,
        len,
        info,
    })
}

pub(crate) fn fence_close(line: &str, fence: &Fence) -> bool {
    body(line).is_some_and(|rest| {
        let len = run_len(rest, fence.byte);
        len >= fence.len && rest[len..].trim().is_empty()
    })
}

pub(crate) fn is_rule(line: &str) -> bool {
    let Some(rest) = body(line) else {
        return false;
    };
    let Some(&mark @ (b'-' | b'*' | b'_')) = rest.as_bytes().first() else {
        return false;
    };
    let mut count = 0;
    for b in rest.bytes() {
        match b {
            b' ' | b'\t' => {}
            b if b == mark => count += 1,
            _ => return false,
        }
    }
    count >= 3
}

pub(crate) fn quote(line: &str) -> Option<&str> {
    let rest = body(line)?.strip_prefix('>')?;
    Some(rest.strip_prefix([' ', '\t']).unwrap_or(rest))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Bullet(u8),
    Ordered(u8),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Marker<'a> {
    pub(crate) indent: usize,
    pub(crate) kind: Kind,
    pub(crate) number: u64,
    pub(crate) content_indent: usize,
    pub(crate) rest: &'a str,
}

pub(crate) fn list_marker(line: &str) -> Option<Marker<'_>> {
    let (cols, offset) = indent(line);
    let rest = &line[offset..];
    let bytes = rest.as_bytes();
    let (kind, number, len) = match *bytes.first()? {
        b @ (b'-' | b'*' | b'+') => (Kind::Bullet(b), 0, 1),
        b'0'..=b'9' => {
            let digits = bytes.iter().take_while(|b| b.is_ascii_digit()).count();
            let delim = *bytes.get(digits)?;
            if digits > 9 || (delim != b'.' && delim != b')') {
                return None;
            }
            (
                Kind::Ordered(delim),
                rest[..digits].parse().ok()?,
                digits + 1,
            )
        }
        _ => return None,
    };
    let after = &rest[len..];
    if cols > 3 || (!after.is_empty() && !after.starts_with([' ', '\t'])) {
        return None;
    }
    let marker_end = cols + len;
    let (spaces, text_offset) = indent(after);
    let (content_indent, rest) = if is_blank(after) {
        (marker_end + 1, "")
    } else if spaces >= 5 {
        (marker_end + 1, &after[1..])
    } else {
        (marker_end + spaces, &after[text_offset..])
    };
    Some(Marker {
        indent: cols,
        kind,
        number,
        content_indent,
        rest,
    })
}

pub(crate) fn html_start(line: &str) -> bool {
    let Some(rest) = body(line).and_then(|r| r.strip_prefix('<')) else {
        return false;
    };
    if rest.starts_with(['!', '?']) {
        return true;
    }
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return false;
    }
    let name = rest.bytes().take_while(u8::is_ascii_alphanumeric).count();
    matches!(
        rest.as_bytes().get(name),
        None | Some(b' ' | b'\t' | b'>' | b'/')
    )
}

/// Whether `line` starts a block that ends a paragraph without a blank line.
pub(crate) fn interrupts(line: &str) -> bool {
    fence_open(line).is_some()
        || atx(line).is_some()
        || is_rule(line)
        || quote(line).is_some()
        || html_start(line)
        || list_marker(line).is_some_and(|m| {
            !m.rest.is_empty() && (matches!(m.kind, Kind::Bullet(_)) || m.number == 1)
        })
}
