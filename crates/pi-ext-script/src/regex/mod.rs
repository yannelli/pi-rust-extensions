//! Small backtracking regex engine (JavaScript syntax subset) with a step budget.

mod parse;
mod vm;

/// Byte ranges of the whole match (index 0) and each capture group.
pub type Captures = Vec<Option<(usize, usize)>>;

#[derive(Debug)]
pub struct Regex {
    prog: vm::Prog,
    source: String,
    flags: String,
    global: bool,
}

const BASE_BUDGET: u64 = 100_000;
const BUDGET_PER_BYTE: u64 = 20;

impl Regex {
    pub fn new(pattern: &str) -> Result<Regex, String> {
        Regex::with_flags(pattern, "")
    }

    /// Flags: `g`, `i`, `m`, `s` are honored; `u`, `y`, `d` are accepted and ignored.
    pub fn with_flags(pattern: &str, flags: &str) -> Result<Regex, String> {
        let mut seen = String::new();
        for f in flags.chars() {
            if !"gimsuyd".contains(f) || seen.contains(f) {
                return Err(format!("invalid regex flag '{f}'"));
            }
            seen.push(f);
        }
        let parsed = parse::parse(pattern)?;
        let vm_flags = vm::Flags {
            icase: seen.contains('i'),
            multiline: seen.contains('m'),
            dotall: seen.contains('s'),
        };
        let prog = vm::compile(&parsed.node, parsed.groups, vm_flags)?;
        Ok(Regex {
            prog,
            source: pattern.to_string(),
            global: seen.contains('g'),
            flags: seen,
        })
    }

    pub fn is_match(&self, s: &str) -> bool {
        self.find(s).is_some()
    }

    /// Byte range of the first match. A pattern that exhausts its step budget reports no match.
    pub fn find(&self, s: &str) -> Option<(usize, usize)> {
        match self.captures_at(s, 0) {
            Ok(Some(caps)) => caps.first().copied().flatten(),
            _ => None,
        }
    }

    /// First match at or after byte offset `start`; `Err` when the step budget runs out.
    pub fn captures_at(&self, s: &str, start: usize) -> Result<Option<Captures>, String> {
        let mut budget = BASE_BUDGET.saturating_add(BUDGET_PER_BYTE.saturating_mul(s.len() as u64));
        let mut slots = vec![None; self.prog.slots];
        let mut pos = start;
        while pos <= s.len() {
            if s.is_char_boundary(pos) {
                slots.iter_mut().for_each(|slot| *slot = None);
                match self.prog.run(s, pos, &mut slots, &mut budget) {
                    Ok(true) => {
                        let caps = slots
                            .chunks(2)
                            .map(|pair| match pair {
                                [Some(a), Some(b)] => Some((*a, *b)),
                                _ => None,
                            })
                            .collect();
                        return Ok(Some(caps));
                    }
                    Ok(false) => {}
                    Err(vm::Exhausted) => return Err("regex is too complex for this input".into()),
                }
            }
            pos += 1;
        }
        Ok(None)
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn flags(&self) -> &str {
        &self.flags
    }

    pub fn is_global(&self) -> bool {
        self.global
    }
}

#[cfg(test)]
mod tests {
    use super::Regex;

    fn m(p: &str, s: &str) -> Option<(usize, usize)> {
        Regex::new(p).unwrap().find(s)
    }

    #[test]
    fn basics() {
        assert_eq!(m("abc", "xxabcx"), Some((2, 5)));
        assert_eq!(m("^abc$", "abc"), Some((0, 3)));
        assert_eq!(m("^abc$", "abcd"), None);
        assert_eq!(m("a|bc", "xbc"), Some((1, 3)));
        assert_eq!(m("a.c", "a\nc"), None);
        assert!(Regex::with_flags("a.c", "s").unwrap().is_match("a\nc"));
        assert_eq!(m("a+?", "aaa"), Some((0, 1)));
        assert_eq!(m("a{2,3}", "aaaa"), Some((0, 3)));
        assert_eq!(m("a{2}", "a"), None);
        assert_eq!(m("x{", "x{"), Some((0, 2)));
        assert_eq!(m("[^a-c]+", "abcdef"), Some((3, 6)));
        assert_eq!(m(r"\d+\.\d+", "v 12.50"), Some((2, 7)));
        assert_eq!(m(r"\bfoo\b", "a foo b"), Some((2, 5)));
        assert_eq!(m(r"\bfoo\b", "afoob"), None);
        assert_eq!(m("(a*)*b", "aaab"), Some((0, 4)));
        assert_eq!(m("(?=.*\\d)\\w+", "ab1"), Some((0, 3)));
        assert_eq!(m("(?!a)\\w", "ab"), Some((1, 2)));
        assert!(Regex::with_flags("ABC", "i").unwrap().is_match("xabcx"));
        assert!(Regex::with_flags("[A-C]+", "i").unwrap().is_match("b"));
        assert!(Regex::with_flags("^b", "m").unwrap().is_match("a\nb"));
        assert!(!Regex::new("^b").unwrap().is_match("a\nb"));
    }

    #[test]
    fn errors() {
        for bad in ["(", ")", "[a", "*a", "a{3,2}", "\\1", "(?<=a)b", "a**"] {
            assert!(Regex::new(bad).is_err(), "{bad}");
        }
        assert!(Regex::with_flags("a", "q").is_err());
    }

    #[test]
    fn catastrophic_backtracking_terminates() {
        let re = Regex::new("(a+)+$").unwrap();
        let input = format!("{}!", "a".repeat(40));
        assert!(re.captures_at(&input, 0).is_err());
        assert!(!re.is_match(&input));
    }
}
