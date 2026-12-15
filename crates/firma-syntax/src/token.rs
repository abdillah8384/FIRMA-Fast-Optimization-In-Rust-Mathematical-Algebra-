use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum TokenKind {
    // Keywords
    Model,
    Set,
    Param,
    Var,
    Minimize,
    Maximize,
    Subject,
    To,
    In,
    Where,
    Sum,
    Solve,
    With,
    Binary,
    Integer,
    Continuous,
    Symmetric,
    Stage,
    Follower,
    Given,
    Dual,
    From,
    Column,
    Sheet,
    Load,
    As,
    Expectation, // E
    Cvar,        // CVaR
    And,
    Or,
    Not,

    // Literals & Identifiers
    Ident(String),
    Number(f64),
    StringLit(String),

    // Operators
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    Eq,       // =
    EqEq,     // ==
    NotEq,    // !=
    Lt,       // <
    Le,       // <= or ≤
    Gt,       // >
    Ge,       // >= or ≥
    GePsd,    // >=_psd or ⪰
    LePsd,    // <=_psd or ⪯
    DotDot,   // ..
    Dot,      // .
    Colon,    // :
    Semi,     // ;
    Comma,    // ,
    Pipe,     // |   ("such that" in index filters)
    ForAll,   // ∀   (alias of `for` in constraints)

    // Delimiters
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    LParen,
    RParen,

    Eof,
}

impl TokenKind {
    /// The source word of an identifier or keyword token (FIRMA 2 reads keywords by word, so
    /// FIRMA 1 keywords such as `load`, `set` or `from` stay usable as ordinary names).
    pub fn word(&self) -> Option<&str> {
        Some(match self {
            TokenKind::Ident(s) => s.as_str(),
            TokenKind::Model => "model",
            TokenKind::Set => "set",
            TokenKind::Param => "param",
            TokenKind::Var => "var",
            TokenKind::Minimize => "minimize",
            TokenKind::Maximize => "maximize",
            TokenKind::Subject => "subject",
            TokenKind::To => "to",
            TokenKind::In => "in",
            TokenKind::Where => "where",
            TokenKind::Sum => "sum",
            TokenKind::Solve => "solve",
            TokenKind::With => "with",
            TokenKind::Binary => "Binary",
            TokenKind::Integer => "Integer",
            TokenKind::Continuous => "Continuous",
            TokenKind::Symmetric => "Symmetric",
            TokenKind::Stage => "stage",
            TokenKind::Follower => "follower",
            TokenKind::Given => "given",
            TokenKind::Dual => "dual",
            TokenKind::From => "from",
            TokenKind::Column => "column",
            TokenKind::Sheet => "sheet",
            TokenKind::Load => "load",
            TokenKind::As => "as",
            TokenKind::Cvar => "CVaR",
            TokenKind::And => "and",
            TokenKind::Or => "or",
            TokenKind::Not => "not",
            _ => return None,
        })
    }
}
