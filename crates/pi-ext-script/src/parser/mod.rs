//! Recursive-descent parser (Pratt-style for binary operators) with a nesting guard.

mod call;
mod expr;
mod literal;
mod pattern;
mod stmt;

use crate::ast::{Block, DeclKind, FnDef, Name, S, Stmt};
use crate::error::{ErrorKind, Pos, STACK_BUDGET, ScriptError, stack_address};
use crate::lexer::{Tok, Token, tokenize};
use std::rc::Rc;

const MAX_NESTING: usize = 400;

const RESERVED: &[&str] = &[
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "debugger",
    "default",
    "delete",
    "do",
    "else",
    "enum",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "let",
    "new",
    "null",
    "return",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "typeof",
    "var",
    "void",
    "while",
    "with",
    "yield",
];

pub(crate) fn parse_program(source: &str) -> Result<FnDef, ScriptError> {
    let toks = tokenize(source)?;
    let mut p = Parser {
        toks,
        i: 0,
        depth: 0,
        stack_base: stack_address(),
        vars: vec![Vec::new()],
        funcs_created: 0,
        no_in: false,
    };
    let mut stmts = Vec::new();
    while !matches!(p.peek().tok, Tok::Eof) {
        stmts.push(p.stmt()?);
    }
    Ok(FnDef {
        name: None,
        params: Vec::new(),
        rest: None,
        body: crate::ast::Body::Block(stmts),
        vars: p.vars.pop().unwrap_or_default(),
        binds_name: false,
        pos: Pos { line: 1, col: 1 },
    })
}

pub(crate) struct Parser {
    toks: Vec<Token>,
    i: usize,
    depth: usize,
    stack_base: usize,
    /// `var` names per enclosing function, innermost last.
    vars: Vec<Vec<Name>>,
    funcs_created: usize,
    no_in: bool,
}

fn describe(tok: &Tok) -> String {
    match tok {
        Tok::Num(_) => "number".into(),
        Tok::Str(_) => "string".into(),
        Tok::Ident(n) => format!("'{n}'"),
        Tok::Punct(p) => format!("'{p}'"),
        Tok::Template { .. } => "template literal".into(),
        Tok::Regex { .. } => "regular expression".into(),
        Tok::Eof => "end of input".into(),
    }
}

impl Parser {
    fn peek(&self) -> &Token {
        &self.toks[self.i.min(self.toks.len() - 1)]
    }

    fn peek_at(&self, k: usize) -> &Token {
        &self.toks[(self.i + k).min(self.toks.len() - 1)]
    }

    fn pos(&self) -> Pos {
        self.peek().pos
    }

    fn next(&mut self) -> Token {
        let t = self.peek().clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }

    fn is_p(&self, p: &str) -> bool {
        matches!(&self.peek().tok, Tok::Punct(q) if *q == p)
    }

    fn is_kw(&self, kw: &str) -> bool {
        matches!(&self.peek().tok, Tok::Ident(n) if n.as_ref() == kw)
    }

    fn eat_p(&mut self, p: &str) -> bool {
        if self.is_p(p) {
            self.next();
            true
        } else {
            false
        }
    }

    fn err_at(&self, pos: Pos, message: impl Into<String>) -> ScriptError {
        ScriptError::new(ErrorKind::Syntax, message, pos)
    }

    fn unexpected(&self) -> ScriptError {
        self.err_at(
            self.pos(),
            format!("unexpected {}", describe(&self.peek().tok)),
        )
    }

    fn expect_p(&mut self, p: &str) -> Result<(), ScriptError> {
        if self.eat_p(p) {
            Ok(())
        } else {
            Err(self.err_at(
                self.pos(),
                format!("expected '{p}' but found {}", describe(&self.peek().tok)),
            ))
        }
    }

    fn enter(&mut self) -> Result<(), ScriptError> {
        self.depth += 1;
        if self.depth > MAX_NESTING || stack_address().abs_diff(self.stack_base) > STACK_BUDGET {
            return Err(ScriptError::new(
                ErrorKind::Limit,
                "code is nested too deeply",
                self.pos(),
            ));
        }
        Ok(())
    }

    fn leave(&mut self) {
        self.depth -= 1;
    }

    fn binding_name(&mut self) -> Result<Name, ScriptError> {
        match &self.peek().tok {
            Tok::Ident(n) if !RESERVED.contains(&n.as_ref()) => {
                let n = n.clone();
                self.next();
                Ok(n)
            }
            _ => Err(self.err_at(
                self.pos(),
                format!(
                    "expected identifier but found {}",
                    describe(&self.peek().tok)
                ),
            )),
        }
    }

    /// Automatic semicolon insertion: accepts `;`, a line break, `}` or end of input.
    fn semicolon(&mut self) -> Result<(), ScriptError> {
        if self.eat_p(";")
            || self.is_p("}")
            || matches!(self.peek().tok, Tok::Eof)
            || self.peek().nl_before
        {
            return Ok(());
        }
        Err(self.unexpected())
    }

    /// Parses `(params) { body }` after the function name.
    pub(crate) fn function_rest(
        &mut self,
        name: Option<Name>,
        binds_name: bool,
        pos: Pos,
    ) -> Result<Rc<FnDef>, ScriptError> {
        let (params, rest) = self.params()?;
        self.vars.push(Vec::new());
        let body = self.block().map(|b| b.stmts);
        let vars = self.vars.pop().unwrap_or_default();
        self.funcs_created += 1;
        Ok(Rc::new(FnDef {
            name,
            params,
            rest,
            body: crate::ast::Body::Block(body?),
            vars,
            binds_name,
            pos,
        }))
    }
}

pub(crate) fn make_block(stmts: Vec<Stmt>) -> Block {
    let scoped = stmts.iter().any(|s| {
        matches!(
            s.kind,
            S::Func(_) | S::Decl(DeclKind::Let | DeclKind::Const, _)
        )
    });
    Block { stmts, scoped }
}
