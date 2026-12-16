use crate::ast::*;
use crate::token::{Span, Token, TokenKind};
use crate::SyntaxError;

/// The FIRMA 1 grammar (AMPL-like `model { set ...; param ...; var ...; subject to { ... } }`).
/// Kept only so `firmac migrate` can read old files and rewrite them in FIRMA 2.
pub struct LegacyParser {
    tokens: Vec<Token>,
    pos: usize,
}

impl LegacyParser {
    pub fn new(tokens: Vec<Token>) -> Self {
        // FIRMA 1 treated `∀` as a decoration and had no single `|` token.
        let tokens = tokens.into_iter().filter(|t| t.kind != TokenKind::ForAll).collect();
        Self { tokens, pos: 0 }
    }

    fn peek(&self) -> &Token {
        self.tokens.get(self.pos).unwrap_or_else(|| self.tokens.last().unwrap())
    }

    fn peek_next(&self) -> Option<&Token> {
        self.tokens.get(self.pos + 1)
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

    fn expect(&mut self, expected: &TokenKind, label: &str) -> Result<Token, SyntaxError> {
        if self.check(expected) {
            Ok(self.bump())
        } else {
            Err(SyntaxError::new(
                self.peek().span,
                format!("Expected {label}, found {:?}", self.peek().kind),
            ))
        }
    }

    fn expect_ident(&mut self, label: &str) -> Result<(String, Span), SyntaxError> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Ident(s) => Ok((s, tok.span)),
            TokenKind::Load => Ok(("load".to_string(), tok.span)),
            TokenKind::Sheet => Ok(("sheet".to_string(), tok.span)),
            TokenKind::Column => Ok(("column".to_string(), tok.span)),
            TokenKind::Dual => Ok(("dual".to_string(), tok.span)),
            TokenKind::Given => Ok(("given".to_string(), tok.span)),
            TokenKind::Stage => Ok(("stage".to_string(), tok.span)),
            other => Err(SyntaxError::new(
                tok.span,
                format!("Expected {label}, found {other:?}"),
            )),
        }
    }

    fn expect_string(&mut self, label: &str) -> Result<(String, Span), SyntaxError> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::StringLit(s) => Ok((s, tok.span)),
            other => Err(SyntaxError::new(
                tok.span,
                format!("Expected {label}, found {other:?}"),
            )),
        }
    }

    pub fn parse_program(&mut self) -> Result<Program, SyntaxError> {
        let mut models = Vec::new();
        let mut solves = Vec::new();
        let mut plots = Vec::new();

        while !self.check(&TokenKind::Eof) {
            match &self.peek().kind {
                TokenKind::Model => models.push(self.parse_model()?),
                TokenKind::Solve => solves.push(self.parse_solve()?),
                TokenKind::Ident(s) if s == "plot" => plots.push(self.parse_plot()?),
                _ => {
                    return Err(SyntaxError::new(
                        self.peek().span,
                        format!("Expected 'model', 'solve' or 'plot', found {:?}", self.peek().kind),
                    ));
                }
            }
        }
        Ok(Program { includes: Vec::new(), models, solves, plots })
    }

    fn parse_model(&mut self) -> Result<ModelDecl, SyntaxError> {
        let start = self.expect(&TokenKind::Model, "'model'")?.span;
        let (name, _) = self.expect_ident("model name")?;
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut items = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            items.extend(self.parse_model_item()?);
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(ModelDecl {
            name,
            items,
            span: start,
        })
    }

    fn parse_model_item(&mut self) -> Result<Vec<ModelItem>, SyntaxError> {
        match self.peek().kind {
            TokenKind::Load => Ok(vec![ModelItem::DataLoad(self.parse_data_load()?)]),
            TokenKind::Set => Ok(vec![ModelItem::Set(self.parse_set()?)]),
            TokenKind::Param => {
                let params = self.parse_param_list()?;
                Ok(params.into_iter().map(ModelItem::Param).collect())
            }
            TokenKind::Var => Ok(vec![ModelItem::Var(self.parse_var()?)]),
            TokenKind::Minimize | TokenKind::Maximize => {
                Ok(vec![ModelItem::Objective(self.parse_objective()?)])
            }
            TokenKind::Subject => Ok(vec![ModelItem::SubjectTo(self.parse_subject_to()?)]),
            TokenKind::Stage => Ok(vec![ModelItem::Stage(self.parse_stage()?)]),
            TokenKind::Follower => Ok(vec![ModelItem::Follower(self.parse_follower()?)]),
            _ => Err(SyntaxError::new(
                self.peek().span,
                format!("Unexpected token inside model: {:?}", self.peek().kind),
            )),
        }
    }

    fn parse_data_load(&mut self) -> Result<DataLoadDecl, SyntaxError> {
        let span = self.expect(&TokenKind::Load, "'load'")?.span;
        let (path, _) = self.expect_string("file path")?;
        let sheet = if self.eat(&TokenKind::Sheet) {
            Some(self.expect_string("sheet name")?.0)
        } else {
            None
        };
        let alias = if self.eat(&TokenKind::As) {
            Some(self.expect_ident("alias")?.0)
        } else {
            None
        };
        self.expect(&TokenKind::Semi, "';'")?;
        Ok(DataLoadDecl {
            path,
            sheet,
            alias,
            span,
        })
    }

    fn parse_data_source_ref(&mut self) -> Result<DataSourceRef, SyntaxError> {
        let (file, _) = self.expect_string("CSV/Excel file path")?;
        let sheet = if self.eat(&TokenKind::Sheet) {
            Some(self.expect_string("Excel sheet name")?.0)
        } else {
            None
        };
        self.expect(&TokenKind::Column, "'column'")?;
        let (column, _) = self.expect_string("column name")?;
        Ok(DataSourceRef {
            file,
            sheet,
            column,
        })
    }

    fn parse_set(&mut self) -> Result<SetDecl, SyntaxError> {
        let span = self.expect(&TokenKind::Set, "'set'")?.span;
        let (name, _) = self.expect_ident("set name")?;
        let value = if self.eat(&TokenKind::From) {
            Some(SetExpr::FromData(self.parse_data_source_ref()?))
        } else if self.eat(&TokenKind::Eq) {
            if self.eat(&TokenKind::LBrace) {
                let mut elems = Vec::new();
                while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                    let tok = self.bump();
                    match tok.kind {
                        TokenKind::StringLit(s) => elems.push(SetElement::Str(s)),
                        TokenKind::Number(n) => elems.push(SetElement::Int(n.round() as i64)),
                        TokenKind::Ident(s) => elems.push(SetElement::Str(s)),
                        other => {
                            return Err(SyntaxError::new(
                                tok.span,
                                format!("Expected set element, found {other:?}"),
                            ))
                        }
                    }
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBrace, "'}'")?;
                Some(SetExpr::Literal(elems))
            } else {
                let start_expr = self.parse_expr()?;
                self.expect(&TokenKind::DotDot, "'..'")?;
                let end_expr = self.parse_expr()?;
                Some(SetExpr::Range(Box::new(start_expr), Box::new(end_expr)))
            }
        } else {
            None
        };
        self.expect(&TokenKind::Semi, "';'")?;
        Ok(SetDecl { name, value, span })
    }

    fn parse_param_list(&mut self) -> Result<Vec<ParamDecl>, SyntaxError> {
        let span = self.expect(&TokenKind::Param, "'param'")?.span;
        let mut decls = Vec::new();
        loop {
            let (name, pspan) = self.expect_ident("parameter name")?;
            let mut domains = Vec::new();
            if self.eat(&TokenKind::LBracket) {
                while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
                    let spec = self.parse_index_set_spec()?;
                    domains.push(IndexDomain { set_expr: spec });
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(&TokenKind::RBracket, "']'")?;
            }
            let value = if self.eat(&TokenKind::From) {
                Some(ParamValue::FromData(self.parse_data_source_ref()?))
            } else if self.eat(&TokenKind::Eq) {
                if self.eat(&TokenKind::LBracket) {
                    if self.check(&TokenKind::LBracket) {
                        // 2D matrix
                        let mut rows = Vec::new();
                        while self.eat(&TokenKind::LBracket) {
                            let mut row = Vec::new();
                            while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
                                row.push(self.parse_expr()?);
                                if !self.eat(&TokenKind::Comma) {
                                    break;
                                }
                            }
                            self.expect(&TokenKind::RBracket, "']'")?;
                            rows.push(row);
                            if !self.eat(&TokenKind::Comma) {
                                break;
                            }
                        }
                        self.expect(&TokenKind::RBracket, "']'")?;
                        Some(ParamValue::Matrix(rows))
                    } else {
                        let mut vals = Vec::new();
                        while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
                            vals.push(self.parse_expr()?);
                            if !self.eat(&TokenKind::Comma) {
                                break;
                            }
                        }
                        self.expect(&TokenKind::RBracket, "']'")?;
                        Some(ParamValue::Vector(vals))
                    }
                } else {
                    Some(ParamValue::Scalar(self.parse_expr()?))
                }
            } else {
                None
            };
            decls.push(ParamDecl {
                name,
                domains,
                value,
                span: if decls.is_empty() { span } else { pspan },
            });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        self.expect(&TokenKind::Semi, "';'")?;
        Ok(decls)
    }

    fn parse_index_set_spec(&mut self) -> Result<IndexSetSpec, SyntaxError> {
        let first = self.parse_add_expr()?;
        if self.eat(&TokenKind::DotDot) {
            let end = self.parse_add_expr()?;
            Ok(IndexSetSpec::Range(Box::new(first), Box::new(end)))
        } else if let Expr::Ident(s) = first {
            Ok(IndexSetSpec::Named(s))
        } else {
            Err(SyntaxError::new(
                self.peek().span,
                "Expected set name or range `a..b` in index domain",
            ))
        }
    }

    fn parse_index_bindings(&mut self) -> Result<Vec<IndexBinding>, SyntaxError> {
        let mut bindings = Vec::new();
        while !self.check(&TokenKind::RBracket)
            && !self.check(&TokenKind::RParen)
            && !self.check(&TokenKind::Where)
            && !self.check(&TokenKind::Eof)
        {
            let is_named_binding = matches!(
                (&self.peek().kind, self.peek_next().map(|t| &t.kind)),
                (TokenKind::Ident(_), Some(TokenKind::In))
            );
            if is_named_binding {
                let (v, _) = self.expect_ident("index variable")?;
                self.expect(&TokenKind::In, "'in'")?;
                let set = self.parse_index_set_spec()?;
                bindings.push(IndexBinding { var: Some(v), set });
            } else {
                let set = self.parse_index_set_spec()?;
                bindings.push(IndexBinding { var: None, set });
            }
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        Ok(bindings)
    }

    fn parse_var(&mut self) -> Result<VarDecl, SyntaxError> {
        let span = self.expect(&TokenKind::Var, "'var'")?.span;
        let (name, _) = self.expect_ident("variable name")?;
        let mut indices = Vec::new();
        if self.eat(&TokenKind::LBracket) {
            indices = self.parse_index_bindings()?;
            self.expect(&TokenKind::RBracket, "']'")?;
        }
        let mut domain = VarDomain::Continuous;
        let mut lower = None;
        let mut upper = None;
        let mut init = None;

        loop {
            if self.eat(&TokenKind::In) {
                let tok = self.bump();
                domain = match tok.kind {
                    TokenKind::Binary => VarDomain::Binary,
                    TokenKind::Integer => VarDomain::Integer,
                    TokenKind::Continuous => VarDomain::Continuous,
                    TokenKind::Symmetric => VarDomain::Symmetric,
                    other => {
                        return Err(SyntaxError::new(
                            tok.span,
                            format!("Expected Binary, Integer, Continuous, or Symmetric; found {other:?}"),
                        ))
                    }
                };
            } else if self.eat(&TokenKind::Ge) {
                lower = Some(self.parse_expr()?);
            } else if self.eat(&TokenKind::Le) {
                upper = Some(self.parse_expr()?);
            } else if self.check(&TokenKind::Colon)
                && matches!(self.peek_next().map(|t| &t.kind), Some(TokenKind::Eq))
            {
                // AMPL-style starting value: `var x[i in I] >= 0, := x0[i];`
                self.bump();
                self.bump();
                init = Some(self.parse_expr()?);
            } else if self.eat(&TokenKind::Comma) {
                continue;
            } else {
                break;
            }
        }
        self.expect(&TokenKind::Semi, "';'")?;
        Ok(VarDecl {
            name,
            indices,
            domain,
            lower,
            upper,
            init,
            span,
        })
    }

    fn parse_objective(&mut self) -> Result<ObjectiveDecl, SyntaxError> {
        let tok = self.bump();
        let sense = match tok.kind {
            TokenKind::Minimize => ObjSense::Minimize,
            TokenKind::Maximize => ObjSense::Maximize,
            _ => unreachable!(),
        };
        let name = if matches!(
            (&self.peek().kind, self.peek_next().map(|t| &t.kind)),
            (TokenKind::Ident(_), Some(TokenKind::Colon))
        ) {
            let (n, _) = self.expect_ident("objective name")?;
            self.expect(&TokenKind::Colon, "':'")?;
            Some(n)
        } else {
            None
        };
        let expr = self.parse_expr()?;
        self.expect(&TokenKind::Semi, "';'")?;
        Ok(ObjectiveDecl {
            sense,
            name,
            expr,
            span: tok.span,
        })
    }

    fn parse_subject_to(&mut self) -> Result<Vec<ConstraintDecl>, SyntaxError> {
        self.expect(&TokenKind::Subject, "'subject'")?;
        self.expect(&TokenKind::To, "'to'")?;
        if self.eat(&TokenKind::LBrace) {
            let mut list = Vec::new();
            while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                list.push(self.parse_constraint()?);
            }
            self.expect(&TokenKind::RBrace, "'}'")?;
            Ok(list)
        } else {
            Ok(vec![self.parse_constraint()?])
        }
    }

    fn parse_constraint(&mut self) -> Result<ConstraintDecl, SyntaxError> {
        let span = self.peek().span;
        let (name, _) = self.expect_ident("constraint name")?;
        let mut indices = Vec::new();
        let mut guard = None;
        if self.eat(&TokenKind::LBracket) {
            indices = self.parse_index_bindings()?;
            if self.eat(&TokenKind::Where) {
                guard = Some(self.parse_expr()?);
            }
            self.expect(&TokenKind::RBracket, "']'")?;
        }
        self.expect(&TokenKind::Colon, "':'")?;

        let lhs = self.parse_add_expr()?;
        let op = self.parse_comp_op()?;
        let rhs = self.parse_add_expr()?;

        let chained = if self.is_comp_op() {
            let op2 = self.parse_comp_op()?;
            let rhs2 = self.parse_add_expr()?;
            Some((op2, rhs2))
        } else {
            None
        };

        let dual = if self.eat(&TokenKind::Dual) {
            self.expect(&TokenKind::Colon, "':'")?;
            Some(self.expect_ident("dual variable name")?.0)
        } else {
            None
        };

        self.expect(&TokenKind::Semi, "';'")?;
        Ok(ConstraintDecl {
            name,
            indices,
            guard,
            lhs,
            op,
            rhs,
            chained,
            dual,
            span,
        })
    }

    fn is_comp_op(&self) -> bool {
        matches!(
            self.peek().kind,
            TokenKind::Le | TokenKind::Ge | TokenKind::EqEq | TokenKind::GePsd | TokenKind::LePsd
        )
    }

    fn parse_comp_op(&mut self) -> Result<CompOp, SyntaxError> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Le => Ok(CompOp::Le),
            TokenKind::Ge => Ok(CompOp::Ge),
            TokenKind::EqEq => Ok(CompOp::Eq),
            TokenKind::GePsd => Ok(CompOp::GePsd),
            TokenKind::LePsd => Ok(CompOp::LePsd),
            other => Err(SyntaxError::new(
                tok.span,
                format!("Expected comparison operator (<=, >=, ==, >=_psd), found {other:?}"),
            )),
        }
    }

    fn parse_stage(&mut self) -> Result<StageDecl, SyntaxError> {
        let span = self.expect(&TokenKind::Stage, "'stage'")?.span;
        let num_tok = self.bump();
        let stage_num = match num_tok.kind {
            TokenKind::Number(n) => n.round() as u32,
            other => {
                return Err(SyntaxError::new(
                    num_tok.span,
                    format!("Expected stage number (1 or 2), found {other:?}"),
                ))
            }
        };
        let scenario_binding = if self.eat(&TokenKind::LParen) {
            let mut b = self.parse_index_bindings()?;
            self.expect(&TokenKind::RParen, "')'")?;
            b.pop()
        } else {
            None
        };
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut items = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            items.extend(self.parse_model_item()?);
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(StageDecl {
            stage_num,
            scenario_binding,
            items,
            span,
        })
    }

    fn parse_follower(&mut self) -> Result<FollowerDecl, SyntaxError> {
        let span = self.expect(&TokenKind::Follower, "'follower'")?.span;
        let (name, _) = self.expect_ident("follower name")?;
        let mut given_vars = Vec::new();
        if self.eat(&TokenKind::LParen) {
            if self.eat(&TokenKind::Given) {
                self.expect(&TokenKind::Colon, "':'")?;
                while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
                    given_vars.push(self.expect_ident("leader variable")?.0);
                    if !self.eat(&TokenKind::Comma) {
                        break;
                    }
                }
            }
            self.expect(&TokenKind::RParen, "')'")?;
        }
        self.expect(&TokenKind::LBrace, "'{'")?;
        let mut items = Vec::new();
        while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
            items.extend(self.parse_model_item()?);
        }
        self.expect(&TokenKind::RBrace, "'}'")?;
        Ok(FollowerDecl {
            name,
            given_vars,
            items,
            span,
        })
    }

    fn parse_solve(&mut self) -> Result<SolveStmt, SyntaxError> {
        let span = self.expect(&TokenKind::Solve, "'solve'")?.span;
        let (model, _) = self.expect_ident("model name")?;
        // `solve M;` and `solve M with auto;` let FIRMA pick the solver from the problem class.
        let solver = if self.eat(&TokenKind::With) {
            self.expect_ident("solver name")?.0
        } else {
            "auto".to_string()
        };
        let options = self.parse_options()?;
        self.expect(&TokenKind::Semi, "';'")?;
        Ok(SolveStmt {
            model,
            solver,
            options,
            span,
        })
    }

    fn is_ident(&self, word: &str) -> bool {
        matches!(&self.peek().kind, TokenKind::Ident(s) if s == word)
    }

    /// `over t`, `over t in T`, `by g in G`
    fn parse_plot_axis(&mut self) -> Result<IndexBinding, SyntaxError> {
        let (v, _) = self.expect_ident("index name")?;
        if self.eat(&TokenKind::In) {
            let set = self.parse_index_set_spec()?;
            Ok(IndexBinding { var: Some(v), set })
        } else {
            Ok(IndexBinding { var: Some(v.clone()), set: IndexSetSpec::Named(String::new()) })
        }
    }

    fn parse_plot(&mut self) -> Result<PlotStmt, SyntaxError> {
        let span = self.bump().span; // `plot`
        const KINDS: [&str; 9] = ["bar", "stacked", "line", "area", "step", "scatter", "pie", "heatmap", "histogram"];
        let (kind, kspan) = self.expect_ident("plot kind")?;
        if !KINDS.contains(&kind.as_str()) {
            return Err(SyntaxError::new(
                kspan,
                format!("Unknown plot kind '{kind}'. Use one of: {}", KINDS.join(", ")),
            ));
        }
        let mut series = Vec::new();
        loop {
            let expr = self.parse_expr()?;
            let label = if self.eat(&TokenKind::As) {
                Some(self.expect_string("series label")?.0)
            } else {
                None
            };
            series.push(PlotSeriesExpr { expr, label });
            if !self.eat(&TokenKind::Comma) {
                break;
            }
        }
        let mut over = None;
        let mut by = None;
        loop {
            if self.is_ident("over") {
                self.bump();
                over = Some(self.parse_plot_axis()?);
            } else if self.is_ident("by") {
                self.bump();
                by = Some(self.parse_plot_axis()?);
            } else {
                break;
            }
        }
        let options = self.parse_options()?;
        self.expect(&TokenKind::Semi, "';' after plot")?;
        Ok(PlotStmt { kind, series, over, by, options, span })
    }

    /// Optional `{ key: value, ... }` block (solver and plot options).
    fn parse_options(&mut self) -> Result<Vec<(String, OptionValue)>, SyntaxError> {
        let mut options = Vec::new();
        if self.eat(&TokenKind::LBrace) {
            while !self.check(&TokenKind::RBrace) && !self.check(&TokenKind::Eof) {
                let (k, _) = self.expect_ident("option key")?;
                self.expect(&TokenKind::Colon, "':'")?;
                let tok = self.bump();
                let val = match tok.kind {
                    TokenKind::Number(n) => OptionValue::Number(n),
                    TokenKind::StringLit(s) => OptionValue::String(s),
                    TokenKind::Ident(s) if s == "true" => OptionValue::Bool(true),
                    TokenKind::Ident(s) if s == "false" => OptionValue::Bool(false),
                    TokenKind::Ident(s) => OptionValue::Ident(s),
                    other => {
                        return Err(SyntaxError::new(
                            tok.span,
                            format!("Expected solver option value, found {other:?}"),
                        ))
                    }
                };
                options.push((k, val));
                if !self.eat(&TokenKind::Comma) {
                    break;
                }
            }
            self.expect(&TokenKind::RBrace, "'}'")?;
        }
        Ok(options)
    }

    // ---- Expression Parsing (Pratt / Precedence Climbing) ----

    pub fn parse_expr(&mut self) -> Result<Expr, SyntaxError> {
        self.parse_or_expr()
    }

    fn parse_or_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_and_expr()?;
        while self.eat(&TokenKind::Or) {
            let rhs = self.parse_and_expr()?;
            lhs = Expr::Binary {
                op: BinOp::Or,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_and_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_cmp_expr()?;
        while self.eat(&TokenKind::And) {
            let rhs = self.parse_cmp_expr()?;
            lhs = Expr::Binary {
                op: BinOp::And,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    fn parse_cmp_expr(&mut self) -> Result<Expr, SyntaxError> {
        let mut lhs = self.parse_add_expr()?;
        loop {
            let op = match self.peek().kind {
                TokenKind::EqEq => BinOp::Eq,
                TokenKind::NotEq => BinOp::NotEq,
                TokenKind::Lt => BinOp::Lt,
                TokenKind::Le => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::Ge => BinOp::Ge,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_add_expr()?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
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
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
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
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }
        Ok(lhs)
    }

    /// Unary operators bind looser than `^`, as in standard mathematics:
    /// `-x^2` is `-(x^2)`, not `(-x)^2`.
    fn parse_unary_expr(&mut self) -> Result<Expr, SyntaxError> {
        if self.eat(&TokenKind::Minus) {
            let expr = self.parse_unary_expr()?;
            Ok(Expr::Unary {
                op: UnaryOp::Neg,
                expr: Box::new(expr),
            })
        } else if self.eat(&TokenKind::Plus) {
            self.parse_unary_expr()
        } else if self.eat(&TokenKind::Not) {
            let expr = self.parse_unary_expr()?;
            Ok(Expr::Unary {
                op: UnaryOp::Not,
                expr: Box::new(expr),
            })
        } else {
            self.parse_pow_expr()
        }
    }

    /// `^` is right-associative and its exponent may carry a sign: `a^b^c = a^(b^c)`, `x^-1`.
    fn parse_pow_expr(&mut self) -> Result<Expr, SyntaxError> {
        let lhs = self.parse_primary()?;
        if self.eat(&TokenKind::Caret) {
            let rhs = self.parse_unary_expr()?;
            Ok(Expr::Binary {
                op: BinOp::Pow,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            })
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
            TokenKind::Sum => {
                self.bump();
                self.expect(&TokenKind::LParen, "'(' after sum")?;
                let bindings = self.parse_index_bindings()?;
                let guard = if self.eat(&TokenKind::Where) {
                    Some(Box::new(self.parse_expr()?))
                } else {
                    None
                };
                self.expect(&TokenKind::RParen, "')'")?;
                let body = if self.eat(&TokenKind::LParen) {
                    let e = self.parse_expr()?;
                    self.expect(&TokenKind::RParen, "')'")?;
                    e
                } else {
                    self.parse_mul_expr()?
                };
                Ok(Expr::Sum {
                    bindings,
                    guard,
                    body: Box::new(body),
                })
            }
            TokenKind::Expectation => {
                self.bump();
                self.expect(&TokenKind::LBracket, "'[' after E")?;
                let mut bindings = self.parse_index_bindings()?;
                self.expect(&TokenKind::RBracket, "']'")?;
                self.expect(&TokenKind::LParen, "'('")?;
                let body = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "')'")?;
                let binding = bindings.pop().ok_or_else(|| {
                    SyntaxError::new(tok.span, "Expected scenario binding inside E[...]")
                })?;
                Ok(Expr::Expectation {
                    binding,
                    body: Box::new(body),
                })
            }
            TokenKind::Cvar => {
                self.bump();
                let mut alpha = Expr::Number(0.95);
                if self.eat(&TokenKind::LParen) {
                    if matches!(self.peek().kind, TokenKind::Ident(ref s) if s == "alpha") {
                        self.bump();
                        self.expect(&TokenKind::Colon, "':'")?;
                    }
                    alpha = self.parse_expr()?;
                    self.expect(&TokenKind::RParen, "')'")?;
                }
                self.expect(&TokenKind::LBracket, "'['")?;
                let mut bindings = self.parse_index_bindings()?;
                self.expect(&TokenKind::RBracket, "']'")?;
                self.expect(&TokenKind::LParen, "'('")?;
                let body = self.parse_expr()?;
                self.expect(&TokenKind::RParen, "')'")?;
                let binding = bindings.pop().ok_or_else(|| {
                    SyntaxError::new(tok.span, "Expected scenario binding inside CVaR[...]")
                })?;
                Ok(Expr::Cvar {
                    alpha: Box::new(alpha),
                    binding,
                    body: Box::new(body),
                })
            }
            TokenKind::Ident(_)
            | TokenKind::Load
            | TokenKind::Sheet
            | TokenKind::Column
            | TokenKind::Dual => {
                let name = match tok.kind.clone() {
                    TokenKind::Ident(s) => s,
                    TokenKind::Load => "load".to_string(),
                    TokenKind::Sheet => "sheet".to_string(),
                    TokenKind::Column => "column".to_string(),
                    TokenKind::Dual => "dual".to_string(),
                    _ => unreachable!(),
                };
                self.bump();
                if self.eat(&TokenKind::Dot) {
                    let (field, _) = self.expect_ident("field name")?;
                    Ok(Expr::FieldAccess { base: name, field })
                } else if self.eat(&TokenKind::LBracket) {
                    let mut indices = Vec::new();
                    while !self.check(&TokenKind::RBracket) && !self.check(&TokenKind::Eof) {
                        indices.push(self.parse_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RBracket, "']'")?;
                    Ok(Expr::Indexed { name, indices })
                } else if self.eat(&TokenKind::LParen) {
                    let mut args = Vec::new();
                    while !self.check(&TokenKind::RParen) && !self.check(&TokenKind::Eof) {
                        args.push(self.parse_expr()?);
                        if !self.eat(&TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(&TokenKind::RParen, "')'")?;
                    Ok(Expr::Call { func: name, args })
                } else {
                    Ok(Expr::Ident(name))
                }
            }
            other => Err(SyntaxError::new(
                tok.span,
                format!("Expected expression, found {other:?}"),
            )),
        }
    }
}
