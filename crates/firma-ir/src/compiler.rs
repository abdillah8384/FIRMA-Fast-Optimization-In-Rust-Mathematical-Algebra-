
use crate::fxhash::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use firma_syntax::*;

use crate::data_loader::{extract_column_numbers, extract_column_strings, DataBinding};
use crate::model::*;
use crate::nl::{merge_lin, merge_quad, NlFunc, Op as NlOp, Tape};

#[derive(Debug, Clone, thiserror::Error)]
#[error("Compile error: {0}")]
pub struct CompileError(pub String);

/// Solved values and index metadata of a previously solved model, used for inter-model
/// communication (`ModelA.x[i]`, `ModelA.objective`) and cross-model `plot` statements.
#[derive(Debug, Clone, Default)]
pub struct SolvedModelSnapshot {
    pub name: String,
    pub objective: Option<f64>,
    /// Full variable name (`"x[1]"`, `"p[Coal_1, 3]"`, or scalar `"y"`) -> primal value.
    pub var_values: HashMap<String, f64>,
    /// Variable base name -> unique element labels per index position (in declaration order).
    pub var_index_labels: HashMap<String, Vec<Vec<String>>>,
}

impl SolvedModelSnapshot {
    /// Builds a snapshot from a compiled model and its primal solution vector.
    pub fn from_solve(
        model: &CompiledModel,
        objective: Option<f64>,
        primal_values: &[f64],
    ) -> Self {
        let mut var_values = HashMap::default();
        let mut var_index_labels: HashMap<String, Vec<Vec<String>>> = HashMap::default();
        for (v, &val) in model.vars.iter().zip(primal_values.iter()) {
            var_values.insert(v.name.clone(), val);
            if v.indices.is_empty() {
                var_values.insert(v.base_name.clone(), val);
            } else {
                let dims = var_index_labels
                    .entry(v.base_name.clone())
                    .or_insert_with(|| vec![Vec::new(); v.indices.len()]);
                if dims.len() < v.indices.len() {
                    dims.resize_with(v.indices.len(), Vec::new);
                }
                for (pos, lbl) in v.indices.iter().enumerate() {
                    if !dims[pos].contains(lbl) {
                        dims[pos].push(lbl.clone());
                    }
                }
            }
        }
        Self {
            name: model.name.clone(),
            objective,
            var_values,
            var_index_labels,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct CompileContext {
    pub base_dir: Option<PathBuf>,
    pub bindings: Vec<DataBinding>,
    /// Solved snapshots of earlier models (from `include`/`import` or earlier `solve` statements).
    pub model_results: HashMap<String, SolvedModelSnapshot>,
}

#[derive(Debug, Clone)]
enum ParamData {
    Scalar(f64),
    Vec1D(Vec<f64>),
    Mat2D(Vec<Vec<f64>>),
}

#[derive(Debug, Clone)]
enum SymValue {
    Affine(AffineExpr),
    Quadratic {
        affine: AffineExpr,
        quad: Vec<(usize, usize, f64)>,
    },
    /// Expressions that are not affine or quadratic: linear and quadratic parts plus a list of
    /// nonlinear terms, each a small expression tape (see `nl.rs`).
    Nonlinear(NlFunc),
}

impl SymValue {
    fn as_affine(&self) -> Option<&AffineExpr> {
        match self {
            SymValue::Affine(a) => Some(a),
            SymValue::Quadratic { affine, quad } if quad.is_empty() => Some(affine),
            _ => None,
        }
    }

    fn constant_value(&self) -> Option<f64> {
        self.as_affine().filter(|a| a.terms.is_empty()).map(|a| a.constant)
    }

    /// The value as `constant + lin + quad + terms`.
    fn into_nl(self) -> NlFunc {
        match self {
            SymValue::Affine(a) => NlFunc { constant: a.constant, lin: a.terms, ..Default::default() },
            SymValue::Quadratic { affine, quad } => {
                NlFunc { constant: affine.constant, lin: affine.terms, quad, terms: vec![] }
            }
            SymValue::Nonlinear(f) => f,
        }
    }

    fn to_tape(&self) -> Tape {
        match self {
            SymValue::Affine(a) => Tape::from_poly(a.constant, &a.terms, &[]),
            SymValue::Quadratic { affine, quad } => Tape::from_poly(affine.constant, &affine.terms, quad),
            SymValue::Nonlinear(f) => f.to_tape(),
        }
    }

    /// A single nonlinear term `tape`.
    fn term(t: Tape) -> SymValue {
        SymValue::Nonlinear(NlFunc { terms: vec![(1.0, t)], ..Default::default() })
    }

    /// `self + other`, reusing both operands' storage.
    fn add_owned(self, other: SymValue) -> SymValue {
        match (self, other) {
            (SymValue::Affine(mut a), SymValue::Affine(b)) => {
                if a.terms.len() < b.terms.len() {
                    let mut b = b;
                    b.add_scaled(&a, 1.0);
                    return SymValue::Affine(b);
                }
                a.add_scaled(&b, 1.0);
                SymValue::Affine(a)
            }
            (a @ SymValue::Nonlinear(_), b) | (a, b @ SymValue::Nonlinear(_)) => {
                let mut f = a.into_nl();
                let g = b.into_nl();
                f.constant += g.constant;
                f.lin.extend(g.lin);
                f.quad.extend(g.quad);
                f.terms.extend(g.terms);
                SymValue::Nonlinear(f)
            }
            (a, b) => a.add(&b),
        }
    }

    /// `self * other`, scaling in place when one side is a constant.
    fn mul_owned(self, other: SymValue) -> SymValue {
        if let Some(c) = self.constant_value() {
            return other.scale_owned(c);
        }
        if let Some(c) = other.constant_value() {
            return self.scale_owned(c);
        }
        self.mul(&other)
    }

    /// `s * self`, in place.
    fn scale_owned(self, s: f64) -> SymValue {
        match self {
            SymValue::Affine(mut a) => {
                a.constant *= s;
                a.terms.iter_mut().for_each(|t| t.1 *= s);
                if s == 0.0 {
                    a.terms.clear();
                }
                SymValue::Affine(a)
            }
            SymValue::Quadratic { mut affine, mut quad } => {
                affine.constant *= s;
                affine.terms.iter_mut().for_each(|t| t.1 *= s);
                quad.iter_mut().for_each(|t| t.2 *= s);
                if s == 0.0 {
                    affine.terms.clear();
                    quad.clear();
                }
                SymValue::Quadratic { affine, quad }
            }
            SymValue::Nonlinear(mut g) => {
                g.constant *= s;
                g.lin.iter_mut().for_each(|t| t.1 *= s);
                g.quad.iter_mut().for_each(|t| t.2 *= s);
                g.terms.iter_mut().for_each(|t| t.0 *= s);
                SymValue::Nonlinear(g)
            }
        }
    }

    fn add(&self, other: &SymValue) -> SymValue {
        match (self, other) {
            (SymValue::Affine(a), SymValue::Affine(b)) => {
                let mut res = a.clone();
                res.add_scaled(b, 1.0);
                SymValue::Affine(res)
            }
            (SymValue::Nonlinear(_), _) | (_, SymValue::Nonlinear(_)) => {
                let mut f = self.clone().into_nl();
                let g = other.clone().into_nl();
                f.constant += g.constant;
                f.lin.extend(g.lin);
                f.quad.extend(g.quad);
                f.terms.extend(g.terms);
                SymValue::Nonlinear(f)
            }
            (a, b) => {
                let (mut aff, mut q) = a.to_quad_parts();
                let (aff_b, q_b) = b.to_quad_parts();
                aff.add_scaled(&aff_b, 1.0);
                q.extend(q_b);
                merge_quad(&mut q);
                if q.is_empty() {
                    SymValue::Affine(aff)
                } else {
                    SymValue::Quadratic { affine: aff, quad: q }
                }
            }
        }
    }

    fn scale(&self, s: f64) -> SymValue {
        match self {
            SymValue::Affine(a) => {
                let mut res = AffineExpr::zero();
                res.add_scaled(a, s);
                SymValue::Affine(res)
            }
            SymValue::Quadratic { affine, quad } => {
                let mut res = AffineExpr::zero();
                res.add_scaled(affine, s);
                let q = quad
                    .iter()
                    .map(|&(i, j, v)| (i, j, v * s))
                    .filter(|(_, _, v)| !(v.abs() <= 1e-15))
                    .collect();
                SymValue::Quadratic { affine: res, quad: q }
            }
            SymValue::Nonlinear(f) => {
                let mut g = f.clone();
                g.constant *= s;
                g.lin.iter_mut().for_each(|t| t.1 *= s);
                g.quad.iter_mut().for_each(|t| t.2 *= s);
                g.terms.iter_mut().for_each(|t| t.0 *= s);
                SymValue::Nonlinear(g)
            }
        }
    }

    fn mul(&self, other: &SymValue) -> SymValue {
        match (self, other) {
            (SymValue::Affine(a), SymValue::Affine(b)) => {
                if a.terms.is_empty() {
                    return other.scale(a.constant);
                }
                if b.terms.is_empty() {
                    return self.scale(b.constant);
                }
                let mut aff = AffineExpr::constant(a.constant * b.constant);
                for &(i, ci) in &a.terms {
                    aff.add_scaled(&AffineExpr::var(i, ci * b.constant), 1.0);
                }
                for &(j, cj) in &b.terms {
                    aff.add_scaled(&AffineExpr::var(j, cj * a.constant), 1.0);
                }
                let mut quad = Vec::with_capacity(a.terms.len() * b.terms.len());
                for &(i, ci) in &a.terms {
                    for &(j, cj) in &b.terms {
                        quad.push((i, j, ci * cj));
                    }
                }
                merge_quad(&mut quad);
                SymValue::Quadratic { affine: aff, quad }
            }
            (SymValue::Affine(a), other) if a.terms.is_empty() => other.scale(a.constant),
            (other, SymValue::Affine(b)) if b.terms.is_empty() => other.scale(b.constant),
            (a, b) => SymValue::term(a.to_tape().binary(NlOp::Mul, b.to_tape())),
        }
    }

    fn to_quad_parts(&self) -> (AffineExpr, Vec<(usize, usize, f64)>) {
        match self {
            SymValue::Affine(a) => (a.clone(), Vec::new()),
            SymValue::Quadratic { affine, quad } => (affine.clone(), quad.clone()),
            SymValue::Nonlinear(_) => (AffineExpr::zero(), Vec::new()),
        }
    }
}

fn add_quad_term(quad: &mut Vec<(usize, usize, f64)>, i: usize, j: usize, coeff: f64) {
    if coeff.abs() <= 1e-15 {
        return;
    }
    let (a, b) = if i <= j { (i, j) } else { (j, i) };
    if let Some(pos) = quad.iter().position(|&(x, y, _)| x == a && y == b) {
        quad[pos].2 += coeff;
    } else {
        quad.push((a, b, coeff));
    }
    quad.retain(|(_, _, v)| !(v.abs() <= 1e-15));
}

struct CompilerState {
    ctx: CompileContext,
    sets: HashMap<String, Rc<Vec<String>>>,
    params: HashMap<String, ParamData>,
    param_domains: HashMap<String, Vec<String>>,
    vars: Vec<VarInfo>,
    /// Variable index by full name. Indexed variables declared in bulk are entered lazily (see
    /// `var_map_pending` and `vmap`): most models never look a variable up by its full name.
    var_map: std::cell::RefCell<HashMap<String, usize>>,
    /// Ranges of variable indices not yet entered in `var_map`.
    var_map_pending: std::cell::RefCell<Vec<(usize, usize)>>,
    /// Base names of all declared variables.
    var_bases: std::collections::HashSet<String, std::hash::BuildHasherDefault<crate::fxhash::FxHasher>>,
    /// Variables (1 or 2 index sets, no prefix) declared once over named sets, whose
    /// `vector_vars` / `matrix_vars` entry holds exactly their elements in declaration order.
    plain_vars: std::collections::HashSet<String, std::hash::BuildHasherDefault<crate::fxhash::FxHasher>>,
    /// Declared index sets of each indexed variable (used to infer plot axes)
    var_domains: HashMap<String, Vec<IndexSetSpec>>,
    /// Tracks matrix-shaped variables e.g. `X` -> (n_rows, n_cols, Vec<Vec<usize>>)
    matrix_vars: HashMap<String, (usize, usize, Vec<Vec<usize>>)>,
    /// Tracks 1D vector-shaped variables e.g. `y` -> Vec<usize>
    vector_vars: HashMap<String, Vec<usize>>,
    /// Tracks alias mappings e.g. `MarketClearing.dispatch` -> var_idx
    field_vars: HashMap<(String, String), usize>,
    constraints: Vec<LinearConstraint>,
    soc_cones: Vec<SocConstraint>,
    psd_cones: Vec<PsdConstraint>,
    nlp_constraints: Vec<NlpConstraint>,
    model_tags: Vec<String>,
    reformulation_notes: Vec<String>,
    cvar_counter: usize,
    /// Positions of each value of an integer-valued data vector, for filters such as
    /// `sum[g in G | gbus[g] == b]` (built on first use, cleared when data are declared).
    filter_index: std::cell::RefCell<HashMap<(String, String), std::rc::Rc<HashMap<i64, Vec<usize>>>>>,
    /// Position of each element label in a set, for data indexed by an index that ranges over
    /// another set (`yt[j]` with `j in 1..n-1` and `yt` declared over `0..n`).
    label_pos: std::cell::RefCell<HashMap<String, std::rc::Rc<HashMap<String, usize>>>>,
}

impl CompilerState {
    fn new(ctx: CompileContext) -> Self {
        Self {
            ctx,
            sets: HashMap::default(),
            params: HashMap::default(),
            param_domains: HashMap::default(),
            label_pos: std::cell::RefCell::new(HashMap::default()),
            vars: Vec::new(),
            var_map: Default::default(),
            var_map_pending: Default::default(),
            var_bases: Default::default(),
            plain_vars: Default::default(),
            var_domains: HashMap::default(),
            matrix_vars: HashMap::default(),
            vector_vars: HashMap::default(),
            field_vars: HashMap::default(),
            constraints: Vec::new(),
            soc_cones: Vec::new(),
            psd_cones: Vec::new(),
            nlp_constraints: Vec::new(),
            model_tags: Vec::new(),
            reformulation_notes: Vec::new(),
            cvar_counter: 0,
            filter_index: Default::default(),
        }
    }

    fn resolve_file(&self, raw: &str) -> PathBuf {
        let p = Path::new(raw);
        if p.is_absolute() {
            p.to_path_buf()
        } else if let Some(base) = &self.ctx.base_dir {
            base.join(p)
        } else {
            p.to_path_buf()
        }
    }

    fn find_binding(&self, kind: &str, name: &str) -> Option<&DataBinding> {
        self.ctx
            .bindings
            .iter()
            .find(|b| b.target_kind.eq_ignore_ascii_case(kind) && b.target_name == name)
    }

    fn add_var(
        &mut self,
        name: String,
        base_name: String,
        indices: Vec<String>,
        var_type: VarType,
        lower: f64,
        upper: f64,
    ) -> usize {
        // pending bulk elements all have bracketed names, so plain names need no flush
        let known = if name.contains('[') { self.vmap().get(&name).copied() } else { self.var_map.borrow().get(&name).copied() };
        if let Some(idx) = known {
            return idx;
        }
        let idx = self.vars.len();
        if !self.var_bases.contains(&base_name) {
            self.var_bases.insert(base_name.clone());
        }
        self.vars.push(VarInfo {
            index: idx,
            name: name.clone(),
            base_name,
            indices,
            var_type,
            lower,
            upper,
            init: None,
        });
        self.vmap().insert(name, idx);
        idx
    }

    /// `var_map`, with the pending bulk-declared variables entered first.
    fn vmap(&self) -> std::cell::RefMut<'_, HashMap<String, usize>> {
        let mut m = self.var_map.borrow_mut();
        let mut pending = self.var_map_pending.borrow_mut();
        for (a, b) in pending.drain(..) {
            m.reserve(b - a);
            for i in a..b {
                m.entry(self.vars[i].name.clone()).or_insert(i);
            }
        }
        m
    }

    /// Evaluate a variable's optional `:= expr` start value under `env` and store it.
    fn set_var_init(
        &mut self,
        idx: usize,
        init: &Option<Expr>,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<(), CompileError> {
        if let Some(e) = init {
            let v = self.eval_scalar(e, env)?;
            self.vars[idx].init = Some(v);
        }
        Ok(())
    }

    fn eval_scalar(&self, expr: &Expr, env: &HashMap<String, (usize, String)>) -> Result<f64, CompileError> {
        match expr {
            Expr::Number(n) => Ok(*n),
            Expr::Ident(id) => {
                if let Some((pos, label)) = env.get(id) {
                    if let Ok(v) = label.parse::<f64>() {
                        return Ok(v);
                    }
                    return Ok((*pos + 1) as f64);
                }
                if let Some(ParamData::Scalar(v)) = self.params.get(id) {
                    return Ok(*v);
                }
                if self.var_domains.contains_key(id) || self.var_bases.contains(id.as_str()) {
                    return Err(CompileError(format!(
                        "'{id}' is a variable; it cannot be used where a number is needed (in data, a bound or an index)"
                    )));
                }
                if let Some(d) = self.param_domains.get(id).filter(|d| !d.is_empty()) {
                    return Err(CompileError(format!(
                        "Data '{id}' is indexed over {}; write '{id}[...]'",
                        d.join(", ")
                    )));
                }
                Err(CompileError(format!("Undefined identifier '{id}': no set index, data or variable has this name")))
            }
            Expr::Indexed { name, indices } => {
                let pos_list = self.resolve_indices(name, indices, env)?;
                match self.params.get(name) {
                    Some(ParamData::Vec1D(v)) if pos_list.len() == 1 => {
                        v.get(pos_list[0]).copied().ok_or_else(|| self.index_diagnostic(name, indices, env))
                    }
                    Some(ParamData::Mat2D(m)) if pos_list.len() == 2 => m
                        .get(pos_list[0])
                        .and_then(|r| r.get(pos_list[1]))
                        .copied()
                        .ok_or_else(|| {
                            CompileError(format!("Matrix param '{name}' index {:?} out of bounds", pos_list))
                        }),
                    _ => Err(self.index_diagnostic(name, indices, env)),
                }
            }
            Expr::FieldAccess { base, field } => {
                if let Some(v) = self.resolve_cross_model_field(base, field)? {
                    return Ok(v);
                }
                Err(CompileError(format!("Undefined field '{base}.{field}'")))
            }
            Expr::QualifiedIndexed { model, name, indices } => {
                self.resolve_cross_model_indexed(model, name, indices, env)
            }
            Expr::Unary { op, expr } => {
                let v = self.eval_scalar(expr, env)?;
                Ok(scalar_un(*op, v))
            }
            Expr::Binary { op, lhs, rhs } => {
                let a = self.eval_scalar(lhs, env)?;
                let b = self.eval_scalar(rhs, env)?;
                Ok(scalar_bin(*op, a, b))
            }
            Expr::Call { func, args } => {
                let vals: Result<Vec<f64>, _> = args.iter().map(|a| self.eval_scalar(a, env)).collect();
                scalar_call(func, &vals?).ok_or_else(|| CompileError(format!("Unsupported scalar function '{func}'")))
            }
            _ => Err(CompileError(format!("Cannot evaluate scalar expression: {expr:?}"))),
        }
    }

    fn resolve_cross_model_field(&self, model: &str, field: &str) -> Result<Option<f64>, CompileError> {
        let Some(snap) = self.ctx.model_results.get(model) else {
            return Ok(None);
        };
        if field == "objective" || field == "obj" {
            return snap
                .objective
                .map(Some)
                .ok_or_else(|| CompileError(format!("Model '{model}' has no objective value")));
        }
        if let Some(&v) = snap.var_values.get(field) {
            return Ok(Some(v));
        }
        Err(CompileError(format!(
            "Model '{model}' has no solved scalar variable or field '{field}'"
        )))
    }

    fn eval_index_label(
        &self,
        idx: &Expr,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<String, CompileError> {
        match idx {
            Expr::StringLit(s) => Ok(s.clone()),
            Expr::Ident(id) => {
                if let Some((_, lbl)) = env.get(id) {
                    return Ok(lbl.clone());
                }
                if let Some(ParamData::Scalar(v)) = self.params.get(id) {
                    return Ok(format_index_number(*v));
                }
                Ok(id.clone())
            }
            other => Ok(format_index_number(self.eval_scalar(other, env)?)),
        }
    }

    fn resolve_cross_model_indexed(
        &self,
        model: &str,
        name: &str,
        indices: &[Expr],
        env: &HashMap<String, (usize, String)>,
    ) -> Result<f64, CompileError> {
        let snap = self.ctx.model_results.get(model).ok_or_else(|| {
            CompileError(format!(
                "Model '{model}' has not been solved before referencing '{model}.{name}[...]'"
            ))
        })?;
        let mut labels = Vec::with_capacity(indices.len());
        for idx in indices {
            labels.push(self.eval_index_label(idx, env)?);
        }
        let key = format!("{name}[{}]", labels.join(","));
        snap.var_values.get(&key).copied().ok_or_else(|| {
            CompileError(format!(
                "Model '{model}' has no solved variable '{key}'"
            ))
        })
    }

    fn eval_guard(&self, expr: &Expr, env: &HashMap<String, (usize, String)>) -> Result<bool, CompileError> {
        let v = self.eval_scalar(expr, env)?;
        Ok(v != 0.0)
    }

    /// Shapes the numbers of one file column into a parameter: a scalar, a vector, or, for a
    /// parameter with two indices, a table filled row by row (the last index varies fastest, as in
    /// a long-format file sorted by the first index and then the second).
    fn column_param(&self, p: &ParamDecl, vals: Vec<f64>) -> Result<ParamData, CompileError> {
        match p.domains.len() {
            0 if vals.len() == 1 => Ok(ParamData::Scalar(vals[0])),
            0 | 1 => Ok(ParamData::Vec1D(vals)),
            2 => {
                let n1 = self.resolve_set_spec(&p.domains[0].set_expr)?.len();
                let n2 = self.resolve_set_spec(&p.domains[1].set_expr)?.len();
                if vals.len() != n1 * n2 {
                    return Err(CompileError(format!(
                        "Parameter '{}' has {} x {} = {} entries, but the column has {} numbers; \
                         a two-index parameter is read row by row (the second index varies fastest)",
                        p.name,
                        n1,
                        n2,
                        n1 * n2,
                        vals.len()
                    )));
                }
                Ok(ParamData::Mat2D(if n2 == 0 { vec![vec![]; n1] } else { vals.chunks(n2).map(|r| r.to_vec()).collect() }))
            }
            n => Err(CompileError(format!(
                "Parameter '{}' has {n} indices; a file column can fill a parameter with at most two",
                p.name
            ))),
        }
    }

    fn resolve_set_spec(&self, spec: &IndexSetSpec) -> Result<Rc<Vec<String>>, CompileError> {
        let empty = HashMap::default();
        match spec {
            IndexSetSpec::Named(n) => self
                .sets
                .get(n)
                .cloned()
                .ok_or_else(|| CompileError(format!("Undefined set '{n}'"))),
            IndexSetSpec::Range(a, b) => {
                let lo = self.eval_scalar(a, &empty)?.round() as i64;
                let hi = self.eval_scalar(b, &empty)?.round() as i64;
                Ok(Rc::new((lo..=hi).map(|i| i.to_string()).collect()))
            }
        }
    }

    /// The element combinations of `bindings`, visited in place (see `Combos`).
    fn combos(&self, bindings: &[IndexBinding]) -> Result<Combos, CompileError> {
        let sets = bindings.iter().map(|b| self.resolve_set_spec(&b.set)).collect::<Result<Vec<_>, _>>()?;
        Ok(Combos::new(sets, bindings.iter().map(|b| b.var.clone()).collect()))
    }

    fn resolve_indices(
        &self,
        target: &str,
        indices: &[Expr],
        env: &HashMap<String, (usize, String)>,
    ) -> Result<Vec<usize>, CompileError> {
        let domains = self.param_domains.get(target);
        let mut out = Vec::with_capacity(indices.len());
        for (dim_idx, idx_expr) in indices.iter().enumerate() {
            if let Expr::Ident(id) = idx_expr {
                if let Some((pos, label)) = env.get(id) {
                    // the index's position is the data position only when it ranges over the
                    // data's own index set; otherwise the element is looked up by its label
                    let elems = domains.and_then(|d| d.get(dim_idx)).and_then(|n| self.sets.get(n).map(|e| (n, e)));
                    match elems {
                        Some((set_name, elems)) if elems.get(*pos) != Some(label) => {
                            out.push(self.label_position(set_name, elems, label).ok_or_else(|| {
                                CompileError(format!("'{label}' is not an element of the index set '{set_name}' of '{target}'"))
                            })?);
                        }
                        _ => out.push(*pos),
                    }
                    continue;
                }
            }
            if let Expr::StringLit(s) = idx_expr {
                if let Some(doms) = domains.and_then(|d| d.get(dim_idx)) {
                    if let Some(elems) = self.sets.get(doms) {
                        if let Some(p) = elems.iter().position(|e| e == s) {
                            out.push(p);
                            continue;
                        }
                    }
                }
            }
            let num = self.eval_scalar(idx_expr, env)?.round() as isize;
            // A numeric index names a set element (e.g. bus 51 of a non-contiguous bus set),
            // the same way variables are resolved; fall back to 1-based position otherwise.
            if let Some(doms) = domains.and_then(|d| d.get(dim_idx)) {
                if let Some(elems) = self.sets.get(doms) {
                    let label = num.to_string();
                    if let Some(p) = elems.iter().position(|e| *e == label) {
                        out.push(p);
                        continue;
                    }
                }
            }
            if num < 1 {
                return Err(CompileError(format!(
                    "Index {num} out of bounds for '{target}' (1-based indexing)"
                )));
            }
            out.push((num - 1) as usize);
        }
        Ok(out)
    }

    /// Index of the variable `name[indices]` when `name` is a one- or two-dimensional variable
    /// declared over named sets; `None` sends the caller to the general lookup by name.
    fn fast_var_index(
        &self,
        name: &str,
        indices: &[Expr],
        env: &HashMap<String, (usize, String)>,
    ) -> Result<Option<usize>, CompileError> {
        let Some(doms) = self.var_domains.get(name) else { return Ok(None) };
        if doms.len() != indices.len() || doms.is_empty() || doms.len() > 2 {
            return Ok(None);
        }
        let mut pos = [0usize; 2];
        let mut labels: [Option<std::borrow::Cow<str>>; 2] = [None, None];
        for (d, (dom, e)) in doms.iter().zip(indices).enumerate() {
            let IndexSetSpec::Named(set) = dom else { return Ok(None) };
            let Some(elems) = self.sets.get(set) else { return Ok(None) };
            let bound = if let Expr::Ident(id) = e { env.get(id) } else { None };
            let (p, label) = match (e, bound) {
                (_, Some((p, label))) => {
                    if elems.get(*p) == Some(label) {
                        (*p, std::borrow::Cow::Borrowed(label.as_str()))
                    } else {
                        match self.label_position(set, elems, label) {
                            Some(q) => (q, std::borrow::Cow::Borrowed(label.as_str())),
                            None => return Ok(None),
                        }
                    }
                }
                (_, None) => {
                    // `k + c` / `k - c` over an integer set: the position follows directly
                    if let Some(q) = offset_position(e, env, elems) {
                        pos[d] = q;
                        labels[d] = Some(std::borrow::Cow::Borrowed(elems[q].as_str()));
                        continue;
                    }
                    let label = self.resolve_index_label(e, env)?;
                    match self.label_position(set, elems, &label) {
                        Some(q) => (q, std::borrow::Cow::Owned(label)),
                        None => return Ok(None),
                    }
                }
            };
            pos[d] = p;
            labels[d] = Some(label);
        }
        let idx = if doms.len() == 1 {
            match self.vector_vars.get(name).and_then(|v| v.get(pos[0])) {
                Some(&i) => i,
                None => return Ok(None),
            }
        } else {
            match self.matrix_vars.get(name).and_then(|(_, _, g)| g.get(pos[0]).and_then(|r| r.get(pos[1]))) {
                Some(&i) => i,
                None => return Ok(None),
            }
        };
        // variables whose element arrays were built from their own declared index sets need no
        // check; for the others confirm that this is the variable asked for (scenario or
        // symmetric storage differs)
        if self.plain_vars.contains(name) {
            return Ok(Some(idx));
        }
        let v = &self.vars[idx];
        let same = v.base_name == name
            && v.indices.len() == doms.len()
            && v.indices.iter().zip(labels.iter()).all(|(a, b)| b.as_deref() == Some(a.as_str()));
        Ok(if same { Some(idx) } else { None })
    }

    fn label_position(&self, set_name: &str, elems: &[String], label: &str) -> Option<usize> {
        // integer ranges such as 1..n: the position follows from the label
        if let (Ok(k), Some(Ok(first))) = (label.parse::<i64>(), elems.first().map(|e| e.parse::<i64>())) {
            let p = k - first;
            if p >= 0 && elems.get(p as usize).map(|e| e.as_str()) == Some(label) {
                return Some(p as usize);
            }
        }
        let cached = self.label_pos.borrow().get(set_name).cloned();
        let map = match cached {
            Some(m) if m.len() == elems.len() => m,
            _ => {
                let m: HashMap<String, usize> = elems.iter().enumerate().map(|(p, e)| (e.clone(), p)).collect();
                let m = std::rc::Rc::new(m);
                self.label_pos.borrow_mut().insert(set_name.to_string(), m.clone());
                m
            }
        };
        map.get(label).copied()
    }

    fn resolve_index_label(
        &self,
        idx_expr: &Expr,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<String, CompileError> {
        if let Expr::Ident(id) = idx_expr {
            if let Some((_, label)) = env.get(id) {
                return Ok(label.clone());
            }
        }
        if let Expr::StringLit(s) = idx_expr {
            return Ok(s.clone());
        }
        let v = self.eval_scalar(idx_expr, env)?;
        if (v - v.round()).abs() < 1e-12 {
            Ok(format!("{}", v.round() as i64))
        } else {
            Ok(format!("{v}"))
        }
    }

    /// Element lists of a parameter's index sets (at most two: FIRMA data are scalars, vectors or tables).
    /// A vector or table written in set order must have exactly one value per element of its
    /// index sets.
    fn check_data_shape(&self, p: &ParamDecl, data: &ParamData) -> Result<(), CompileError> {
        if p.domains.is_empty() || !matches!(p.value, Some(ParamValue::Vector(_)) | Some(ParamValue::Matrix(_))) {
            return Ok(());
        }
        let dims = self.param_dims(p)?;
        let set_name = |d: usize| match &p.domains[d].set_expr {
            IndexSetSpec::Named(n) => n.clone(),
            IndexSetSpec::Range(..) => "its range".to_string(),
        };
        match (data, dims.len()) {
            (ParamData::Vec1D(v), 1) if v.len() != dims[0].len() => Err(CompileError(format!(
                "Data '{}' has {} values but its index set {} has {} elements",
                p.name,
                v.len(),
                set_name(0),
                dims[0].len()
            ))),
            (ParamData::Mat2D(m), 2) => {
                if m.len() != dims[0].len() {
                    return Err(CompileError(format!(
                        "Data '{}' has {} rows but its first index set {} has {} elements",
                        p.name,
                        m.len(),
                        set_name(0),
                        dims[0].len()
                    )));
                }
                if let Some((r, row)) = m.iter().enumerate().find(|(_, r)| r.len() != dims[1].len()) {
                    return Err(CompileError(format!(
                        "Data '{}': row {} has {} values but the second index set {} has {} elements",
                        p.name,
                        r + 1,
                        row.len(),
                        set_name(1),
                        dims[1].len()
                    )));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// The reason an indexed name `name[indices]` could not be evaluated: undefined name, wrong
    /// number of indices, or an index outside the declared set.
    fn index_diagnostic(&self, name: &str, indices: &[Expr], env: &HashMap<String, (usize, String)>) -> CompileError {
        let (kind, declared): (&str, Vec<String>) = if let Some(d) = self.var_domains.get(name) {
            let sets = d
                .iter()
                .map(|s| match s {
                    IndexSetSpec::Named(n) => n.clone(),
                    IndexSetSpec::Range(..) => "a range".to_string(),
                })
                .collect();
            ("Variable", sets)
        } else if let Some(d) = self.param_domains.get(name) {
            ("Data", d.iter().map(|n| if n == "_range" { "a range".to_string() } else { n.clone() }).collect())
        } else if self.sets.contains_key(name) {
            return CompileError(format!("'{name}' is an index set and cannot be indexed; write 'i in {name}' in a sum or label"));
        } else {
            return CompileError(format!("Undefined identifier '{name}': no data or variable has this name"));
        };
        if declared.len() != indices.len() {
            return CompileError(format!(
                "{kind} '{name}' is declared over {} index set(s) [{}] but is used with {} index(es)",
                declared.len(),
                declared.join(", "),
                indices.len()
            ));
        }
        for (d, (e, set)) in indices.iter().zip(&declared).enumerate() {
            if let Ok(label) = self.resolve_index_label(e, env) {
                if let Some(elems) = self.sets.get(set) {
                    if !elems.iter().any(|x| x == &label) {
                        return CompileError(format!(
                            "{kind} '{name}': index {} is '{label}', which is not an element of its index set {set}",
                            d + 1
                        ));
                    }
                }
            }
        }
        CompileError(format!("{kind} '{name}[...]' could not be evaluated here"))
    }

    fn param_dims(&self, p: &ParamDecl) -> Result<Vec<Vec<String>>, CompileError> {
        if p.domains.len() > 2 {
            return Err(CompileError(format!(
                "Data '{}' has {} indices; FIRMA data have at most two (use a formula or a variable instead)",
                p.name,
                p.domains.len()
            )));
        }
        p.domains.iter().map(|d| self.resolve_set_spec(&d.set_expr).map(|s| s.to_vec())).collect()
    }

    /// `a[I] = {seattle: 350, ...}` / `d[I,J] = {(seattle, chicago): 1.7, ...}`; unlisted entries are 0.
    fn keyed_param(
        &self,
        p: &ParamDecl,
        entries: &[(Vec<String>, Expr)],
        env: &HashMap<String, (usize, String)>,
    ) -> Result<ParamData, CompileError> {
        let dims = self.param_dims(p)?;
        if dims.is_empty() {
            return Err(CompileError(format!("Data '{}' needs index sets to use a keyed table {{key: value}}", p.name)));
        }
        let pos = |d: usize, key: &str| -> Result<usize, CompileError> {
            dims[d].iter().position(|e| e == key).ok_or_else(|| {
                CompileError(format!("Data '{}': '{key}' is not an element of its index set", p.name))
            })
        };
        let mut v1 = vec![0.0; dims[0].len()];
        let mut v2 = vec![vec![0.0; dims.get(1).map_or(0, |d| d.len())]; dims[0].len()];
        for (key, e) in entries {
            if key.len() != dims.len() {
                return Err(CompileError(format!(
                    "Data '{}': key ({}) has {} part(s), expected {}",
                    p.name,
                    key.join(", "),
                    key.len(),
                    dims.len()
                )));
            }
            let val = self.eval_scalar(e, env)?;
            if dims.len() == 1 {
                v1[pos(0, &key[0])?] = val;
            } else {
                v2[pos(0, &key[0])?][pos(1, &key[1])?] = val;
            }
        }
        Ok(if dims.len() == 1 { ParamData::Vec1D(v1) } else { ParamData::Mat2D(v2) })
    }

    /// `c[i in I, j in J] = formula`, evaluated for every index tuple.
    /// `p[i in I, j in J] = formula` evaluated positionally: the formula is translated once into
    /// a tree whose data references are array positions, and the tree is evaluated for every
    /// element without looking names up. Formulas it does not cover (other index expressions,
    /// data over other sets, sums) return None and take the general path; an element whose data
    /// position is out of range is also left to the general path, which reports it.
    fn fast_formula_param(
        &self,
        p: &ParamDecl,
        vars: &[String],
        e: &Expr,
        env: &HashMap<String, (usize, String)>,
        dims: &[Vec<String>],
    ) -> Option<ParamData> {
        if dims.is_empty() || dims.len() != vars.len() {
            return None;
        }
        let sets: Vec<&str> = p
            .domains
            .iter()
            .map(|d| match &d.set_expr {
                IndexSetSpec::Named(n) => Some(n.as_str()),
                IndexSetSpec::Range(..) => None,
            })
            .collect::<Option<_>>()?;
        let prog = self.fast_expr(e, vars, &sets, env)?;
        // value of an index name in a formula: its label as a number, else its 1-based position
        let idx_val: Vec<Vec<f64>> = dims
            .iter()
            .map(|d| d.iter().enumerate().map(|(i, l)| l.parse::<f64>().unwrap_or((i + 1) as f64)).collect())
            .collect();
        let slow = |pos: &[usize]| -> Option<f64> {
            let mut local = env.clone();
            for (k, &i) in pos.iter().enumerate() {
                local.insert(vars[k].clone(), (i, dims[k][i].clone()));
            }
            self.eval_scalar(e, &local).ok()
        };
        let mut at = [0usize; 2];
        let mut val = |pos: &[usize]| -> Option<f64> {
            at[..pos.len()].copy_from_slice(pos);
            prog.eval(&at, &idx_val).or_else(|| slow(pos))
        };
        match dims.len() {
            1 => (0..dims[0].len()).map(|i| val(&[i])).collect::<Option<Vec<f64>>>().map(ParamData::Vec1D),
            2 => {
                let mut m = Vec::with_capacity(dims[0].len());
                for i in 0..dims[0].len() {
                    m.push((0..dims[1].len()).map(|j| val(&[i, j])).collect::<Option<Vec<f64>>>()?);
                }
                Some(ParamData::Mat2D(m))
            }
            _ => None,
        }
    }

    fn fast_expr<'a>(&'a self, e: &Expr, vars: &[String], sets: &[&str], env: &HashMap<String, (usize, String)>) -> Option<FastExpr<'a>> {
        let var_of = |x: &Expr| match x {
            Expr::Ident(id) => vars.iter().position(|v| v == id),
            _ => None,
        };
        let same_set = |name: &str, dim: usize, k: usize| {
            self.param_domains.get(name).and_then(|d| d.get(dim)).is_some_and(|s| s == sets[k])
        };
        Some(match e {
            Expr::Number(n) => FastExpr::Const(*n),
            Expr::Ident(id) => {
                if let Some(k) = vars.iter().position(|v| v == id) {
                    FastExpr::Index(k)
                } else if env.contains_key(id) {
                    return None;
                } else if let Some(ParamData::Scalar(v)) = self.params.get(id) {
                    FastExpr::Const(*v)
                } else {
                    return None;
                }
            }
            Expr::Indexed { name, indices } => match (self.params.get(name), indices.as_slice()) {
                (Some(ParamData::Vec1D(v)), [a]) => {
                    let k = var_of(a)?;
                    if !same_set(name, 0, k) {
                        return None;
                    }
                    FastExpr::Vec1(v, k)
                }
                (Some(ParamData::Mat2D(m)), [a, b]) => {
                    let (k1, k2) = (var_of(a)?, var_of(b)?);
                    if !same_set(name, 0, k1) || !same_set(name, 1, k2) {
                        return None;
                    }
                    FastExpr::Mat(m, k1, k2)
                }
                _ => return None,
            },
            Expr::Unary { op, expr } => FastExpr::Un(*op, Box::new(self.fast_expr(expr, vars, sets, env)?)),
            Expr::Binary { op, lhs, rhs } => FastExpr::Bin(
                *op,
                Box::new(self.fast_expr(lhs, vars, sets, env)?),
                Box::new(self.fast_expr(rhs, vars, sets, env)?),
            ),
            Expr::Call { func, args } => {
                let a: Vec<FastExpr> = args.iter().map(|x| self.fast_expr(x, vars, sets, env)).collect::<Option<_>>()?;
                scalar_call(func, &vec![1.0; a.len()])?; // a supported function with this many arguments
                FastExpr::Call(func.clone(), a)
            }
            _ => return None,
        })
    }

    /// `sum[i in I, j in J] a[i,j] * b[j] * x[i,j]`: a sum of one variable times data, over at
    /// most two index sets, with every index a sum index or an index fixed outside the sum. The
    /// variable position and the data positions follow from the index positions, so the terms
    /// are written directly into the term list, with the coefficients multiplied in the same
    /// order as the general path (the variable counts as 1). Anything else returns None.
    fn fast_linear_sum(&self, bindings: &[IndexBinding], body: &Expr, env: &HashMap<String, (usize, String)>) -> Option<SymValue> {
        if bindings.is_empty() || bindings.len() > 2 {
            return None;
        }
        let mut names = Vec::new();
        let mut set_names = Vec::new();
        let mut sets = Vec::new();
        for b in bindings {
            let (Some(v), IndexSetSpec::Named(sn)) = (&b.var, &b.set) else { return None };
            // a data or variable name that shadows the index would be read differently
            if self.params.contains_key(v) || self.var_map.borrow().contains_key(v) {
                return None;
            }
            names.push(v.as_str());
            set_names.push(sn.as_str());
            sets.push(self.sets.get(sn)?.clone());
        }
        // position of an index expression over the set `set`: a sum index, or a fixed position
        let ix = |e: &Expr, set: &str| -> Option<Ix> {
            let Expr::Ident(id) = e else { return None };
            if let Some(k) = names.iter().position(|n| n == id) {
                return (set_names[k] == set).then_some(Ix::Bind(k));
            }
            let (p, label) = env.get(id)?;
            let elems = self.sets.get(set)?;
            (elems.get(*p) == Some(label)).then_some(Ix::Fixed(*p))
        };
        let mut var: Option<(VarRef, Vec<Ix>)> = None;
        let coef = self.coef_expr(body, &ix, &mut var)?;
        let (vref, vix) = var?;
        let n0 = sets[0].len();
        let n1 = sets.get(1).map_or(1, |s| s.len());
        let mut terms = Vec::with_capacity(n0 * n1);
        let pos = |i: &Ix, at: &[usize; 2]| match i {
            Ix::Bind(k) => at[*k],
            Ix::Fixed(p) => *p,
        };
        for i in 0..n0 {
            for j in 0..n1 {
                let at = [i, j];
                let idx = match &vref {
                    VarRef::Vec(v) => *v.get(pos(&vix[0], &at))?,
                    VarRef::Mat(m) => *m.get(pos(&vix[0], &at))?.get(pos(&vix[1], &at))?,
                };
                terms.push((idx, coef.eval(&at, &pos)?));
            }
        }
        let mut acc = SumAcc::default();
        acc.terms = terms;
        Some(acc.finish())
    }

    /// The coefficient tree of a product of data and one variable (the variable becomes 1).
    fn coef_expr<'a>(&'a self, e: &Expr, ix: &dyn Fn(&Expr, &str) -> Option<Ix>, var: &mut Option<(VarRef<'a>, Vec<Ix>)>) -> Option<Coef<'a>> {
        Some(match e {
            Expr::Number(n) => Coef::Const(*n),
            Expr::Ident(id) => match self.params.get(id) {
                Some(ParamData::Scalar(v)) if !self.var_map.borrow().contains_key(id) => Coef::Const(*v),
                _ => return None,
            },
            Expr::Unary { op: UnaryOp::Neg, expr } => Coef::Neg(Box::new(self.coef_expr(expr, ix, var)?)),
            Expr::Binary { op: BinOp::Mul, lhs, rhs } => {
                Coef::Mul(Box::new(self.coef_expr(lhs, ix, var)?), Box::new(self.coef_expr(rhs, ix, var)?))
            }
            Expr::Indexed { name, indices } => {
                if let Some(doms) = self.var_domains.get(name) {
                    // the variable: over its own named sets, element arrays in declaration order
                    if var.is_some() || !self.plain_vars.contains(name) || doms.len() != indices.len() {
                        return None;
                    }
                    let mut v = Vec::new();
                    for (d, e) in doms.iter().zip(indices) {
                        let IndexSetSpec::Named(sn) = d else { return None };
                        v.push(ix(e, sn)?);
                    }
                    let r = match doms.len() {
                        1 => VarRef::Vec(self.vector_vars.get(name)?),
                        2 => VarRef::Mat(&self.matrix_vars.get(name)?.2),
                        _ => return None,
                    };
                    *var = Some((r, v));
                    return Some(Coef::One);
                }
                if self.vector_vars.contains_key(name) || self.matrix_vars.contains_key(name) {
                    return None;
                }
                let doms = self.param_domains.get(name)?;
                let mut v = Vec::new();
                for (d, e) in doms.iter().zip(indices) {
                    v.push(ix(e, d)?);
                }
                match (self.params.get(name)?, v.as_slice()) {
                    (ParamData::Vec1D(a), [i]) if indices.len() == 1 => Coef::Vec1(a, *i),
                    (ParamData::Mat2D(m), [i, j]) if indices.len() == 2 => Coef::Mat(m, *i, *j),
                    _ => return None,
                }
            }
            _ => return None,
        })
    }

    fn formula_param(
        &self,
        p: &ParamDecl,
        vars: &[String],
        e: &Expr,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<ParamData, CompileError> {
        let dims = self.param_dims(p)?;
        if let Some(d) = self.fast_formula_param(p, vars, e, env, &dims) {
            return Ok(d);
        }
        let mut local = env.clone();
        let at = |k: usize, i: usize, local: &mut HashMap<String, (usize, String)>| {
            local.insert(vars[k].clone(), (i, dims[k][i].clone()));
        };
        match dims.len() {
            1 => {
                let mut v = Vec::with_capacity(dims[0].len());
                for i in 0..dims[0].len() {
                    at(0, i, &mut local);
                    v.push(self.eval_scalar(e, &local)?);
                }
                Ok(ParamData::Vec1D(v))
            }
            2 => {
                let mut m = Vec::with_capacity(dims[0].len());
                for i in 0..dims[0].len() {
                    at(0, i, &mut local);
                    let mut row = Vec::with_capacity(dims[1].len());
                    for j in 0..dims[1].len() {
                        at(1, j, &mut local);
                        row.push(self.eval_scalar(e, &local)?);
                    }
                    m.push(row);
                }
                Ok(ParamData::Mat2D(m))
            }
            _ => Ok(ParamData::Scalar(self.eval_scalar(e, &local)?)),
        }
    }

    fn process_items(
        &mut self,
        items: &[ModelItem],
        prefix: Option<&str>,
        extra_env: &HashMap<String, (usize, String)>,
        objective_out: &mut Option<ObjectiveDecl>,
    ) -> Result<(), CompileError> {
        for item in items {
            let _timer = Timer::start(|| match item {
                ModelItem::Set(s) => format!("index {}", s.name),
                ModelItem::Param(p) => format!("given {}", p.name),
                ModelItem::Var(v) => format!("decide {}", v.name),
                _ => String::new(),
            });
            match item {
                ModelItem::Include(_) | ModelItem::DataLoad(_) => {}
                ModelItem::Set(s) => {
                    let elems = if let Some(b) = self.find_binding("set", &s.name) {
                        extract_column_strings(Path::new(&b.file_path), b.sheet.as_deref(), &b.column)
                            .map_err(CompileError)?
                    } else if let Some(val) = &s.value {
                        match val {
                            SetExpr::Range(a, b) => {
                                let lo = self.eval_scalar(a, extra_env)?.round() as i64;
                                let hi = self.eval_scalar(b, extra_env)?.round() as i64;
                                (lo..=hi).map(|i| i.to_string()).collect()
                            }
                            SetExpr::Literal(list) => list
                                .iter()
                                .map(|e| match e {
                                    SetElement::Str(st) => st.clone(),
                                    SetElement::Int(i) => i.to_string(),
                                })
                                .collect(),
                            SetExpr::FromData(dref) => {
                                let path = self.resolve_file(&dref.file);
                                extract_column_strings(&path, dref.sheet.as_deref(), &dref.column)
                                    .map_err(CompileError)?
                            }
                        }
                    } else {
                        return Err(CompileError(format!(
                            "Set '{}' has no values and no CSV/Excel data binding",
                            s.name
                        )));
                    };
                    self.label_pos.borrow_mut().remove(&s.name);
                    self.sets.insert(s.name.clone(), Rc::new(elems));
                }
                ModelItem::Param(p) => {
                    self.filter_index.borrow_mut().clear();
                    let dom_names: Vec<String> = p
                        .domains
                        .iter()
                        .map(|d| match &d.set_expr {
                            IndexSetSpec::Named(n) => n.clone(),
                            IndexSetSpec::Range(_, _) => "_range".to_string(),
                        })
                        .collect();
                    self.param_domains.insert(p.name.clone(), dom_names);

                    let data = if let Some(b) = self.find_binding("param", &p.name) {
                        let vals = extract_column_numbers(
                            Path::new(&b.file_path),
                            b.sheet.as_deref(),
                            &b.column,
                        )
                        .map_err(CompileError)?;
                        self.column_param(p, vals)?
                    } else if let Some(val) = &p.value {
                        match val {
                            ParamValue::Scalar(e) => ParamData::Scalar(self.eval_scalar(e, extra_env)?),
                            ParamValue::Vector(list) => {
                                let mut vals = Vec::with_capacity(list.len());
                                for e in list {
                                    vals.push(self.eval_scalar(e, extra_env)?);
                                }
                                ParamData::Vec1D(vals)
                            }
                            ParamValue::Matrix(rows) => {
                                let mut mat = Vec::with_capacity(rows.len());
                                for r in rows {
                                    let mut row_v = Vec::with_capacity(r.len());
                                    for e in r {
                                        row_v.push(self.eval_scalar(e, extra_env)?);
                                    }
                                    mat.push(row_v);
                                }
                                ParamData::Mat2D(mat)
                            }
                            ParamValue::Keyed(entries) => self.keyed_param(p, entries, extra_env)?,
                            ParamValue::Formula { vars, expr } => self.formula_param(p, vars, expr, extra_env)?,
                            ParamValue::FromData(dref) => {
                                let path = self.resolve_file(&dref.file);
                                let vals =
                                    extract_column_numbers(&path, dref.sheet.as_deref(), &dref.column)
                                        .map_err(CompileError)?;
                                self.column_param(p, vals)?
                            }
                        }
                    } else {
                        return Err(CompileError(format!(
                            "Parameter '{}' has no values and no CSV/Excel data binding",
                            p.name
                        )));
                    };
                    self.check_data_shape(p, &data)?;
                    self.params.insert(p.name.clone(), data);
                }
                ModelItem::Var(v) => {
                    self.register_var(v, prefix, extra_env)?;
                }
                ModelItem::Objective(obj) => {
                    *objective_out = Some(obj.clone());
                }
                ModelItem::SubjectTo(constrs) => {
                    for c in constrs {
                        let _timer = Timer::start(|| format!("constraint {}", c.name));
                        self.compile_constraint(c, prefix, extra_env)?;
                    }
                }
                ModelItem::Stage(st) => {
                    if !self.model_tags.iter().any(|t| t == "Stochastic Two-Stage") {
                        self.model_tags.push("Stochastic Two-Stage".to_string());
                    }
                    if let Some(binding) = &st.scenario_binding {
                        let elems = self.resolve_set_spec(&binding.set)?;
                        self.reformulation_notes.push(format!(
                            "Stochastic Stage {} expanded across {} scenarios into Deterministic Equivalent",
                            st.stage_num,
                            elems.len()
                        ));
                        // First register indexed vars across scenarios (once) or per-scenario
                        for (pos, label) in elems.iter().enumerate() {
                            let mut sc_env = extra_env.clone();
                            if let Some(var_name) = &binding.var {
                                sc_env.insert(var_name.clone(), (pos, label.clone()));
                            }
                            for sub in &st.items {
                                match sub {
                                    ModelItem::Var(v) => {
                                        self.register_var_with_scenario(v, label, &sc_env)?;
                                    }
                                    ModelItem::SubjectTo(cs) => {
                                        for c in cs {
                                            self.compile_constraint(c, None, &sc_env)?;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        }
                    } else {
                        self.process_items(&st.items, prefix, extra_env, objective_out)?;
                    }
                }
                ModelItem::Follower(fl) => {
                    self.compile_bilevel_follower(fl)?;
                }
            }
        }
        Ok(())
    }

    fn register_var_with_scenario(
        &mut self,
        v: &VarDecl,
        scenario_label: &str,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<(), CompileError> {
        let var_type = match v.domain {
            VarDomain::Binary => VarType::Binary,
            VarDomain::Integer => VarType::Integer,
            VarDomain::Continuous | VarDomain::Symmetric => VarType::Continuous,
        };
        let lower = match (&v.lower, var_type) {
            (Some(e), _) => self.eval_scalar(e, env)?,
            (None, VarType::Binary) => 0.0,
            (None, _) => -1e20,
        };
        let upper = match (&v.upper, var_type) {
            (Some(e), _) => self.eval_scalar(e, env)?,
            (None, VarType::Binary) => 1.0,
            (None, _) => 1e20,
        };
        if v.indices.is_empty() {
            let full_name = format!("{}[{}]", v.name, scenario_label);
            let idx = self.add_var(
                full_name,
                v.name.clone(),
                vec![scenario_label.to_string()],
                var_type,
                lower,
                upper,
            );
            self.vector_vars.entry(v.name.clone()).or_default().push(idx);
            self.plain_vars.remove(&v.name);
        } else {
            // Check if index already references the scenario variable
            let mut idx_labels = Vec::new();
            for b in &v.indices {
                if let IndexSetSpec::Named(n) = &b.set {
                    if let Some((_, lbl)) = env.get(n) {
                        idx_labels.push(lbl.clone());
                        continue;
                    }
                }
                idx_labels.push(scenario_label.to_string());
            }
            let full_name = format!("{}[{}]", v.name, idx_labels.join(","));
            let idx = self.add_var(
                full_name,
                v.name.clone(),
                idx_labels,
                var_type,
                lower,
                upper,
            );
            self.vector_vars.entry(v.name.clone()).or_default().push(idx);
            self.plain_vars.remove(&v.name);
        }
        Ok(())
    }

    fn register_var(
        &mut self,
        v: &VarDecl,
        prefix: Option<&str>,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<(), CompileError> {
        let var_type = match v.domain {
            VarDomain::Binary => VarType::Binary,
            VarDomain::Integer => VarType::Integer,
            VarDomain::Continuous | VarDomain::Symmetric => VarType::Continuous,
        };
        // Bounds that use the variable's own indices (`p[g in G] in [lo[g], hi[g]]`) are
        // evaluated per element below; all others once, here.
        let index_names: Vec<&String> = v.indices.iter().filter_map(|b| b.var.as_ref()).collect();
        let per_element = |e: &Option<Expr>| e.as_ref().map_or(false, |e| index_names.iter().any(|n| expr_mentions(e, n)));
        let (lower_each, upper_each) = (per_element(&v.lower), per_element(&v.upper));
        let lower = match (&v.lower, var_type) {
            (Some(_), _) if lower_each => -1e20,
            (Some(e), _) => self.eval_scalar(e, env)?,
            (None, VarType::Binary) => 0.0,
            (None, _) => -1e20,
        };
        let upper = match (&v.upper, var_type) {
            (Some(_), _) if upper_each => 1e20,
            (Some(e), _) => self.eval_scalar(e, env)?,
            (None, VarType::Binary) => 1.0,
            (None, _) => 1e20,
        };

        let base_full = match prefix {
            Some(p) => format!("{p}.{}", v.name),
            None => v.name.clone(),
        };
        if prefix.is_none() && !v.indices.is_empty() {
            self.var_domains
                .insert(v.name.clone(), v.indices.iter().map(|b| b.set.clone()).collect());
        }

        if v.indices.is_empty() {
            let idx = self.add_var(base_full.clone(), base_full, vec![], var_type, lower, upper);
            self.set_var_init(idx, &v.init, env)?;
            if let Some(p) = prefix {
                self.field_vars.insert((p.to_string(), v.name.clone()), idx);
            }
            return Ok(());
        }

        // Symmetric 2D Matrix variable for SDP
        if matches!(v.domain, VarDomain::Symmetric) && v.indices.len() == 2 {
            let r_elems = self.resolve_set_spec(&v.indices[0].set)?;
            let c_elems = self.resolve_set_spec(&v.indices[1].set)?;
            let n = r_elems.len();
            if n != c_elems.len() {
                return Err(CompileError(format!(
                    "Symmetric matrix variable '{}' must be square ({}x{})",
                    v.name,
                    n,
                    c_elems.len()
                )));
            }
            let mut grid = vec![vec![0usize; n]; n];
            for i in 0..n {
                for j in i..n {
                    let full_name = format!("{}[{},{}]", base_full, r_elems[i], c_elems[j]);
                    let idx = self.add_var(
                        full_name,
                        base_full.clone(),
                        vec![r_elems[i].clone(), c_elems[j].clone()],
                        VarType::Continuous,
                        lower,
                        upper,
                    );
                    grid[i][j] = idx;
                    grid[j][i] = idx;
                }
            }
            self.matrix_vars.insert(v.name.clone(), (n, n, grid));
            return Ok(());
        }

        let mut combos = self.combos(&v.indices)?;
        let mut idxs = Vec::with_capacity(combos.total());
        let needs_local = v.init.is_some() || lower_each || upper_each;
        let mut local = if needs_local { env.clone() } else { HashMap::default() };
        self.vars.reserve(combos.total());
        // a variable name declared for the first time cannot clash with an existing variable, so
        // its elements are appended directly and entered in `var_map` only if ever needed
        let fresh = !self.var_bases.contains(&base_full);
        let first = self.vars.len();
        if fresh {
            self.var_bases.insert(base_full.clone());
        }
        while combos.advance() {
            let labels = combos.labels();
            let mut full_name = String::with_capacity(base_full.len() + 2 + labels.iter().map(|l| l.len() + 1).sum::<usize>());
            full_name.push_str(&base_full);
            full_name.push('[');
            for (d, l) in labels.iter().enumerate() {
                if d > 0 {
                    full_name.push(',');
                }
                full_name.push_str(l);
            }
            full_name.push(']');
            if needs_local {
                combos.bind(&mut local);
            }
            let lo = if lower_each { self.eval_scalar(v.lower.as_ref().unwrap(), &local)? } else { lower };
            let hi = if upper_each { self.eval_scalar(v.upper.as_ref().unwrap(), &local)? } else { upper };
            let idx = if fresh {
                let idx = self.vars.len();
                self.vars.push(VarInfo {
                    index: idx,
                    name: full_name,
                    base_name: base_full.clone(),
                    indices: labels,
                    var_type,
                    lower: lo,
                    upper: hi,
                    init: None,
                });
                idx
            } else {
                self.add_var(full_name, base_full.clone(), labels, var_type, lo, hi)
            };
            if v.init.is_some() {
                self.set_var_init(idx, &v.init, &local)?;
            }
            idxs.push(idx);
        }
        if fresh && self.vars.len() > first {
            self.var_map_pending.borrow_mut().push((first, self.vars.len()));
        }
        let named = v.indices.iter().all(|b| matches!(b.set, IndexSetSpec::Named(_)));
        if fresh && prefix.is_none() && named && (1..=2).contains(&v.indices.len()) {
            self.plain_vars.insert(v.name.clone());
        } else {
            self.plain_vars.remove(&v.name);
        }
        if v.indices.len() == 1 {
            self.vector_vars.insert(v.name.clone(), idxs);
        } else if v.indices.len() == 2 {
            let r_len = self.resolve_set_spec(&v.indices[0].set)?.len();
            let c_len = self.resolve_set_spec(&v.indices[1].set)?.len();
            let mut grid = vec![vec![0usize; c_len]; r_len];
            for r in 0..r_len {
                for c in 0..c_len {
                    grid[r][c] = idxs[r * c_len + c];
                }
            }
            self.matrix_vars.insert(v.name.clone(), (r_len, c_len, grid));
        }
        Ok(())
    }

    /// Automatic Bi-Level Follower -> KKT + Fortuny-Amat Big-M MPEC MILP reformulation!
    fn compile_bilevel_follower(&mut self, fl: &FollowerDecl) -> Result<(), CompileError> {
        self.model_tags.push("Bi-Level (KKT/MPEC)".to_string());
        let mut fl_vars = Vec::new();
        let mut fl_obj: Option<ObjectiveDecl> = None;
        let mut fl_constrs = Vec::new();
        let empty = HashMap::default();

        for item in &fl.items {
            match item {
                ModelItem::Var(v) => {
                    self.register_var(v, Some(&fl.name), &empty)?;
                    if let Some(&idx) = self.field_vars.get(&(fl.name.clone(), v.name.clone())) {
                        fl_vars.push((v.name.clone(), idx, v.lower.is_some(), v.upper.is_some()));
                    }
                }
                ModelItem::Objective(o) => fl_obj = Some(o.clone()),
                ModelItem::SubjectTo(cs) => fl_constrs.extend(cs.clone()),
                _ => {}
            }
        }

        // Map follower's own unqualified variable names temporarily when evaluating follower expressions
        let mut fl_env_aliases = Vec::new();
        for (vname, idx, _, _) in &fl_vars {
            if !self.vmap().contains_key(vname) {
                self.vmap().insert(vname.clone(), *idx);
                fl_env_aliases.push(vname.clone());
            }
        }

        // 1. Add follower primal constraints and collect dual variables
        struct DualEntry {
            dual_idx: usize,
            slack_affine: AffineExpr, // g(x) <= 0 => slack = -g(x) >= 0
            grad_wrt_y: HashMap<usize, f64>,
            cname: String,
        }
        let mut dual_entries = Vec::new();
        let big_m_primal = 1000.0;
        let big_m_dual = 1000.0;

        for (k, c) in fl_constrs.iter().enumerate() {
            let lhs = self.eval_sym(&c.lhs, &empty)?;
            let rhs = self.eval_sym(&c.rhs, &empty)?;
            let diff = lhs.add_owned(rhs.scale_owned(-1.0));
            let aff = diff.as_affine().ok_or_else(|| {
                CompileError(format!("Follower constraint '{}' must be affine for KKT reformulation", c.name))
            })?;

            // Normalize to g(x) <= 0 (for Le: lhs - rhs <= 0; for Ge: rhs - lhs <= 0)
            let (g_expr, is_eq) = match c.op {
                CompOp::Le => (aff.clone(), false),
                CompOp::Ge => {
                    let mut neg = AffineExpr::zero();
                    neg.add_scaled(aff, -1.0);
                    (neg, false)
                }
                CompOp::Eq => (aff.clone(), true),
                _ => {
                    return Err(CompileError(
                        "Follower KKT reformulation supports linear <=, >=, == constraints".into(),
                    ))
                }
            };

            // Primal constraint: g(x) <= 0  <=>  sum c_i x_i <= -const
            self.constraints.push(LinearConstraint {
                name: format!("{}_{}", fl.name, c.name),
                coeffs: g_expr.terms.clone(),
                op: if is_eq { ConstraintOp::Eq } else { ConstraintOp::Le },
                rhs: -g_expr.constant,
            });

            let dual_name = c
                .dual
                .clone()
                .unwrap_or_else(|| format!("{}_dual_{}", fl.name, k + 1));
            let dual_full = format!("{}.{}", fl.name, dual_name);
            let dual_idx = self.add_var(
                dual_full.clone(),
                dual_full,
                vec![],
                VarType::Continuous,
                if is_eq { -big_m_dual } else { 0.0 },
                big_m_dual,
            );
            self.field_vars
                .insert((fl.name.clone(), dual_name.clone()), dual_idx);

            let mut grad_wrt_y = HashMap::default();
            for &(vidx, coeff) in &g_expr.terms {
                grad_wrt_y.insert(vidx, coeff);
            }

            if !is_eq {
                let mut slack = AffineExpr::zero();
                slack.add_scaled(&g_expr, -1.0); // slack = -g(x) >= 0
                dual_entries.push(DualEntry {
                    dual_idx,
                    slack_affine: slack,
                    grad_wrt_y,
                    cname: c.name.clone(),
                });
            }
        }

        // 2. KKT Stationarity for each follower variable y:
        //    dL/dy = d(f_follower)/dy + sum_k mu_k * dg_k/dy = 0
        if let Some(obj) = fl_obj {
            let obj_sym = self.eval_sym(&obj.expr, &empty)?;
            let sign = if obj.sense == ObjSense::Minimize { 1.0 } else { -1.0 };
            let (obj_aff, obj_quad) = obj_sym.to_quad_parts();

            for (vname, y_idx, has_lb, _) in &fl_vars {
                let mut stat = AffineExpr::zero();
                // Linear derivative of follower objective wrt y
                for &(i, c) in &obj_aff.terms {
                    if i == *y_idx {
                        stat.constant += sign * c;
                    }
                }
                // Bilinear/Quadratic derivative of follower objective wrt y (e.g. bid_price * dispatch => d/d(dispatch) = bid_price!)
                for &(i, j, q) in &obj_quad {
                    if i == *y_idx && j == *y_idx {
                        stat.add_scaled(&AffineExpr::var(*y_idx, sign * 2.0 * q), 1.0);
                    } else if i == *y_idx {
                        stat.add_scaled(&AffineExpr::var(j, sign * q), 1.0);
                    } else if j == *y_idx {
                        stat.add_scaled(&AffineExpr::var(i, sign * q), 1.0);
                    }
                }
                // + sum_k mu_k * dg_k/dy
                for d in &dual_entries {
                    if let Some(&g_coeff) = d.grad_wrt_y.get(y_idx) {
                        stat.add_scaled(&AffineExpr::var(d.dual_idx, g_coeff), 1.0);
                    }
                }
                // If y >= 0 lower bound, add dual multiplier s_lb >= 0: stat - s_lb == 0, s_lb * y == 0
                if *has_lb {
                    let y_lb = self.vars[*y_idx].lower;
                    if y_lb.abs() < 1e15 {
                        let s_idx = self.add_var(
                            format!("{}.dual_lb_{vname}", fl.name),
                            format!("{}.dual_lb_{vname}", fl.name),
                            vec![],
                            VarType::Continuous,
                            0.0,
                            big_m_dual,
                        );
                        stat.add_scaled(&AffineExpr::var(s_idx, -1.0), 1.0);
                        // Complementarity for y - y_lb >= 0 and s_idx >= 0
                        let b_idx = self.add_var(
                            format!("{}.kkt_bin_lb_{vname}", fl.name),
                            format!("{}.kkt_bin_lb_{vname}", fl.name),
                            vec![],
                            VarType::Binary,
                            0.0,
                            1.0,
                        );
                        // y - y_lb <= M * (1 - b)  =>  y + M*b <= M + y_lb
                        self.constraints.push(LinearConstraint {
                            name: format!("KKT_PrimalLB_{vname}"),
                            coeffs: vec![(*y_idx, 1.0), (b_idx, big_m_primal)],
                            op: ConstraintOp::Le,
                            rhs: big_m_primal + y_lb,
                        });
                        // s_idx <= M * b  =>  s_idx - M*b <= 0
                        self.constraints.push(LinearConstraint {
                            name: format!("KKT_DualLB_{vname}"),
                            coeffs: vec![(s_idx, 1.0), (b_idx, -big_m_dual)],
                            op: ConstraintOp::Le,
                            rhs: 0.0,
                        });
                    }
                }
                self.constraints.push(LinearConstraint {
                    name: format!("KKT_Stationarity_{}_{vname}", fl.name),
                    coeffs: stat.terms,
                    op: ConstraintOp::Eq,
                    rhs: -stat.constant,
                });
            }
        }

        // 3. Fortuny-Amat Big-M Complementarity for every inequality constraint:
        //    slack_k <= M * (1 - b_k)  and  mu_k <= M * b_k,  b_k in {0, 1}
        for d in &dual_entries {
            let b_idx = self.add_var(
                format!("{}.kkt_bin_{}", fl.name, d.cname),
                format!("{}.kkt_bin_{}", fl.name, d.cname),
                vec![],
                VarType::Binary,
                0.0,
                1.0,
            );
            // slack + M * b <= M
            let mut c1 = d.slack_affine.clone();
            c1.add_scaled(&AffineExpr::var(b_idx, big_m_primal), 1.0);
            self.constraints.push(LinearConstraint {
                name: format!("KKT_CompPrimal_{}", d.cname),
                coeffs: c1.terms,
                op: ConstraintOp::Le,
                rhs: big_m_primal - c1.constant,
            });
            // mu - M * b <= 0
            self.constraints.push(LinearConstraint {
                name: format!("KKT_CompDual_{}", d.cname),
                coeffs: vec![(d.dual_idx, 1.0), (b_idx, -big_m_dual)],
                op: ConstraintOp::Le,
                rhs: 0.0,
            });
        }

        // Clean temporary unqualified aliases
        for alias in fl_env_aliases {
            self.vmap().remove(&alias);
        }

        self.reformulation_notes.push(format!(
            "Bi-Level follower '{}' automatically reformulated via KKT + Fortuny-Amat Big-M MPEC ({} complementarity binary indicators)",
            fl.name,
            dual_entries.len()
        ));
        Ok(())
    }

    fn compile_constraint(
        &mut self,
        c: &ConstraintDecl,
        prefix: Option<&str>,
        base_env: &HashMap<String, (usize, String)>,
    ) -> Result<(), CompileError> {
        let mut combos = self.combos(&c.indices)?;
        let mut env = base_env.clone();
        while combos.advance() {
            combos.bind(&mut env);
            if let Some(guard) = &c.guard {
                if !self.eval_guard(guard, &env)? {
                    continue;
                }
            }
            let cname = if c.indices.is_empty() {
                match prefix {
                    Some(p) => format!("{p}_{}", c.name),
                    None => c.name.clone(),
                }
            } else {
                let mut n = String::with_capacity(c.name.len() + 12);
                n.push_str(&c.name);
                n.push('[');
                for d in 0..c.indices.len() {
                    if d > 0 {
                        n.push(',');
                    }
                    n.push_str(combos.label(d));
                }
                n.push(']');
                n
            };

            // Handle PSD cone constraint: X >=_psd 0 or X <=_psd 0
            if matches!(c.op, CompOp::GePsd | CompOp::LePsd) {
                self.compile_psd_constraint(&cname, &c.lhs, c.op, &c.rhs)?;
                continue;
            }

            // Handle SOCP constraint: norm2(...) <= rhs
            if let Expr::Call { func, args } = &c.lhs {
                if func == "norm2" && c.op == CompOp::Le {
                    self.compile_soc_constraint(&cname, args, &c.rhs, &env)?;
                    continue;
                }
            }

            // Standard linear or NLP constraint
            self.emit_single_constraint(&cname, &c.lhs, c.op, &c.rhs, &env)?;
            if let Some((op2, rhs2)) = &c.chained {
                self.emit_single_constraint(&format!("{cname}_upper"), &c.rhs, *op2, rhs2, &env)?;
            }
        }
        Ok(())
    }

    fn compile_psd_constraint(
        &mut self,
        cname: &str,
        lhs: &Expr,
        op: CompOp,
        _rhs: &Expr,
    ) -> Result<(), CompileError> {
        let sign = if op == CompOp::GePsd { 1.0 } else { -1.0 };
        if let Expr::Ident(mat_name) = lhs {
            if let Some((n, _, grid)) = self.matrix_vars.get(mat_name).cloned() {
                let mut entries = Vec::with_capacity(n);
                for r in 0..n {
                    let mut row = Vec::with_capacity(n);
                    for col in 0..n {
                        row.push(AffineExpr::var(grid[r][col], sign));
                    }
                    entries.push(row);
                }
                self.psd_cones.push(PsdConstraint {
                    name: cname.to_string(),
                    dim: n,
                    entries,
                });
                if !self.model_tags.iter().any(|t| t == "Semidefinite (SDP)") {
                    self.model_tags.push("Semidefinite (SDP)".to_string());
                }
                return Ok(());
            }
        }
        Err(CompileError(format!(
            "PSD constraint '{cname}' expects a Symmetric matrix variable on LHS"
        )))
    }

    fn compile_soc_constraint(
        &mut self,
        cname: &str,
        norm_args: &[Expr],
        rhs_expr: &Expr,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<(), CompileError> {
        let rhs_sym = self.eval_sym(rhs_expr, env)?;
        let rhs_aff = rhs_sym.as_affine().ok_or_else(|| {
            CompileError(format!("RHS of norm2 constraint '{cname}' must be affine"))
        })?;

        let mut vec_affines = Vec::new();
        for arg in norm_args {
            // Case 1: Matrix * Vector product `A * y`
            if let Expr::Binary {
                op: BinOp::Mul,
                lhs,
                rhs,
            } = arg
            {
                if let (Expr::Ident(mat_name), Expr::Ident(vec_name)) = (&**lhs, &**rhs) {
                    if let (Some(ParamData::Mat2D(mat)), Some(v_idxs)) =
                        (self.params.get(mat_name), self.vector_vars.get(vec_name))
                    {
                        for row in mat {
                            let mut aff = AffineExpr::zero();
                            for (j, &a_ij) in row.iter().enumerate() {
                                if j < v_idxs.len() && !(a_ij.abs() <= 1e-15) {
                                    aff.add_scaled(&AffineExpr::var(v_idxs[j], a_ij), 1.0);
                                }
                            }
                            vec_affines.push(aff);
                        }
                        continue;
                    }
                }
            }
            // Case 2: Whole 1D vector variable `norm2(y)`
            if let Expr::Ident(vname) = arg {
                if let Some(v_idxs) = self.vector_vars.get(vname) {
                    for &idx in v_idxs {
                        vec_affines.push(AffineExpr::var(idx, 1.0));
                    }
                    continue;
                }
            }
            // Case 3: General scalar affine argument
            let sym = self.eval_sym(arg, env)?;
            let aff = sym.as_affine().ok_or_else(|| {
                CompileError(format!("Argument inside norm2() in '{cname}' must be affine"))
            })?;
            vec_affines.push(aff.clone());
        }

        self.soc_cones.push(SocConstraint {
            name: cname.to_string(),
            args: vec_affines,
            rhs: rhs_aff.clone(),
        });
        if !self.model_tags.iter().any(|t| t == "Second-Order Cone (SOCP)") {
            self.model_tags.push("Second-Order Cone (SOCP)".to_string());
        }
        Ok(())
    }

    fn emit_single_constraint(
        &mut self,
        cname: &str,
        lhs: &Expr,
        op: CompOp,
        rhs: &Expr,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<(), CompileError> {
        let l = self.eval_sym(lhs, env)?;
        let r = self.eval_sym(rhs, env)?;
        let mut diff = l.add_owned(r.scale_owned(-1.0));
        if let SymValue::Quadratic { quad, .. } = &mut diff {
            merge_quad(quad);
        }
        let cop = match op {
            CompOp::Le => ConstraintOp::Le,
            CompOp::Ge => ConstraintOp::Ge,
            CompOp::Eq => ConstraintOp::Eq,
            _ => return Err(CompileError(format!("Unsupported operator in '{cname}'"))),
        };
        if let Some(aff) = diff.as_affine() {
            self.constraints.push(LinearConstraint {
                name: cname.to_string(),
                coeffs: aff.terms.clone(),
                op: cop,
                rhs: -aff.constant,
            });
        } else {
            let mut func = diff.into_nl();
            func.normalize();
            // keep the constant on the right-hand side, as for linear constraints
            let rhs = -func.constant;
            func.constant = 0.0;
            self.nlp_constraints.push(NlpConstraint { name: cname.to_string(), func, op: cop, rhs });
            if !self.model_tags.iter().any(|t| t == "Nonlinear (NLP)") {
                self.model_tags.push("Nonlinear (NLP)".to_string());
            }
        }
        Ok(())
    }

    fn eval_sym(
        &mut self,
        expr: &Expr,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<SymValue, CompileError> {
        match expr {
            Expr::Number(n) => Ok(SymValue::Affine(AffineExpr::constant(*n))),
            Expr::StringLit(_) => Err(CompileError("Unexpected string literal in math expression".into())),
            Expr::Ident(id) => {
                if let Some(idx) = self.var_map.borrow().get(id).copied() {
                    return Ok(SymValue::Affine(AffineExpr::var(idx, 1.0)));
                }
                if let Some(ParamData::Scalar(v)) = self.params.get(id) {
                    return Ok(SymValue::Affine(AffineExpr::constant(*v)));
                }
                if let Some((pos, lbl)) = env.get(id) {
                    if let Ok(v) = lbl.parse::<f64>() {
                        return Ok(SymValue::Affine(AffineExpr::constant(v)));
                    }
                    return Ok(SymValue::Affine(AffineExpr::constant((*pos + 1) as f64)));
                }
                Err(CompileError(format!("Undefined identifier '{id}'")))
            }
            Expr::FieldAccess { base, field } => {
                if let Some(&idx) = self.field_vars.get(&(base.clone(), field.clone())) {
                    return Ok(SymValue::Affine(AffineExpr::var(idx, 1.0)));
                }
                let combined = format!("{base}.{field}");
                if let Some(idx) = self.var_map.borrow().get(&combined).copied() {
                    return Ok(SymValue::Affine(AffineExpr::var(idx, 1.0)));
                }
                if let Some(v) = self.resolve_cross_model_field(base, field)? {
                    return Ok(SymValue::Affine(AffineExpr::constant(v)));
                }
                Err(CompileError(format!("Undefined field '{base}.{field}'")))
            }
            Expr::QualifiedIndexed { model, name, indices } => {
                let v = self.resolve_cross_model_indexed(model, name, indices, env)?;
                Ok(SymValue::Affine(AffineExpr::constant(v)))
            }
            Expr::Indexed { name, indices } => {
                // the common case first: a variable over its declared index sets
                if self.var_domains.contains_key(name) {
                    if let Some(idx) = self.fast_var_index(name, indices, env)? {
                        return Ok(SymValue::Affine(AffineExpr::var(idx, 1.0)));
                    }
                }
                // data: no variable has this name
                if self.params.contains_key(name)
                    && !self.vector_vars.contains_key(name)
                    && !self.matrix_vars.contains_key(name)
                    && !self.var_domains.contains_key(name)
                {
                    let v = self.eval_scalar(expr, env)?;
                    return Ok(SymValue::Affine(AffineExpr::constant(v)));
                }
                // a variable over named index sets: found by position, no name string needed
                if let Some(idx) = self.fast_var_index(name, indices, env)? {
                    return Ok(SymValue::Affine(AffineExpr::var(idx, 1.0)));
                }
                // Check if variable first
                let labels: Result<Vec<String>, _> = indices
                    .iter()
                    .map(|e| self.resolve_index_label(e, env))
                    .collect();
                let labels = labels?;
                let full_var_name = format!("{name}[{}]", labels.join(","));
                if let Some(idx) = self.vmap().get(&full_var_name).copied() {
                    return Ok(SymValue::Affine(AffineExpr::var(idx, 1.0)));
                }
                // Check symmetric matrix swapped indices `X[j, i]`
                if labels.len() == 2 {
                    let swapped = format!("{name}[{},{}]", labels[1], labels[0]);
                    if let Some(idx) = self.vmap().get(&swapped).copied() {
                        return Ok(SymValue::Affine(AffineExpr::var(idx, 1.0)));
                    }
                }
                // Otherwise parameter
                let v = self.eval_scalar(expr, env)?;
                Ok(SymValue::Affine(AffineExpr::constant(v)))
            }
            Expr::Unary { op, expr } => {
                let inner = self.eval_sym(expr, env)?;
                match op {
                    UnaryOp::Neg => Ok(inner.scale_owned(-1.0)),
                    UnaryOp::Not => Err(CompileError("Logical 'not' cannot be used in numeric expression".into())),
                }
            }
            Expr::Binary { op, lhs, rhs } => {
                let l = self.eval_sym(lhs, env)?;
                let r = self.eval_sym(rhs, env)?;
                match op {
                    BinOp::Add => Ok(l.add_owned(r)),
                    BinOp::Sub => Ok(l.add_owned(r.scale_owned(-1.0))),
                    BinOp::Mul => Ok(l.mul_owned(r)),
                    BinOp::Div => {
                        if let Some(ra) = r.as_affine() {
                            if ra.terms.is_empty() && ra.constant.abs() > 1e-15 {
                                return Ok(l.scale_owned(1.0 / ra.constant));
                            }
                        }
                        Ok(SymValue::term(l.to_tape().binary(NlOp::Div, r.to_tape())))
                    }
                    BinOp::Pow => {
                        if let Some(ra) = r.as_affine() {
                            if ra.terms.is_empty() {
                                let exp = ra.constant;
                                if (exp - 2.0).abs() < 1e-12 {
                                    return Ok(l.mul(&l));
                                }
                                if let Some(la) = l.as_affine() {
                                    if la.terms.is_empty() {
                                        return Ok(SymValue::Affine(AffineExpr::constant(
                                            la.constant.powf(exp),
                                        )));
                                    }
                                }
                            }
                        }
                        if let Some(c) = r.constant_value() {
                            if c == 1.0 {
                                return Ok(l);
                            }
                            return Ok(SymValue::term(l.to_tape().unary(NlOp::PowC(c))));
                        }
                        Ok(SymValue::term(l.to_tape().binary(NlOp::Pow, r.to_tape())))
                    }
                    _ => Err(CompileError(format!("Comparison operator {op:?} not allowed here"))),
                }
            }
            Expr::Sum { bindings, guard, body } => {
                // Fast path: sum(i in S where p[i] == expr) body  -> scan numeric param vector only
                if let (1, Some(g)) = (bindings.len(), guard) {
                    if let Some(matches) = self.fast_filter_matches(&bindings[0], g, env)? {
                        let mut acc = SumAcc::default();
                        let var_name = bindings[0].var.clone();
                        let mut sub_env = env.clone();
                        for (pos, lbl) in matches {
                            if let Some(vn) = &var_name {
                                sub_env.insert(vn.clone(), (pos, lbl));
                            }
                            let term = self.eval_sym(body, &sub_env)?;
                            acc.push(term);
                        }
                        return Ok(acc.finish());
                    }
                }
                if guard.is_none() {
                    if let Some(v) = self.fast_linear_sum(bindings, body, env) {
                        return Ok(v);
                    }
                }
                let mut combos = self.combos(bindings)?;
                let mut acc = SumAcc::default();
                let mut sub_env = env.clone();
                while combos.advance() {
                    combos.bind(&mut sub_env);
                    if let Some(g) = guard {
                        if !self.eval_guard(g, &sub_env)? {
                            continue;
                        }
                    }
                    let term = self.eval_sym(body, &sub_env)?;
                    acc.push(term);
                }
                Ok(acc.finish())
            }
            Expr::Expectation { binding, body } => {
                let elems = self.resolve_set_spec(&binding.set)?;
                let probs = self.get_scenario_probs(&elems);
                let mut acc = SymValue::Affine(AffineExpr::zero());
                for (pos, lbl) in elems.iter().enumerate() {
                    let mut sub_env = env.clone();
                    if let Some(vn) = &binding.var {
                        sub_env.insert(vn.clone(), (pos, lbl.clone()));
                    }
                    let term = self.eval_sym(body, &sub_env)?;
                    acc = acc.add_owned(term.scale_owned(probs[pos]));
                }
                Ok(acc)
            }
            Expr::Cvar { alpha, binding, body } => {
                // Rockafellar-Uryasev exact linear reformulation:
                // CVaR_alpha(L) = min_{eta, z >= 0}  eta + 1/(1 - alpha) * sum_w p_w * z_w
                // s.t. z_w >= L_w - eta   for all w in Omega
                let a_val = self.eval_scalar(alpha, env)?;
                if !(0.0..1.0).contains(&a_val) {
                    return Err(CompileError(format!("CVaR alpha must be in (0, 1), got {a_val}")));
                }
                self.cvar_counter += 1;
                let cid = self.cvar_counter;
                let elems = self.resolve_set_spec(&binding.set)?;
                let probs = self.get_scenario_probs(&elems);

                let eta_idx = self.add_var(
                    format!("_cvar_eta_{cid}"),
                    format!("_cvar_eta_{cid}"),
                    vec![],
                    VarType::Continuous,
                    -1e15,
                    1e15,
                );
                let mut cvar_expr = AffineExpr::var(eta_idx, 1.0);
                let inv_tail = 1.0 / (1.0 - a_val);

                for (pos, lbl) in elems.iter().enumerate() {
                    let mut sub_env = env.clone();
                    if let Some(vn) = &binding.var {
                        sub_env.insert(vn.clone(), (pos, lbl.clone()));
                    }
                    let loss_sym = self.eval_sym(body, &sub_env)?;
                    let loss_aff = loss_sym.as_affine().ok_or_else(|| {
                        CompileError("CVaR inner loss expression must be affine".into())
                    })?;
                    let z_idx = self.add_var(
                        format!("_cvar_z_{cid}[{lbl}]"),
                        format!("_cvar_z_{cid}"),
                        vec![lbl.clone()],
                        VarType::Continuous,
                        0.0,
                        1e15,
                    );
                    // z_w - loss_w + eta >= 0  <=>  loss_w - eta - z_w <= 0
                    let mut c_aff = loss_aff.clone();
                    c_aff.add_scaled(&AffineExpr::var(eta_idx, -1.0), 1.0);
                    c_aff.add_scaled(&AffineExpr::var(z_idx, -1.0), 1.0);
                    self.constraints.push(LinearConstraint {
                        name: format!("CVaR_Tail_{cid}[{lbl}]"),
                        coeffs: c_aff.terms,
                        op: ConstraintOp::Le,
                        rhs: -c_aff.constant,
                    });
                    cvar_expr.add_scaled(&AffineExpr::var(z_idx, probs[pos] * inv_tail), 1.0);
                }
                self.reformulation_notes.push(format!(
                    "CVaR(alpha={a_val:.2}) automatically linearized via Rockafellar-Uryasev formulation ({} scenarios)",
                    elems.len()
                ));
                if !self.model_tags.iter().any(|t| t == "Stochastic CVaR") {
                    self.model_tags.push("Stochastic CVaR".to_string());
                }
                Ok(SymValue::Affine(cvar_expr))
            }
            Expr::Call { func, args } => {
                // Handle trace(C * X) or trace(X) for SDP!
                if func == "trace" && args.len() == 1 {
                    return self.eval_trace(&args[0]);
                }
                // Handle norm2(y)^2 pattern (norm2 itself inside objective -> handled if squared)
                if func == "norm2" && args.len() == 1 {
                    if let Expr::Ident(vname) = &args[0] {
                        if let Some(v_idxs) = self.vector_vars.get(vname) {
                            // Symbolic placeholder for squared norm if exponentiated, else nonlinear
                            let quad: Vec<(usize, usize, f64)> = v_idxs.iter().map(|&i| (i, i, 1.0)).collect();
                            return Ok(SymValue::term(Tape::from_poly(0.0, &[], &quad).unary(NlOp::Sqrt)));
                        }
                    }
                }
                // Standard NLP functions: sin, cos, exp, log, sqrt, abs
                let arg_syms: Result<Vec<SymValue>, _> =
                    args.iter().map(|a| self.eval_sym(a, env)).collect();
                let arg_syms = arg_syms?;
                if arg_syms
                    .iter()
                    .all(|s| s.as_affine().map(|a| a.terms.is_empty()).unwrap_or(false))
                {
                    let v = self.eval_scalar(expr, env)?;
                    return Ok(SymValue::Affine(AffineExpr::constant(v)));
                }
                match (func.as_str(), arg_syms.as_slice()) {
                    (f, [a]) => match NlOp::unary_from_name(f) {
                        Some(op) => Ok(SymValue::term(a.to_tape().unary(op))),
                        None => Err(CompileError(format!("Unknown function '{f}' of one argument"))),
                    },
                    ("min", [a, b]) => Ok(SymValue::term(a.to_tape().binary(NlOp::Min, b.to_tape()))),
                    ("max", [a, b]) => Ok(SymValue::term(a.to_tape().binary(NlOp::Max, b.to_tape()))),
                    (f, args) => Err(CompileError(format!("Unknown function '{f}' of {} arguments", args.len()))),
                }
            }
        }
    }

    /// Free index names of a plot expression with the set each one ranges over, inferred from
    /// the declaration of the variable or parameter it indexes (`Pg[g]` -> g in G).
    fn plot_free_indices(&self, e: &Expr, bound: &mut Vec<String>, out: &mut Vec<(String, Option<IndexSetSpec>)>) {
        let is_known = |s: &CompilerState, id: &str| {
            s.sets.contains_key(id) || s.params.contains_key(id) || s.var_map.borrow().contains_key(id)
        };
        match e {
            Expr::Indexed { name, indices } => {
                let declared = self.var_domains.contains_key(name)
                    || self.params.contains_key(name)
                    || self.vector_vars.contains_key(name)
                    || self.matrix_vars.contains_key(name);
                if !declared && !out.iter().any(|(n, _)| n == &format!("?{name}")) {
                    out.insert(0, (format!("?{name}"), None)); // reported as undefined by compile_plots
                }
                for (pos, idx) in indices.iter().enumerate() {
                    if let Expr::Ident(id) = idx {
                        if bound.contains(id) || is_known(self, id) {
                            continue;
                        }
                        let dom = self
                            .var_domains
                            .get(name)
                            .and_then(|d| d.get(pos).cloned())
                            .or_else(|| {
                                self.param_domains
                                    .get(name)
                                    .and_then(|d| d.get(pos))
                                    .map(|n| IndexSetSpec::Named(n.clone()))
                            });
                        match out.iter_mut().find(|(n, _)| n == id) {
                            Some(slot) => {
                                if slot.1.is_none() {
                                    slot.1 = dom;
                                }
                            }
                            None => out.push((id.clone(), dom)),
                        }
                    } else {
                        self.plot_free_indices(idx, bound, out);
                    }
                }
            }
            Expr::Unary { expr, .. } => self.plot_free_indices(expr, bound, out),
            Expr::Binary { lhs, rhs, .. } => {
                self.plot_free_indices(lhs, bound, out);
                self.plot_free_indices(rhs, bound, out);
            }
            Expr::Call { args, .. } => {
                for a in args {
                    self.plot_free_indices(a, bound, out);
                }
            }
            Expr::Sum { bindings, guard, body } => {
                let n = bound.len();
                bound.extend(bindings.iter().filter_map(|b| b.var.clone()));
                if let Some(g) = guard {
                    self.plot_free_indices(g, bound, out);
                }
                self.plot_free_indices(body, bound, out);
                bound.truncate(n);
            }
            Expr::Expectation { binding, body } | Expr::Cvar { binding, body, .. } => {
                let n = bound.len();
                bound.extend(binding.var.clone());
                self.plot_free_indices(body, bound, out);
                bound.truncate(n);
            }
            _ => {}
        }
    }

    fn compile_plots(&mut self, plots: &[PlotStmt]) -> Result<Vec<PlotSpec>, CompileError> {
        let mut specs = Vec::with_capacity(plots.len());
        for (k, st) in plots.iter().enumerate() {
            let ctx = |m: String| CompileError(format!("plot #{} ({}): {m}", k + 1, st.kind));
            let mut free: Vec<(String, Option<IndexSetSpec>)> = Vec::new();
            for s in &st.series {
                self.plot_free_indices(&s.expr, &mut Vec::new(), &mut free);
            }
            if let Some((n, _)) = free.iter().find(|(n, _)| n.starts_with('?')) {
                return Err(ctx(format!("'{}' is not a declared variable or parameter", &n[1..])));
            }
            let explicit = |b: &Option<IndexBinding>| {
                b.as_ref().map(|b| {
                    let set = match &b.set {
                        IndexSetSpec::Named(n) if n.is_empty() => None,
                        other => Some(other.clone()),
                    };
                    (b.var.clone().unwrap_or_default(), set)
                })
            };
            let mut over = explicit(&st.over);
            let mut by = explicit(&st.by);
            for (word, ax) in [("over", &over), ("by", &by)] {
                if let Some((name, None)) = ax {
                    if !free.iter().any(|(n, _)| n == name) {
                        return Err(ctx(format!(
                            "index '{name}' in '{word} {name}' does not appear in the plotted expression"
                        )));
                    }
                }
            }
            if free.len() > 2 {
                let names: Vec<_> = free.iter().map(|(n, _)| n.as_str()).collect();
                return Err(ctx(format!(
                    "the expression has {} free indices ({}) but a chart shows at most two \
                     (`over` = x axis, `by` = series); add the others up with sum(...) or fix them, e.g. p[g, 3]",
                    free.len(),
                    names.join(", ")
                )));
            }
            let taken = |n: &str, o: &Option<(String, Option<IndexSetSpec>)>| o.as_ref().map(|(v, _)| v == n).unwrap_or(false);
            // Defaults: the last free index runs along the x axis, the one before it splits series.
            let mut rest: Vec<(String, Option<IndexSetSpec>)> =
                free.iter().filter(|(n, _)| !taken(n, &over) && !taken(n, &by)).cloned().collect();
            if over.is_none() {
                over = rest.pop();
            }
            if by.is_none() {
                by = rest.pop();
            }
            if !rest.is_empty() {
                let names: Vec<_> = rest.iter().map(|(n, _)| n.as_str()).collect();
                return Err(ctx(format!(
                    "too many free indices ({}); fix them with `over`/`by` or add them up with sum(...)",
                    names.join(", ")
                )));
            }
            let resolve_axis = |axis: &mut Option<(String, Option<IndexSetSpec>)>| -> Result<Option<(String, String, Vec<String>)>, CompileError> {
                let Some((name, set)) = axis.take() else { return Ok(None) };
                let set = set
                    .or_else(|| free.iter().find(|(n, _)| *n == name).and_then(|(_, d)| d.clone()))
                    .ok_or_else(|| ctx(format!("cannot tell which set index '{name}' runs over; write `over {name} in SET`")))?;
                let set_name = match &set {
                    IndexSetSpec::Named(n) => n.clone(),
                    IndexSetSpec::Range(..) => name.clone(),
                };
                let labels = self.resolve_set_spec(&set).map_err(|e| ctx(e.0))?;
                Ok(Some((name, set_name, labels.to_vec())))
            };
            let over_ax = resolve_axis(&mut over)?;
            let by_ax = resolve_axis(&mut by)?;

            let mut opt = HashMap::default();
            let mut extra = Vec::new();
            for (key, v) in &st.options {
                let vs = match v {
                    OptionValue::Number(n) => format!("{n}"),
                    OptionValue::Ident(i) => i.clone(),
                    OptionValue::String(s) => s.clone(),
                    OptionValue::Bool(b) => b.to_string(),
                };
                match key.as_str() {
                    "title" | "xlabel" | "ylabel" => {
                        opt.insert(key.clone(), vs);
                    }
                    _ => extra.push((key.clone(), vs)),
                }
            }

            let x = match &over_ax {
                Some((_, _, labels)) => labels.clone(),
                None => vec![String::new()],
            };
            let by_labels: Vec<Option<(usize, String)>> = match &by_ax {
                Some((_, _, labels)) => labels.iter().cloned().enumerate().map(Some).collect(),
                None => vec![None],
            };
            let mut series = Vec::new();
            for s in &st.series {
                let base = s.label.clone().unwrap_or_else(|| expr_text(&s.expr));
                for b in &by_labels {
                    let name = match (b, st.series.len()) {
                        (Some((_, l)), 1) => l.clone(),
                        (Some((_, l)), _) => format!("{base} {l}"),
                        (None, _) => base.clone(),
                    };
                    let mut env: HashMap<String, (usize, String)> = HashMap::default();
                    if let (Some((bn, _, _)), Some((pos, l))) = (&by_ax, b) {
                        env.insert(bn.clone(), (*pos, l.clone()));
                    }
                    let mut points = Vec::with_capacity(x.len());
                    for (pos, l) in x.iter().enumerate() {
                        if let Some((on, _, _)) = &over_ax {
                            env.insert(on.clone(), (pos, l.clone()));
                        }
                        let v = self.eval_sym(&s.expr, &env).map_err(|e| ctx(e.0))?;
                        points.push(match v {
                            SymValue::Affine(a) => PlotPoint { constant: a.constant, linear: a.terms, ..Default::default() },
                            SymValue::Quadratic { affine, quad } => PlotPoint {
                                constant: affine.constant,
                                linear: affine.terms,
                                quad,
                                nonlinear: None,
                            },
                            SymValue::Nonlinear(mut f) => {
                                f.normalize();
                                PlotPoint { nonlinear: Some(f), ..Default::default() }
                            }
                        });
                    }
                    series.push(PlotSeriesSpec { name, points });
                }
            }
            let default_title = st
                .series
                .iter()
                .map(|s| s.label.clone().unwrap_or_else(|| expr_text(&s.expr)))
                .collect::<Vec<_>>()
                .join(", ");
            specs.push(PlotSpec {
                kind: st.kind.clone(),
                title: opt.remove("title").unwrap_or(default_title),
                xlabel: opt
                    .remove("xlabel")
                    .unwrap_or_else(|| over_ax.as_ref().map(|(_, set, _)| set.clone()).unwrap_or_default()),
                ylabel: opt.remove("ylabel").unwrap_or_default(),
                x,
                series,
                options: extra,
            });
        }
        Ok(specs)
    }

    /// Detects guards of the form `param[i] == rhs` (rhs independent of `i`) over a named set
    /// and returns the matching (position, label) pairs without cloning the whole set.
    fn fast_filter_matches(
        &self,
        binding: &IndexBinding,
        guard: &Expr,
        env: &HashMap<String, (usize, String)>,
    ) -> Result<Option<Vec<(usize, String)>>, CompileError> {
        let (Some(bvar), IndexSetSpec::Named(set_name)) = (&binding.var, &binding.set) else {
            return Ok(None);
        };
        let Expr::Binary { op: BinOp::Eq, lhs, rhs } = guard else {
            return Ok(None);
        };
        let (pname, other) = match (&**lhs, &**rhs) {
            (Expr::Indexed { name, indices }, o)
                if indices.len() == 1 && matches!(&indices[0], Expr::Ident(v) if v == bvar) =>
            {
                (name, o)
            }
            (o, Expr::Indexed { name, indices })
                if indices.len() == 1 && matches!(&indices[0], Expr::Ident(v) if v == bvar) =>
            {
                (name, o)
            }
            _ => return Ok(None),
        };
        if expr_mentions(other, bvar) {
            return Ok(None);
        }
        let (Some(ParamData::Vec1D(vals)), Some(elems)) =
            (self.params.get(pname), self.sets.get(set_name))
        else {
            return Ok(None);
        };
        // positions in `set_name` are data positions only if the data are declared over it
        if self.param_domains.get(pname).and_then(|d| d.first()) != Some(set_name) {
            return Ok(None);
        }
        let target = self.eval_scalar(other, env)?;
        // integer-valued data (bus numbers, ids): look the value up instead of scanning
        let key = (pname.clone(), set_name.clone());
        let cached = self.filter_index.borrow().get(&key).cloned();
        let index = match cached {
            Some(ix) => Some(ix),
            None => {
                let n = vals.len().min(elems.len());
                let integral = vals[..n].iter().all(|v| v.fract() == 0.0 && v.abs() < 9.0e15);
                if integral && n >= 64 {
                    let mut ix: HashMap<i64, Vec<usize>> = HashMap::default();
                    for (p, v) in vals[..n].iter().enumerate() {
                        ix.entry(*v as i64).or_default().push(p);
                    }
                    let ix = std::rc::Rc::new(ix);
                    self.filter_index.borrow_mut().insert(key, ix.clone());
                    Some(ix)
                } else {
                    None
                }
            }
        };
        if let Some(ix) = index {
            let r = target.round();
            if (target - r).abs() >= 1e-9 || r.abs() >= 9.0e15 {
                return Ok(Some(Vec::new()));
            }
            return Ok(Some(
                ix.get(&(r as i64)).map_or(Vec::new(), |ps| ps.iter().map(|&p| (p, elems[p].clone())).collect()),
            ));
        }
        Ok(Some(
            vals.iter()
                .enumerate()
                .take(elems.len())
                .filter(|(_, v)| (**v - target).abs() < 1e-9)
                .map(|(p, _)| (p, elems[p].clone()))
                .collect(),
        ))
    }

    fn eval_trace(&self, arg: &Expr) -> Result<SymValue, CompileError> {
        match arg {
            Expr::Ident(mat_name) => {
                if let Some((n, _, grid)) = self.matrix_vars.get(mat_name) {
                    let mut aff = AffineExpr::zero();
                    for i in 0..*n {
                        aff.add_scaled(&AffineExpr::var(grid[i][i], 1.0), 1.0);
                    }
                    return Ok(SymValue::Affine(aff));
                }
                Err(CompileError(format!("Unknown matrix variable '{mat_name}' in trace()")))
            }
            Expr::Binary {
                op: BinOp::Mul,
                lhs,
                rhs,
            } => {
                if let (Expr::Ident(pname), Expr::Ident(vname)) = (&**lhs, &**rhs) {
                    if let (Some(ParamData::Mat2D(mat)), Some((n, _, grid))) =
                        (self.params.get(pname), self.matrix_vars.get(vname))
                    {
                        let mut aff = AffineExpr::zero();
                        for i in 0..*n {
                            for j in 0..*n {
                                let c_ij = mat.get(i).and_then(|r| r.get(j)).copied().unwrap_or(0.0);
                                if !(c_ij.abs() <= 1e-15) {
                                    // tr(C * X) = sum_{i,j} C_{i,j} * X_{j,i}
                                    aff.add_scaled(&AffineExpr::var(grid[j][i], c_ij), 1.0);
                                }
                            }
                        }
                        return Ok(SymValue::Affine(aff));
                    }
                }
                Err(CompileError("trace(C * X) expects a 2D param matrix C and Symmetric matrix var X".into()))
            }
            _ => Err(CompileError("Unsupported expression inside trace()".into())),
        }
    }

    fn get_scenario_probs(&self, elems: &[String]) -> Vec<f64> {
        if let Some(ParamData::Vec1D(p)) = self.params.get("prob") {
            if p.len() == elems.len() {
                return p.clone();
            }
        }
        vec![1.0 / (elems.len().max(1) as f64); elems.len()]
    }
}

/// Short source-like text of an expression, used as the default plot series label.
fn expr_text(e: &Expr) -> String {
    fn prec(op: BinOp) -> u8 {
        match op {
            BinOp::Or => 1,
            BinOp::And => 2,
            BinOp::Eq | BinOp::NotEq | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 3,
            BinOp::Add | BinOp::Sub => 4,
            BinOp::Mul | BinOp::Div => 5,
            BinOp::Pow => 6,
        }
    }
    fn sym(op: BinOp) -> &'static str {
        match op {
            BinOp::Add => " + ",
            BinOp::Sub => " - ",
            BinOp::Mul => " * ",
            BinOp::Div => " / ",
            BinOp::Pow => "^",
            BinOp::Eq => " == ",
            BinOp::NotEq => " != ",
            BinOp::Lt => " < ",
            BinOp::Le => " <= ",
            BinOp::Gt => " > ",
            BinOp::Ge => " >= ",
            BinOp::And => " and ",
            BinOp::Or => " or ",
        }
    }
    fn binding(b: &IndexBinding) -> String {
        let set = match &b.set {
            IndexSetSpec::Named(n) => n.clone(),
            IndexSetSpec::Range(a, z) => format!("{}..{}", go(a, 0), go(z, 0)),
        };
        match &b.var {
            Some(v) => format!("{v} in {set}"),
            None => set,
        }
    }
    fn go(e: &Expr, parent: u8) -> String {
        match e {
            Expr::Number(n) => {
                if n.fract() == 0.0 && n.abs() < 1e15 { format!("{}", *n as i64) } else { format!("{n}") }
            }
            Expr::StringLit(s) => format!("\"{s}\""),
            Expr::Ident(i) => i.clone(),
            Expr::FieldAccess { base, field } => format!("{base}.{field}"),
            Expr::QualifiedIndexed { model, name, indices } => {
                format!("{model}.{name}[{}]", indices.iter().map(|i| go(i, 0)).collect::<Vec<_>>().join(", "))
            }
            Expr::Indexed { name, indices } => {
                format!("{name}[{}]", indices.iter().map(|i| go(i, 0)).collect::<Vec<_>>().join(", "))
            }
            Expr::Unary { op: UnaryOp::Neg, expr } => format!("-{}", go(expr, 7)),
            Expr::Unary { op: UnaryOp::Not, expr } => format!("not {}", go(expr, 7)),
            Expr::Binary { op, lhs, rhs } => {
                let p = prec(*op);
                let t = format!("{}{}{}", go(lhs, p), sym(*op), go(rhs, p + 1));
                if p < parent { format!("({t})") } else { t }
            }
            Expr::Sum { bindings, guard, body } => {
                let b = bindings.iter().map(binding).collect::<Vec<_>>().join(", ");
                let g = guard.as_ref().map(|g| format!(" where {}", go(g, 0))).unwrap_or_default();
                format!("sum({b}{g}) {}", go(body, 5))
            }
            Expr::Expectation { binding: b, body } => format!("E({}) {}", binding(b), go(body, 5)),
            Expr::Cvar { alpha, binding: b, body } => format!("CVaR[{}]({}) {}", go(alpha, 0), binding(b), go(body, 5)),
            Expr::Call { func, args } => {
                format!("{func}({})", args.iter().map(|a| go(a, 0)).collect::<Vec<_>>().join(", "))
            }
        }
    }
    go(e, 0)
}

fn expr_mentions(e: &Expr, name: &str) -> bool {
    match e {
        Expr::Ident(i) => i == name,
        Expr::Indexed { indices, .. } | Expr::QualifiedIndexed { indices, .. } => {
            indices.iter().any(|x| expr_mentions(x, name))
        }
        Expr::Unary { expr, .. } => expr_mentions(expr, name),
        Expr::Binary { lhs, rhs, .. } => expr_mentions(lhs, name) || expr_mentions(rhs, name),
        Expr::Call { args, .. } => args.iter().any(|x| expr_mentions(x, name)),
        Expr::Number(_) | Expr::StringLit(_) | Expr::FieldAccess { .. } => false,
        _ => true,
    }
}

fn scalar_bin(op: BinOp, a: f64, b: f64) -> f64 {
    match op {
        BinOp::Add => a + b,
        BinOp::Sub => a - b,
        BinOp::Mul => a * b,
        BinOp::Div => a / b,
        BinOp::Pow => a.powf(b),
        BinOp::Eq => if (a - b).abs() < 1e-12 { 1.0 } else { 0.0 },
        BinOp::NotEq => if (a - b).abs() >= 1e-12 { 1.0 } else { 0.0 },
        BinOp::Lt => if a < b { 1.0 } else { 0.0 },
        BinOp::Le => if a <= b { 1.0 } else { 0.0 },
        BinOp::Gt => if a > b { 1.0 } else { 0.0 },
        BinOp::Ge => if a >= b { 1.0 } else { 0.0 },
        BinOp::And => if a != 0.0 && b != 0.0 { 1.0 } else { 0.0 },
        BinOp::Or => if a != 0.0 || b != 0.0 { 1.0 } else { 0.0 },
    }
}

fn scalar_un(op: UnaryOp, v: f64) -> f64 {
    match op {
        UnaryOp::Neg => -v,
        UnaryOp::Not => if v == 0.0 { 1.0 } else { 0.0 },
    }
}

/// Value of a scalar function, or None if `func` is not one with `vals.len()` arguments.
fn scalar_call(func: &str, vals: &[f64]) -> Option<f64> {
    Some(match func {
        "sqrt" if vals.len() == 1 => vals[0].sqrt(),
        "abs" if vals.len() == 1 => vals[0].abs(),
        "sin" if vals.len() == 1 => vals[0].sin(),
        "cos" if vals.len() == 1 => vals[0].cos(),
        "exp" if vals.len() == 1 => vals[0].exp(),
        "log" | "ln" if vals.len() == 1 => vals[0].ln(),
        "min" if vals.len() == 2 => vals[0].min(vals[1]),
        "max" if vals.len() == 2 => vals[0].max(vals[1]),
        _ => return None,
    })
}

/// Position of an index in a fast sum: the k-th sum index, or fixed.
#[derive(Clone, Copy)]
enum Ix {
    Bind(usize),
    Fixed(usize),
}

/// Element arrays of a variable (model index of each element).
enum VarRef<'a> {
    Vec(&'a Vec<usize>),
    Mat(&'a Vec<Vec<usize>>),
}

/// Coefficient of a product of data and one variable (`One` stands for the variable).
enum Coef<'a> {
    Const(f64),
    One,
    Vec1(&'a [f64], Ix),
    Mat(&'a [Vec<f64>], Ix, Ix),
    Neg(Box<Coef<'a>>),
    Mul(Box<Coef<'a>>, Box<Coef<'a>>),
}

impl Coef<'_> {
    fn eval(&self, at: &[usize; 2], pos: &dyn Fn(&Ix, &[usize; 2]) -> usize) -> Option<f64> {
        Some(match self {
            Coef::Const(c) => *c,
            Coef::One => 1.0,
            Coef::Vec1(v, i) => *v.get(pos(i, at))?,
            Coef::Mat(m, i, j) => *m.get(pos(i, at))?.get(pos(j, at))?,
            Coef::Neg(x) => -x.eval(at, pos)?,
            Coef::Mul(x, y) => x.eval(at, pos)? * y.eval(at, pos)?,
        })
    }
}

/// A data formula with its names resolved to positions (see `fast_formula_param`).
enum FastExpr<'a> {
    Const(f64),
    /// Value of the formula's k-th index.
    Index(usize),
    /// `v[i_k]`
    Vec1(&'a [f64], usize),
    /// `m[i_k1, i_k2]`
    Mat(&'a [Vec<f64>], usize, usize),
    Un(UnaryOp, Box<FastExpr<'a>>),
    Bin(BinOp, Box<FastExpr<'a>>, Box<FastExpr<'a>>),
    Call(String, Vec<FastExpr<'a>>),
}

impl FastExpr<'_> {
    /// Value at the index positions `at`; None when a data position is out of range.
    fn eval(&self, at: &[usize; 2], idx_val: &[Vec<f64>]) -> Option<f64> {
        Some(match self {
            FastExpr::Const(c) => *c,
            FastExpr::Index(k) => idx_val[*k][at[*k]],
            FastExpr::Vec1(v, k) => *v.get(at[*k])?,
            FastExpr::Mat(m, a, b) => *m.get(at[*a])?.get(at[*b])?,
            FastExpr::Un(op, x) => scalar_un(*op, x.eval(at, idx_val)?),
            FastExpr::Bin(op, x, y) => scalar_bin(*op, x.eval(at, idx_val)?, y.eval(at, idx_val)?),
            FastExpr::Call(f, xs) => {
                let mut v = [0.0f64; 2];
                for (i, x) in xs.iter().enumerate() {
                    v[i] = x.eval(at, idx_val)?;
                }
                scalar_call(f, &v[..xs.len()])?
            }
        })
    }
}

/// Every coefficient that reaches a solver must be a number. A NaN or an infinite coefficient
/// comes from the data (0/0, log of a negative number, a missing value) and is reported with the
/// constraint it appears in, instead of being dropped with the zeros.
fn check_finite(
    cons: &[LinearConstraint],
    nlp: &[crate::model::NlpConstraint],
    obj_linear: &[f64],
    obj_quad: &[(usize, usize, f64)],
    obj_const: f64,
    obj_nl: Option<&crate::nl::NlFunc>,
    vars: &[VarInfo],
) -> Result<(), CompileError> {
    let bad = |where_: &str, var: Option<usize>| {
        let v = var.and_then(|i| vars.get(i)).map(|v| format!(" (coefficient of {})", v.name)).unwrap_or_default();
        Err(CompileError(format!(
            "{where_} has a value that is not a finite number (NaN or infinity){v}; check the data it uses (division by zero, log or sqrt of a negative number, a missing value)"
        )))
    };
    let tape_ok = |f: &crate::nl::NlFunc| {
        f.constant.is_finite()
            && f.lin.iter().all(|t| t.1.is_finite())
            && f.quad.iter().all(|t| t.2.is_finite())
            && f.terms.iter().all(|(c, t)| c.is_finite() && t.ops.iter().all(|o| !matches!(o, crate::nl::Op::Const(v) | crate::nl::Op::PowC(v) if !v.is_finite())))
    };
    for c in cons {
        if let Some(&(i, _)) = c.coeffs.iter().find(|t| !t.1.is_finite()) {
            return bad(&format!("Constraint '{}'", c.name), Some(i));
        }
        if !c.rhs.is_finite() {
            return bad(&format!("Constraint '{}'", c.name), None);
        }
    }
    for c in nlp {
        if !c.rhs.is_finite() || !tape_ok(&c.func) {
            return bad(&format!("Constraint '{}'", c.name), None);
        }
    }
    if let Some(i) = obj_linear.iter().position(|c| !c.is_finite()) {
        return bad("The objective", Some(i));
    }
    if !obj_const.is_finite() || obj_quad.iter().any(|t| !t.2.is_finite()) || obj_nl.is_some_and(|f| !tape_ok(f)) {
        return bad("The objective", None);
    }
    Ok(())
}

fn compute_sparsity(n_vars: usize, constraints: &[LinearConstraint]) -> SparsityStats {
    // one pass over the nonzeros; only the first 12000 are kept as points for the spy plot
    let n_rows = constraints.len();
    let n_cols = n_vars;
    let mut spy_points = Vec::new();
    let mut min_abs = f64::INFINITY;
    let mut max_abs = 0.0_f64;
    let mut nnz = 0usize;
    for (r, c) in constraints.iter().enumerate() {
        for &(col, val) in &c.coeffs {
            let a = val.abs();
            if !(a > 1e-15) {
                continue;
            }
            nnz += 1;
            min_abs = min_abs.min(a);
            max_abs = max_abs.max(a);
            if spy_points.len() < 12000 {
                spy_points.push(SpyPoint { row: r, col, val });
            }
        }
    }
    let total_cells = (n_rows * n_cols).max(1) as f64;
    let density = nnz as f64 / total_cells;
    if !min_abs.is_finite() {
        min_abs = 0.0;
    }
    let condition_ratio = if min_abs > 0.0 { max_abs / min_abs } else { 1.0 };
    let ill_conditioned = condition_ratio > 1e7;
    let warning = if ill_conditioned {
        Some(format!(
            "Numerical ill-conditioning detected: max|a_ij|/min|a_ij| = {:.2e} (> 1e7). Consider scaling parameters.",
            condition_ratio
        ))
    } else {
        None
    };

    SparsityStats {
        n_rows,
        n_cols,
        nnz,
        density,
        min_abs_coeff: min_abs,
        max_abs_coeff: max_abs,
        condition_ratio,
        ill_conditioned,
        warning,
        spy_points,
    }
}

pub fn compile_program(
    program: &Program,
    ctx: CompileContext,
) -> Result<CompiledModel, CompileError> {
    let resolved = crate::loader::resolve_program_includes(program, ctx.base_dir.as_deref())?;
    let first_name = resolved
        .models
        .first()
        .ok_or_else(|| CompileError("No `model` block found in FIRMA source".into()))?
        .name
        .clone();
    compile_model(&resolved, &first_name, ctx)
}

/// Compiles a named model from a (possibly multi-model / multi-file) `Program`.
/// Cross-model `plot` statements (those referencing `OtherModel.var[...]`) are skipped here and
/// evaluated after all models are solved via `compile_cross_model_plots`.
pub fn compile_model(
    program: &Program,
    model_name: &str,
    ctx: CompileContext,
) -> Result<CompiledModel, CompileError> {
    let t0 = Instant::now();
    let resolved = crate::loader::resolve_program_includes(program, ctx.base_dir.as_deref())?;
    let model_decl = resolved
        .models
        .iter()
        .find(|m| m.name == model_name)
        .ok_or_else(|| CompileError(format!("Model '{model_name}' not found in FIRMA program")))?;

    let mut state = CompilerState::new(ctx);
    let mut objective_decl: Option<ObjectiveDecl> = None;
    let empty = HashMap::default();

    state.process_items(&model_decl.items, None, &empty, &mut objective_decl)?;

    let obj_decl = objective_decl
        .ok_or_else(|| CompileError(format!("Model '{}' is missing minimize/maximize objective", model_decl.name)))?;

    // Special-case `0.5 * norm2(y)^2` or `norm2(y)^2` in objective so it compiles cleanly as QP!
    let obj_sym = {
        let _timer = Timer::start(|| "objective".to_string());
        eval_objective_expr(&mut state, &obj_decl.expr, &empty)?
    };
    let local_plots: Vec<PlotStmt> = resolved
        .plots
        .iter()
        .filter(|p| !plot_is_cross_model(p))
        .cloned()
        .collect();
    let plots = if resolved.models.len() == 1 {
        state.compile_plots(&local_plots)?
    } else {
        Vec::new()
    };

    let n_vars = state.vars.len();
    let mut obj_linear = vec![0.0; n_vars];
    let obj_const;
    let mut obj_quad = Vec::new();
    let mut obj_nl = None;

    match obj_sym {
        SymValue::Affine(a) => {
            obj_const = a.constant;
            for (i, c) in a.terms {
                if i < n_vars {
                    obj_linear[i] += c;
                }
            }
        }
        SymValue::Quadratic { affine, quad } => {
            obj_const = affine.constant;
            for (i, c) in affine.terms {
                if i < n_vars {
                    obj_linear[i] += c;
                }
            }
            obj_quad = quad;
            merge_quad(&mut obj_quad);
        }
        SymValue::Nonlinear(mut f) => {
            // linear and quadratic parts go where every solver expects them; the rest is `obj_nl`
            f.normalize();
            obj_const = f.constant;
            for &(i, c) in &f.lin {
                if i < n_vars {
                    obj_linear[i] += c;
                }
            }
            obj_quad = std::mem::take(&mut f.quad);
            f.constant = 0.0;
            f.lin.clear();
            obj_nl = Some(f);
        }
    }

    check_finite(&state.constraints, &state.nlp_constraints, &obj_linear, &obj_quad, obj_const, obj_nl.as_ref(), &state.vars)?;

    let has_int = state
        .vars
        .iter()
        .any(|v| matches!(v.var_type, VarType::Binary | VarType::Integer));
    let has_psd = !state.psd_cones.is_empty();
    let has_soc = !state.soc_cones.is_empty();
    let has_quad = !obj_quad.is_empty();
    let has_nlp = obj_nl.is_some() || !state.nlp_constraints.is_empty();

    let problem_class = if has_nlp {
        if has_int { ProblemClass::MINLP } else { ProblemClass::NLP }
    } else if has_psd {
        ProblemClass::SDP
    } else if has_soc {
        if has_int { ProblemClass::MISOCP } else { ProblemClass::SOCP }
    } else if has_quad {
        if has_int { ProblemClass::MIQP } else { ProblemClass::QP }
    } else if has_int {
        ProblemClass::MILP
    } else {
        ProblemClass::LP
    };

    let sparsity = compute_sparsity(n_vars, &state.constraints);

    let (requested_solver, solver_options) = if let Some(s) = resolved
        .solves
        .iter()
        .rev()
        .find(|s| s.model == model_decl.name)
        .or_else(|| if resolved.models.len() == 1 { resolved.solves.first() } else { None })
    {
        let opts = s
            .options
            .iter()
            .map(|(k, v)| {
                let vs = match v {
                    OptionValue::Number(n) => format!("{n}"),
                    OptionValue::Ident(i) => i.clone(),
                    OptionValue::String(st) => st.clone(),
                    OptionValue::Bool(b) => b.to_string(),
                };
                (k.clone(), vs)
            })
            .collect();
        (Some(s.solver.clone()), opts)
    } else {
        (None, vec![])
    };

    Ok(CompiledModel {
        name: model_decl.name.clone(),
        sense: obj_decl.sense,
        problem_class,
        model_tags: state.model_tags,
        reformulation_notes: state.reformulation_notes,
        vars: state.vars,
        obj_linear,
        obj_const,
        obj_quad,
        obj_nl,
        constraints: state.constraints,
        soc_cones: state.soc_cones,
        psd_cones: state.psd_cones,
        nlp_constraints: state.nlp_constraints,
        sparsity,
        compile_time_ms: t0.elapsed().as_secs_f64() * 1000.0,
        requested_solver,
        solver_options,
        plots,
    })
}

fn eval_objective_expr(
    state: &mut CompilerState,
    expr: &Expr,
    env: &HashMap<String, (usize, String)>,
) -> Result<SymValue, CompileError> {
    match expr {
        Expr::Binary {
            op: BinOp::Add,
            lhs,
            rhs,
        } => {
            let l = eval_objective_expr(state, lhs, env)?;
            let r = eval_objective_expr(state, rhs, env)?;
            Ok(l.add_owned(r))
        }
        Expr::Binary {
            op: BinOp::Sub,
            lhs,
            rhs,
        } => {
            let l = eval_objective_expr(state, lhs, env)?;
            let r = eval_objective_expr(state, rhs, env)?;
            Ok(l.add_owned(r.scale_owned(-1.0)))
        }
        Expr::Binary {
            op: BinOp::Mul,
            lhs,
            rhs,
        } => {
            let l = eval_objective_expr(state, lhs, env)?;
            let r = eval_objective_expr(state, rhs, env)?;
            Ok(l.mul_owned(r))
        }
        Expr::Binary {
            op: BinOp::Pow,
            lhs,
            rhs,
        } => {
            if let (Expr::Call { func, args }, Expr::Number(p)) = (&**lhs, &**rhs) {
                if func == "norm2" && (*p - 2.0).abs() < 1e-12 && args.len() == 1 {
                    if let Expr::Ident(vname) = &args[0] {
                        if let Some(v_idxs) = state.vector_vars.get(vname).cloned() {
                            let mut quad = Vec::new();
                            for idx in v_idxs {
                                add_quad_term(&mut quad, idx, idx, 1.0);
                            }
                            return Ok(SymValue::Quadratic {
                                affine: AffineExpr::zero(),
                                quad,
                            });
                        }
                    }
                }
            }
            state.eval_sym(expr, env)
        }
        _ => state.eval_sym(expr, env),
    }
}

/// With `FIRMA_PROFILE` set, prints the compile time of each declaration to stderr.
struct Timer(Option<(String, std::time::Instant)>);

impl Timer {
    fn start(label: impl FnOnce() -> String) -> Timer {
        static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *ON.get_or_init(|| std::env::var_os("FIRMA_PROFILE").is_some()) {
            let l = label();
            if !l.is_empty() {
                return Timer(Some((l, std::time::Instant::now())));
            }
        }
        Timer(None)
    }
}

impl Drop for Timer {
    fn drop(&mut self) {
        if let Some((l, t)) = &self.0 {
            eprintln!("[profile] {l:<32} {:10.2} ms", t.elapsed().as_secs_f64() * 1e3);
        }
    }
}

/// Odometer over the element combinations of a list of index bindings. The index values of the
/// current combination are written into an environment in place, so a loop over 10^6 elements
/// allocates nothing per element.
struct Combos {
    sets: Vec<Rc<Vec<String>>>,
    names: Vec<Option<String>>,
    pos: Vec<usize>,
    started: bool,
}

impl Combos {
    fn new(sets: Vec<Rc<Vec<String>>>, names: Vec<Option<String>>) -> Combos {
        let n = sets.len();
        Combos { sets, names, pos: vec![0; n], started: false }
    }

    fn total(&self) -> usize {
        self.sets.iter().map(|s| s.len()).product()
    }

    /// Moves to the next combination; false when there are no more.
    fn advance(&mut self) -> bool {
        if !self.started {
            self.started = true;
            return self.sets.iter().all(|s| !s.is_empty());
        }
        for d in (0..self.pos.len()).rev() {
            self.pos[d] += 1;
            if self.pos[d] < self.sets[d].len() {
                return true;
            }
            self.pos[d] = 0;
        }
        false
    }

    /// Writes the current index values into `env`.
    fn bind(&self, env: &mut HashMap<String, (usize, String)>) {
        for (d, name) in self.names.iter().enumerate() {
            if let Some(n) = name {
                let (p, label) = (self.pos[d], &self.sets[d][self.pos[d]]);
                match env.get_mut(n) {
                    Some(slot) => {
                        slot.0 = p;
                        slot.1.clear();
                        slot.1.push_str(label);
                    }
                    None => {
                        env.insert(n.clone(), (p, label.clone()));
                    }
                }
            }
        }
    }

    fn label(&self, d: usize) -> &str {
        &self.sets[d][self.pos[d]]
    }

    fn labels(&self) -> Vec<String> {
        (0..self.pos.len()).map(|d| self.label(d).to_string()).collect()
    }
}

/// Running total of a `sum[...]`: the linear, quadratic and nonlinear pieces of the terms are
/// appended to flat lists and merged once at the end, so a sum of n terms costs O(n log n)
/// instead of copying the running total for every term.
#[derive(Default)]
struct SumAcc {
    constant: f64,
    terms: Vec<(usize, f64)>,
    quad: Vec<(usize, usize, f64)>,
    nl: Vec<(f64, Tape)>,
}

impl SumAcc {
    fn push(&mut self, term: SymValue) {
        match term {
            SymValue::Affine(a) => {
                self.constant += a.constant;
                self.terms.extend(a.terms);
            }
            SymValue::Quadratic { affine, quad } => {
                self.constant += affine.constant;
                self.terms.extend(affine.terms);
                self.quad.extend(quad);
            }
            SymValue::Nonlinear(f) => {
                self.constant += f.constant;
                self.terms.extend(f.lin);
                self.quad.extend(f.quad);
                self.nl.extend(f.terms);
            }
        }
    }

    fn finish(mut self) -> SymValue {
        merge_lin(&mut self.terms);
        self.terms.retain(|(_, c)| !(c.abs() <= 1e-15)); // zeros out, NaN kept (reported later)
        if !self.nl.is_empty() {
            merge_quad(&mut self.quad);
            return SymValue::Nonlinear(NlFunc { constant: self.constant, lin: self.terms, quad: self.quad, terms: self.nl });
        }
        let affine = AffineExpr { constant: self.constant, terms: self.terms };
        if self.quad.is_empty() {
            return SymValue::Affine(affine);
        }
        merge_quad(&mut self.quad);
        if self.quad.is_empty() {
            SymValue::Affine(affine)
        } else {
            SymValue::Quadratic { affine, quad: self.quad }
        }
    }
}

/// Position in `elems` of the index expression `k + c` or `k - c` (k bound in `env`, c an
/// integer literal) when the labels are integers: no label string is built.
fn offset_position(e: &Expr, env: &HashMap<String, (usize, String)>, elems: &[String]) -> Option<usize> {
    let Expr::Binary { op, lhs, rhs } = e else { return None };
    let (Expr::Ident(id), Expr::Number(c)) = (lhs.as_ref(), rhs.as_ref()) else { return None };
    if c.fract() != 0.0 {
        return None;
    }
    let off = match op {
        BinOp::Add => *c as i64,
        BinOp::Sub => -(*c as i64),
        _ => return None,
    };
    let (p, label) = env.get(id)?;
    let k: i64 = label.parse().ok()?;
    let target = k + off;
    // consecutive integer labels: the element sits `off` places away
    let q = *p as i64 + off;
    if q >= 0 {
        if let Some(l) = elems.get(q as usize) {
            if l.parse::<i64>().ok() == Some(target) {
                return Some(q as usize);
            }
        }
    }
    // otherwise count from the first label of the target set (sets of different start)
    let first: i64 = elems.first()?.parse().ok()?;
    let q = target - first;
    if q >= 0 {
        if let Some(l) = elems.get(q as usize) {
            if l.parse::<i64>().ok() == Some(target) {
                return Some(q as usize);
            }
        }
    }
    None
}

fn format_index_number(v: f64) -> String {
    if (v - v.round()).abs() < 1e-12 && v.abs() < 1e15 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    }
}

fn expr_is_cross_model(e: &Expr) -> bool {
    match e {
        Expr::QualifiedIndexed { .. } | Expr::FieldAccess { .. } => true,
        Expr::Indexed { indices, .. } => indices.iter().any(expr_is_cross_model),
        Expr::Unary { expr, .. } => expr_is_cross_model(expr),
        Expr::Binary { lhs, rhs, .. } => expr_is_cross_model(lhs) || expr_is_cross_model(rhs),
        Expr::Call { args, .. } => args.iter().any(expr_is_cross_model),
        Expr::Sum { guard, body, .. } => {
            guard.as_ref().is_some_and(|g| expr_is_cross_model(g)) || expr_is_cross_model(body)
        }
        Expr::Expectation { body, .. } | Expr::Cvar { body, .. } => expr_is_cross_model(body),
        Expr::Number(_) | Expr::StringLit(_) | Expr::Ident(_) => false,
    }
}

pub fn plot_is_cross_model(st: &PlotStmt) -> bool {
    st.series.iter().any(|s| expr_is_cross_model(&s.expr))
}

/// Evaluates `plot` statements (including cross-model plots referencing `ModelA.x[i]`,
/// `ModelB.x[i]`, `ModelA.objective`, etc.) against a map of solved model snapshots.
pub fn compile_cross_model_plots(
    plots: &[PlotStmt],
    snapshots: &HashMap<String, SolvedModelSnapshot>,
    default_model: Option<&str>,
) -> Result<Vec<PlotData>, CompileError> {
    let mut out = Vec::with_capacity(plots.len());
    for (k, st) in plots.iter().enumerate() {
        let ctx = |m: String| CompileError(format!("plot #{} ({}): {m}", k + 1, st.kind));
        let mut free: Vec<(String, Option<Vec<String>>)> = Vec::new();
        for s in &st.series {
            collect_cross_plot_free_indices(&s.expr, &mut Vec::new(), snapshots, default_model, &mut free);
        }

        let explicit_axis = |b: &Option<IndexBinding>| -> Result<Option<(String, Option<Vec<String>>)>, CompileError> {
            let Some(b) = b else { return Ok(None) };
            let name = b.var.clone().unwrap_or_default();
            let labels = match &b.set {
                IndexSetSpec::Named(n) if n.is_empty() => None,
                IndexSetSpec::Range(a, z) => {
                    let lo = eval_cross_expr(a, &HashMap::default(), snapshots, default_model)?.round() as i64;
                    let hi = eval_cross_expr(z, &HashMap::default(), snapshots, default_model)?.round() as i64;
                    Some((lo..=hi).map(|i| i.to_string()).collect())
                }
                IndexSetSpec::Named(set_name) => {
                    // Check if any snapshot has a variable dimension or matching set name
                    let found = snapshots.values().find_map(|snap| {
                        snap.var_index_labels
                            .values()
                            .flat_map(|dims| dims.iter())
                            .find(|_| false)
                            .cloned()
                    });
                    let _ = (set_name, found);
                    None
                }
            };
            Ok(Some((name, labels)))
        };

        let mut over = explicit_axis(&st.over).map_err(|e| ctx(e.0))?;
        let mut by = explicit_axis(&st.by).map_err(|e| ctx(e.0))?;

        let taken = |n: &str, ax: &Option<(String, Option<Vec<String>>)>| {
            ax.as_ref().map(|(v, _)| v == n).unwrap_or(false)
        };
        let mut rest: Vec<(String, Option<Vec<String>>)> = free
            .iter()
            .filter(|(n, _)| !taken(n, &over) && !taken(n, &by))
            .cloned()
            .collect();
        if over.is_none() {
            over = rest.pop();
        }
        if by.is_none() {
            by = rest.pop();
        }
        if !rest.is_empty() {
            let names: Vec<_> = rest.iter().map(|(n, _)| n.as_str()).collect();
            return Err(ctx(format!(
                "too many free indices ({}); fix them with `over`/`by` or aggregate with sum[...]",
                names.join(", ")
            )));
        }

        let resolve_ax = |ax: Option<(String, Option<Vec<String>>)>| -> Result<Option<(String, Vec<String>)>, CompileError> {
            let Some((name, explicit)) = ax else { return Ok(None) };
            let labels = explicit
                .or_else(|| free.iter().find(|(n, _)| *n == name).and_then(|(_, l)| l.clone()))
                .ok_or_else(|| ctx(format!("cannot infer domain for index '{name}'; specify a range e.g. `over {name} in 1..N`")))?;
            Ok(Some((name, labels)))
        };
        let over_ax = resolve_ax(over)?;
        let by_ax = resolve_ax(by)?;

        let mut opt = HashMap::default();
        let mut extra = Vec::new();
        for (key, v) in &st.options {
            let vs = match v {
                OptionValue::Number(n) => format!("{n}"),
                OptionValue::Ident(i) => i.clone(),
                OptionValue::String(s) => s.clone(),
                OptionValue::Bool(b) => b.to_string(),
            };
            match key.as_str() {
                "title" | "xlabel" | "ylabel" => {
                    opt.insert(key.clone(), vs);
                }
                _ => extra.push((key.clone(), vs)),
            }
        }

        let x = match &over_ax {
            Some((_, labels)) => labels.clone(),
            None => vec![String::new()],
        };
        let by_labels: Vec<Option<(usize, String)>> = match &by_ax {
            Some((_, labels)) => labels.iter().cloned().enumerate().map(Some).collect(),
            None => vec![None],
        };

        let mut series = Vec::new();
        for s in &st.series {
            let base = s.label.clone().unwrap_or_else(|| expr_text(&s.expr));
            for b in &by_labels {
                let name = match (b, st.series.len()) {
                    (Some((_, l)), 1) => l.clone(),
                    (Some((_, l)), _) => format!("{base} {l}"),
                    (None, _) => base.clone(),
                };
                let mut env: HashMap<String, (usize, String)> = HashMap::default();
                if let (Some((bn, _)), Some((pos, l))) = (&by_ax, b) {
                    env.insert(bn.clone(), (*pos, l.clone()));
                }
                let mut values = Vec::with_capacity(x.len());
                for (pos, l) in x.iter().enumerate() {
                    if let Some((on, _)) = &over_ax {
                        env.insert(on.clone(), (pos, l.clone()));
                    }
                    let v = eval_cross_expr(&s.expr, &env, snapshots, default_model)
                        .map_err(|e| ctx(e.0))?;
                    values.push(Some(v));
                }
                series.push(PlotSeriesData { name, values });
            }
        }

        let default_title = st
            .series
            .iter()
            .map(|s| s.label.clone().unwrap_or_else(|| expr_text(&s.expr)))
            .collect::<Vec<_>>()
            .join(", ");
        let complete = series.iter().all(|s| s.values.iter().all(|v| v.is_some()));
        out.push(PlotData {
            kind: st.kind.clone(),
            title: opt.remove("title").unwrap_or(default_title),
            xlabel: opt
                .remove("xlabel")
                .unwrap_or_else(|| over_ax.as_ref().map(|(n, _)| n.clone()).unwrap_or_default()),
            ylabel: opt.remove("ylabel").unwrap_or_default(),
            x,
            series,
            options: extra,
            complete,
        });
    }
    Ok(out)
}

fn collect_cross_plot_free_indices(
    e: &Expr,
    bound: &mut Vec<String>,
    snapshots: &HashMap<String, SolvedModelSnapshot>,
    default_model: Option<&str>,
    out: &mut Vec<(String, Option<Vec<String>>)>,
) {
    let record = |model_name: Option<&str>, var_name: &str, indices: &[Expr], bound: &mut Vec<String>, out: &mut Vec<(String, Option<Vec<String>>)>| {
        let dims = model_name
            .and_then(|m| snapshots.get(m))
            .and_then(|s| s.var_index_labels.get(var_name));
        for (pos, idx) in indices.iter().enumerate() {
            if let Expr::Ident(id) = idx {
                if bound.contains(id) {
                    continue;
                }
                let labels = dims.and_then(|d| d.get(pos)).cloned();
                // If `id` is literally a known element label in that dimension (e.g. `Coal_1`),
                // treat it as a fixed element rather than a free index variable.
                if labels.as_ref().is_some_and(|ls| ls.iter().any(|l| l == id)) {
                    continue;
                }
                match out.iter_mut().find(|(n, _)| n == id) {
                    Some(slot) => {
                        if slot.1.is_none() {
                            slot.1 = labels;
                        }
                    }
                    None => out.push((id.clone(), labels)),
                }
            } else {
                collect_cross_plot_free_indices(idx, bound, snapshots, default_model, out);
            }
        }
    };

    match e {
        Expr::QualifiedIndexed { model, name, indices } => {
            record(Some(model.as_str()), name, indices, bound, out);
        }
        Expr::Indexed { name, indices } => {
            record(default_model, name, indices, bound, out);
        }
        Expr::Unary { expr, .. } => collect_cross_plot_free_indices(expr, bound, snapshots, default_model, out),
        Expr::Binary { lhs, rhs, .. } => {
            collect_cross_plot_free_indices(lhs, bound, snapshots, default_model, out);
            collect_cross_plot_free_indices(rhs, bound, snapshots, default_model, out);
        }
        Expr::Call { args, .. } => {
            for a in args {
                collect_cross_plot_free_indices(a, bound, snapshots, default_model, out);
            }
        }
        Expr::Sum { bindings, guard, body } => {
            let n = bound.len();
            bound.extend(bindings.iter().filter_map(|b| b.var.clone()));
            if let Some(g) = guard {
                collect_cross_plot_free_indices(g, bound, snapshots, default_model, out);
            }
            collect_cross_plot_free_indices(body, bound, snapshots, default_model, out);
            bound.truncate(n);
        }
        _ => {}
    }
}

fn eval_cross_expr(
    e: &Expr,
    env: &HashMap<String, (usize, String)>,
    snapshots: &HashMap<String, SolvedModelSnapshot>,
    default_model: Option<&str>,
) -> Result<f64, CompileError> {
    let eval_label = |idx: &Expr, env: &HashMap<String, (usize, String)>| -> Result<String, CompileError> {
        match idx {
            Expr::StringLit(s) => Ok(s.clone()),
            Expr::Ident(id) => {
                if let Some((_, lbl)) = env.get(id) {
                    Ok(lbl.clone())
                } else {
                    Ok(id.clone())
                }
            }
            other => Ok(format_index_number(eval_cross_expr(other, env, snapshots, default_model)?)),
        }
    };

    match e {
        Expr::Number(n) => Ok(*n),
        Expr::Ident(id) => {
            if let Some((pos, lbl)) = env.get(id) {
                return Ok(lbl.parse::<f64>().unwrap_or((*pos + 1) as f64));
            }
            if let Some(m) = default_model.and_then(|n| snapshots.get(n)) {
                if let Some(&v) = m.var_values.get(id) {
                    return Ok(v);
                }
            }
            Err(CompileError(format!("Undefined identifier '{id}' in cross-model plot")))
        }
        Expr::FieldAccess { base, field } => {
            let snap = snapshots.get(base).ok_or_else(|| {
                CompileError(format!("Model '{base}' has no solved results for '{base}.{field}'"))
            })?;
            if field == "objective" || field == "obj" {
                snap.objective
                    .ok_or_else(|| CompileError(format!("Model '{base}' has no objective value")))
            } else {
                snap.var_values.get(field).copied().ok_or_else(|| {
                    CompileError(format!("Model '{base}' has no solved scalar '{field}'"))
                })
            }
        }
        Expr::QualifiedIndexed { model, name, indices } => {
            let snap = snapshots.get(model).ok_or_else(|| {
                CompileError(format!("Model '{model}' has no solved results for '{model}.{name}[...]'"))
            })?;
            let mut labels = Vec::with_capacity(indices.len());
            for idx in indices {
                labels.push(eval_label(idx, env)?);
            }
            let key = format!("{name}[{}]", labels.join(","));
            snap.var_values.get(&key).copied().ok_or_else(|| {
                CompileError(format!("Model '{model}' has no solved variable '{key}'"))
            })
        }
        Expr::Indexed { name, indices } => {
            let model = default_model.ok_or_else(|| {
                CompileError(format!("Unqualified '{name}[...]' in multi-model plot; qualify as Model.{name}[...]"))
            })?;
            let snap = snapshots.get(model).ok_or_else(|| {
                CompileError(format!("Model '{model}' has no solved results"))
            })?;
            let mut labels = Vec::with_capacity(indices.len());
            for idx in indices {
                labels.push(eval_label(idx, env)?);
            }
            let key = format!("{name}[{}]", labels.join(","));
            snap.var_values.get(&key).copied().ok_or_else(|| {
                CompileError(format!("Model '{model}' has no solved variable '{key}'"))
            })
        }
        Expr::Unary { op, expr } => Ok(scalar_un(*op, eval_cross_expr(expr, env, snapshots, default_model)?)),
        Expr::Binary { op, lhs, rhs } => Ok(scalar_bin(
            *op,
            eval_cross_expr(lhs, env, snapshots, default_model)?,
            eval_cross_expr(rhs, env, snapshots, default_model)?,
        )),
        Expr::Call { func, args } => {
            let vals: Result<Vec<f64>, _> = args
                .iter()
                .map(|a| eval_cross_expr(a, env, snapshots, default_model))
                .collect();
            scalar_call(func, &vals?)
                .ok_or_else(|| CompileError(format!("Unsupported function '{func}' in plot")))
        }
        Expr::Sum { bindings, guard, body } => {
            // Support range sums such as `sum[i in 1..N] ModelA.x[i]` in cross-model plots
            let mut sets: Vec<(String, Vec<String>)> = Vec::with_capacity(bindings.len());
            for b in bindings {
                let var = b.var.clone().unwrap_or_default();
                let labels = match &b.set {
                    IndexSetSpec::Range(a, z) => {
                        let lo = eval_cross_expr(a, env, snapshots, default_model)?.round() as i64;
                        let hi = eval_cross_expr(z, env, snapshots, default_model)?.round() as i64;
                        (lo..=hi).map(|i| i.to_string()).collect()
                    }
                    IndexSetSpec::Named(sn) => {
                        return Err(CompileError(format!(
                            "Cross-model sum over named set '{sn}' is not yet supported; use an integer range like `1..N`"
                        )));
                    }
                };
                sets.push((var, labels));
            }
            fn rec(
                k: usize,
                sets: &[(String, Vec<String>)],
                guard: Option<&Expr>,
                body: &Expr,
                env: &mut HashMap<String, (usize, String)>,
                snapshots: &HashMap<String, SolvedModelSnapshot>,
                default_model: Option<&str>,
            ) -> Result<f64, CompileError> {
                if k == sets.len() {
                    if let Some(g) = guard {
                        if eval_cross_expr(g, env, snapshots, default_model)? == 0.0 {
                            return Ok(0.0);
                        }
                    }
                    return eval_cross_expr(body, env, snapshots, default_model);
                }
                let (ref var, ref labels) = sets[k];
                let mut total = 0.0;
                for (pos, lbl) in labels.iter().enumerate() {
                    env.insert(var.clone(), (pos, lbl.clone()));
                    total += rec(k + 1, sets, guard, body, env, snapshots, default_model)?;
                }
                env.remove(var);
                Ok(total)
            }
            let mut local_env = env.clone();
            rec(0, &sets, guard.as_deref(), body, &mut local_env, snapshots, default_model)
        }
        _ => Err(CompileError(format!("Unsupported expression in cross-model plot: {e:?}"))),
    }
}
