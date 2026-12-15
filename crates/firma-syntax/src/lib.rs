//! FIRMA Syntax Crate — Lexer, Parser, AST, and Live LaTeX Renderer
//! Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

pub mod ast;
pub mod latex;
pub mod legacy;
pub mod lexer;
pub mod parser;
pub mod printer;
pub mod token;

pub use ast::*;
pub use latex::{render_latex, render_unicode};
pub use lexer::Lexer;
pub use parser::Parser;
pub use printer::print_program;
pub use token::{Span, Token, TokenKind};

/// Parses a FIRMA model (`model Name ... end`; the FIRMA 2 form `problem Name { ... }` is read
/// too). If the text is valid FIRMA 1 instead, the error says how to convert it.
pub fn parse_firma(source: &str) -> Result<Program, SyntaxError> {
    let tokens = Lexer::new(source).tokenize()?;
    match Parser::new(tokens.clone()).parse_program() {
        Ok(p) => Ok(p),
        Err(e) => {
            if legacy::LegacyParser::new(tokens).parse_program().is_ok() {
                Err(SyntaxError {
                    message: format!(
                        "{} (this file is written in FIRMA 1 syntax; convert it with `firmac migrate <file>` \
                         or File > Convert to current FIRMA syntax in FIRMA Studio)",
                        e.message
                    ),
                    ..e
                })
            } else {
                Err(e)
            }
        }
    }
}

/// Parses the FIRMA 1 grammar (`model { set ...; param ...; var ...; subject to { ... } }`).
pub fn parse_firma_legacy(source: &str) -> Result<Program, SyntaxError> {
    let tokens = Lexer::new(source).tokenize()?;
    legacy::LegacyParser::new(tokens).parse_program()
}

/// True when `source` is not in the current syntax but can be converted (FIRMA 1 or FIRMA 2).
pub fn is_legacy_source(source: &str) -> bool {
    let Ok(tokens) = Lexer::new(source).tokenize() else { return false };
    if Parser::new(tokens.clone()).parse_program().is_ok() {
        return uses_firma2_layout(&tokens);
    }
    legacy::LegacyParser::new(tokens).parse_program().is_ok()
}

/// True when the file opens a model with the FIRMA 2 word `problem`.
fn uses_firma2_layout(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| t.span.col == 1 && t.kind.word() == Some("problem"))
}

/// Rewrites a FIRMA 1 or FIRMA 2 model in the current syntax, keeping its comments.
pub fn migrate(source: &str) -> Result<String, SyntaxError> {
    let tokens = Lexer::new(source).tokenize()?;
    let program = match Parser::new(tokens.clone()).parse_program() {
        Ok(p) => p,
        Err(_) => legacy::LegacyParser::new(tokens).parse_program()?,
    };
    Ok(print_program(&program, Some(source)))
}

/// Re-prints a model in the standard layout (and the current syntax), keeping its comments.
pub fn format_source(source: &str) -> Result<String, SyntaxError> {
    let tokens = Lexer::new(source).tokenize()?;
    let program = Parser::new(tokens).parse_program()?;
    Ok(print_program(&program, Some(source)))
}

#[derive(Debug, Clone, thiserror::Error, serde::Serialize, serde::Deserialize)]
#[error("Line {line}, Col {col}: {message}")]
pub struct SyntaxError {
    pub line: usize,
    pub col: usize,
    pub message: String,
}

impl SyntaxError {
    pub fn new(span: Span, message: impl Into<String>) -> Self {
        Self {
            line: span.line,
            col: span.col,
            message: message.into(),
        }
    }
}
