//! FIRMA parser.
//!
//! A model is written the way an optimization model is laid out in a textbook:
//!
//! ```text
//! model Transport
//!
//! sets
//!   I = {seattle, san_diego}
//!   J = {new_york, chicago, topeka}
//!
//! params
//!   a[I] = [350, 600]
//!   b[J] = {new_york: 325, chicago: 300, topeka: 275}
//!   c[i in I, j in J] = 90 * d[i,j] / 1000
//!
//! vars
//!   x[I,J] >= 0
//!
//! minimize Cost:
//!   sum[i in I, j in J] c[i,j] * x[i,j]
//!
//! subject to
//!   Supply[i in I]: sum[j in J] x[i,j] <= a[i]
//!   Demand[j in J]: sum[i in I] x[i,j] >= b[j]
//!
//! end
//!
//! solve Transport
//! ```
//!
//! Section words (`sets`, `params`, `vars`, `minimize`/`maximize`, `subject to`) open a section
//! that lasts until the next one. The FIRMA 2 form (`problem P { index / given / decide / min /
//! such that }`) is still read, so older files keep working; `firmac fmt` rewrites them.
//! Statements need no terminator: the grammar has no juxtaposition, so a new statement starts
//! wherever the previous expression cannot continue. `;` is accepted as an optional separator.
//! A name is followed by `(` (call) or `[` (index) only on the same line.

use crate::ast::*;
use crate::token::{Span, Token, TokenKind};
use crate::SyntaxError;

/// Words with a fixed meaning in FIRMA 2; they cannot name sets, data or variables.
pub const RESERVED: &[&str] = &[
    "include", "import", "model", "sets", "params", "vars", "minimize", "maximize", "subject", "end", "problem", "index", "given", "decide", "min", "max", "such", "that", "for", "in", "sum",
    "stage", "follower", "sees", "dual", "solve", "with", "plot", "as", "over", "by", "and", "or",
    "not", "binary", "integer", "real", "free", "symmetric", "start", "csv", "xlsx",
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Section {
    None,
    Index,
    Given,
    Decide,
    Constraints,
}

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
    auto_names: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0, auto_names: 0 }
    }

    // ------------------------------------------------------------------ token helpers
    fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek_at(&self, k: usize) -> &Token {
        self.tokens.get(self.pos + k).unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn bump(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn check(&self, kind: &TokenKind) -> bool {
        std::mem::discriminant(&self.peek().kind) == std::mem::discriminant(kind)
    }

    fn eat(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn err<T>(&self, msg: impl Into<String>) -> Result<T, SyntaxError> {
        Err(SyntaxError::new(self.peek().span, msg))
    }

    fn found(&self) -> String {
        describe(&self.peek().kind)
    }

    fn expect(&mut self, kind: &TokenKind, label: &str) -> Result<Token, SyntaxError> {
        if self.check(kind) {
            Ok(self.bump())
        } else {
            self.err(format!("Expected {label}, found {}", self.found()))
        }
    }

    /// The word of the current token, if it is an identifier or keyword.
    fn word(&self) -> Option<&str> {
        self.peek().kind.word()
    }

    fn is_word(&self, w: &str) -> bool {
        self.word() == Some(w)
    }

    fn eat_word(&mut self, w: &str) -> bool {
        if self.is_word(w) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect_word(&mut self, w: &str) -> Result<(), SyntaxError> {
        if self.eat_word(w) {
            Ok(())
        } else {
            self.err(format!("Expected '{w}', found {}", self.found()))
        }
    }

    /// A user name (set, data, variable, label): any word that is not reserved.
    fn name(&mut self, label: &str) -> Result<(String, Span), SyntaxError> {
        match self.word() {
            Some(w) if !RESERVED.contains(&w) => {
                let w = w.to_string();
                let span = self.bump().span;
                Ok((w, span))
            }
            Some(w) => self.err(format!("'{w}' is a FIRMA keyword and cannot be used as {label}")),
            None => self.err(format!("Expected {label}, found {}", self.found())),
        }
    }

    fn string(&mut self, label: &str) -> Result<String, SyntaxError> {
        match self.peek().kind.clone() {
            TokenKind::StringLit(s) => {
                self.bump();
                Ok(s)
            }
            _ => self.err(format!("Expected {label} in quotes, found {}", self.found())),
        }
    }

    /// True when the current token starts on the same line as the previous one.
    fn same_line(&self) -> bool {
        self.pos > 0 && self.tokens[self.pos - 1].span.line == self.peek().span.line
    }

    fn skip_semis(&mut self) {
        while self.eat(&TokenKind::Semi) {}
    }

    // ------------------------------------------------------------------ program
    pub fn parse_program(&mut self) -> Result<Program, SyntaxError> {
        let mut includes = Vec::new();
        let mut models = Vec::new();
        let mut solves = Vec::new();
        let mut plots = Vec::new();
        loop {
            self.skip_semis();
            if self.check(&TokenKind::Eof) {
                break;
            }
            match self.word() {
                Some("include") | Some("import") => includes.push(self.parse_include()?),
                Some("problem") => models.push(self.parse_problem()?),
                Some("solve") => solves.push(self.parse_solve()?),
                Some("plot") => plots.push(self.parse_plot()?),
                Some("model") if !matches!(self.peek_at(2).kind, TokenKind::LBrace) => models.push(self.parse_model()?),
                Some("model") => {
                    return self.err(
                        "This is FIRMA 1 syntax (`model ... { ... }`). A model now reads \
                         `model Name  sets ... params ... vars ... minimize ... subject to ... end`; \
                         run `firmac migrate <file>` to convert it.",
                    )
                }
                _ => return self.err(format!("Expected 'include', 'import', 'model', 'solve' or 'plot', found {}", self.found())),
            }
        }
        Ok(Program { includes, models, solves, plots })
    }

    /// `include "other.frm"` or `import "other.frm" [as Alias]`
    fn parse_include(&mut self) -> Result<IncludeDecl, SyntaxError> {
        let span = self.peek().span;
        self.bump(); // `include` or `import`
        let path = self.string("file path")?;
        let alias = if self.eat_word("as") {
            Some(self.name("model alias")?.0)
        } else {
            None
        };
        Ok(IncludeDecl { path, alias, span })
    }

    /// `model Name ... end`
    fn parse_model(&mut self) -> Result<ModelDecl, SyntaxError> {
        let span = self.peek().span;
        self.expect_word("model")?;
        let (name, _) = self.name("model name")?;
        let items = self.parse_body(true)?;
        self.close_block("model", &name)?;
        Ok(ModelDecl { name, items, span })
    }

    /// FIRMA 2: `problem Name { ... }`
    fn parse_problem(&mut self) -> Result<ModelDecl, SyntaxError> {
        let span = self.peek().span;
        self.expect_word("problem")?;
        let (name, _) = self.name("problem name")?;
        self.expect(&TokenKind::LBrace, "'{' after the problem name")?;
        let items = self.parse_body(false)?;
        self.expect(&TokenKind::RBrace, "'}' closing the problem")?;
        Ok(ModelDecl { name, items, span })
    }

    /// `end` closing a model, stage or follower block.
    fn close_block(&mut self, what: &str, name: &str) -> Result<(), SyntaxError> {
        if self.eat_word("end") {
            return Ok(());
        }
        self.err(format!("Expected `end` closing {what} {name}, found {}", self.found()))
    }

    /// Opens a stage or follower body: `{` (FIRMA 2) or nothing (closed by `end`).
    /// Returns true for the `end` form.
    fn open_block(&mut self) -> bool {
        !self.eat(&TokenKind::LBrace)
    }

    /// Statements up to the `end` (or FIRMA 2 `}`) of a model, stage or follower block.
    fn parse_body(&mut self, until_end: bool) -> Result<Vec<ModelItem>, SyntaxError> {
        let mut items = Vec::new();
        let mut section = Section::None;
        let mut constraints: Vec<ConstraintDecl> = Vec::new();
        let flush = |items: &mut Vec<ModelItem>, cons: &mut Vec<ConstraintDecl>| {
            if !cons.is_empty() {
                items.push(ModelItem::SubjectTo(std::mem::take(cons)));
            }
        };
        loop {
            self.skip_semis();
            if self.check(&TokenKind::RBrace) || self.check(&TokenKind::Eof) {
                break;
            }
            if until_end && self.is_word("end") {
                break;
            }
            match self.word() {
                Some("include") | Some("import") => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Include(self.parse_include()?));
                    section = Section::None;
                    continue;
                }
                Some("sets") => {
                    self.bump();
                    section = Section::Index;
                    continue;
                }
                Some("params") => {
                    self.bump();
                    section = Section::Given;
                    continue;
                }
                Some("vars") => {
                    self.bump();
                    section = Section::Decide;
                    continue;
                }
                Some("subject") if self.peek_at(1).kind.word() == Some("to") => {
                    self.bump();
                    self.bump();
                    section = Section::Constraints;
                    continue;
                }
                Some("minimize") | Some("maximize") => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Objective(self.parse_objective()?));
                    section = Section::None;
                    continue;
                }
                Some("index") => {
                    self.bump();
                    section = Section::Index;
                    continue;
                }
                Some("given") => {
                    self.bump();
                    section = Section::Given;
                    continue;
                }
                Some("decide") => {
                    self.bump();
                    section = Section::Decide;
                    continue;
                }
                Some("such") => {
                    self.bump();
                    self.expect_word("that")?;
                    section = Section::Constraints;
                    continue;
                }
                Some("min") | Some("max") => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Objective(self.parse_objective()?));
                    section = Section::None;
                    continue;
                }
                Some("stage") => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Stage(self.parse_stage()?));
                    section = Section::None;
                    continue;
                }
                Some("follower") => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Follower(self.parse_follower()?));
                    section = Section::None;
                    continue;
                }
                _ => {}
            }
            if let Some(w) = self.word() {
                if let Some(hint) = foreign_word_hint(w) {
                    // only when used as a keyword, e.g. `set I ...`, `minimize z: ...`
                    if matches!(self.peek_at(1).kind, TokenKind::Ident(_)) || self.peek_at(1).kind.word().is_some() {
                        return self.err(format!("`{w}` is not a FIRMA word: {hint}"));
                    }
                }
            }
            match section {
                Section::Index => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Set(self.parse_index_decl()?));
                }
                Section::Given => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Param(self.parse_given_decl()?));
                }
                Section::Decide => {
                    flush(&mut items, &mut constraints);
                    items.push(ModelItem::Var(self.parse_decide_decl()?));
                }
                Section::Constraints => constraints.push(self.parse_constraint()?),
                Section::None => {
                    return self.err(format!(
                        "Expected a section word (sets, params, vars, minimize, maximize, subject to{}), found {}",
                        if until_end { ", end" } else { "" },
                        self.found()
                    ))
                }
            }
        }
        flush(&mut items, &mut constraints);
        Ok(items)
    }

    // ------------------------------------------------------------------ index
    /// `I = {a, b}` | `T = 1..24` | `G = csv("file", "column")` | `H = xlsx("file", "sheet", "column")`
    fn parse_index_decl(&mut self) -> Result<SetDecl, SyntaxError> {
        let (name, span) = self.name("index set name")?;
        self.expect(&TokenKind::Eq, "'=' after the index set name")?;
        let value = if self.eat(&TokenKind::LBrace) {
            let mut elems = Vec::new();
            while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                let tok = self.bump();
                match tok.kind {
                    TokenKind::StringLit(s) => elems.push(SetElement::Str(s)),
                    TokenKind::Number(n) => elems.push(SetElement::Int(n.round() as i64)),
                    ref k if k.word().is_some() => elems.push(SetElement::Str(k.word().unwrap().to_string())),
                    other => {
                        return Err(SyntaxError::new(
                            tok.span,
                            format!("Expected a set element (a name, \"text\" or number), found {}", describe(&other)),
                        ))
                    }
                }
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace, "'}' closing the set")?;
            SetExpr::Literal(elems)
        } else if let Some(src) = self.try_data_source()? {
            SetExpr::FromData(src)
        } else {
            let a = self.parse_add_expr()?;
            self.expect(&TokenKind::DotDot, "'..' in a range such as 1..24")?;
            let b = self.parse_add_expr()?;
            SetExpr::Range(Box::new(a), Box::new(b))
        };
        Ok(SetDecl { name, value: Some(value), span })
    }

    /// `csv("file", "column")` or `xlsx("file", "sheet", "column")`.
    fn try_data_source(&mut self) -> Result<Option<DataSourceRef>, SyntaxError> {
        let kind = match self.word() {
            Some("csv") => "csv",
            Some("xlsx") => "xlsx",
            _ => return Ok(None),
        };
        self.bump();
        self.expect(&TokenKind::LParen, "'('")?;
        let file = self.string("file path")?;
        self.expect(&TokenKind::Comma, "','")?;
        let (sheet, column) = if kind == "xlsx" {
            let a = self.string("sheet or column name")?;
            if self.eat(&TokenKind::Comma) {
                (Some(a), self.string("column name")?)
            } else {
                (None, a)
            }
        } else {
            (None, self.string("column name")?)
        };
        self.expect(&TokenKind::RParen, "')'")?;
        Ok(Some(DataSourceRef { file, sheet, column }))
    }

    // ------------------------------------------------------------------ given
    /// `f = 90` | `a[I] = [..]` | `d[I,J] = [[..],[..]]` | `a[I] = {k: v, ..}` |
    /// `c[i in I, j in J] = expr` | `a[I] = csv(..)`
    fn parse_given_decl(&mut self) -> Result<ParamDecl, SyntaxError> {
        let (name, span) = self.name("data name")?;
        let mut bindings = Vec::new();
        if self.same_line() && self.eat(&TokenKind::LBracket) {
            bindings = self.parse_bindings(&[TokenKind::RBracket])?;
            self.expect(&TokenKind::RBracket, "']'")?;
        }
        let domains = bindings.iter().map(|b| IndexDomain { set_expr: b.set.clone() }).collect();
        self.expect(&TokenKind::Eq, "'=' after the data name")?;
        let value = if self.check(&TokenKind::LBracket) {
            self.bump();
            if self.check(&TokenKind::LBracket) {
                let mut rows = Vec::new();
                while self.eat(&TokenKind::LBracket) {
                    rows.push(self.parse_expr_list(&TokenKind::RBracket)?);
                    self.expect(&TokenKind::RBracket, "']' closing a row")?;
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBracket, "']' closing the table")?;
                ParamValue::Matrix(rows)
            } else {
                let vals = self.parse_expr_list(&TokenKind::RBracket)?;
                self.expect(&TokenKind::RBracket, "']'")?;
                ParamValue::Vector(vals)
            }
        } else if self.check(&TokenKind::LBrace) {
            self.bump();
            let mut entries = Vec::new();
            while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                let key = if self.eat(&TokenKind::LParen) {
                    let mut k = Vec::new();
                    while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
                        k.push(self.key_label()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen, "')' closing the key")?;
                    k
                } else {
                    vec![self.key_label()?]
                };
                self.expect(&TokenKind::Colon, "':' between key and value")?;
                entries.push((key, self.parse_expr()?));
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace, "'}' closing the table")?;
            ParamValue::Keyed(entries)
        } else if let Some(src) = self.try_data_source()? {
            ParamValue::FromData(src)
        } else {
            let expr = self.parse_expr()?;
            if bindings.is_empty() {
                ParamValue::Scalar(expr)
            } else {
                let vars = bindings
                    .iter()
                    .enumerate()
                    .map(|(k, b)| b.var.clone().unwrap_or_else(|| format!("_{k}")))
                    .collect();
                ParamValue::Formula { vars, expr }
            }
        };
        Ok(ParamDecl { name, domains, value: Some(value), span })
    }

    fn key_label(&mut self) -> Result<String, SyntaxError> {
        let tok = self.bump();
        match &tok.kind {
            TokenKind::StringLit(s) => Ok(s.clone()),
            TokenKind::Number(n) => Ok(if n.fract() == 0.0 { format!("{}", *n as i64) } else { n.to_string() }),
            k if k.word().is_some() => Ok(k.word().unwrap().to_string()),
            k => Err(SyntaxError::new(tok.span, format!("Expected an element label, found {}", describe(k)))),
        }
    }

    fn parse_expr_list(&mut self, close: &TokenKind) -> Result<Vec<Expr>, SyntaxError> {
        let mut vals = Vec::new();
        while !self.check(close) && !self.check(&TokenKind::Eof) {
            vals.push(self.parse_expr()?);
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(vals)
    }

    // ------------------------------------------------------------------ decide
    /// `x[I,J] >= 0` | `p[g in G] in [lo[g], hi[g]] start p0[g]` | `u[G,T] binary` |
    /// `n[I] integer in [0, 10]` | `X[1..3, 1..3] symmetric` | `y free`
    fn parse_decide_decl(&mut self) -> Result<VarDecl, SyntaxError> {
        let (name, span) = self.name("variable name")?;
        let mut indices = Vec::new();
        if self.same_line() && self.eat(&TokenKind::LBracket) {
            indices = self.parse_bindings(&[TokenKind::RBracket])?;
            self.expect(&TokenKind::RBracket, "']'")?;
        }
        let mut decl = VarDecl {
            name,
            indices,
            domain: VarDomain::Continuous,
            lower: None,
            upper: None,
            init: None,
            span,
        };
        loop {
            if self.eat(&TokenKind::Ge) {
                decl.lower = Some(self.parse_add_expr()?);
            } else if self.eat(&TokenKind::Le) {
                decl.upper = Some(self.parse_add_expr()?);
            } else if self.check(&TokenKind::In) && matches!(self.peek_at(1).kind, TokenKind::LBracket) {
                self.bump();
                self.bump();
                decl.lower = Some(self.parse_add_expr()?);
                self.expect(&TokenKind::Comma, "',' in an interval [lower, upper]")?;
                decl.upper = Some(self.parse_add_expr()?);
                self.expect(&TokenKind::RBracket, "']' closing the interval")?;
            } else if self.eat(&TokenKind::Comma) {
                continue;
            } else {
                match self.word() {
                    Some("binary") | Some("Binary") => decl.domain = VarDomain::Binary,
                    Some("integer") | Some("Integer") => decl.domain = VarDomain::Integer,
                    Some("real") | Some("continuous") | Some("Continuous") => decl.domain = VarDomain::Continuous,
                    Some("symmetric") | Some("Symmetric") => decl.domain = VarDomain::Symmetric,
                    Some("free") => {}
                    Some("start") => {
                        self.bump();
                        decl.init = Some(self.parse_add_expr()?);
                        continue;
                    }
                    _ => break,
                }
                self.bump();
            }
        }
        Ok(decl)
    }

    // ------------------------------------------------------------------ objective
    /// `minimize Cost: expr` | `maximize expr` | FIRMA 2 `min cost = expr`
    fn parse_objective(&mut self) -> Result<ObjectiveDecl, SyntaxError> {
        let span = self.peek().span;
        let sense = if self.eat_word("min") || self.eat_word("minimize") {
            ObjSense::Minimize
        } else if self.eat_word("max") || self.eat_word("maximize") {
            ObjSense::Maximize
        } else {
            return self.err(format!("Expected `minimize` or `maximize`, found {}", self.found()));
        };
        let labelled = self.word().map_or(false, |w| !RESERVED.contains(&w))
            && matches!(self.peek_at(1).kind, TokenKind::Eq | TokenKind::Colon);
        let name = if labelled {
            let (n, _) = self.name("objective name")?;
            self.bump(); // '='
            Some(n)
        } else {
            None
        };
        let expr = self.parse_expr()?;
        Ok(ObjectiveDecl { sense, name, expr, span })
    }

    // ------------------------------------------------------------------ constraints
    /// Position of the `]` matching the `[` at token `open`, if any.
    fn matching_bracket(&self, open: usize) -> Option<usize> {
        let mut depth = 0usize;
        let mut k = open;
        while k < self.tokens.len() {
            match self.tokens[k].kind {
                TokenKind::LBracket => depth += 1,
                TokenKind::RBracket => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                TokenKind::Eof => return None,
                _ => {}
            }
            k += 1;
        }
        None
    }

    /// `Label[i in I, j in J | cond]: lhs rel rhs [rel rhs] [dual mu]`, or `Label: ...`;
    /// FIRMA 2 writes the indices at the end: `label: lhs rel rhs for i in I`.
    fn parse_constraint(&mut self) -> Result<ConstraintDecl, SyntaxError> {
        let span = self.peek().span;
        let plain_word = self.word().map_or(false, |w| !RESERVED.contains(&w));
        let labelled = plain_word && matches!(self.peek_at(1).kind, TokenKind::Colon);
        let indexed_label = plain_word
            && matches!(self.peek_at(1).kind, TokenKind::LBracket)
            && self.tokens[self.pos + 1].span.line == self.peek().span.line
            && self
                .matching_bracket(self.pos + 1)
                .map_or(false, |k| matches!(self.tokens.get(k + 1).map(|t| &t.kind), Some(TokenKind::Colon)));
        let mut indices = Vec::new();
        let mut guard = None;
        let name = if indexed_label {
            let (n, _) = self.name("constraint label")?;
            let (b, g) = self.parse_bracket_bindings(&n)?;
            indices = b;
            guard = g;
            self.expect(&TokenKind::Colon, "':' after the constraint label")?;
            n
        } else if labelled {
            let (n, _) = self.name("constraint label")?;
            self.bump(); // ':'
            n
        } else {
            self.auto_names += 1;
            format!("c{}", self.auto_names)
        };
        let lhs = self.parse_add_expr()?;
        let op = self.parse_relation()?;
        if op == CompOp::Eq {
            // GAMS-style `=l=`, `=g=`, `=e=`
            if let Some(w @ ("l" | "g" | "e" | "n")) = self.word() {
                if self.peek_at(1).kind == TokenKind::Eq || self.peek_at(1).kind == TokenKind::EqEq {
                    let fix = match w {
                        "l" => "<=",
                        "g" => ">=",
                        _ => "=",
                    };
                    return self.err(format!("`={w}=` is not FIRMA syntax; write `{fix}`"));
                }
            }
        }
        let rhs = self.parse_add_expr()?;
        let chained = if self.is_relation() {
            let op2 = self.parse_relation()?;
            let ok = matches!((op, op2), (CompOp::Le, CompOp::Le) | (CompOp::Ge, CompOp::Ge));
            if !ok {
                return self.err("a chained relation must read `lo <= expr <= hi` or `hi >= expr >= lo`");
            }
            Some((op2, self.parse_add_expr()?))
        } else {
            None
        };
        let mut dual = None;
        loop {
            if self.eat_word("dual") {
                dual = Some(self.name("dual variable name")?.0);
            } else if indices.is_empty() && (self.is_word("for") || self.check(&TokenKind::ForAll)) {
                self.bump();
                indices = self.parse_bindings(&[TokenKind::Pipe])?;
                if self.eat(&TokenKind::Pipe) {
                    guard = Some(self.parse_expr()?);
                }
            } else {
                break;
            }
        }
        Ok(ConstraintDecl { name, indices, guard, lhs, op, rhs, chained, dual, span })
    }

    fn is_relation(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Le | TokenKind::Ge | TokenKind::Eq | TokenKind::EqEq | TokenKind::GePsd | TokenKind::LePsd
        )
    }

    fn parse_relation(&mut self) -> Result<CompOp, SyntaxError> {
        let op = match self.peek().kind {
            TokenKind::Le => CompOp::Le,
            TokenKind::Ge => CompOp::Ge,
            TokenKind::Eq | TokenKind::EqEq => CompOp::Eq,
            TokenKind::GePsd => CompOp::GePsd,
            TokenKind::LePsd => CompOp::LePsd,
            _ => return self.err(format!("Expected a relation (<=, >=, =, ⪰), found {}", self.found())),
        };
        self.bump();
        Ok(op)
    }

    // ------------------------------------------------------------------ stage / follower
    /// `stage 1 { ... }` | `stage 2 for w in Omega { ... }`
    fn parse_stage(&mut self) -> Result<StageDecl, SyntaxError> {
        let span = self.peek().span;
        self.expect_word("stage")?;
        let stage_num = match self.bump().kind {
            TokenKind::Number(n) => n.round() as u32,
            _ => return self.err("Expected a stage number (1 or 2)"),
        };
        let scenario_binding = if self.eat_word("for") || self.eat(&TokenKind::ForAll) {
            self.parse_bindings(&[TokenKind::LBrace])?.pop()
        } else {
            None
        };
        let until_end = self.open_block();
        let items = self.parse_body(until_end)?;
        if until_end {
            self.close_block("stage", &stage_num.to_string())?;
        } else {
            self.expect(&TokenKind::RBrace, "'}' closing the stage")?;
        }
        Ok(StageDecl { stage_num, scenario_binding, items, span })
    }

    /// `follower Market sees bid, qty { ... }`
    fn parse_follower(&mut self) -> Result<FollowerDecl, SyntaxError> {
        let span = self.peek().span;
        self.expect_word("follower")?;
        let (name, _) = self.name("follower name")?;
        let mut given_vars = Vec::new();
        if self.eat_word("sees") {
            loop {
                given_vars.push(self.name("leader variable")?.0);
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
        }
        let until_end = self.open_block();
        let items = self.parse_body(until_end)?;
        if until_end {
            self.close_block("follower", &name)?;
        } else {
            self.expect(&TokenKind::RBrace, "'}' closing the follower")?;
        }
        Ok(FollowerDecl { name, given_vars, items, span })
    }

    // ------------------------------------------------------------------ solve / plot
    /// `solve P` | `solve P with HiGHS { mip_gap: 1e-4 }`
    fn parse_solve(&mut self) -> Result<SolveStmt, SyntaxError> {
        let span = self.peek().span;
        self.expect_word("solve")?;
        let (model, _) = self.name("problem name")?;
        let solver = if self.eat_word("with") {
            match self.word() {
                Some(w) => {
                    let w = w.to_string();
                    self.bump();
                    w
                }
                None => return self.err("Expected a solver name after 'with'"),
            }
        } else {
            "auto".to_string()
        };
        let options = self.parse_options()?;
        Ok(SolveStmt { model, solver, options, span })
    }

    /// `over t` / `over t in T`
    fn parse_plot_axis(&mut self) -> Result<IndexBinding, SyntaxError> {
        let (v, _) = self.name("index name")?;
        if self.eat(&TokenKind::In) {
            Ok(IndexBinding { var: Some(v), set: self.parse_set_spec()? })
        } else {
            Ok(IndexBinding { var: Some(v), set: IndexSetSpec::Named(String::new()) })
        }
    }

    fn parse_plot(&mut self) -> Result<PlotStmt, SyntaxError> {
        let span = self.peek().span;
        self.expect_word("plot")?;
        const KINDS: [&str; 9] = ["bar", "stacked", "line", "area", "step", "scatter", "pie", "heatmap", "histogram"];
        let kspan = self.peek().span;
        let kind = self.word().unwrap_or("").to_string();
        if !KINDS.contains(&kind.as_str()) {
            return Err(SyntaxError::new(
                kspan,
                format!("Unknown plot kind '{kind}'. Use one of: {}", KINDS.join(", ")),
            ));
        }
        self.bump();
        let mut series = Vec::new();
        loop {
            let expr = self.parse_expr()?;
            let label = if self.eat_word("as") { Some(self.string("series label")?) } else { None };
            series.push(PlotSeriesExpr { expr, label });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let (mut over, mut by) = (None, None);
        loop {
            if self.eat_word("over") {
                over = Some(self.parse_plot_axis()?);
            } else if self.eat_word("by") {
                by = Some(self.parse_plot_axis()?);
            } else {
                break;
            }
        }
        let options = self.parse_options()?;
        Ok(PlotStmt { kind, series, over, by, options, span })
    }

    /// Optional `{ key: value, ... }` (solver and plot options).
    fn parse_options(&mut self) -> Result<Vec<(String, OptionValue)>, SyntaxError> {
        let mut options = Vec::new();
        if !(self.check(&TokenKind::LBrace) && self.same_line()) {
            return Ok(options);
        }
        self.bump();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            let key = match self.word() {
                Some(w) => w.to_string(),
                None => return self.err("Expected an option name"),
            };
            self.bump();
            self.expect(&TokenKind::Colon, "':' after the option name")?;
            let negative = self.eat(&TokenKind::Minus);
            let tok = self.bump();
            let val = match tok.kind {
                TokenKind::Number(n) => OptionValue::Number(if negative { -n } else { n }),
                TokenKind::StringLit(s) => OptionValue::String(s),
                ref k if k.word() == Some("true") => OptionValue::Bool(true),
                ref k if k.word() == Some("false") => OptionValue::Bool(false),
                ref k if k.word().is_some() => OptionValue::Ident(k.word().unwrap().to_string()),
                other => {
                    return Err(SyntaxError::new(tok.span, format!("Expected an option value, found {}", describe(&other))))
                }
            };
            options.push((key, val));
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::RBrace, "'}' closing the options")?;
        Ok(options)
    }

    // ------------------------------------------------------------------ bindings
    /// `i in I, j in J`, `t ∈ 1..T`, or bare sets `I, J` (declarations only).
    fn parse_bindings(&mut self, stop: &[TokenKind]) -> Result<Vec<IndexBinding>, SyntaxError> {
        let mut out = Vec::new();
        loop {
            if stop.iter().any(|k| self.check(k)) || self.check(&TokenKind::Eof) {
                break;
            }
            let named = self.word().map_or(false, |w| !RESERVED.contains(&w))
                && matches!(self.peek_at(1).kind, TokenKind::In);
            if named {
                let (v, _) = self.name("index name")?;
                self.bump(); // in / ∈
                out.push(IndexBinding { var: Some(v), set: self.parse_set_spec()? });
            } else {
                out.push(IndexBinding { var: None, set: self.parse_set_spec()? });
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(out)
    }

    fn parse_set_spec(&mut self) -> Result<IndexSetSpec, SyntaxError> {
        let first = self.parse_add_expr()?;
        if self.eat(&TokenKind::DotDot) {
            let end = self.parse_add_expr()?;
            Ok(IndexSetSpec::Range(Box::new(first), Box::new(end)))
        } else if let Expr::Ident(s) = first {
            Ok(IndexSetSpec::Named(s))
        } else {
            self.err("Expected an index set name or a range such as 1..24")
        }
    }

    /// `[i in I, j in J | cond]` after `sum`, `E`.
    fn parse_bracket_bindings(&mut self, what: &str) -> Result<(Vec<IndexBinding>, Option<Expr>), SyntaxError> {
        if self.check(&TokenKind::LParen) {
            // GAMS `sum(i, ...)`, JuMP/Python `sum(... for i in I)`
            return self.err(format!(
                "`{what}(...)` is not FIRMA syntax; write `{what}[i in I] term` (the index binding in brackets)"
            ));
        }
        self.expect(&TokenKind::LBracket, &format!("'[' after {what}"))?;
        let bindings = self.parse_bindings(&[TokenKind::Pipe, TokenKind::RBracket])?;
        if let Some(b) = bindings.iter().find(|b| b.var.is_none()) {
            let set = match &b.set {
                IndexSetSpec::Named(n) => n.clone(),
                IndexSetSpec::Range(..) => "a..b".to_string(),
            };
            return self.err(format!("Name the index in {what}[...], e.g. `{what}[i in {set}]`"));
        }
        let guard = if self.eat(&TokenKind::Pipe) { Some(self.parse_expr()?) } else { None };
        self.expect(&TokenKind::RBracket, "']'")?;
        Ok((bindings, guard))
    }

    // ------------------------------------------------------------------ expressions
    pub fn parse_expr(&mut self) -> Result<Expr, SyntaxError> {
        self.parse_or_expr()
    }

    fn parse_or_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_and_expr()?;
        while self.eat(&TokenKind::Or) {
            let rhs = self.parse_and_expr()?;
            lhs = bin(BinOp::Or, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_and_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_not_expr()?;
        while self.eat(&TokenKind::And) {
            let rhs = self.parse_not_expr()?;
            lhs = bin(BinOp::And, lhs, rhs);
        }
        Ok(lhs)
    }

    /// `not` applies to a whole comparison: `not b == 9` means `not (b == 9)`.
    fn parse_not_expr(&mut self) -> Result<Expr, SyntaxError> {
        if self.eat(&TokenKind::Not) {
            let e = self.parse_not_expr()?;
            return Ok(Expr::Unary { op: UnaryOp::Not, expr: Box::new(e) });
        }
        self.parse_cmp_expr()
    }

    fn parse_cmp_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_add_expr()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::EqEq | TokenKind::Eq => BinOp::Eq,
                TokenKind::NotEq => BinOp::NotEq,
                TokenKind::Lt => BinOp::Lt,
                TokenKind::Le => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::Ge => BinOp::Ge,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_add_expr()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_add_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_mul_expr()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_mul_expr()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_mul_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_unary_expr()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_unary_expr()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    /// `-x^2` is `-(x^2)`, as in mathematics.
    fn parse_unary_expr(&mut self) -> Result<Expr, SyntaxError> {
        if self.eat(&TokenKind::Minus) {
            let e = self.parse_unary_expr()?;
            Ok(Expr::Unary { op: UnaryOp::Neg, expr: Box::new(e) })
        } else if self.eat(&TokenKind::Plus) {
            self.parse_unary_expr()
        } else {
            self.parse_pow_expr()
        }
    }

    fn parse_pow_expr(&mut self) -> Result<Expr, SyntaxError> {
        let lhs = self.parse_primary()?;
        if self.eat(&TokenKind::Caret) {
            let rhs = self.parse_unary_expr()?;
            Ok(bin(BinOp::Pow, lhs, rhs))
        } else {
            Ok(lhs)
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, SyntaxError> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Number(n) => {
                self.bump();
                Ok(Expr::Number(n))
            }
            TokenKind::StringLit(s) => {
                self.bump();
                Ok(Expr::StringLit(s))
            }
            TokenKind::LParen => {
                self.bump();
                let e = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "')'")?;
                Ok(e)
            }
            // sum[i in I, j in J | cond] term   (Σ is the same operator)
            TokenKind::Sum => {
                self.bump();
                let (bindings, guard) = self.parse_bracket_bindings("sum")?;
                let body = self.parse_mul_expr()?;
                Ok(Expr::Sum { bindings, guard: guard.map(Box::new), body: Box::new(body) })
            }
            // E[w in Omega] term
            TokenKind::Expectation => {
                self.bump();
                let (mut bindings, _) = self.parse_bracket_bindings("E")?;
                let body = self.parse_mul_expr()?;
                let binding = bindings.pop().ok_or_else(|| SyntaxError::new(tok.span, "E[...] needs a scenario index"))?;
                Ok(Expr::Expectation { binding, body: Box::new(body) })
            }
            // CVaR(0.95)[w in Omega] term
            TokenKind::Cvar => {
                self.bump();
                let mut alpha = Expr::Number(0.95);
                if self.eat(&TokenKind::LParen) {
                    if self.is_word("alpha") && matches!(self.peek_at(1).kind, TokenKind::Colon) {
                        self.bump();
                        self.bump();
                    }
                    alpha = self.parse_expr()?;
                    self.expect(&TokenKind::RParen, "')'")?;
                }
                let (mut bindings, _) = self.parse_bracket_bindings("CVaR")?;
                let body = self.parse_mul_expr()?;
                let binding = bindings.pop().ok_or_else(|| SyntaxError::new(tok.span, "CVaR[...] needs a scenario index"))?;
                Ok(Expr::Cvar { alpha: Box::new(alpha), binding, body: Box::new(body) })
            }
            ref k if k.word().is_some() => {
                let name = k.word().unwrap().to_string();
                // `min(a, b)` / `max(a, b)` are functions inside expressions
                let is_fn_word = (name == "min" || name == "max") && matches!(self.peek_at(1).kind, TokenKind::LParen);
                if RESERVED.contains(&name.as_str()) && !is_fn_word {
                    return self.err(format!("Unexpected keyword '{name}' in an expression"));
                }
                self.bump();
                if self.check(&TokenKind::Dot) && self.same_line() {
                    self.bump();
                    let field = self.name("field name")?.0;
                    if self.check(&TokenKind::LBracket) && self.same_line() {
                        self.bump();
                        let indices = self.parse_expr_list(&TokenKind::RBracket)?;
                        self.expect(&TokenKind::RBracket, "']'")?;
                        Ok(Expr::QualifiedIndexed { model: name, name: field, indices })
                    } else {
                        Ok(Expr::FieldAccess { base: name, field })
                    }
                } else if self.check(&TokenKind::LBracket) && self.same_line() {
                    self.bump();
                    let indices = self.parse_expr_list(&TokenKind::RBracket)?;
                    self.expect(&TokenKind::RBracket, "']'")?;
                    Ok(Expr::Indexed { name, indices })
                } else if self.check(&TokenKind::LParen) && self.same_line() {
                    self.bump();
                    let args = self.parse_expr_list(&TokenKind::RParen)?;
                    self.expect(&TokenKind::RParen, "')'")?;
                    Ok(Expr::Call { func: name, args })
                } else {
                    Ok(Expr::Ident(name))
                }
            }
            _ => self.err(format!("Expected an expression, found {}", self.found())),
        }
    }
}

fn bin(op: BinOp, lhs: Expr, rhs: Expr) -> Expr {
    Expr::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) }
}

/// A short, readable name for a token in error messages.
pub fn describe(k: &TokenKind) -> String {
    match k {
        TokenKind::Eof => "the end of the file".into(),
        TokenKind::Number(n) => format!("number {n}"),
        TokenKind::StringLit(s) => format!("\"{s}\""),
        k if k.word().is_some() => format!("'{}'", k.word().unwrap()),
        TokenKind::Expectation => "'E'".into(),
        TokenKind::Plus => "'+'".into(),
        TokenKind::Minus => "'-'".into(),
        TokenKind::Star => "'*'".into(),
        TokenKind::Slash => "'/'".into(),
        TokenKind::Caret => "'^'".into(),
        TokenKind::Eq => "'='".into(),
        TokenKind::EqEq => "'=='".into(),
        TokenKind::NotEq => "'!='".into(),
        TokenKind::Lt => "'<'".into(),
        TokenKind::Le => "'<='".into(),
        TokenKind::Gt => "'>'".into(),
        TokenKind::Ge => "'>='".into(),
        TokenKind::GePsd => "'⪰'".into(),
        TokenKind::LePsd => "'⪯'".into(),
        TokenKind::DotDot => "'..'".into(),
        TokenKind::Dot => "'.'".into(),
        TokenKind::Colon => "':'".into(),
        TokenKind::Semi => "';'".into(),
        TokenKind::Comma => "','".into(),
        TokenKind::Pipe => "'|'".into(),
        TokenKind::ForAll => "'∀'".into(),
        TokenKind::LBrace => "'{'".into(),
        TokenKind::RBrace => "'}'".into(),
        TokenKind::LBracket => "'['".into(),
        TokenKind::RBracket => "']'".into(),
        TokenKind::LParen => "'('".into(),
        TokenKind::RParen => "')'".into(),
        other => format!("{other:?}"),
    }
}

/// Hints for keywords of other modelling languages that people type by habit.
fn foreign_word_hint(w: &str) -> Option<&'static str> {
    Some(match w {
        "set" | "Set" | "Sets" => "list index sets under `sets`, e.g. `sets  I = {a, b}`",
        "param" | "parameter" | "parameters" | "Parameter" | "Parameters" | "Scalar" | "Scalars" | "Table" => {
            "list data under `params`, e.g. `params  c[I] = [1, 2]`"
        }
        "var" | "Variable" | "Variables" | "Positive" | "Binary" | "Integer" => {
            "list decisions under `vars`, e.g. `vars  x[I] >= 0` or `u[I] binary`"
        }
        "minimise" | "maximise" | "Minimize" | "Maximize" => {
            "write the objective as `minimize Name: expression` (or `maximize`)"
        }
        "Equation" | "Equations" | "constraints" | "s.t." | "st" => {
            "start the constraint list with `subject to`, then `Label[i in I]: expression <= rhs`"
        }
        "Model" | "Solve" => "solve with `solve Name` (or `solve Name with HiGHS`) after the model's `end`",
        _ => return None,
    })
}
