//! A text field of one or more lines.

use pi_ext_sdk::Key;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Field {
    pub text: String,
    /// Cursor position in characters.
    pub cursor: usize,
}

impl Field {
    pub fn with(text: &str) -> Field {
        Field {
            text: text.to_owned(),
            cursor: text.chars().count(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Empties the field and returns its text.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        std::mem::take(&mut self.text)
    }

    /// Edits the field; false for keys it does not use.
    pub fn key(&mut self, key: &Key) -> bool {
        let len = self.text.chars().count();
        match key {
            Key::Char(c) => self.insert(&c.to_string()),
            Key::Text(text) => self.insert(&text.replace("\r\n", "\n").replace('\r', "\n")),
            Key::Backspace if self.cursor > 0 => {
                self.remove(self.cursor - 1);
                self.cursor -= 1;
            }
            Key::Delete if self.cursor < len => self.remove(self.cursor),
            Key::Left => self.cursor = self.cursor.saturating_sub(1),
            Key::Right => self.cursor = (self.cursor + 1).min(len),
            Key::Home | Key::Ctrl('a') => self.cursor = 0,
            Key::End | Key::Ctrl('e') => self.cursor = len,
            Key::Ctrl('u') => {
                self.text = self.text.chars().skip(self.cursor).collect();
                self.cursor = 0;
            }
            Key::Ctrl('w') => {
                let chars: Vec<char> = self.text.chars().collect();
                let mut start = self.cursor;
                while start > 0 && chars[start - 1].is_whitespace() {
                    start -= 1;
                }
                while start > 0 && !chars[start - 1].is_whitespace() {
                    start -= 1;
                }
                self.text = chars[..start].iter().chain(&chars[self.cursor..]).collect();
                self.cursor = start;
            }
            Key::Backspace | Key::Delete => {}
            _ => return false,
        }
        true
    }

    pub fn insert(&mut self, text: &str) {
        let at = self.byte(self.cursor);
        self.text.insert_str(at, text);
        self.cursor += text.chars().count();
    }

    /// The text cut into lines of at most `width` characters, with the cursor drawn in reverse
    /// when `focused`, and the line that holds it.
    pub fn lines(&self, width: usize, focused: bool) -> (Vec<String>, usize) {
        let width = width.max(4);
        let mut lines = vec![String::new()];
        let mut columns = 0;
        let mut cursor_line = 0;
        let chars = self.text.chars().map(Some).chain(std::iter::once(None));
        for (index, c) in chars.enumerate() {
            let shown = match c {
                Some('\n') | None => ' ',
                Some('\t') => ' ',
                Some(c) => c,
            };
            let wide = pi_ext_sdk::style::visible_width(shown.encode_utf8(&mut [0; 4]));
            if columns + wide > width {
                lines.push(String::new());
                columns = 0;
            }
            let line = lines.last_mut().expect("one line");
            if focused && index == self.cursor {
                line.push_str(&format!("\x1b[7m{shown}\x1b[27m"));
                cursor_line = lines.len() - 1;
            } else if c.is_some_and(|c| c != '\n') {
                line.push(shown);
            }
            columns += wide;
            if c == Some('\n') {
                lines.push(String::new());
                columns = 0;
            }
        }
        (lines, cursor_line)
    }

    fn remove(&mut self, index: usize) {
        let at = self.byte(index);
        self.text.remove(at);
    }

    fn byte(&self, index: usize) -> usize {
        self.text
            .char_indices()
            .nth(index)
            .map_or(self.text.len(), |(i, _)| i)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(keys: &[Key]) -> Field {
        let mut field = Field::default();
        for key in keys {
            field.key(key);
        }
        field
    }

    #[test]
    fn edits_at_the_cursor() {
        let mut field = typed(&[Key::Text("fix the tests".into()), Key::Ctrl('w')]);
        assert_eq!(field.text, "fix the ");
        for key in [Key::Home, Key::Delete, Key::Char('F'), Key::End] {
            field.key(&key);
        }
        assert_eq!((field.text.as_str(), field.cursor), ("Fix the ", 8));
        field.key(&Key::Ctrl('u'));
        assert!(field.is_empty());
        assert!(!field.key(&Key::Up));
    }

    #[test]
    fn a_paste_keeps_its_lines_and_long_lines_wrap() {
        let field = typed(&[Key::Text("one\r\ntwo three".into())]);
        assert_eq!(field.text, "one\ntwo three");
        let (lines, at) = field.lines(6, false);
        assert_eq!(lines, ["one", "two th", "ree"]);
        assert_eq!(at, 0, "an unfocused field has no cursor line");
        let (lines, at) = field.lines(20, true);
        assert_eq!(at, 1);
        assert!(lines[1].ends_with("\x1b[7m \x1b[27m"), "{lines:?}");
    }
}
