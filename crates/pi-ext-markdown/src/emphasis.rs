//! Matches emphasis delimiter runs with CommonMark's delimiter stack.

#[derive(Debug, Clone, Copy)]
pub(crate) enum Piece {
    /// A byte range of the parser's text buffer.
    Text {
        start: usize,
        end: usize,
        flags: u8,
    },
    Delim(Delim),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Delim {
    pub(crate) byte: u8,
    /// Characters not yet used by a match; leftovers render literally.
    pub(crate) count: usize,
    pub(crate) orig: usize,
    pub(crate) open: bool,
    pub(crate) close: bool,
    pub(crate) flags: u8,
}

/// Indexes of the dynamic styles in a [`Match`].
pub(crate) const ITALIC: usize = 0;
pub(crate) const BOLD: usize = 1;
pub(crate) const STRIKE: usize = 2;

/// Pieces strictly between `opener` and `closer` get the `style`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Match {
    pub(crate) opener: usize,
    pub(crate) closer: usize,
    pub(crate) style: usize,
}

/// Whether a run of `byte` between `before` and `after` can open and close emphasis.
pub(crate) fn flanking(byte: u8, before: Option<char>, after: Option<char>) -> (bool, bool) {
    let space = |c: Option<char>| c.is_none_or(char::is_whitespace);
    let punct = |c: Option<char>| c.is_some_and(is_punctuation);
    let left = !space(after) && (!punct(after) || space(before) || punct(before));
    let right = !space(before) && (!punct(before) || space(after) || punct(after));
    if byte == b'_' {
        (
            left && (!right || punct(before)),
            right && (!left || punct(after)),
        )
    } else {
        (left, right)
    }
}

fn is_punctuation(c: char) -> bool {
    c.is_ascii_punctuation() || (!c.is_ascii() && !c.is_alphanumeric() && !c.is_whitespace())
}

fn delim(pieces: &[Piece], index: usize) -> Option<Delim> {
    match pieces[index] {
        Piece::Delim(d) => Some(d),
        Piece::Text { .. } => None,
    }
}

fn take(pieces: &mut [Piece], index: usize, used: usize) {
    if let Piece::Delim(d) = &mut pieces[index] {
        d.count -= used;
    }
}

fn can_match(opener: &Delim, closer: &Delim) -> bool {
    if opener.byte != closer.byte || !opener.open || opener.count == 0 {
        return false;
    }
    let odd = (opener.close || closer.open)
        && (opener.orig + closer.orig).is_multiple_of(3)
        && !(opener.orig.is_multiple_of(3) && closer.orig.is_multiple_of(3));
    closer.byte == b'~' || !odd
}

fn bottom_key(closer: &Delim) -> usize {
    let byte = match closer.byte {
        b'*' => 0,
        b'_' => 1,
        _ => 2,
    };
    byte * 6 + usize::from(closer.open) * 3 + closer.orig % 3
}

pub(crate) fn resolve(pieces: &mut [Piece], stack: &mut Vec<usize>, matches: &mut Vec<Match>) {
    stack.clear();
    let mut bottoms = [0usize; 18];
    for c in 0..pieces.len() {
        let Some(first) = delim(pieces, c) else {
            continue;
        };
        if first.close {
            let key = bottom_key(&first);
            while let Some(closer) = delim(pieces, c) {
                let floor = bottoms[key].min(stack.len());
                let found = (floor..stack.len()).rev().find_map(|s| {
                    delim(pieces, stack[s])
                        .filter(|o| can_match(o, &closer))
                        .map(|o| (s, o))
                });
                let Some((s, opener)) = found else {
                    bottoms[key] = stack.len();
                    break;
                };
                let o = stack[s];
                let used = if closer.byte == b'~' || (opener.count >= 2 && closer.count >= 2) {
                    2.min(opener.count).min(closer.count)
                } else {
                    1
                };
                let style = match (closer.byte, used) {
                    (b'~', _) => STRIKE,
                    (_, 2) => BOLD,
                    _ => ITALIC,
                };
                take(pieces, o, used);
                take(pieces, c, used);
                matches.push(Match {
                    opener: o,
                    closer: c,
                    style,
                });
                stack.truncate(s + 1);
                if opener.count == used {
                    stack.pop();
                }
                for bottom in &mut bottoms {
                    *bottom = (*bottom).min(stack.len());
                }
                if closer.count == used {
                    break;
                }
            }
        }
        if delim(pieces, c).is_some_and(|d| d.open && d.count > 0) {
            stack.push(c);
        }
    }
}
