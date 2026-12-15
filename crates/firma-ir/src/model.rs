use firma_syntax::ObjSense;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProblemClass {
    LP,
    MILP,
    QP,
    MIQP,
    SOCP,
    MISOCP,
    SDP,
    NLP,
    MINLP,
}

impl ProblemClass {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::LP => "LP",
            Self::MILP => "MILP",
            Self::QP => "QP",
            Self::MIQP => "MIQP",
            Self::SOCP => "SOCP",
            Self::MISOCP => "MISOCP",
            Self::SDP => "SDP",
            Self::NLP => "NLP",
            Self::MINLP => "MINLP",
        }
    }

    pub fn has_integer(&self) -> bool {
        matches!(self, Self::MILP | Self::MIQP | Self::MISOCP | Self::MINLP)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VarType {
    Continuous,
    Binary,
    Integer,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VarInfo {
    pub index: usize,
    pub name: String,
    pub base_name: String,
    pub indices: Vec<String>,
    pub var_type: VarType,
    pub lower: f64,
    pub upper: f64,
    /// Starting value for NLP solvers (`var x := ...`), if given.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub init: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConstraintOp {
    Le,
    Ge,
    Eq,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LinearConstraint {
    pub name: String,
    pub coeffs: Vec<(usize, f64)>,
    pub op: ConstraintOp,
    pub rhs: f64,
}

/// Affine expression `constant + sum_i coeff_i * x_{var_i}`
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AffineExpr {
    pub constant: f64,
    pub terms: Vec<(usize, f64)>,
}

impl AffineExpr {
    pub fn zero() -> Self {
        Self::default()
    }

    pub fn constant(c: f64) -> Self {
        Self {
            constant: c,
            terms: Vec::new(),
        }
    }

    pub fn var(idx: usize, coeff: f64) -> Self {
        Self {
            constant: 0.0,
            terms: vec![(idx, coeff)],
        }
    }

    pub fn add_scaled(&mut self, other: &AffineExpr, scale: f64) {
        self.constant += other.constant * scale;
        if self.terms.is_empty() {
            // the common case (scaling, negation): no merging needed
            self.terms.extend(other.terms.iter().map(|&(i, c)| (i, c * scale)));
        } else if self.terms.len() + other.terms.len() <= 16 {
            for &(i, c) in &other.terms {
                if let Some(pos) = self.terms.iter().position(|(k, _)| *k == i) {
                    self.terms[pos].1 += c * scale;
                } else {
                    self.terms.push((i, c * scale));
                }
            }
        } else {
            // long expressions: append and merge by sorting, O(n log n) instead of O(n^2)
            self.terms.extend(other.terms.iter().map(|&(i, c)| (i, c * scale)));
            crate::nl::merge_lin(&mut self.terms);
        }
        // drop zeros; NaN and infinite coefficients are kept, so the compiler can report them
        self.terms.retain(|(_, c)| !(c.abs() <= 1e-15));
    }

    pub fn eval(&self, x: &[f64]) -> f64 {
        let mut s = self.constant;
        for &(i, c) in &self.terms {
            s += c * x.get(i).copied().unwrap_or(0.0);
        }
        s
    }
}

/// Second-Order Cone constraint: ||[args[0], args[1], ..., args[k-1]]||_2 <= rhs
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SocConstraint {
    pub name: String,
    pub args: Vec<AffineExpr>,
    pub rhs: AffineExpr,
}

/// Positive Semidefinite Cone constraint: M(x) >=_psd 0
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PsdConstraint {
    pub name: String,
    pub dim: usize,
    /// For each entry (r, c), an AffineExpr representing M_{r,c}(x)
    pub entries: Vec<Vec<AffineExpr>>,
}

/// General nonlinear expression string (for NLP/MINLP solvers like Ipopt / SCIP)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NlpConstraint {
    pub name: String,
    /// `func op rhs`; the function holds the linear, quadratic and nonlinear parts.
    pub func: crate::nl::NlFunc,
    pub op: ConstraintOp,
    pub rhs: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SpyPoint {
    pub row: usize,
    pub col: usize,
    pub val: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SparsityStats {
    pub n_rows: usize,
    pub n_cols: usize,
    pub nnz: usize,
    pub density: f64,
    pub min_abs_coeff: f64,
    pub max_abs_coeff: f64,
    pub condition_ratio: f64,
    pub ill_conditioned: bool,
    pub warning: Option<String>,
    pub spy_points: Vec<SpyPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledModel {
    pub name: String,
    pub sense: ObjSense,
    pub problem_class: ProblemClass,
    pub model_tags: Vec<String>,
    pub reformulation_notes: Vec<String>,
    pub vars: Vec<VarInfo>,
    pub obj_linear: Vec<f64>,
    pub obj_const: f64,
    /// Quadratic objective terms `0.5 * sum q * x_i * x_j` (stored as (i, j, coeff) where true contribution is coeff * x_i * x_j)
    pub obj_quad: Vec<(usize, usize, f64)>,
    /// Nonlinear part of the objective (added to `obj_const`, `obj_linear` and `obj_quad`).
    #[serde(default)]
    pub obj_nl: Option<crate::nl::NlFunc>,
    pub constraints: Vec<LinearConstraint>,
    pub soc_cones: Vec<SocConstraint>,
    pub psd_cones: Vec<PsdConstraint>,
    pub nlp_constraints: Vec<NlpConstraint>,
    pub sparsity: SparsityStats,
    pub compile_time_ms: f64,
    pub requested_solver: Option<String>,
    pub solver_options: Vec<(String, String)>,
    /// Charts requested with `plot ...;`, evaluated with `PlotSpec::evaluate` after the solve.
    #[serde(default)]
    pub plots: Vec<PlotSpec>,
}

impl CompiledModel {
    pub fn n_vars(&self) -> usize {
        self.vars.len()
    }

    pub fn n_constraints(&self) -> usize {
        self.constraints.len() + self.soc_cones.len() + self.psd_cones.len() + self.nlp_constraints.len()
    }
}


// ---------------------------------------------------------------------------
// Charts (`plot` statements)
// ---------------------------------------------------------------------------

/// One point of a chart: `constant + sum(coef * x[i]) + sum(coef * x[i] * x[j])`, or a
/// nonlinear function (same form as `NlpConstraint`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlotPoint {
    pub constant: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linear: Vec<(usize, f64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quad: Vec<(usize, usize, f64)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonlinear: Option<crate::nl::NlFunc>,
}

impl PlotPoint {
    pub fn uses_variables(&self) -> bool {
        !self.linear.is_empty() || !self.quad.is_empty() || self.nonlinear.is_some()
    }

    /// Value at the solution `x`; `None` if it needs variables and no solution is given.
    pub fn value(&self, x: Option<&[f64]>) -> Option<f64> {
        if !self.uses_variables() {
            return Some(self.constant);
        }
        let x = x?;
        if x.is_empty() {
            return None;
        }
        if let Some(f) = &self.nonlinear {
            if f.max_var().map_or(false, |m| m >= x.len()) {
                return None;
            }
            return Some(f.eval(x));
        }
        let get = |i: usize| x.get(i).copied();
        let mut v = self.constant;
        for &(i, c) in &self.linear {
            v += c * get(i)?;
        }
        for &(i, j, c) in &self.quad {
            v += c * get(i)? * get(j)?;
        }
        Some(v)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotSeriesSpec {
    pub name: String,
    pub points: Vec<PlotPoint>,
}

/// A compiled `plot` statement: categories on the x axis and one or more series.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotSpec {
    pub kind: String,
    pub title: String,
    pub xlabel: String,
    pub ylabel: String,
    pub x: Vec<String>,
    pub series: Vec<PlotSeriesSpec>,
    /// Other `{ key: value }` options, passed through to the renderer.
    #[serde(default)]
    pub options: Vec<(String, String)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotSeriesData {
    pub name: String,
    pub values: Vec<Option<f64>>,
}

/// A chart with numbers filled in, ready to draw.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlotData {
    pub kind: String,
    pub title: String,
    pub xlabel: String,
    pub ylabel: String,
    pub x: Vec<String>,
    pub series: Vec<PlotSeriesData>,
    pub options: Vec<(String, String)>,
    /// True when every value is known (false before solving a chart of variables).
    pub complete: bool,
}

impl PlotSpec {
    pub fn uses_variables(&self) -> bool {
        self.series.iter().any(|s| s.points.iter().any(|p| p.uses_variables()))
    }

    pub fn evaluate(&self, x: Option<&[f64]>) -> PlotData {
        let series: Vec<PlotSeriesData> = self
            .series
            .iter()
            .map(|s| PlotSeriesData {
                name: s.name.clone(),
                values: s.points.iter().map(|p| p.value(x)).collect(),
            })
            .collect();
        let complete = series.iter().all(|s| s.values.iter().all(|v| v.is_some()));
        PlotData {
            kind: self.kind.clone(),
            title: self.title.clone(),
            xlabel: self.xlabel.clone(),
            ylabel: self.ylabel.clone(),
            x: self.x.clone(),
            series,
            options: self.options.clone(),
            complete,
        }
    }
}
