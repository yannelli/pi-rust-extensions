//! Scanners for links, autolinks, and entities.

pub(crate) const ENTITIES: [(&str, &str); 6] = [
    ("&amp;", "&"),
    ("&lt;", "<"),
    ("&gt;", ">"),
    ("&quot;", "\""),
    ("&apos;", "'"),
    ("&nbsp;", "\u{a0}"),
];

/// Bounds the bracket scan of each `[` so unmatched brackets stay linear in practice.
const MAX_LABEL: usize = 4096;

pub(crate) fn is_autolink(text: &str) -> bool {
    if let Some((scheme, rest)) = text.split_once(':') {
        let mut chars = scheme.chars();
        let valid = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '.' | '-'));
        return valid && (2..=32).contains(&scheme.len()) && !rest.is_empty();
    }
    text.split_once('@')
        .is_some_and(|(user, domain)| !user.is_empty() && domain.contains('.'))
}

pub(crate) fn numeric_entity(text: &str) -> Option<(char, usize)> {
    let digits = text.strip_prefix("&#")?;
    let (radix, digits, prefix) = match digits.strip_prefix(['x', 'X']) {
        Some(hex) => (16, hex, 3),
        None => (10, digits, 2),
    };
    let len = digits.bytes().take_while(|b| b.is_ascii_hexdigit()).count();
    if len == 0 || len > 7 || digits.as_bytes().get(len) != Some(&b';') {
        return None;
    }
    let code = u32::from_str_radix(&digits[..len], radix).ok()?;
    let value = char::from_u32(code)
        .filter(|&c| c != '\0')
        .unwrap_or('\u{fffd}');
    Some((value, prefix + len + 1))
}

pub(crate) struct LinkParts {
    pub(crate) label: (usize, usize),
    pub(crate) url: (usize, usize),
    pub(crate) end: usize,
}

/// `[label](url "title")` starting at the `[` at `open`.
pub(crate) fn link(src: &str, open: usize) -> Option<LinkParts> {
    let bytes = src.as_bytes();
    let limit = (open + MAX_LABEL).min(bytes.len());
    let mut depth = 0;
    let mut j = open;
    let label_end = loop {
        match *bytes.get(j).filter(|_| j < limit)? {
            b'\\' => j += 1,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    break j;
                }
            }
            _ => {}
        }
        j += 1;
    };
    if bytes.get(label_end + 1) != Some(&b'(') {
        return None;
    }
    let is_space = |b: u8| b == b' ' || b == b'\n';
    let mut k = label_end + 2;
    while bytes.get(k).is_some_and(|&b| is_space(b)) {
        k += 1;
    }
    let url = if bytes.get(k) == Some(&b'<') {
        let start = k + 1;
        let close = start + src[start..].find(['>', '\n'])?;
        if bytes[close] != b'>' {
            return None;
        }
        k = close + 1;
        (start, close)
    } else {
        let start = k;
        let mut parens = 0;
        while let Some(&b) = bytes.get(k) {
            match b {
                b'\\' => k += 1,
                b'(' => parens += 1,
                b')' if parens == 0 => break,
                b')' => parens -= 1,
                b if b <= b' ' => break,
                _ => {}
            }
            k += 1;
        }
        (start, k.min(bytes.len()))
    };
    while bytes.get(k).is_some_and(|&b| is_space(b)) {
        k += 1;
    }
    if let Some(&quote @ (b'"' | b'\'' | b'(')) = bytes.get(k) {
        let close = if quote == b'(' { b')' } else { quote };
        k += 1 + bytes.get(k + 1..)?.iter().position(|&b| b == close)? + 1;
        while bytes.get(k).is_some_and(|&b| is_space(b)) {
            k += 1;
        }
    }
    (bytes.get(k) == Some(&b')')).then_some(LinkParts {
        label: (open + 1, label_end),
        url,
        end: k + 1,
    })
}

pub(crate) fn run_len(src: &str, i: usize, byte: u8) -> usize {
    src.as_bytes()[i..]
        .iter()
        .take_while(|&&b| b == byte)
        .count()
}

pub(crate) fn skip_spaces(src: &str, mut i: usize) -> usize {
    while src.as_bytes().get(i) == Some(&b' ') {
        i += 1;
    }
    i
}
