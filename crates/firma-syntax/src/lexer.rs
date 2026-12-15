use crate::token::{Span, Token, TokenKind};
use crate::SyntaxError;

pub struct Lexer<'a> {
    chars: Vec<char>,
    pos: usize,
    line: usize,
    col: usize,
    _src: &'a str,
}

impl<'a> Lexer<'a> {
    pub fn new(src: &'a str) -> Self {
        Self {
            chars: src.chars().collect(),
            pos: 0,
            line: 1,
            col: 1,
            _src: src,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_next(&self) -> Option<char> {
        self.chars.get(self.pos + 1).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.chars.get(self.pos).copied()?;
        self.pos += 1;
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            while let Some(ch) = self.peek() {
                if ch.is_whitespace() {
                    self.bump();
                } else {
                    break;
                }
            }
            if self.peek() == Some('/') && self.peek_next() == Some('/') {
                while let Some(ch) = self.bump() {
                    if ch == '\n' {
                        break;
                    }
                }
                continue;
            }
            if self.peek() == Some('/') && self.peek_next() == Some('*') {
                self.bump();
                self.bump();
                while let Some(ch) = self.bump() {
                    if ch == '*' && self.peek() == Some('/') {
                        self.bump();
                        break;
                    }
                }
                continue;
            }
            if self.peek() == Some('#') {
                while let Some(ch) = self.bump() {
                    if ch == '\n' {
                        break;
                    }
                }
                continue;
            }
            break;
        }
    }

    fn starts_with_str(&self, s: &str) -> bool {
        let target: Vec<char> = s.chars().collect();
        if self.pos + target.len() > self.chars.len() {
            return false;
        }
        self.chars[self.pos..self.pos + target.len()] == target[..]
    }

    pub fn tokenize(&mut self) -> Result<Vec<Token>, SyntaxError> {
        let mut tokens = Vec::new();
        loop {
            self.skip_whitespace_and_comments();
            let start = self.pos;
            let line = self.line;
            let col = self.col;

            let Some(ch) = self.peek() else {
                tokens.push(Token {
                    kind: TokenKind::Eof,
                    span: Span { start, end: start, line, col },
                });
                break;
            };

            // Unicode math symbols
            if ch == '∑' || ch == 'Σ' {
                self.bump();
                tokens.push(Token {
                    kind: TokenKind::Sum,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }
            if ch == '∈' {
                self.bump();
                tokens.push(Token {
                    kind: TokenKind::In,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }
            if ch == '≤' {
                self.bump();
                tokens.push(Token {
                    kind: TokenKind::Le,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }
            if ch == '≥' {
                self.bump();
                tokens.push(Token {
                    kind: TokenKind::Ge,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }
            if ch == '⪰' || ch == '≽' {
                self.bump();
                tokens.push(Token {
                    kind: TokenKind::GePsd,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }
            if ch == '⪯' || ch == '≼' {
                self.bump();
                tokens.push(Token {
                    kind: TokenKind::LePsd,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }
            if ch == '∀' {
                self.bump();
                tokens.push(Token {
                    kind: TokenKind::ForAll,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }

            // Multi-char PSD operators >=_psd, <=_psd
            if self.starts_with_str(">=_psd") {
                for _ in 0..6 {
                    self.bump();
                }
                tokens.push(Token {
                    kind: TokenKind::GePsd,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }
            if self.starts_with_str("<=_psd") {
                for _ in 0..6 {
                    self.bump();
                }
                tokens.push(Token {
                    kind: TokenKind::LePsd,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }

            // Numbers
            if ch.is_ascii_digit() {
                let mut s = String::new();
                while let Some(c) = self.peek() {
                    if c.is_ascii_digit() {
                        s.push(c);
                        self.bump();
                    } else {
                        break;
                    }
                }
                if self.peek() == Some('.') && self.peek_next() != Some('.') {
                    s.push('.');
                    self.bump();
                    while let Some(c) = self.peek() {
                        if c.is_ascii_digit() {
                            s.push(c);
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                if matches!(self.peek(), Some('e') | Some('E')) {
                    s.push(self.bump().unwrap());
                    if matches!(self.peek(), Some('+') | Some('-')) {
                        s.push(self.bump().unwrap());
                    }
                    while let Some(c) = self.peek() {
                        if c.is_ascii_digit() {
                            s.push(c);
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                let val = s.parse::<f64>().map_err(|_| {
                    SyntaxError::new(
                        Span { start, end: self.pos, line, col },
                        format!("Invalid numeric literal '{s}'"),
                    )
                })?;
                tokens.push(Token {
                    kind: TokenKind::Number(val),
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }

            // String literals
            if ch == '"' {
                self.bump();
                let mut s = String::new();
                let mut closed = false;
                while let Some(c) = self.bump() {
                    if c == '"' {
                        closed = true;
                        break;
                    }
                    if c == '\\' {
                        if let Some(esc) = self.bump() {
                            match esc {
                                'n' => s.push('\n'),
                                't' => s.push('\t'),
                                '"' => s.push('"'),
                                '\\' => s.push('\\'),
                                other => s.push(other),
                            }
                        }
                    } else {
                        s.push(c);
                    }
                }
                if !closed {
                    return Err(SyntaxError::new(
                        Span { start, end: self.pos, line, col },
                        "Unterminated string literal",
                    ));
                }
                tokens.push(Token {
                    kind: TokenKind::StringLit(s),
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }

            // Identifiers & Keywords
            if ch.is_alphabetic() || ch == '_' {
                let mut ident = String::new();
                while let Some(c) = self.peek() {
                    if c.is_alphanumeric() || c == '_' {
                        ident.push(c);
                        self.bump();
                    } else {
                        break;
                    }
                }
                let kind = match ident.as_str() {
                    "model" => TokenKind::Model,
                    "set" => TokenKind::Set,
                    "param" => TokenKind::Param,
                    "var" => TokenKind::Var,
                    "minimize" => TokenKind::Minimize,
                    "maximize" => TokenKind::Maximize,
                    "subject" => TokenKind::Subject,
                    "to" => TokenKind::To,
                    "in" => TokenKind::In,
                    "where" => TokenKind::Where,
                    "sum" => TokenKind::Sum,
                    "solve" => TokenKind::Solve,
                    "with" => TokenKind::With,
                    "Binary" => TokenKind::Binary,
                    "Integer" => TokenKind::Integer,
                    "Continuous" => TokenKind::Continuous,
                    "Symmetric" => TokenKind::Symmetric,
                    "stage" => TokenKind::Stage,
                    "follower" => TokenKind::Follower,
                    "given" => TokenKind::Given,
                    "dual" => TokenKind::Dual,
                    "from" => TokenKind::From,
                    "column" => TokenKind::Column,
                    "sheet" => TokenKind::Sheet,
                    "load" => TokenKind::Load,
                    "as" => TokenKind::As,
                    "E" if self.peek() == Some('[') => TokenKind::Expectation,
                    "CVaR" => TokenKind::Cvar,
                    "and" => TokenKind::And,
                    "or" => TokenKind::Or,
                    "not" => TokenKind::Not,
                    _ => TokenKind::Ident(ident),
                };
                tokens.push(Token {
                    kind,
                    span: Span { start, end: self.pos, line, col },
                });
                continue;
            }

            // Two-char & one-char punctuation/operators
            self.bump();
            let kind = match ch {
                '+' => TokenKind::Plus,
                '-' => TokenKind::Minus,
                '*' => TokenKind::Star,
                '/' => TokenKind::Slash,
                '^' => TokenKind::Caret,
                ':' => TokenKind::Colon,
                ';' => TokenKind::Semi,
                ',' => TokenKind::Comma,
                '{' => TokenKind::LBrace,
                '}' => TokenKind::RBrace,
                '[' => TokenKind::LBracket,
                ']' => TokenKind::RBracket,
                '(' => TokenKind::LParen,
                ')' => TokenKind::RParen,
                '=' => {
                    if self.peek() == Some('=') {
                        self.bump();
                        TokenKind::EqEq
                    } else {
                        TokenKind::Eq
                    }
                }
                '!' => {
                    if self.peek() == Some('=') {
                        self.bump();
                        TokenKind::NotEq
                    } else {
                        TokenKind::Not
                    }
                }
                '<' => {
                    if self.peek() == Some('=') {
                        self.bump();
                        TokenKind::Le
                    } else {
                        TokenKind::Lt
                    }
                }
                '>' => {
                    if self.peek() == Some('=') {
                        self.bump();
                        TokenKind::Ge
                    } else {
                        TokenKind::Gt
                    }
                }
                '.' => {
                    if self.peek() == Some('.') {
                        self.bump();
                        TokenKind::DotDot
                    } else {
                        TokenKind::Dot
                    }
                }
                '&' if self.peek() == Some('&') => {
                    self.bump();
                    TokenKind::And
                }
                '|' => {
                    if self.peek() == Some('|') {
                        self.bump();
                        TokenKind::Or
                    } else {
                        TokenKind::Pipe
                    }
                }
                other => {
                    return Err(SyntaxError::new(
                        Span { start, end: self.pos, line, col },
                        format!("Unexpected character '{other}'"),
                    ));
                }
            };
            tokens.push(Token {
                kind,
                span: Span { start, end: self.pos, line, col },
            });
        }
        Ok(tokens)
    }
}
