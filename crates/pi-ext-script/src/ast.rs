//! Syntax tree produced by the parser and walked by the interpreter.

use crate::error::Pos;
use crate::regex::Regex;
use std::rc::Rc;

pub(crate) type Name = Rc<str>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeclKind {
    Var,
    Let,
    Const,
}

#[derive(Debug)]
pub(crate) struct Stmt {
    pub pos: Pos,
    pub kind: S,
}

#[derive(Debug)]
pub(crate) struct Block {
    pub stmts: Vec<Stmt>,
    /// Declares let/const/function directly, so it needs its own scope.
    pub scoped: bool,
}

#[derive(Debug)]
pub(crate) struct Case {
    pub test: Option<Expr>,
    pub body: Vec<Stmt>,
}

#[derive(Debug)]
pub(crate) enum ForInit {
    Decl(DeclKind, Vec<(Pattern, Option<Expr>)>),
    Expr(Expr),
}

#[derive(Debug)]
pub(crate) enum S {
    Expr(Expr),
    Decl(DeclKind, Vec<(Pattern, Option<Expr>)>),
    Func(Rc<FnDef>),
    Return(Option<Expr>),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    Block(Block),
    For {
        init: Option<ForInit>,
        test: Option<Expr>,
        update: Option<Expr>,
        body: Box<Stmt>,
        /// Body creates closures, so let bindings need a fresh copy per iteration.
        per_iteration: bool,
    },
    ForIn {
        decl: Option<DeclKind>,
        target: Pattern,
        iter: Expr,
        body: Box<Stmt>,
        of: bool,
    },
    While(Expr, Box<Stmt>),
    DoWhile(Box<Stmt>, Expr),
    Break(Option<Name>),
    Continue(Option<Name>),
    Throw(Expr),
    Try {
        block: Block,
        param: Option<Pattern>,
        handler: Option<Block>,
        finalizer: Option<Block>,
    },
    Switch(Expr, Vec<Case>),
    Labeled(Name, Box<Stmt>),
    Empty,
}

#[derive(Debug)]
pub(crate) struct Expr {
    pub pos: Pos,
    pub kind: E,
}

#[derive(Debug)]
pub(crate) enum PropKey {
    Static(Name),
    Computed(Box<Expr>),
}

#[derive(Debug)]
pub(crate) enum Prop {
    Init(PropKey, Expr),
    /// `{ a }` or, inside a destructuring assignment, `{ a = 1 }`.
    Shorthand(Name, Option<Box<Expr>>),
    Spread(Expr),
}

#[derive(Debug)]
pub(crate) struct Arg {
    pub expr: Expr,
    pub spread: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UnOp {
    Not,
    Neg,
    Plus,
    BitNot,
    Typeof,
    Void,
    Delete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Pow,
    Eq,
    Ne,
    StrictEq,
    StrictNe,
    Lt,
    Gt,
    Le,
    Ge,
    BitAnd,
    BitOr,
    BitXor,
    Shl,
    Shr,
    UShr,
    In,
    InstanceOf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LogicOp {
    And,
    Or,
    Nullish,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AssignOp {
    Assign,
    Bin(BinOp),
    Logic(LogicOp),
}

#[derive(Debug)]
pub(crate) enum E {
    Num(f64),
    Str(Name),
    Template(Vec<Name>, Vec<Expr>),
    Regex(Rc<Regex>),
    Ident(Name),
    Undefined,
    Bool(bool),
    Null,
    Array(Vec<Option<Arg>>),
    Object(Vec<Prop>),
    Func(Rc<FnDef>),
    Unary(UnOp, Box<Expr>),
    Update {
        inc: bool,
        prefix: bool,
        target: Box<Expr>,
    },
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Logic(LogicOp, Box<Expr>, Box<Expr>),
    Cond(Box<Expr>, Box<Expr>, Box<Expr>),
    Assign(AssignOp, Box<Pattern>, Box<Expr>),
    Seq(Vec<Expr>),
    Member {
        obj: Box<Expr>,
        prop: PropKey,
        optional: bool,
    },
    Call {
        callee: Box<Expr>,
        args: Vec<Arg>,
        optional: bool,
    },
    New(Box<Expr>, Vec<Arg>),
    /// Top of a chain containing `?.`; a nullish link short-circuits to undefined here.
    OptChain(Box<Expr>),
}

#[derive(Debug)]
pub(crate) enum Pattern {
    Ident(Name, Pos),
    /// Member expression target, only valid in assignments.
    Member(Box<Expr>),
    Object {
        props: Vec<(PropKey, Pattern, Option<Expr>)>,
        rest: Option<Box<Pattern>>,
    },
    Array {
        items: Vec<Option<(Pattern, Option<Expr>)>>,
        rest: Option<Box<Pattern>>,
    },
}

#[derive(Debug)]
pub(crate) enum Body {
    Expr(Expr),
    Block(Vec<Stmt>),
}

#[derive(Debug)]
pub(crate) struct FnDef {
    pub name: Option<Name>,
    pub params: Vec<(Pattern, Option<Expr>)>,
    pub rest: Option<Pattern>,
    pub body: Body,
    /// Names declared with `var` anywhere in the body, hoisted to function scope.
    pub vars: Vec<Name>,
    /// Named function expression: its name is bound inside its own body.
    pub binds_name: bool,
    pub pos: Pos,
}

impl Pattern {
    pub(crate) fn names(&self, out: &mut Vec<Name>) {
        match self {
            Pattern::Ident(n, _) => out.push(n.clone()),
            Pattern::Member(_) => {}
            Pattern::Object { props, rest } => {
                props.iter().for_each(|(_, p, _)| p.names(out));
                if let Some(r) = rest {
                    r.names(out);
                }
            }
            Pattern::Array { items, rest } => {
                items.iter().flatten().for_each(|(p, _)| p.names(out));
                if let Some(r) = rest {
                    r.names(out);
                }
            }
        }
    }
}
