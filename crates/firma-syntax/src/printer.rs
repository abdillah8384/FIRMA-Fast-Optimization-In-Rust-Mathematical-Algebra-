//! Writes a parsed program as FIRMA source (`firmac fmt`, `firmac migrate`).
//!
//! Comments are carried over by line: a comment on its own line is printed above the
//! declaration that follows it, and a comment after code stays at the end of that declaration.

use crate::ast::*;
use crate::parser::RESERVED;

const IND: &str = "  ";
const SECTIONS: [&str; 4] = ["sets", "params", "vars", "subject to"];
/// Placeholder between code and its end-of-line comment, replaced by `align_comments`.
const MARK: char = '\u{1}';

#[derive(Clone, Debug)]
struct Comment {
    line: usize,
    text: String,
    own_line: bool,
}

/// `//` comments of a source file (outside strings), with their line and whether they stand alone.
fn scan_comments(src: &str) -> Vec<Comment> {
    let mut out = Vec::new();
    for (i, line) in src.lines().enumerate() {
        let mut in_str = false;
        let chars: Vec<char> = line.chars().collect();
        let mut k = 0;
        while k < chars.len() {
            let c = chars[k];
            if c == '"' {
                in_str = !in_str;
            } else if !in_str && c == '/' && chars.get(k + 1) == Some(&'/') {
                let before: String = chars[..k].iter().collect();
                let text: String = chars[k..].iter().collect();
                out.push(Comment { line: i + 1, text: text.trim_end().to_string(), own_line: before.trim().is_empty() });
                break;
            }
            k += 1;
        }
    }
    out
}

pub struct Printer {
    out: String,
    comments: Vec<Comment>,
    next_comment: usize,
    /// `blank[l]`: source line `l` (1-based) is empty; paragraph breaks are kept.
    blank: Vec<bool>,
    last_line: usize,
}

/// Formats `program` as FIRMA 2. `source` (optional) supplies the comments to keep.
pub fn print_program(program: &Program, source: Option<&str>) -> String {
    let mut blank = vec![false];
    blank.extend(source.unwrap_or("").lines().map(|l| l.trim().is_empty()));
    let mut p = Printer {
        out: String::new(),
        comments: source.map(scan_comments).unwrap_or_default(),
        next_comment: 0,
        blank,
        last_line: 0,
    };
    let mut tops: Vec<(usize, u8, usize)> = Vec::new(); // (line, kind, index)
    for (i, m) in program.models.iter().enumerate() {
        tops.push((m.span.line, 0, i));
    }
    for (i, s) in program.solves.iter().enumerate() {
        tops.push((s.span.line, 1, i));
    }
    for (i, s) in program.includes.iter().enumerate() {
        tops.push((s.span.line, 3, i));
    }
    for (i, s) in program.plots.iter().enumerate() {
        tops.push((s.span.line, 2, i));
    }
    tops.sort();
    let mut prev_kind = None;
    for (line, kind, i) in tops {
        if prev_kind.is_some() && (prev_kind != Some(kind) || kind == 0) {
            p.out.push('\n');
        }
        p.comments_before(line, "");
        p.gap(line);
        match kind {
            3 => {
                let t = p.trailing(line);
                let inc = &program.includes[i];
                let s = match &inc.alias {
                    Some(a) => format!("import \"{}\" as {a}", inc.path),
                    None => format!("include \"{}\"", inc.path),
                };
                p.line("", &s, t);
            }
            0 => p.problem(&program.models[i]),
            1 => {
                let t = p.trailing(line);
                let s = solve_text(&program.solves[i]);
                p.line("", &s, t);
            }
            _ => {
                let t = p.trailing(line);
                let s = plot_text(&program.plots[i]);
                p.line("", &s, t);
            }
        }
        prev_kind = Some(kind);
    }
    p.comments_before(usize::MAX, "");
    let mut s = align_comments(p.out.trim_end());
    s.truncate(s.trim_end().len());
    s.push('\n');
    s
}

impl Printer {
    fn line(&mut self, indent: &str, text: &str, trailing: Option<String>) {
        self.out.push_str(indent);
        self.out.push_str(text);
        if let Some(t) = trailing {
            self.out.push(MARK); // aligned with its neighbours in `align_comments`
            self.out.push_str(&t);
        }
        self.out.push('\n');
    }

    /// Keeps one empty line where the source had empty lines before `line`.
    fn gap(&mut self, line: usize) {
        let had_blank = self.last_line > 0
            && line > self.last_line + 1
            && (self.last_line + 1..line).any(|l| self.blank.get(l).copied().unwrap_or(false));
        let last = self.out.trim_end_matches('\n').rsplit('\n').next().unwrap_or("").trim();
        let after_header = last.ends_with('{')
            || SECTIONS.contains(&last)
            || last.starts_with("model ")
            || last.starts_with("minimize")
            || last.starts_with("maximize")
            || last.starts_with("stage ")
            || last.starts_with("follower ");
        if had_blank && !self.out.is_empty() && !self.out.ends_with("\n\n") && !after_header {
            self.out.push('\n');
        }
        if line != usize::MAX {
            self.last_line = self.last_line.max(line);
        }
    }

    /// Prints the stand-alone comments that come before `line`.
    fn comments_before(&mut self, line: usize, indent: &str) {
        while self.next_comment < self.comments.len() && self.comments[self.next_comment].line < line {
            let c = self.comments[self.next_comment].clone();
            self.next_comment += 1;
            self.gap(c.line);
            self.out.push_str(indent);
            self.out.push_str(&c.text);
            self.out.push('\n');
        }
    }

    /// The end-of-line comment on `line`, if any.
    fn trailing(&mut self, line: usize) -> Option<String> {
        if self.next_comment < self.comments.len() {
            let c = &self.comments[self.next_comment];
            if c.line == line && !c.own_line {
                let t = c.text.clone();
                self.next_comment += 1;
                return Some(t);
            }
        }
        None
    }

    fn problem(&mut self, m: &ModelDecl) {
        let t = self.trailing(m.span.line);
        self.line("", &format!("model {}", m.name), t);
        self.body(&m.items, "");
        self.blank_line();
        self.line("", "end", None);
    }

    /// One empty line, unless the output already ends with one.
    fn blank_line(&mut self) {
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn body(&mut self, items: &[ModelItem], indent: &str) {
        let inner = format!("{indent}{IND}");
        let top = indent.is_empty();
        let mut section = "";
        let open = |p: &mut Printer, want: &'static str, line: usize, section: &mut &'static str| {
            if *section != want && top {
                p.blank_line();
            }
            p.comments_before(line, if *section == want { &inner } else { indent });
            if *section != want {
                if !top {
                    p.gap(line);
                }
                p.line(indent, want, None);
                *section = want;
            }
            p.gap(line);
        };
        for item in items {
            match item {
                ModelItem::Set(s) => {
                    open(self, "sets", s.span.line, &mut section);
                    let t = self.trailing(s.span.line);
                    self.line(&inner, &set_text(s), t);
                }
                ModelItem::Param(p) => {
                    open(self, "params", p.span.line, &mut section);
                    let t = self.trailing(p.span.line);
                    let text = param_text(p, &inner);
                    let rows = match &p.value {
                        Some(ParamValue::Matrix(r)) => r.len(),
                        _ => 0,
                    };
                    let lines: Vec<&str> = text.lines().collect();
                    if rows > 1 && lines.len() == rows {
                        // one matrix row per line: each row keeps the comment of its source line
                        self.line(&inner, lines[0], t);
                        for (k, l) in lines.iter().enumerate().skip(1) {
                            let tk = self.trailing(p.span.line + k);
                            self.line("", l, tk);
                        }
                    } else {
                        self.line(&inner, &text, t);
                    }
                }
                ModelItem::Var(v) => {
                    open(self, "vars", v.span.line, &mut section);
                    let t = self.trailing(v.span.line);
                    self.line(&inner, &var_text(v), t);
                }
                ModelItem::Objective(o) => {
                    if top {
                        self.blank_line();
                    }
                    self.comments_before(o.span.line, indent);
                    self.gap(o.span.line);
                    section = "";
                    let t = self.trailing(o.span.line);
                    let sense = if o.sense == ObjSense::Minimize { "minimize" } else { "maximize" };
                    let head = match &o.name {
                        Some(n) => format!("{sense} {n}:"),
                        None => sense.to_string(),
                    };
                    let body = wrapped(&o.expr, inner.len(), inner.len());
                    self.line(indent, &head, t);
                    self.line(&inner, &body, None);
                }
                ModelItem::SubjectTo(list) => {
                    // labels of one block are padded to the same width, so the bodies line up
                    let heads: Vec<String> = list.iter().map(constraint_head).collect();
                    let width = heads.iter().map(|h| h.chars().count()).filter(|&w| w <= 28).max().unwrap_or(0);
                    for (c, h) in list.iter().zip(&heads) {
                        open(self, "subject to", c.span.line, &mut section);
                        let t = self.trailing(c.span.line);
                        let n = h.chars().count();
                        let head = if n < width { format!("{h}{}", " ".repeat(width - n)) } else { h.clone() };
                        let text = constraint_text(c, &head, &inner);
                        self.line(&inner, &text, t);
                    }
                }
                ModelItem::Stage(st) => {
                    if top {
                        self.blank_line();
                    }
                    self.comments_before(st.span.line, indent);
                    section = "";
                    let t = self.trailing(st.span.line);
                    let scen = st.scenario_binding.as_ref().map(|b| format!(" for {}", binding(b))).unwrap_or_default();
                    self.line(indent, &format!("stage {}{scen}", st.stage_num), t);
                    self.body(&st.items, &inner);
                    self.line(indent, "end", None);
                }
                ModelItem::Follower(f) => {
                    if top {
                        self.blank_line();
                    }
                    self.comments_before(f.span.line, indent);
                    section = "";
                    let t = self.trailing(f.span.line);
                    let sees = if f.given_vars.is_empty() { String::new() } else { format!(" sees {}", f.given_vars.join(", ")) };
                    self.line(indent, &format!("follower {}{sees}", f.name), t);
                    self.body(&f.items, &inner);
                    self.line(indent, "end", None);
                }
                ModelItem::Include(inc) => {
                    self.comments_before(inc.span.line, indent);
                    section = "";
                    let t = self.trailing(inc.span.line);
                    let s = match &inc.alias {
                        Some(a) => format!("import \"{}\" as {a}", inc.path),
                        None => format!("include \"{}\"", inc.path),
                    };
                    self.line(indent, &s, t);
                }
                ModelItem::DataLoad(d) => {
                    self.comments_before(d.span.line, indent);
                    self.line(
                        indent,
                        &format!("// FIRMA 1 `load \"{}\"` removed: read columns with csv(...) or xlsx(...)", d.path),
                        None,
                    );
                }
            }
        }
    }
}

/// Lines up end-of-line comments of neighbouring lines with the same indentation.
fn align_comments(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let indent = |l: &str| l.len() - l.trim_start().len();
    let mut out = String::new();
    let mut i = 0;
    while i < lines.len() {
        if !lines[i].contains(MARK) {
            out.push_str(lines[i]);
            out.push('\n');
            i += 1;
            continue;
        }
        // a run of commented lines at one indentation (uncommented lines in between are kept)
        let ind = indent(lines[i]);
        let mut j = i;
        while j < lines.len() && !lines[j].trim().is_empty() && (indent(lines[j]) == ind || (j > i && indent(lines[j]) > ind && lines[j].trim_start().starts_with('[') && lines[j].contains(MARK)))
            && !lines[j].trim_start().starts_with("//")
        {
            j += 1;
        }
        let width = lines[i..j]
            .iter()
            .filter_map(|l| l.split(MARK).next().filter(|_| l.contains(MARK)))
            .map(|c| c.chars().count())
            .filter(|&w| w <= 64)
            .max()
            .unwrap_or(0);
        for l in &lines[i..j.max(i + 1)] {
            if let Some((code, note)) = l.split_once(MARK) {
                let pad = (width + 3).saturating_sub(code.chars().count()).max(3);
                out.push_str(code);
                out.push_str(&" ".repeat(pad));
                out.push_str(note);
            } else {
                out.push_str(l);
            }
            out.push('\n');
        }
        i = j.max(i + 1);
    }
    out
}

// ---------------------------------------------------------------------------- declarations
fn label(s: &str) -> String {
    let ok = s.chars().next().map_or(false, |c| c.is_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !RESERVED.contains(&s);
    if ok {
        s.to_string()
    } else {
        format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

fn source_text(d: &DataSourceRef) -> String {
    let lower = d.file.to_lowercase();
    if d.sheet.is_some() || lower.ends_with(".xlsx") || lower.ends_with(".xls") {
        match &d.sheet {
            Some(s) => format!("xlsx(\"{}\", \"{}\", \"{}\")", d.file, s, d.column),
            None => format!("xlsx(\"{}\", \"{}\")", d.file, d.column),
        }
    } else {
        format!("csv(\"{}\", \"{}\")", d.file, d.column)
    }
}

fn set_text(s: &SetDecl) -> String {
    let v = match &s.value {
        Some(SetExpr::Literal(list)) => {
            let items: Vec<String> = list
                .iter()
                .map(|e| match e {
                    SetElement::Str(x) => label(x),
                    SetElement::Int(n) => n.to_string(),
                })
                .collect();
            format!("{{{}}}", items.join(", "))
        }
        Some(SetExpr::Range(a, b)) => format!("{}..{}", expr(a), expr(b)),
        Some(SetExpr::FromData(d)) => source_text(d),
        None => "{}".to_string(),
    };
    format!("{} = {v}", s.name)
}

fn domain_text(d: &IndexSetSpec) -> String {
    match d {
        IndexSetSpec::Named(n) => n.clone(),
        IndexSetSpec::Range(a, b) => format!("{}..{}", expr(a), expr(b)),
    }
}

fn binding(b: &IndexBinding) -> String {
    match &b.var {
        Some(v) if !domain_text(&b.set).is_empty() => format!("{v} in {}", domain_text(&b.set)),
        Some(v) => v.clone(),
        None => domain_text(&b.set),
    }
}

fn bindings(bs: &[IndexBinding]) -> String {
    bs.iter().map(binding).collect::<Vec<_>>().join(", ")
}

/// Wraps a list of numbers over several lines when it is long.
fn wrap_list(items: &[String], indent: &str, first_len: usize) -> String {
    let one = items.join(", ");
    if first_len + one.len() <= 96 {
        return format!("[{one}]");
    }
    let pad = format!("{indent}{IND}");
    let mut out = String::from("[\n");
    let mut cur = String::new();
    for (k, it) in items.iter().enumerate() {
        let piece = if k + 1 < items.len() { format!("{it}, ") } else { it.clone() };
        if !cur.is_empty() && pad.len() + cur.len() + piece.len() > 100 {
            out.push_str(&pad);
            out.push_str(cur.trim_end());
            out.push('\n');
            cur.clear();
        }
        cur.push_str(&piece);
    }
    if !cur.is_empty() {
        out.push_str(&pad);
        out.push_str(cur.trim_end());
        out.push('\n');
    }
    out.push_str(indent);
    out.push(']');
    out
}

fn param_text(p: &ParamDecl, indent: &str) -> String {
    let doms: Vec<String> = p.domains.iter().map(|d| domain_text(&d.set_expr)).collect();
    let head_plain = if doms.is_empty() { p.name.clone() } else { format!("{}[{}]", p.name, doms.join(", ")) };
    match &p.value {
        Some(ParamValue::Scalar(e)) => format!("{head_plain} = {}", expr(e)),
        Some(ParamValue::Vector(list)) => {
            let items: Vec<String> = list.iter().map(expr).collect();
            format!("{head_plain} = {}", wrap_list(&items, indent, indent.len() + head_plain.len() + 3))
        }
        Some(ParamValue::Matrix(rows)) => {
            let rows_txt: Vec<String> = rows.iter().map(|r| format!("[{}]", r.iter().map(expr).collect::<Vec<_>>().join(", "))).collect();
            let one = rows_txt.join(", ");
            let pad_len = indent.len() + head_plain.len() + 4;
            if rows.len() == 1 && indent.len() + head_plain.len() + one.len() + 5 <= 100 {
                format!("{head_plain} = [{one}]")
            } else if rows_txt.iter().any(|r| pad_len + r.len() > 100) {
                // long rows: one wrapped row after another
                let pad = format!("{indent}{IND}");
                let body: Vec<String> = rows
                    .iter()
                    .map(|r| {
                        let items: Vec<String> = r.iter().map(expr).collect();
                        format!("{pad}{}", wrap_list(&items, &pad, 101))
                    })
                    .collect();
                format!("{head_plain} = [\n{}\n{indent}]", body.join(",\n"))
            } else {
                let pad = " ".repeat(head_plain.len() + 4);
                format!("{head_plain} = [{}]", rows_txt.join(&format!(",\n{indent}{pad}")))
            }
        }
        Some(ParamValue::FromData(d)) => format!("{head_plain} = {}", source_text(d)),
        Some(ParamValue::Keyed(entries)) => {
            let items: Vec<String> = entries
                .iter()
                .map(|(k, v)| {
                    let key = if k.len() == 1 { label(&k[0]) } else { format!("({})", k.iter().map(|x| label(x)).collect::<Vec<_>>().join(", ")) };
                    format!("{key}: {}", expr(v))
                })
                .collect();
            format!("{head_plain} = {{{}}}", items.join(", "))
        }
        Some(ParamValue::Formula { vars, expr: e }) => {
            let bs: Vec<String> = vars.iter().zip(doms.iter()).map(|(v, d)| format!("{v} in {d}")).collect();
            format!("{}[{}] = {}", p.name, bs.join(", "), expr(e))
        }
        None => format!("{head_plain} = 0"),
    }
}

fn var_text(v: &VarDecl) -> String {
    let mut s = v.name.clone();
    if !v.indices.is_empty() {
        let uses_index = |e: &Option<Expr>| e.as_ref().map_or(false, |e| !matches!(e, Expr::Number(_)));
        let named = uses_index(&v.lower) || uses_index(&v.upper) || uses_index(&v.init);
        let parts: Vec<String> = v
            .indices
            .iter()
            .map(|b| if named { binding(b) } else { domain_text(&b.set) })
            .collect();
        s.push_str(&format!("[{}]", parts.join(", ")));
    }
    match v.domain {
        VarDomain::Binary => s.push_str(" binary"),
        VarDomain::Integer => s.push_str(" integer"),
        VarDomain::Symmetric => s.push_str(" symmetric"),
        VarDomain::Continuous => {}
    }
    match (&v.lower, &v.upper) {
        (Some(l), Some(u)) => s.push_str(&format!(" in [{}, {}]", expr(l), expr(u))),
        (Some(l), None) => s.push_str(&format!(" >= {}", expr(l))),
        (None, Some(u)) => s.push_str(&format!(" <= {}", expr(u))),
        (None, None) => {
            if matches!(v.domain, VarDomain::Continuous) {
                s.push_str(" free");
            }
        }
    }
    if let Some(i) = &v.init {
        s.push_str(&format!(" start {}", expr(i)));
    }
    s
}

fn rel(op: CompOp) -> &'static str {
    match op {
        CompOp::Le => "<=",
        CompOp::Ge => ">=",
        CompOp::Eq => "==",
        CompOp::GePsd => ">=_psd",
        CompOp::LePsd => "<=_psd",
    }
}

/// `Label[i in I | cond]:` -- the label with the indices the constraint runs over.
fn constraint_head(c: &ConstraintDecl) -> String {
    let mut h = c.name.clone();
    if !c.indices.is_empty() {
        h.push('[');
        h.push_str(&bindings(&c.indices));
        if let Some(g) = &c.guard {
            h.push_str(&format!(" | {}", expr(g)));
        }
        h.push(']');
    }
    h.push(':');
    h
}

fn constraint_text(c: &ConstraintDecl, head: &str, indent: &str) -> String {
    let head = format!("{head} ");
    let col0 = indent.len() + head.chars().count();
    let r = rel(c.op);
    let mut tail = String::new();
    if let Some((op, e)) = &c.chained {
        tail.push_str(&format!(" {} {}", rel(*op), expr(e)));
    }
    if let Some(d) = &c.dual {
        tail.push_str(&format!(" dual {d}"));
    }
    let (lhs1, rhs1) = (expr(&c.lhs), expr(&c.rhs));
    let full = format!("{head}{lhs1} {r} {rhs1}{tail}");
    if indent.len() + full.len() <= 100 {
        return full;
    }
    // break before the relation when the left side fits on the first line
    if col0 + lhs1.len() <= 100 && lhs1.len() > 12 {
        let at = col0 + r.len() + 1;
        return format!("{head}{lhs1}\n{}{r} {}{tail}", " ".repeat(col0), wrapped(&c.rhs, at, at));
    }
    let mut s = head;
    s.push_str(&wrapped(&c.lhs, col0, col0));
    let col = |s: &str| if s.contains('\n') { s.rsplit('\n').next().unwrap().len() } else { indent.len() + s.len() };
    let start = col(&s) + r.len() + 2;
    s.push_str(&format!(" {r} {}", wrapped(&c.rhs, start, col0 + 2)));
    s.push_str(&tail);
    s
}

/// `a * (b + c + ...)` starting at column `col`, broken inside the parentheses, one term of the
/// sum per line, aligned after the `(`.
fn paren_break(t: &Expr, col: usize) -> Option<String> {
    // `a * (b + c) / d`: break inside the parentheses, keep `/ d` at the end
    if let Expr::Binary { op: BinOp::Div, lhs, rhs } = t {
        let inner = paren_break(lhs, col)?;
        return Some(format!("{inner} / {}", wrap(rhs, 6)));
    }
    let Expr::Binary { op: BinOp::Mul, lhs, rhs } = t else { return None };
    if !matches!(**rhs, Expr::Binary { op: BinOp::Add | BinOp::Sub, .. }) {
        return None;
    }
    let mut parts = Vec::new();
    add_chain(rhs, &mut parts);
    let head = format!("{} * (", wrap(lhs, 6));
    let inner_col = col + head.len();
    let mut out = head;
    for (k, (op, term)) in parts.iter().enumerate() {
        let txt = wrap(term, if *op == "-" { 6 } else { 5 });
        if k == 0 {
            out.push_str(&txt);
        } else {
            out.push('\n');
            out.push_str(&" ".repeat(inner_col));
            out.push_str(&format!("{op} {txt}"));
        }
    }
    out.push(')');
    Some(out)
}

/// The top-level `+` / `-` chain of an expression: (operator, term), the first with "".
fn add_chain<'a>(e: &'a Expr, out: &mut Vec<(&'static str, &'a Expr)>) {
    match e {
        Expr::Binary { op: BinOp::Add, lhs, rhs } => {
            add_chain(lhs, out);
            out.push(("+", rhs));
        }
        Expr::Binary { op: BinOp::Sub, lhs, rhs } => {
            add_chain(lhs, out);
            out.push(("-", rhs));
        }
        _ => out.push(("", e)),
    }
}

/// An expression starting at column `first_col`, broken before top-level `+` / `-` (continuation
/// lines indented to `pad`) when it does not fit in 100 columns.
fn wrapped(e: &Expr, first_col: usize, pad: usize) -> String {
    let one = expr(e);
    if first_col + one.len() <= 100 {
        return one;
    }
    let mut parts = Vec::new();
    add_chain(e, &mut parts);
    if parts.len() < 2 {
        return paren_break(e, first_col).unwrap_or(one);
    }
    let mut out = String::new();
    let mut col = first_col;
    for (i, (op, t)) in parts.iter().enumerate() {
        let term = if i == 0 {
            wrap(t, 5)
        } else if matches!(t, Expr::Sum { .. } | Expr::Expectation { .. } | Expr::Cvar { .. }) {
            expr(t)
        } else {
            wrap(t, if *op == "+" { 5 } else { 6 })
        };
        let mut piece = if i == 0 { term } else { format!("{op} {term}") };
        if i > 0 && col + 1 + piece.len() > 100 {
            out.push('\n');
            out.push_str(&" ".repeat(pad));
            col = pad;
        } else if i > 0 {
            out.push(' ');
            col += 1;
        }
        if col + piece.len() > 100 {
            let lead = if i == 0 { String::new() } else { format!("{op} ") };
            if let Some(alt) = paren_break(t, col + lead.len()) {
                piece = format!("{lead}{alt}");
            }
        }
        out.push_str(&piece);
        col = if piece.contains('\n') { piece.rsplit('\n').next().unwrap().len() } else { col + piece.len() };
    }
    out
}

fn option_text(opts: &[(String, OptionValue)]) -> String {
    if opts.is_empty() {
        return String::new();
    }
    let items: Vec<String> = opts
        .iter()
        .map(|(k, v)| {
            let val = match v {
                OptionValue::Number(n) => num(*n),
                OptionValue::Ident(s) => s.clone(),
                OptionValue::String(s) => format!("\"{s}\""),
                OptionValue::Bool(b) => b.to_string(),
            };
            format!("{k}: {val}")
        })
        .collect();
    format!(" {{ {} }}", items.join(", "))
}

fn solve_text(s: &SolveStmt) -> String {
    let with = if s.solver.eq_ignore_ascii_case("auto") { String::new() } else { format!(" with {}", s.solver) };
    format!("solve {}{with}{}", s.model, option_text(&s.options))
}

fn plot_text(p: &PlotStmt) -> String {
    let series: Vec<String> = p
        .series
        .iter()
        .map(|s| match &s.label {
            Some(l) => format!("{} as \"{l}\"", expr(&s.expr)),
            None => expr(&s.expr),
        })
        .collect();
    let mut s = format!("plot {} {}", p.kind, series.join(", "));
    if let Some(o) = &p.over {
        s.push_str(&format!(" over {}", binding(o)));
    }
    if let Some(b) = &p.by {
        s.push_str(&format!(" by {}", binding(b)));
    }
    s.push_str(&option_text(&p.options));
    s
}

// ---------------------------------------------------------------------------- expressions
pub fn num(n: f64) -> String {
    if n.is_infinite() {
        return if n > 0.0 { "inf".into() } else { "-inf".into() };
    }
    let a = n.abs();
    if a != 0.0 && (a >= 1e15 || a < 1e-4) {
        format!("{n:e}")
    } else {
        format!("{n}")
    }
}

fn prec(e: &Expr) -> u8 {
    match e {
        Expr::Binary { op, .. } => match op {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 4,
            BinOp::Add | BinOp::Sub => 5,
            BinOp::Mul | BinOp::Div => 6,
            BinOp::Pow => 8,
        },
        Expr::Unary { op: UnaryOp::Not, .. } => 3,
        Expr::Unary { op: UnaryOp::Neg, .. } => 7,
        // a sum takes a product as its body; operands of `+`/`-` print without parentheses
        Expr::Sum { .. } | Expr::Expectation { .. } | Expr::Cvar { .. } => 6,
        _ => 9,
    }
}

/// True when the expression ends in an open `sum[..] body`, which would swallow a following `*`.
fn right_open(e: &Expr) -> bool {
    match e {
        Expr::Sum { .. } | Expr::Expectation { .. } | Expr::Cvar { .. } => true,
        Expr::Unary { expr, .. } => right_open(expr),
        Expr::Binary { rhs, .. } => right_open(rhs),
        _ => false,
    }
}

fn wrap(e: &Expr, min: u8) -> String {
    let s = expr(e);
    if prec(e) < min {
        format!("({s})")
    } else {
        s
    }
}

pub fn expr(e: &Expr) -> String {
    match e {
        Expr::Number(n) => num(*n),
        Expr::StringLit(s) => format!("\"{}\"", s.replace('"', "\\\"")),
        Expr::Ident(s) => s.clone(),
        Expr::FieldAccess { base, field } => format!("{base}.{field}"),
        Expr::QualifiedIndexed { model, name, indices } => {
            format!("{model}.{name}[{}]", indices.iter().map(expr).collect::<Vec<_>>().join(", "))
        }
        Expr::Indexed { name, indices } => format!("{name}[{}]", indices.iter().map(expr).collect::<Vec<_>>().join(", ")),
        Expr::Call { func, args } => format!("{func}({})", args.iter().map(expr).collect::<Vec<_>>().join(", ")),
        Expr::Unary { op: UnaryOp::Neg, expr: inner } => format!("-{}", wrap(inner, 7)),
        Expr::Unary { op: UnaryOp::Not, expr: inner } => format!("not {}", wrap(inner, 3)),
        Expr::Binary { op, lhs, rhs } => {
            let p = prec(e);
            let sym = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Pow => "^",
                BinOp::Eq => "==",
                BinOp::NotEq => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::And => "and",
                BinOp::Or => "or",
            };
            // left operand: same precedence is fine (left-associative), except `^`
            let mut l = wrap(lhs, if *op == BinOp::Pow { 9 } else { p });
            if p >= 6 && right_open(lhs) && !l.starts_with('(') {
                l = format!("({l})");
            }
            // right operand: needs one level more, except for an open sum after `+`/`-`
            let rmin = match op {
                BinOp::Pow => 7,
                BinOp::Add | BinOp::Mul | BinOp::And | BinOp::Or => p,
                _ => p + 1,
            };
            let r = if matches!(**rhs, Expr::Sum { .. } | Expr::Expectation { .. } | Expr::Cvar { .. }) && p <= 6 && *op != BinOp::Pow {
                expr(rhs)
            } else {
                wrap(rhs, rmin)
            };
            if *op == BinOp::Pow {
                format!("{l}^{r}")
            } else {
                format!("{l} {sym} {r}")
            }
        }
        Expr::Sum { bindings: bs, guard, body } => {
            let g = guard.as_ref().map(|g| format!(" | {}", expr(g))).unwrap_or_default();
            format!("sum[{}{g}] {}", bindings(bs), wrap(body, 6))
        }
        Expr::Expectation { binding: b, body } => format!("E[{}] {}", binding(b), wrap(body, 6)),
        Expr::Cvar { alpha, binding: b, body } => format!("CVaR({})[{}] {}", expr(alpha), binding(b), wrap(body, 6)),
    }
}
