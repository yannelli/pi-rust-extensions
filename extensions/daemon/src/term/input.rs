//! Keys in raw terminal input: the detach key in its legacy, kitty, and `modifyOtherKeys`
//! encodings, and a splitter that cuts a read into single keys.

/// A `ctrl+<key>` that detaches an attached terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DetachKey {
    /// The code point of the key without Ctrl, such as `\` (92).
    code: u32,
    /// The byte a terminal sends without extended keyboard modes.
    legacy: u8,
}

impl DetachKey {
    /// Parses `ctrl+\`, `ctrl+]`, `ctrl+^`, `ctrl+_`, or `ctrl+<letter>`.
    pub fn parse(spec: &str) -> Result<DetachKey, String> {
        let lower = spec.trim().to_ascii_lowercase();
        let Some(key) = lower.strip_prefix("ctrl+") else {
            return Err(format!("{spec:?} is not ctrl+<key>"));
        };
        let mut chars = key.chars();
        let (Some(c), None) = (chars.next(), chars.next()) else {
            return Err(format!("{spec:?} names more than one key"));
        };
        let legacy = match c {
            'a'..='z' => c as u8 - b'a' + 1,
            '\\' => 0x1c,
            ']' => 0x1d,
            '^' => 0x1e,
            '_' => 0x1f,
            _ => {
                return Err(format!(
                    "ctrl+{c} cannot detach; use ctrl+\\, ctrl+], or ctrl+<letter>"
                ));
            }
        };
        if matches!(c, 'c' | 'd' | 'i' | 'j' | 'm' | 'h') {
            return Err(format!("ctrl+{c} is a key pi needs"));
        }
        Ok(DetachKey {
            code: c as u32,
            legacy,
        })
    }

    pub fn label(&self) -> String {
        format!("ctrl+{}", char::from_u32(self.code).unwrap_or('?'))
    }

    /// The byte range of the first detach key press in `data`.
    pub fn find(&self, data: &[u8]) -> Option<(usize, usize)> {
        let mut i = 0;
        while i < data.len() {
            if data[i] == self.legacy {
                return Some((i, i + 1));
            }
            if data[i] == 0x1b && data.get(i + 1) == Some(&b'[') {
                let start = i;
                let mut j = i + 2;
                while j < data.len() && !(0x40..=0x7e).contains(&data[j]) {
                    j += 1;
                }
                if j >= data.len() {
                    return None;
                }
                if self.is_csi_press(&data[i + 2..j], data[j]) {
                    return Some((start, j + 1));
                }
                i = j + 1;
                continue;
            }
            i += 1;
        }
        None
    }

    fn is_csi_press(&self, params: &[u8], last: u8) -> bool {
        let Ok(text) = std::str::from_utf8(params) else {
            return false;
        };
        let fields: Vec<&str> = text.split(';').collect();
        let sub = |field: Option<&&str>, index: usize| -> Option<u32> {
            field?.split(':').nth(index).and_then(|v| v.parse().ok())
        };
        match last {
            // kitty: CSI code[:alternates] ; modifiers[:event] u
            b'u' => {
                let ctrl_only = sub(fields.get(1), 0) == Some(5);
                let event = sub(fields.get(1), 1).unwrap_or(1);
                sub(fields.first(), 0) == Some(self.code) && ctrl_only && event != 3
            }
            // modifyOtherKeys: CSI 27 ; modifiers ; code ~
            b'~' => {
                sub(fields.first(), 0) == Some(27)
                    && sub(fields.get(1), 0) == Some(5)
                    && sub(fields.get(2), 0) == Some(self.code)
            }
            _ => false,
        }
    }
}

/// Cuts raw input into keys: escape sequences, Alt+key pairs, a bracketed paste, or single UTF-8
/// characters. An unfinished escape sequence at the end stays one key.
pub fn split_keys(data: &str) -> Vec<String> {
    const PASTE_START: &str = "\x1b[200~";
    const PASTE_END: &str = "\x1b[201~";
    let mut keys = Vec::new();
    let mut rest = data;
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix(PASTE_START) {
            let (paste, tail) = match after.find(PASTE_END) {
                Some(end) => (&after[..end], &after[end + PASTE_END.len()..]),
                None => (after, ""),
            };
            keys.push(paste.replace(['\r', '\n'], " "));
            rest = tail;
            continue;
        }
        let len = key_len(rest);
        keys.push(rest[..len].to_owned());
        rest = &rest[len..];
    }
    keys
}

fn key_len(text: &str) -> usize {
    let bytes = text.as_bytes();
    if bytes[0] != 0x1b || bytes.len() == 1 {
        return text.chars().next().map_or(1, char::len_utf8);
    }
    match bytes[1] {
        b'[' => {
            let mut i = 2;
            while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                i += 1;
            }
            (i + 1).min(bytes.len())
        }
        b'O' => 3.min(bytes.len()),
        _ => 1 + text[1..].chars().next().map_or(0, char::len_utf8),
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;
