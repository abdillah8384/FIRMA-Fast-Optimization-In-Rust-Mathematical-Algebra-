use crate::ast::*;

fn escape_latex(name: &str) -> String {
    name.replace('_', "\\_")
}

fn fmt_set_spec(spec: &IndexSetSpec) -> String {
    match spec {
        IndexSetSpec::Named(n) => format!("\\mathcal{{{}}}", escape_latex(n)),
        IndexSetSpec::Range(a, b) => format!("\\{{{}, \\dots, {}\\}}", expr_to_latex(a), expr_to_latex(b)),
    }
}

fn fmt_bindings_latex(bindings: &[IndexBinding]) -> String {
    bindings
        .iter()
        .map(|b| match &b.var {
            Some(v) => format!("{} \\in {}", escape_latex(v), fmt_set_spec(&b.set)),
            None => fmt_set_spec(&b.set),
        })
        .collect::<Vec<_>>()
        .join(",\\;")
}

pub fn expr_to_latex(expr: &Expr) -> String {
    match expr {
        Expr::Number(n) => {
            if (n - n.round()).abs() < 1e-12 && n.abs() < 1e12 {
                format!("{}", n.round() as i64)
            } else {
                format!("{n}")
            }
        }
        Expr::StringLit(s) => format!("\\text{{{}}}", escape_latex(s)),
        Expr::Ident(id) => format!("\\mathrm{{{}}}", escape_latex(id)),
        Expr::FieldAccess { base, field } => {
            format!("\\mathrm{{{}}}.\\mathrm{{{}}}", escape_latex(base), escape_latex(field))
        }
        Expr::QualifiedIndexed { model, name, indices } => {
            let idx = indices.iter().map(expr_to_latex).collect::<Vec<_>>().join(",");
            format!("\\mathrm{{{}}}.\\mathrm{{{}}}_{{{idx}}}", escape_latex(model), escape_latex(name))
        }
        Expr::Indexed { name, indices } => {
            let idx = indices.iter().map(expr_to_latex).collect::<Vec<_>>().join(",");
            format!("\\mathrm{{{}}}_{{{idx}}}", escape_latex(name))
        }
        Expr::Unary { op, expr } => match op {
            UnaryOp::Neg => format!("-{}", expr_to_latex(expr)),
            UnaryOp::Not => format!("\\neg {}", expr_to_latex(expr)),
        },
        Expr::Binary { op, lhs, rhs } => {
            let l = expr_to_latex(lhs);
            let r = expr_to_latex(rhs);
            match op {
                BinOp::Add => format!("{l} + {r}"),
                BinOp::Sub => format!("{l} - {r}"),
                BinOp::Mul => format!("{l} \\cdot {r}"),
                BinOp::Div => format!("\\frac{{{l}}}{{{r}}}"),
                BinOp::Pow => format!("{{{l}}}^{{{r}}}"),
                BinOp::Eq => format!("{l} = {r}"),
                BinOp::NotEq => format!("{l} \\neq {r}"),
                BinOp::Lt => format!("{l} < {r}"),
                BinOp::Le => format!("{l} \\le {r}"),
                BinOp::Gt => format!("{l} > {r}"),
                BinOp::Ge => format!("{l} \\ge {r}"),
                BinOp::And => format!("{l} \\land {r}"),
                BinOp::Or => format!("{l} \\lor {r}"),
            }
        }
        Expr::Sum { bindings, guard, body } => {
            let sub = if let Some(g) = guard {
                format!("{},\\; {}", fmt_bindings_latex(bindings), expr_to_latex(g))
            } else {
                fmt_bindings_latex(bindings)
            };
            format!("\\sum_{{{sub}}} \\left({}\\right)", expr_to_latex(body))
        }
        Expr::Expectation { binding, body } => {
            format!(
                "\\mathbb{{E}}_{{{}}}\\left[{}\\right]",
                fmt_bindings_latex(&[binding.clone()]),
                expr_to_latex(body)
            )
        }
        Expr::Cvar { alpha, binding, body } => {
            format!(
                "\\mathrm{{CVaR}}_{{{}}}^{{{}}}\\left({}\\right)",
                expr_to_latex(alpha),
                fmt_bindings_latex(&[binding.clone()]),
                expr_to_latex(body)
            )
        }
        Expr::Call { func, args } => {
            let a = args.iter().map(expr_to_latex).collect::<Vec<_>>().join(", ");
            match func.as_str() {
                "norm2" => format!("\\left\\| {a} \\right\\|_2"),
                "sqrt" => format!("\\sqrt{{{a}}}"),
                "trace" => format!("\\operatorname{{tr}}\\left({a}\\right)"),
                "abs" => format!("\\left| {a} \\right|"),
                _ => format!("\\operatorname{{{}}}\\left({a}\\right)", escape_latex(func)),
            }
        }
    }
}

fn comp_to_latex(op: CompOp) -> &'static str {
    match op {
        CompOp::Le => "\\le",
        CompOp::Ge => "\\ge",
        CompOp::Eq => "=",
        CompOp::GePsd => "\\succeq",
        CompOp::LePsd => "\\preceq",
    }
}

fn render_items_latex(items: &[ModelItem], lines: &mut Vec<String>) {
    for item in items {
        match item {
            ModelItem::Objective(obj) => {
                let sense = match obj.sense {
                    ObjSense::Minimize => "\\min",
                    ObjSense::Maximize => "\\max",
                };
                let label = obj
                    .name
                    .as_ref()
                    .map(|n| format!("\\quad \\text{{({})}}", escape_latex(n)))
                    .unwrap_or_default();
                lines.push(format!("{sense} &\\quad {} {label}", expr_to_latex(&obj.expr)));
            }
            ModelItem::SubjectTo(constrs) => {
                for (i, c) in constrs.iter().enumerate() {
                    let prefix = if i == 0 { "\\text{s.t.}" } else { "" };
                    let mut eq = format!(
                        "{} {} {}",
                        expr_to_latex(&c.lhs),
                        comp_to_latex(c.op),
                        expr_to_latex(&c.rhs)
                    );
                    if let Some((op2, rhs2)) = &c.chained {
                        eq.push_str(&format!(" {} {}", comp_to_latex(*op2), expr_to_latex(rhs2)));
                    }
                    let quant = if !c.indices.is_empty() {
                        let mut q = format!("\\quad \\forall {}", fmt_bindings_latex(&c.indices));
                        if let Some(g) = &c.guard {
                            q.push_str(&format!(",\\; {}", expr_to_latex(g)));
                        }
                        q
                    } else {
                        String::new()
                    };
                    let dual = c
                        .dual
                        .as_ref()
                        .map(|d| format!("\\;\\; (\\mathrm{{{}}})", escape_latex(d)))
                        .unwrap_or_default();
                    lines.push(format!(
                        "{prefix} &\\quad {eq} {quant} {dual} && \\text{{[{}]}}",
                        escape_latex(&c.name)
                    ));
                }
            }
            ModelItem::Var(v) => {
                let idx = if !v.indices.is_empty() {
                    format!("_{{{}}}", fmt_bindings_latex(&v.indices))
                } else {
                    String::new()
                };
                let dom = match v.domain {
                    VarDomain::Binary => "\\in \\{0, 1\\}".to_string(),
                    VarDomain::Integer => "\\in \\mathbb{Z}".to_string(),
                    VarDomain::Symmetric => "\\in \\mathbb{S}^n".to_string(),
                    VarDomain::Continuous => match (&v.lower, &v.upper) {
                        (Some(l), Some(u)) => format!("\\in [{}, {}]", expr_to_latex(l), expr_to_latex(u)),
                        (Some(l), None) => format!("\\ge {}", expr_to_latex(l)),
                        (None, Some(u)) => format!("\\le {}", expr_to_latex(u)),
                        (None, None) => "\\in \\mathbb{R}".to_string(),
                    },
                };
                lines.push(format!(
                    "&\\quad \\mathrm{{{}}}{idx} {dom}",
                    escape_latex(&v.name)
                ));
            }
            ModelItem::Stage(st) => {
                let sc = st
                    .scenario_binding
                    .as_ref()
                    .map(|b| format!("\\;({})", fmt_bindings_latex(&[b.clone()])))
                    .unwrap_or_default();
                lines.push(format!(
                    "\\textbf{{Stage {}}} &\\quad {sc}",
                    st.stage_num
                ));
                render_items_latex(&st.items, lines);
            }
            ModelItem::Follower(fl) => {
                let given = fl.given_vars.iter().map(|g| escape_latex(g)).collect::<Vec<_>>().join(", ");
                lines.push(format!(
                    "\\textbf{{Follower}} &\\quad \\text{{{}}}\\;(\\text{{given }}\\mathrm{{{given}}})",
                    escape_latex(&fl.name)
                ));
                render_items_latex(&fl.items, lines);
            }
            _ => {}
        }
    }
}

pub fn render_latex(program: &Program) -> String {
    let mut blocks = Vec::new();
    for m in &program.models {
        let mut lines = Vec::new();
        lines.push(format!("\\textbf{{Model }} \\mathsf{{{}}}", escape_latex(&m.name)));
        render_items_latex(&m.items, &mut lines);
        let body = lines.join(" \\\\\n");
        blocks.push(format!("\\begin{{aligned}}\n{body}\n\\end{{aligned}}"));
    }
    blocks.join("\n\\vspace{1em}\n")
}

pub fn render_unicode(program: &Program) -> String {
    let mut out = String::new();
    for m in &program.models {
        out.push_str(&format!("Model {}\n", m.name));
        out.push_str(&"─".repeat(52));
        out.push('\n');
        for item in &m.items {
            match item {
                ModelItem::Objective(o) => {
                    let s = if o.sense == ObjSense::Minimize { "min" } else { "max" };
                    out.push_str(&format!("  {s}  {}\n", expr_to_latex(&o.expr)));
                }
                ModelItem::SubjectTo(cs) => {
                    out.push_str("  s.t.\n");
                    for c in cs {
                        out.push_str(&format!("    [{}] {} {:?} {}\n", c.name, expr_to_latex(&c.lhs), c.op, expr_to_latex(&c.rhs)));
                    }
                }
                _ => {}
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::parse_firma;

    #[test]
    fn parses_unicode_and_ascii_unit_commitment() {
        let src = r#"
        problem UnitCommitment {
            index
                G = {Coal_1, Gas_CCGT, Peaker_GT}
                T = 1..4
            given
                var_cost[G] = [22, 38, 65]
                demand[T] = [110, 165, 210, 140]
            decide
                p[G, T] >= 0
                u[G, T] binary
            min TotalCost = sum[g in G, t in T] var_cost[g] * p[g, t]
            such that
                Balance: sum[g in G] p[g, t] = demand[t]   for t in T
                RampUp: p[g, t] - p[g, t - 1] <= 50   for g in G, t in T | t > 1
        }

        solve UnitCommitment with HiGHS { threads: 8, mip_gap: 0.0001 }
    "#;
        let prog = parse_firma(src).expect("should parse");
        assert_eq!(prog.models.len(), 1);
        assert_eq!(prog.solves.len(), 1);
        let tex = crate::render_latex(&prog);
        assert!(tex.contains("\\sum_"));
    }
}
