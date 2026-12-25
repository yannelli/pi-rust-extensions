use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Syntax,
    Runtime,
    Thrown,
    Limit,
    Host,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ScriptError {
    pub message: String,
    pub line: u32,
    pub column: u32,
    pub kind: ErrorKind,
}

impl ScriptError {
    pub(crate) fn new(kind: ErrorKind, message: impl Into<String>, pos: Pos) -> ScriptError {
        ScriptError {
            message: message.into(),
            line: pos.line,
            column: pos.col,
            kind,
        }
    }
}

impl fmt::Display for ScriptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.line, self.column, self.message)
    }
}

impl std::error::Error for ScriptError {}

/// 1-based source position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Pos {
    pub line: u32,
    pub col: u32,
}

/// Bytes of native stack that parsing or evaluation may use before failing with a limit error.
pub(crate) const STACK_BUDGET: usize = 1024 * 1024;

/// Approximate address of the current stack frame, used to bound recursion.
#[inline(always)]
pub(crate) fn stack_address() -> usize {
    let marker = 0u8;
    std::hint::black_box(&marker) as *const u8 as usize
}
