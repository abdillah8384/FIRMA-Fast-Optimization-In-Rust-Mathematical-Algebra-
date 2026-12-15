//! Nonlinear expressions of a compiled model and their exact derivatives.
//!
//! A nonlinear function is stored as `constant + linear part + quadratic part + sum of terms`,
//! where each term is a coefficient times a small expression *tape*: a postfix program over the
//! term's own (local) variables. Sums that the modeler writes, such as
//! `sum[i in I] (x[i]^2 - 10 * cos(2 * pi * x[i]))`, therefore become one quadratic part and one
//! tiny tape per element instead of one huge expression, which keeps the derivative work
//! proportional to the size of each term:
//!
//! * gradients are computed by reverse-mode automatic differentiation of each tape;
//! * Hessians by forward-over-reverse (second-order adjoints), one sweep per local variable of a
//!   term, so a term in k variables costs O(k * length) and contributes a dense k x k block;
//! * the sparsity patterns of the constraint Jacobian and of the Hessian of the Lagrangian are
//!   the unions of these blocks; they are computed once, together with the position ("slot")
//!   that every block entry is accumulated into, so each evaluation is a pass over flat arrays.

use crate::fxhash::HashMap;

use serde::{Deserialize, Serialize};

use crate::model::{CompiledModel, ConstraintOp};
use crate::nl_batch::{self, Groups};

/// One instruction of a postfix tape.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Op {
    Const(f64),
    /// Local variable of the tape (index into `Tape::vars`).
    Var(u32),
    Add,
    Sub,
    Mul,
    Div,
    /// `a ^ b` with a variable exponent.
    Pow,
    Min,
    Max,
    Neg,
    /// `a ^ c` with a constant exponent.
    PowC(f64),
    Sqrt,
    Exp,
    Log,
    Sin,
    Cos,
    Tan,
    Abs,
    Tanh,
    Atan,
}

impl Op {
    fn arity(self) -> usize {
        match self {
            Op::Const(_) | Op::Var(_) => 0,
            Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Min | Op::Max => 2,
            _ => 1,
        }
    }

    /// The unary operation called `name` in FIRMA.
    pub fn unary_from_name(name: &str) -> Option<Op> {
        Some(match name {
            "sqrt" => Op::Sqrt,
            "exp" => Op::Exp,
            "log" | "ln" => Op::Log,
            "sin" => Op::Sin,
            "cos" => Op::Cos,
            "tan" => Op::Tan,
            "abs" => Op::Abs,
            "tanh" => Op::Tanh,
            "atan" => Op::Atan,
            _ => return None,
        })
    }
}

/// A postfix expression over a few model variables.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Tape {
    /// Model variable index of each local variable.
    pub vars: Vec<usize>,
    pub ops: Vec<Op>,
}

impl Tape {
    pub fn constant(c: f64) -> Tape {
        Tape { vars: vec![], ops: vec![Op::Const(c)] }
    }

    pub fn var(global: usize) -> Tape {
        Tape { vars: vec![global], ops: vec![Op::Var(0)] }
    }

    /// `c0 + sum c_i x_i + sum q_ij x_i x_j` as a tape.
    pub fn from_poly(constant: f64, lin: &[(usize, f64)], quad: &[(usize, usize, f64)]) -> Tape {
        let mut t = Tape::default();
        let mut started = false;
        let mut push_term = |t: &mut Tape, ops: &[Op]| {
            t.ops.extend_from_slice(ops);
            if started {
                t.ops.push(Op::Add);
            }
            started = true;
        };
        if constant != 0.0 || (lin.is_empty() && quad.is_empty()) {
            push_term(&mut t, &[Op::Const(constant)]);
        }
        for &(i, c) in lin {
            let v = t.local(i);
            if c == 1.0 {
                push_term(&mut t, &[Op::Var(v)]);
            } else {
                push_term(&mut t, &[Op::Const(c), Op::Var(v), Op::Mul]);
            }
        }
        for &(i, j, c) in quad {
            let (a, b) = (t.local(i), t.local(j));
            if i == j {
                push_term(&mut t, &[Op::Const(c), Op::Var(a), Op::PowC(2.0), Op::Mul]);
            } else {
                push_term(&mut t, &[Op::Const(c), Op::Var(a), Op::Mul, Op::Var(b), Op::Mul]);
            }
        }
        t
    }

    /// Local index of model variable `global`, added if new.
    fn local(&mut self, global: usize) -> u32 {
        if let Some(p) = self.vars.iter().position(|&g| g == global) {
            return p as u32;
        }
        self.vars.push(global);
        (self.vars.len() - 1) as u32
    }

    pub fn unary(mut self, op: Op) -> Tape {
        self.ops.push(op);
        self
    }

    pub fn binary(mut self, op: Op, other: Tape) -> Tape {
        let map: Vec<u32> = other.vars.iter().map(|&g| self.local(g)).collect();
        self.ops.reserve(other.ops.len() + 1);
        for o in other.ops {
            self.ops.push(match o {
                Op::Var(k) => Op::Var(map[k as usize]),
                o => o,
            });
        }
        self.ops.push(op);
        self
    }

    /// Value at the model point `x`.
    pub fn eval(&self, x: &[f64]) -> f64 {
        let mut st: Vec<f64> = Vec::with_capacity(8);
        for &o in &self.ops {
            match o.arity() {
                0 => st.push(match o {
                    Op::Const(c) => c,
                    Op::Var(k) => x[self.vars[k as usize]],
                    _ => unreachable!(),
                }),
                1 => {
                    let a = st.pop().unwrap();
                    st.push(unary_val(o, a));
                }
                _ => {
                    let b = st.pop().unwrap();
                    let a = st.pop().unwrap();
                    st.push(binary_val(o, a, b));
                }
            }
        }
        st.pop().unwrap_or(0.0)
    }

    /// Infix text in terms of `x[i]`, for messages and exports.
    pub fn to_text(&self) -> String {
        let mut st: Vec<String> = Vec::new();
        for &o in &self.ops {
            match o {
                Op::Const(c) => st.push(format!("{c}")),
                Op::Var(k) => st.push(format!("x[{}]", self.vars[k as usize])),
                _ if o.arity() == 1 => {
                    let a = st.pop().unwrap_or_default();
                    st.push(match o {
                        Op::Neg => format!("-({a})"),
                        Op::PowC(c) => format!("({a})^{c}"),
                        _ => format!("{}({a})", unary_name(o)),
                    });
                }
                _ => {
                    let b = st.pop().unwrap_or_default();
                    let a = st.pop().unwrap_or_default();
                    st.push(match o {
                        Op::Add => format!("({a} + {b})"),
                        Op::Sub => format!("({a} - {b})"),
                        Op::Mul => format!("{a} * {b}"),
                        Op::Div => format!("({a}) / ({b})"),
                        Op::Pow => format!("({a})^({b})"),
                        Op::Min => format!("min({a}, {b})"),
                        _ => format!("max({a}, {b})"),
                    });
                }
            }
        }
        st.pop().unwrap_or_default()
    }
}

fn unary_name(o: Op) -> &'static str {
    match o {
        Op::Sqrt => "sqrt",
        Op::Exp => "exp",
        Op::Log => "log",
        Op::Sin => "sin",
        Op::Cos => "cos",
        Op::Tan => "tan",
        Op::Abs => "abs",
        Op::Tanh => "tanh",
        Op::Atan => "atan",
        _ => "?",
    }
}

#[inline]
pub(crate) fn unary_val(o: Op, a: f64) -> f64 {
    match o {
        Op::Neg => -a,
        Op::PowC(c) => {
            if c == 2.0 {
                a * a
            } else {
                a.powf(c)
            }
        }
        Op::Sqrt => a.sqrt(),
        Op::Exp => a.exp(),
        Op::Log => a.ln(),
        Op::Sin => a.sin(),
        Op::Cos => a.cos(),
        Op::Tan => a.tan(),
        Op::Abs => a.abs(),
        Op::Tanh => a.tanh(),
        Op::Atan => a.atan(),
        _ => f64::NAN,
    }
}

#[inline]
pub(crate) fn binary_val(o: Op, a: f64, b: f64) -> f64 {
    match o {
        Op::Add => a + b,
        Op::Sub => a - b,
        Op::Mul => a * b,
        Op::Div => a / b,
        Op::Pow => a.powf(b),
        Op::Min => a.min(b),
        Op::Max => a.max(b),
        _ => f64::NAN,
    }
}

/// `f'(a)` and `f''(a)` of a unary operation whose value is `v = f(a)`.
#[inline]
pub(crate) fn unary_d(o: Op, a: f64, v: f64) -> (f64, f64) {
    match o {
        Op::Neg => (-1.0, 0.0),
        Op::PowC(c) => {
            if c == 2.0 {
                (2.0 * a, 2.0)
            } else {
                (c * a.powf(c - 1.0), c * (c - 1.0) * a.powf(c - 2.0))
            }
        }
        Op::Sqrt => (0.5 / v, -0.25 / (v * v * v)),
        Op::Exp => (v, v),
        Op::Log => (1.0 / a, -1.0 / (a * a)),
        Op::Sin => (a.cos(), -v),
        Op::Cos => (-a.sin(), -v),
        Op::Tan => (1.0 + v * v, 2.0 * v * (1.0 + v * v)),
        Op::Abs => (if a >= 0.0 { 1.0 } else { -1.0 }, 0.0),
        Op::Tanh => (1.0 - v * v, -2.0 * v * (1.0 - v * v)),
        Op::Atan => {
            let d = 1.0 / (1.0 + a * a);
            (d, -2.0 * a * d * d)
        }
        _ => (f64::NAN, f64::NAN),
    }
}

/// Scratch buffers for tape sweeps, reused between terms.
#[derive(Default)]
pub struct Workspace {
    val: Vec<f64>,
    arg: Vec<(u32, u32)>,
    stack: Vec<u32>,
    adj: Vec<f64>,
    tan: Vec<f64>,
    adjt: Vec<f64>,
    /// Gradient of the last differentiated tape, by local variable.
    pub grad: Vec<f64>,
    /// Hessian of the last differentiated tape, row-major `k x k` by local variable.
    pub hess: Vec<f64>,
}

impl Workspace {
    /// Forward sweep: values and argument positions of every instruction.
    fn forward(&mut self, t: &Tape, x: &[f64]) -> f64 {
        let n = t.ops.len();
        self.val.clear();
        self.arg.clear();
        self.stack.clear();
        self.val.reserve(n);
        self.arg.reserve(n);
        for (i, &o) in t.ops.iter().enumerate() {
            let (v, a) = match o.arity() {
                0 => (
                    match o {
                        Op::Const(c) => c,
                        Op::Var(k) => x[t.vars[k as usize]],
                        _ => unreachable!(),
                    },
                    (u32::MAX, u32::MAX),
                ),
                1 => {
                    let a = self.stack.pop().unwrap();
                    (unary_val(o, self.val[a as usize]), (a, u32::MAX))
                }
                _ => {
                    let b = self.stack.pop().unwrap();
                    let a = self.stack.pop().unwrap();
                    (binary_val(o, self.val[a as usize], self.val[b as usize]), (a, b))
                }
            };
            self.val.push(v);
            self.arg.push(a);
            self.stack.push(i as u32);
        }
        self.val.last().copied().unwrap_or(0.0)
    }

    /// Value and gradient (in `self.grad`, by local variable).
    pub fn gradient(&mut self, t: &Tape, x: &[f64]) -> f64 {
        let f = self.forward(t, x);
        let n = t.ops.len();
        self.adj.clear();
        self.adj.resize(n, 0.0);
        self.grad.clear();
        self.grad.resize(t.vars.len(), 0.0);
        if n == 0 {
            return f;
        }
        self.adj[n - 1] = 1.0;
        for i in (0..n).rev() {
            let w = self.adj[i];
            if w == 0.0 {
                continue;
            }
            let o = t.ops[i];
            let (a, b) = self.arg[i];
            match o {
                Op::Const(_) => {}
                Op::Var(k) => self.grad[k as usize] += w,
                Op::Add => {
                    self.adj[a as usize] += w;
                    self.adj[b as usize] += w;
                }
                Op::Sub => {
                    self.adj[a as usize] += w;
                    self.adj[b as usize] -= w;
                }
                Op::Mul => {
                    let (va, vb) = (self.val[a as usize], self.val[b as usize]);
                    self.adj[a as usize] += w * vb;
                    self.adj[b as usize] += w * va;
                }
                Op::Div => {
                    let vb = self.val[b as usize];
                    self.adj[a as usize] += w / vb;
                    self.adj[b as usize] -= w * self.val[i] / vb;
                }
                Op::Pow => {
                    let (va, vb, v) = (self.val[a as usize], self.val[b as usize], self.val[i]);
                    self.adj[a as usize] += w * vb * va.powf(vb - 1.0);
                    if va > 0.0 {
                        self.adj[b as usize] += w * v * va.ln();
                    }
                }
                Op::Min | Op::Max => {
                    let (va, vb) = (self.val[a as usize], self.val[b as usize]);
                    let pick_a = if o == Op::Min { va <= vb } else { va >= vb };
                    self.adj[if pick_a { a } else { b } as usize] += w;
                }
                _ => {
                    let (d1, _) = unary_d(o, self.val[a as usize], self.val[i]);
                    self.adj[a as usize] += w * d1;
                }
            }
        }
        f
    }

    /// Value, gradient and full local Hessian (`self.hess`, row-major k x k).
    pub fn hessian(&mut self, t: &Tape, x: &[f64]) -> f64 {
        let f = self.gradient(t, x);
        let n = t.ops.len();
        let k = t.vars.len();
        self.hess.clear();
        self.hess.resize(k * k, 0.0);
        for dir in 0..k {
            // forward tangent along local variable `dir`
            self.tan.clear();
            self.tan.resize(n, 0.0);
            for i in 0..n {
                let o = t.ops[i];
                let (a, b) = self.arg[i];
                self.tan[i] = match o {
                    Op::Const(_) => 0.0,
                    Op::Var(kk) => {
                        if kk as usize == dir {
                            1.0
                        } else {
                            0.0
                        }
                    }
                    Op::Add => self.tan[a as usize] + self.tan[b as usize],
                    Op::Sub => self.tan[a as usize] - self.tan[b as usize],
                    Op::Mul => {
                        self.tan[a as usize] * self.val[b as usize] + self.val[a as usize] * self.tan[b as usize]
                    }
                    Op::Div => {
                        let vb = self.val[b as usize];
                        (self.tan[a as usize] - self.val[i] * self.tan[b as usize]) / vb
                    }
                    Op::Pow => {
                        let (va, vb, v) = (self.val[a as usize], self.val[b as usize], self.val[i]);
                        let mut d = vb * va.powf(vb - 1.0) * self.tan[a as usize];
                        if va > 0.0 {
                            d += v * va.ln() * self.tan[b as usize];
                        }
                        d
                    }
                    Op::Min | Op::Max => {
                        let (va, vb) = (self.val[a as usize], self.val[b as usize]);
                        let pick_a = if o == Op::Min { va <= vb } else { va >= vb };
                        self.tan[if pick_a { a } else { b } as usize]
                    }
                    _ => unary_d(o, self.val[a as usize], self.val[i]).0 * self.tan[a as usize],
                };
            }
            // reverse sweep of the tangent adjoints (the adjoints themselves are in self.adj)
            self.adjt.clear();
            self.adjt.resize(n, 0.0);
            for i in (0..n).rev() {
                let w = self.adj[i];
                let wt = self.adjt[i];
                if w == 0.0 && wt == 0.0 {
                    continue;
                }
                let o = t.ops[i];
                let (a, b) = self.arg[i];
                match o {
                    Op::Const(_) => {}
                    Op::Var(kk) => self.hess[dir * k + kk as usize] += wt,
                    Op::Add => {
                        self.adjt[a as usize] += wt;
                        self.adjt[b as usize] += wt;
                    }
                    Op::Sub => {
                        self.adjt[a as usize] += wt;
                        self.adjt[b as usize] -= wt;
                    }
                    Op::Mul => {
                        let (va, vb) = (self.val[a as usize], self.val[b as usize]);
                        let (ta, tb) = (self.tan[a as usize], self.tan[b as usize]);
                        self.adjt[a as usize] += wt * vb + w * tb;
                        self.adjt[b as usize] += wt * va + w * ta;
                    }
                    Op::Div => {
                        let (va, vb) = (self.val[a as usize], self.val[b as usize]);
                        let (ta, tb) = (self.tan[a as usize], self.tan[b as usize]);
                        // g_a = 1/vb, g_b = -va/vb^2
                        let ga = 1.0 / vb;
                        let gb = -va / (vb * vb);
                        let dga = -tb / (vb * vb);
                        let dgb = -ta / (vb * vb) + 2.0 * va * tb / (vb * vb * vb);
                        self.adjt[a as usize] += wt * ga + w * dga;
                        self.adjt[b as usize] += wt * gb + w * dgb;
                    }
                    Op::Pow => {
                        let (va, vb, v) = (self.val[a as usize], self.val[b as usize], self.val[i]);
                        let (ta, tb) = (self.tan[a as usize], self.tan[b as usize]);
                        let ga = vb * va.powf(vb - 1.0);
                        let la = if va > 0.0 { va.ln() } else { 0.0 };
                        let gb = v * la;
                        let dga = vb * (vb - 1.0) * va.powf(vb - 2.0) * ta + (va.powf(vb - 1.0) + ga * la) * tb;
                        let dgb = (ga * la + va.powf(vb - 1.0)) * ta + v * la * la * tb;
                        self.adjt[a as usize] += wt * ga + w * dga;
                        self.adjt[b as usize] += wt * gb + w * dgb;
                    }
                    Op::Min | Op::Max => {
                        let (va, vb) = (self.val[a as usize], self.val[b as usize]);
                        let pick_a = if o == Op::Min { va <= vb } else { va >= vb };
                        self.adjt[if pick_a { a } else { b } as usize] += wt;
                    }
                    _ => {
                        let (d1, d2) = unary_d(o, self.val[a as usize], self.val[i]);
                        self.adjt[a as usize] += wt * d1 + w * d2 * self.tan[a as usize];
                    }
                }
            }
        }
        f
    }
}

/// `constant + sum lin + sum quad + sum coef * tape`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct NlFunc {
    pub constant: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lin: Vec<(usize, f64)>,
    /// `c * x_i * x_j` with `i <= j`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub quad: Vec<(usize, usize, f64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub terms: Vec<(f64, Tape)>,
}

impl NlFunc {
    pub fn eval(&self, x: &[f64]) -> f64 {
        let mut v = self.constant;
        for &(i, c) in &self.lin {
            v += c * x[i];
        }
        for &(i, j, c) in &self.quad {
            v += c * x[i] * x[j];
        }
        for (c, t) in &self.terms {
            v += c * t.eval(x);
        }
        v
    }

    /// Merges repeated linear and quadratic entries and drops zeros.
    pub fn normalize(&mut self) {
        merge_lin(&mut self.lin);
        merge_quad(&mut self.quad);
        self.terms.retain(|(c, _)| *c != 0.0);
    }

    pub fn is_polynomial(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn max_var(&self) -> Option<usize> {
        let a = self.lin.iter().map(|t| t.0);
        let b = self.quad.iter().map(|t| t.1.max(t.0));
        let c = self.terms.iter().flat_map(|(_, t)| t.vars.iter().copied());
        a.chain(b).chain(c).max()
    }

    /// The whole function as one tape (used when it is the argument of another operation).
    pub fn to_tape(&self) -> Tape {
        let mut t = Tape::from_poly(self.constant, &self.lin, &self.quad);
        for (c, term) in &self.terms {
            let scaled = if *c == 1.0 { term.clone() } else { Tape::constant(*c).binary(Op::Mul, term.clone()) };
            t = t.binary(Op::Add, scaled);
        }
        t
    }

    pub fn to_text(&self) -> String {
        let mut parts = Vec::new();
        if self.constant != 0.0 {
            parts.push(format!("{}", self.constant));
        }
        for &(i, c) in &self.lin {
            parts.push(format!("{c}*x[{i}]"));
        }
        for &(i, j, c) in &self.quad {
            parts.push(format!("{c}*x[{i}]*x[{j}]"));
        }
        for (c, t) in &self.terms {
            parts.push(if *c == 1.0 { t.to_text() } else { format!("{c}*{}", t.to_text()) });
        }
        if parts.is_empty() {
            "0".into()
        } else {
            parts.join(" + ")
        }
    }
}

pub fn merge_lin(v: &mut Vec<(usize, f64)>) {
    if v.len() > 1 {
        if !v.windows(2).all(|w| w[0].0 <= w[1].0) {
            v.sort_unstable_by_key(|t| t.0);
        }
        let mut w = 0;
        for r in 1..v.len() {
            if v[r].0 == v[w].0 {
                v[w].1 += v[r].1;
            } else {
                w += 1;
                v[w] = v[r];
            }
        }
        v.truncate(w + 1);
    }
    v.retain(|t| t.1 != 0.0);
}

pub fn merge_quad(v: &mut Vec<(usize, usize, f64)>) {
    for t in v.iter_mut() {
        if t.0 > t.1 {
            std::mem::swap(&mut t.0, &mut t.1);
        }
    }
    if v.len() > 1 {
        if !v.windows(2).all(|w| (w[0].0, w[0].1) <= (w[1].0, w[1].1)) {
            v.sort_unstable_by_key(|t| (t.0, t.1));
        }
        let mut w = 0;
        for r in 1..v.len() {
            if (v[r].0, v[r].1) == (v[w].0, v[w].1) {
                v[w].2 += v[r].2;
            } else {
                w += 1;
                v[w] = v[r];
            }
        }
        v.truncate(w + 1);
    }
    v.retain(|t| t.2 != 0.0);
}

// ---------------------------------------------------------------------------------------------
// Evaluator of a whole nonlinear program in the form an interior-point solver (Ipopt) asks for.
// ---------------------------------------------------------------------------------------------

/// The linear and quadratic part of a function with their Jacobian and Hessian positions.
struct Poly {
    constant: f64,
    lin: Vec<(usize, f64)>,
    quad: Vec<(usize, usize, f64)>,
    /// Jacobian slot of each `lin` entry (constraints only).
    jac_lin: Vec<u32>,
    /// Jacobian slots of each `quad` entry (i, j).
    jac_quad: Vec<(u32, u32)>,
    /// Hessian slot of each `quad` entry.
    hess_quad: Vec<u32>,
}

/// Evaluates the objective, constraints, gradient, Jacobian and Hessian of the Lagrangian of a
/// compiled model (linear constraints first, then nonlinear ones). Linear and quadratic parts
/// are evaluated directly; the nonlinear terms are grouped by template and differentiated in
/// batches (`nl_batch`).
pub struct NlpEvaluator {
    pub n: usize,
    pub m: usize,
    pub obj_sign: f64,
    obj: Poly,
    obj_lin_dense: Vec<f64>,
    obj_terms: Groups,
    /// CSR of the linear constraints.
    lin_start: Vec<usize>,
    lin_col: Vec<usize>,
    lin_val: Vec<f64>,
    nl_rows: Vec<Poly>,
    nl_terms: Groups,
    pub g_lower: Vec<f64>,
    pub g_upper: Vec<f64>,
    pub jac_row: Vec<i32>,
    pub jac_col: Vec<i32>,
    /// Number of Jacobian entries of the linear rows (their values never change).
    n_jac_lin: usize,
    pub hess_row: Vec<i32>,
    pub hess_col: Vec<i32>,
    pub eval_seconds: f64,
}

const INF: f64 = 1e19;

/// Compensated (Kahan-Babuska-Neumaier) summation.
pub struct Neumaier {
    s: f64,
    c: f64,
}

impl Neumaier {
    #[inline]
    pub fn new(s: f64) -> Self {
        Neumaier { s, c: 0.0 }
    }
    #[inline]
    pub fn add(&mut self, v: f64) {
        let t = self.s + v;
        if self.s.abs() >= v.abs() {
            self.c += (self.s - t) + v;
        } else {
            self.c += (v - t) + self.s;
        }
        self.s = t;
    }
    #[inline]
    pub fn sum(&self) -> f64 {
        self.s + self.c
    }
}

impl NlpEvaluator {
    pub fn new(model: &CompiledModel) -> NlpEvaluator {
        let n = model.vars.len();
        let sign = if matches!(model.sense, firma_syntax::ObjSense::Maximize) { -1.0 } else { 1.0 };

        // ---- objective ------------------------------------------------------------------
        // (the terms stay in the model; only the linear and quadratic parts are copied)
        let mut obj_f = NlFunc {
            constant: model.obj_const,
            lin: model.obj_linear.iter().enumerate().filter(|(_, c)| **c != 0.0).map(|(i, c)| (i, *c)).collect(),
            quad: model.obj_quad.clone(),
            terms: vec![],
        };
        if let Some(f) = &model.obj_nl {
            obj_f.constant += f.constant;
            obj_f.lin.extend_from_slice(&f.lin);
            obj_f.quad.extend_from_slice(&f.quad);
        }
        obj_f.normalize();
        if sign < 0.0 {
            obj_f.constant = -obj_f.constant;
            obj_f.lin.iter_mut().for_each(|t| t.1 = -t.1);
            obj_f.quad.iter_mut().for_each(|t| t.2 = -t.2);
        }
        let mut obj_lin_dense = vec![0.0; n];
        for &(i, c) in &obj_f.lin {
            obj_lin_dense[i] += c;
        }

        // ---- linear constraints ---------------------------------------------------------
        let mut lin_start = Vec::with_capacity(model.constraints.len() + 1);
        let mut lin_col = Vec::new();
        let mut lin_val = Vec::new();
        let mut g_lower = Vec::new();
        let mut g_upper = Vec::new();
        let mut jac_row = Vec::new();
        let mut jac_col = Vec::new();
        lin_start.push(0);
        for (r, c) in model.constraints.iter().enumerate() {
            let mut coeffs = c.coeffs.clone();
            merge_lin(&mut coeffs);
            for &(j, v) in &coeffs {
                lin_col.push(j);
                lin_val.push(v);
                jac_row.push(r as i32);
                jac_col.push(j as i32);
            }
            lin_start.push(lin_col.len());
            let (lo, hi) = bounds(c.op, c.rhs);
            g_lower.push(lo);
            g_upper.push(hi);
        }
        let n_jac_lin = jac_row.len();
        let m_lin = model.constraints.len();

        // ---- Hessian structure shared by all functions ------------------------------------
        let mut hess_slot: HashMap<(u32, u32), u32> = HashMap::default();
        let mut hess_row = Vec::new();
        let mut hess_col = Vec::new();
        let mut hslot = |i: usize, j: usize| -> u32 {
            let (r, c) = if i >= j { (i as u32, j as u32) } else { (j as u32, i as u32) };
            *hess_slot.entry((r, c)).or_insert_with(|| {
                hess_row.push(r as i32);
                hess_col.push(c as i32);
                (hess_row.len() - 1) as u32
            })
        };

        let hq: Vec<u32> = obj_f.quad.iter().map(|&(i, j, _)| hslot(i, j)).collect();
        let mut obj_terms = Groups::default();
        if let Some(f) = &model.obj_nl {
            for (c, t) in &f.terms {
                if *c != 0.0 {
                    obj_terms.add(t, sign * *c, nl_batch::OBJ, &[], &mut hslot);
                }
            }
        }
        let obj = Poly {
            constant: obj_f.constant,
            lin: obj_f.lin,
            quad: obj_f.quad,
            jac_lin: vec![],
            jac_quad: vec![],
            hess_quad: hq,
        };

        // ---- nonlinear constraints --------------------------------------------------------
        let mut nl_rows = Vec::with_capacity(model.nlp_constraints.len());
        let mut nl_terms = Groups::default();
        let mut col_slot: HashMap<usize, u32> = HashMap::default();
        let mut jt: Vec<u32> = Vec::new();
        for (k, c) in model.nlp_constraints.iter().enumerate() {
            let row = (m_lin + k) as i32;
            // the compiler stores constraint functions normalized; only the polynomial part is
            // copied, the terms are read in place
            let f = &c.func;
            // Jacobian slots: one per distinct variable of the row
            col_slot.clear();
            let mut jslot = |j: usize| -> u32 {
                *col_slot.entry(j).or_insert_with(|| {
                    jac_row.push(row);
                    jac_col.push(j as i32);
                    (jac_row.len() - 1) as u32
                })
            };
            let jac_lin = f.lin.iter().map(|&(j, _)| jslot(j)).collect();
            let jac_quad = f.quad.iter().map(|&(i, j, _)| (jslot(i), jslot(j))).collect();
            for (cf, t) in &f.terms {
                if *cf == 0.0 {
                    continue;
                }
                jt.clear();
                jt.extend(t.vars.iter().map(|&j| jslot(j)));
                nl_terms.add(t, *cf, k as u32, &jt, &mut hslot);
            }
            let hess_quad = f.quad.iter().map(|&(i, j, _)| hslot(i, j)).collect();
            let (lo, hi) = bounds(c.op, c.rhs);
            g_lower.push(lo);
            g_upper.push(hi);
            nl_rows.push(Poly { constant: f.constant, lin: f.lin.clone(), quad: f.quad.clone(), jac_lin, jac_quad, hess_quad });
        }
        let n_nl = nl_rows.len();
        NlpEvaluator {
            n,
            m: m_lin + n_nl,
            obj_sign: sign,
            obj,
            obj_lin_dense,
            obj_terms,
            lin_start,
            lin_col,
            lin_val,
            nl_rows,
            nl_terms,
            g_lower,
            g_upper,
            jac_row,
            jac_col,
            n_jac_lin,
            hess_row,
            hess_col,
            eval_seconds: 0.0,
        }
    }

    /// Number of nonlinear terms and of distinct templates among them.
    pub fn term_stats(&self) -> (usize, usize) {
        (
            self.obj_terms.n_terms() + self.nl_terms.n_terms(),
            self.obj_terms.groups.len() + self.nl_terms.groups.len(),
        )
    }

    fn poly_value(f: &Poly, x: &[f64], acc: &mut Neumaier) {
        acc.add(f.constant);
        for &(i, c) in &f.lin {
            acc.add(c * x[i]);
        }
        for &(i, j, c) in &f.quad {
            acc.add(c * x[i] * x[j]);
        }
    }

    /// Objective value (in the minimization sense). Summed with Neumaier's compensated
    /// summation: with 10^5 to 10^6 terms, plain summation leaves rounding noise in `f` larger
    /// than the decrease Ipopt's line search asks for near a solution, and the search stalls.
    pub fn objective(&mut self, x: &[f64]) -> f64 {
        let t = std::time::Instant::now();
        let mut acc = Neumaier::new(0.0);
        Self::poly_value(&self.obj, x, &mut acc);
        self.obj_terms.values(x, &mut acc, &mut []);
        self.eval_seconds += t.elapsed().as_secs_f64();
        acc.sum()
    }

    pub fn objective_gradient(&mut self, x: &[f64], g: &mut [f64]) {
        let t0 = std::time::Instant::now();
        g.copy_from_slice(&self.obj_lin_dense);
        for &(i, j, c) in &self.obj.quad {
            if i == j {
                g[i] += 2.0 * c * x[i];
            } else {
                g[i] += c * x[j];
                g[j] += c * x[i];
            }
        }
        self.obj_terms.gradients(x, g, &mut []);
        self.eval_seconds += t0.elapsed().as_secs_f64();
    }

    pub fn constraints(&mut self, x: &[f64], g: &mut [f64]) {
        let t0 = std::time::Instant::now();
        let m_lin = self.lin_start.len() - 1;
        for r in 0..m_lin {
            let mut s = 0.0;
            for p in self.lin_start[r]..self.lin_start[r + 1] {
                s += self.lin_val[p] * x[self.lin_col[p]];
            }
            g[r] = s;
        }
        let rows = &mut g[m_lin..];
        for (k, f) in self.nl_rows.iter().enumerate() {
            let mut acc = Neumaier::new(0.0);
            Self::poly_value(f, x, &mut acc);
            rows[k] = acc.sum();
        }
        let mut dummy = Neumaier::new(0.0);
        self.nl_terms.values(x, &mut dummy, rows);
        self.eval_seconds += t0.elapsed().as_secs_f64();
    }

    pub fn jacobian_values(&mut self, x: &[f64], vals: &mut [f64]) {
        let t0 = std::time::Instant::now();
        vals[..self.n_jac_lin].copy_from_slice(&self.lin_val);
        for v in vals[self.n_jac_lin..].iter_mut() {
            *v = 0.0;
        }
        for f in &self.nl_rows {
            for (p, &(_, c)) in f.lin.iter().enumerate() {
                vals[f.jac_lin[p] as usize] += c;
            }
            for (p, &(i, j, c)) in f.quad.iter().enumerate() {
                let (si, sj) = f.jac_quad[p];
                if i == j {
                    vals[si as usize] += 2.0 * c * x[i];
                } else {
                    vals[si as usize] += c * x[j];
                    vals[sj as usize] += c * x[i];
                }
            }
        }
        self.nl_terms.gradients(x, &mut [], vals);
        self.eval_seconds += t0.elapsed().as_secs_f64();
    }

    /// Lower triangle of `obj_factor * H_f + sum lambda_r H_g_r`.
    pub fn hessian_values(&mut self, x: &[f64], obj_factor: f64, lambda: &[f64], vals: &mut [f64]) {
        let t0 = std::time::Instant::now();
        vals.iter_mut().for_each(|v| *v = 0.0);
        let add_quad = |f: &Poly, w: f64, vals: &mut [f64]| {
            if w != 0.0 {
                for (p, &(i, j, c)) in f.quad.iter().enumerate() {
                    vals[f.hess_quad[p] as usize] += if i == j { 2.0 * c * w } else { c * w };
                }
            }
        };
        add_quad(&self.obj, obj_factor, vals);
        let m_lin = self.lin_start.len() - 1;
        let lam = &lambda[m_lin.min(lambda.len())..];
        for (k, f) in self.nl_rows.iter().enumerate() {
            add_quad(f, lam[k], vals);
        }
        self.obj_terms.hessians(x, obj_factor, &[], vals);
        self.nl_terms.hessians(x, obj_factor, lam, vals);
        self.eval_seconds += t0.elapsed().as_secs_f64();
    }
}

fn bounds(op: ConstraintOp, rhs: f64) -> (f64, f64) {
    match op {
        ConstraintOp::Le => (-INF, rhs),
        ConstraintOp::Ge => (rhs, INF),
        ConstraintOp::Eq => (rhs, rhs),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fd_check(t: &Tape, x: &[f64]) {
        let mut ws = Workspace::default();
        ws.hessian(t, x);
        let k = t.vars.len();
        let h = 1e-6;
        for a in 0..k {
            let mut xp = x.to_vec();
            let mut xm = x.to_vec();
            xp[t.vars[a]] += h;
            xm[t.vars[a]] -= h;
            let fd = (t.eval(&xp) - t.eval(&xm)) / (2.0 * h);
            assert!((fd - ws.grad[a]).abs() < 1e-5 * (1.0 + fd.abs()), "grad {a}: {fd} vs {}", ws.grad[a]);
            let mut wp = Workspace::default();
            let mut wm = Workspace::default();
            wp.gradient(t, &xp);
            wm.gradient(t, &xm);
            for b in 0..k {
                let fdh = (wp.grad[b] - wm.grad[b]) / (2.0 * h);
                let an = ws.hess[a * k + b];
                assert!((fdh - an).abs() < 1e-4 * (1.0 + fdh.abs()), "hess {a},{b}: {fdh} vs {an}");
            }
        }
    }

    #[test]
    fn derivatives_match_finite_differences() {
        let x = [0.7, -1.3, 2.1];
        // x0 * x1 * cos(x0 - x2) + exp(x1) / (1 + x2^2) + sqrt(x2) * log(x2) + x0^x2
        let a = Tape::var(0).binary(Op::Mul, Tape::var(1));
        let b = Tape::var(0).binary(Op::Sub, Tape::var(2)).unary(Op::Cos);
        let t1 = a.binary(Op::Mul, b);
        let t2 = Tape::var(1).unary(Op::Exp).binary(Op::Div, Tape::constant(1.0).binary(Op::Add, Tape::var(2).unary(Op::PowC(2.0))));
        let t3 = Tape::var(2).unary(Op::Sqrt).binary(Op::Mul, Tape::var(2).unary(Op::Log));
        let t4 = Tape::var(0).binary(Op::Pow, Tape::var(2));
        let t5 = Tape::var(1).unary(Op::Tanh).binary(Op::Add, Tape::var(0).unary(Op::Atan)).binary(Op::Sub, Tape::var(2).unary(Op::Sin).unary(Op::Neg));
        let t = t1.binary(Op::Add, t2).binary(Op::Add, t3).binary(Op::Add, t4).binary(Op::Add, t5).binary(Op::Add, Tape::var(1).unary(Op::Tan));
        fd_check(&t, &x);
        fd_check(&Tape::from_poly(1.5, &[(0, 2.0), (2, -1.0)], &[(0, 1, 3.0), (2, 2, 0.5)]), &x);
    }
}
