//! Batched, structure-sharing automatic differentiation of the nonlinear terms of a model.
//!
//! Large models repeat a few expression shapes many times: every term of
//! `sum[i in I] (x[i]^2 - 10 * cos(2 * pi * x[i]))` has the same tape, and the branch flow
//! equations of an AC power flow use a handful of shapes for 10^4 to 10^5 branches. The terms are
//! therefore grouped by *template*: the tape with its constants replaced by per-term parameters.
//! A template is turned once into a register program (every instruction names the positions of
//! its arguments), and the terms that share it are stored as structure-of-arrays (their
//! variables, constants, coefficients and the Jacobian and Hessian positions they feed).
//!
//! Evaluation runs instruction by instruction over chunks of `CH` terms: each instruction is a
//! short loop over contiguous arrays, with no stack, no dispatch per term and no allocation. The
//! three sweeps are the forward sweep (values), the reverse sweep (gradients, reverse-mode AD)
//! and, for Hessians, one forward-tangent plus one reverse second-order-adjoint sweep per local
//! variable of the template (forward-over-reverse AD).

use rayon::prelude::*;

use crate::fxhash::HashMap;

use crate::nl::{binary_val, unary_d, unary_val, Neumaier, Op, Tape};

/// Terms evaluated together; small enough for the work arrays to stay in the L1/L2 cache.
const CH: usize = 128;

/// Owner value of terms of the objective.
pub const OBJ: u32 = u32::MAX;

/// A template with at least this many terms is evaluated on several threads.
const PAR_MIN: usize = 32 * CH;

thread_local! {
    static SERIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Makes the evaluations on the calling thread serial (for threads that already run in
/// parallel with others, such as the solves of the blocks of a decomposed model).
pub fn set_serial(serial: bool) {
    SERIAL.with(|c| c.set(serial));
}

/// Whether a template with `count` terms is evaluated in parallel. The terms are split into
/// chunks; each thread writes the results of its chunks into a buffer with one slot per term,
/// and the buffer is then added into the outputs in term order, so the sums are the same, bit
/// for bit, as in a serial evaluation.
fn parallel(count: usize) -> bool {
    count >= PAR_MIN && threads() > 1 && !SERIAL.with(|c| c.get())
}

/// Threads for evaluation: `FIRMA_THREADS` (default 1: serial).
fn threads() -> usize {
    static T: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *T.get_or_init(|| std::env::var("FIRMA_THREADS").ok().and_then(|v| v.parse().ok()).unwrap_or(1))
}

#[derive(Clone, Copy, Debug)]
struct Ins {
    op: Op,
    /// First argument position, or the constant slot for `Op::Const`.
    a: u32,
    b: u32,
}

/// All terms that share one template.
pub struct Group {
    ins: Vec<Ins>,
    /// Local variables per term.
    k: usize,
    /// Constants per term.
    nc: usize,
    count: usize,
    vars: Vec<u32>,
    consts: Vec<f64>,
    coef: Vec<f64>,
    /// Row (index among the nonlinear rows) or `OBJ`.
    owner: Vec<u32>,
    /// Jacobian slot of each local variable of each term (`k` per term; constraint terms only).
    jac: Vec<u32>,
    /// Hessian slot of each lower-triangle local pair `(a, b)`, `b <= a`, of each term.
    hess: Vec<u32>,
    /// Instruction that defines whether a local variable is used in a nonlinear way: directions
    /// along variables that enter only linearly contribute no Hessian entries and are skipped.
    curved: Vec<bool>,
}

/// The templates of a set of terms.
#[derive(Default)]
pub struct Groups {
    pub groups: Vec<Group>,
    index: HashMap<Vec<u64>, usize>,
    key: Vec<u64>,
    consts: Vec<f64>,
}

fn op_code(o: Op) -> u64 {
    match o {
        Op::Const(_) => 0,
        Op::Var(l) => 1 | ((l as u64) << 8),
        Op::Add => 2,
        Op::Sub => 3,
        Op::Mul => 4,
        Op::Div => 5,
        Op::Pow => 6,
        Op::Min => 7,
        Op::Max => 8,
        Op::Neg => 9,
        Op::PowC(_) => 10,
        Op::Sqrt => 11,
        Op::Exp => 12,
        Op::Log => 13,
        Op::Sin => 14,
        Op::Cos => 15,
        Op::Tan => 16,
        Op::Abs => 17,
        Op::Tanh => 18,
        Op::Atan => 19,
    }
}

fn arity(o: Op) -> usize {
    match o {
        Op::Const(_) | Op::Var(_) => 0,
        Op::Add | Op::Sub | Op::Mul | Op::Div | Op::Pow | Op::Min | Op::Max => 2,
        _ => 1,
    }
}

/// Register program of a tape; constants get slots in order of appearance.
fn compile(t: &Tape) -> (Vec<Ins>, usize, Vec<bool>) {
    let mut ins = Vec::with_capacity(t.ops.len());
    let mut stack: Vec<u32> = Vec::with_capacity(8);
    let mut nc = 0u32;
    // whether each position depends on each local variable, and nonlinearly
    let k = t.vars.len();
    let mut dep: Vec<Vec<bool>> = Vec::with_capacity(t.ops.len());
    let mut curved = vec![false; k];
    for (p, &o) in t.ops.iter().enumerate() {
        let (a, b) = match arity(o) {
            0 => {
                if let Op::Const(_) = o {
                    nc += 1;
                    (nc - 1, 0)
                } else {
                    (0, 0)
                }
            }
            1 => (stack.pop().unwrap(), 0),
            _ => {
                let b = stack.pop().unwrap();
                (stack.pop().unwrap(), b)
            }
        };
        let mut d = vec![false; k];
        match o {
            Op::Var(l) => d[l as usize] = true,
            Op::Const(_) => {}
            Op::Add | Op::Sub | Op::Min | Op::Max => {
                for v in 0..k {
                    d[v] = dep[a as usize][v] || dep[b as usize][v];
                }
            }
            Op::Mul | Op::Div | Op::Pow => {
                for v in 0..k {
                    d[v] = dep[a as usize][v] || dep[b as usize][v];
                }
                // a product (or quotient, power) is nonlinear in every variable of a factor when
                // the other factor is not constant
                let a_var = dep[a as usize].iter().any(|&x| x);
                let b_var = dep[b as usize].iter().any(|&x| x);
                if (a_var && b_var) || (o != Op::Mul && b_var) || o == Op::Pow {
                    for v in 0..k {
                        if d[v] {
                            curved[v] = true;
                        }
                    }
                }
            }
            Op::Neg | Op::Abs => d.clone_from(&dep[a as usize]),
            _ => {
                d.clone_from(&dep[a as usize]);
                for v in 0..k {
                    if d[v] {
                        curved[v] = true;
                    }
                }
            }
        }
        dep.push(d);
        ins.push(Ins { op: o, a, b });
        stack.push(p as u32);
    }
    (ins, nc as usize, curved)
}

impl Groups {
    /// Adds the term `coef * t` owned by `owner`; `jac` are the Jacobian slots of the tape's
    /// local variables (empty for the objective). `hslot(i, j)` gives the Hessian slot of the
    /// model variables `i, j`; it is asked only for pairs that both enter the term nonlinearly.
    pub fn add(&mut self, t: &Tape, coef: f64, owner: u32, jac: &[u32], hslot: &mut dyn FnMut(usize, usize) -> u32) {
        self.key.clear();
        self.consts.clear();
        self.key.push(t.vars.len() as u64);
        for &o in &t.ops {
            self.key.push(op_code(o));
            match o {
                Op::Const(c) => self.consts.push(c),
                Op::PowC(c) => self.key.push(c.to_bits()),
                _ => {}
            }
        }
        let g = match self.index.get(self.key.as_slice()) {
            Some(&g) => g,
            None => {
                let (ins, nc, curved) = compile(t);
                self.groups.push(Group {
                    ins,
                    k: t.vars.len(),
                    nc,
                    count: 0,
                    vars: vec![],
                    consts: vec![],
                    coef: vec![],
                    owner: vec![],
                    jac: vec![],
                    hess: vec![],
                    curved,
                });
                self.index.insert(self.key.clone(), self.groups.len() - 1);
                self.groups.len() - 1
            }
        };
        let gr = &mut self.groups[g];
        gr.count += 1;
        gr.vars.extend(t.vars.iter().map(|&v| v as u32));
        gr.consts.extend_from_slice(&self.consts);
        gr.coef.push(coef);
        gr.owner.push(owner);
        gr.jac.extend_from_slice(jac);
        for a in 0..gr.k {
            for b in 0..=a {
                gr.hess.push(if gr.curved[a] && gr.curved[b] { hslot(t.vars[a], t.vars[b]) } else { u32::MAX });
            }
        }
    }

    pub fn n_terms(&self) -> usize {
        self.groups.iter().map(|g| g.count).sum()
    }

    /// Adds every term's `coef * value` to `obj` (objective terms) or `rows[owner]`.
    pub fn values(&self, x: &[f64], obj: &mut Neumaier, rows: &mut [f64]) {
        let mut ws = Work::default();
        for g in &self.groups {
            if parallel(g.count) {
                let mut buf = vec![0.0; g.count];
                let out = (g.ins.len() - 1) * CH;
                buf.par_chunks_mut(CH).enumerate().for_each_init(Work::default, |ws, (c, b)| {
                    let s = c * CH;
                    g.forward(ws, x, s, b.len());
                    for (j, v) in b.iter_mut().enumerate() {
                        *v = g.coef[s + j] * ws.val[out + j];
                    }
                });
                for (t, &v) in buf.iter().enumerate() {
                    match g.owner[t] {
                        OBJ => obj.add(v),
                        r => rows[r as usize] += v,
                    }
                }
                continue;
            }
            let mut s = 0;
            while s < g.count {
                let len = CH.min(g.count - s);
                g.forward(&mut ws, x, s, len);
                let out = (g.ins.len() - 1) * CH;
                for j in 0..len {
                    let v = g.coef[s + j] * ws.val[out + j];
                    match g.owner[s + j] {
                        OBJ => obj.add(v),
                        r => rows[r as usize] += v,
                    }
                }
                s += len;
            }
        }
    }

    pub fn gradients(&self, x: &[f64], grad: &mut [f64], jac: &mut [f64]) {
        let mut ws = Work::default();
        for g in &self.groups {
            if parallel(g.count) {
                let k = g.k;
                let mut buf = vec![0.0; g.count * k];
                buf.par_chunks_mut(CH * k.max(1)).enumerate().for_each_init(Work::default, |ws, (c, b)| {
                    let s = c * CH;
                    let len = b.len() / k.max(1);
                    g.forward(ws, x, s, len);
                    g.reverse(ws, len);
                    for j in 0..len {
                        let cf = g.coef[s + j];
                        for l in 0..k {
                            b[j * k + l] = cf * ws.grad[l * CH + j];
                        }
                    }
                });
                for t in 0..g.count {
                    if g.owner[t] == OBJ {
                        for l in 0..k {
                            grad[g.vars[t * k + l] as usize] += buf[t * k + l];
                        }
                    } else {
                        for l in 0..k {
                            jac[g.jac[t * k + l] as usize] += buf[t * k + l];
                        }
                    }
                }
                continue;
            }
            let mut s = 0;
            while s < g.count {
                let len = CH.min(g.count - s);
                g.forward(&mut ws, x, s, len);
                g.reverse(&mut ws, len);
                for j in 0..len {
                    let c = g.coef[s + j];
                    let t = s + j;
                    if g.owner[t] == OBJ {
                        for l in 0..g.k {
                            grad[g.vars[t * g.k + l] as usize] += c * ws.grad[l * CH + j];
                        }
                    } else {
                        for l in 0..g.k {
                            jac[g.jac[t * g.k + l] as usize] += c * ws.grad[l * CH + j];
                        }
                    }
                }
                s += len;
            }
        }
    }

    pub fn hessians(&self, x: &[f64], obj_factor: f64, lambda: &[f64], vals: &mut [f64]) {
        let mut ws = Work::default();
        let mut w = [0.0f64; CH];
        for g in &self.groups {
            if !g.curved.iter().any(|&c| c) {
                continue;
            }
            let np = g.k * (g.k + 1) / 2;
            let weight = |t: usize| g.coef[t] * if g.owner[t] == OBJ { obj_factor } else { lambda[g.owner[t] as usize] };
            if parallel(g.count) {
                // weighted second derivatives of every term, then added in term order
                let mut buf = vec![0.0; g.count * np];
                buf.par_chunks_mut(CH * np).enumerate().for_each_init(Work::default, |ws, (c, b)| {
                    let s = c * CH;
                    let len = b.len() / np;
                    if (0..len).all(|j| weight(s + j) == 0.0) {
                        return;
                    }
                    g.forward(ws, x, s, len);
                    g.reverse(ws, len);
                    g.second_order(ws, len);
                    for j in 0..len {
                        let wj = weight(s + j);
                        if wj == 0.0 {
                            continue;
                        }
                        let mut p = 0;
                        for a in 0..g.k {
                            for bb in 0..=a {
                                if g.curved[a] && g.curved[bb] {
                                    b[j * np + p] = wj * ws.hess[(a * g.k + bb) * CH + j];
                                }
                                p += 1;
                            }
                        }
                    }
                });
                for t in 0..g.count {
                    if weight(t) == 0.0 {
                        continue;
                    }
                    let mut p = 0;
                    for a in 0..g.k {
                        for bb in 0..=a {
                            if g.curved[a] && g.curved[bb] {
                                vals[g.hess[t * np + p] as usize] += buf[t * np + p];
                            }
                            p += 1;
                        }
                    }
                }
                continue;
            }
            let mut s = 0;
            while s < g.count {
                let len = CH.min(g.count - s);
                let mut any = false;
                for j in 0..len {
                    let t = s + j;
                    w[j] = g.coef[t] * if g.owner[t] == OBJ { obj_factor } else { lambda[g.owner[t] as usize] };
                    any |= w[j] != 0.0;
                }
                if any {
                    g.forward(&mut ws, x, s, len);
                    g.reverse(&mut ws, len);
                    g.second_order(&mut ws, len);
                    for j in 0..len {
                        if w[j] == 0.0 {
                            continue;
                        }
                        let t = s + j;
                        let mut p = 0;
                        for a in 0..g.k {
                            for b in 0..=a {
                                if g.curved[a] && g.curved[b] {
                                    vals[g.hess[t * np + p] as usize] += w[j] * ws.hess[(a * g.k + b) * CH + j];
                                }
                                p += 1;
                            }
                        }
                    }
                }
                s += len;
            }
        }
    }
}

/// Work arrays, `CH` entries per instruction (or per local variable, or per pair).
#[derive(Default)]
struct Work {
    val: Vec<f64>,
    adj: Vec<f64>,
    tan: Vec<f64>,
    adjt: Vec<f64>,
    grad: Vec<f64>,
    hess: Vec<f64>,
}

fn reset(v: &mut Vec<f64>, n: usize) {
    v.clear();
    v.resize(n, 0.0);
}

impl Group {
    fn forward(&self, ws: &mut Work, x: &[f64], s: usize, len: usize) {
        let n = self.ins.len();
        if ws.val.len() < n * CH {
            ws.val.resize(n * CH, 0.0);
        }
        let val = ws.val.as_mut_ptr();
        // SAFETY: every position p, a, b is < n and j < len <= CH, so all accesses are inside
        // `val`; a and b are earlier positions than p, so the output never aliases an input.
        unsafe {
            for (p, ins) in self.ins.iter().enumerate() {
                let out = val.add(p * CH);
                let va = val.add(ins.a as usize * CH);
                let vb = val.add(ins.b as usize * CH);
                match ins.op {
                    Op::Const(_) => {
                        let (nc, c) = (self.nc, ins.a as usize);
                        for j in 0..len {
                            *out.add(j) = *self.consts.get_unchecked((s + j) * nc + c);
                        }
                    }
                    Op::Var(l) => {
                        let (k, l) = (self.k, l as usize);
                        for j in 0..len {
                            *out.add(j) = *x.get_unchecked(*self.vars.get_unchecked((s + j) * k + l) as usize);
                        }
                    }
                    Op::Add => (0..len).for_each(|j| *out.add(j) = *va.add(j) + *vb.add(j)),
                    Op::Sub => (0..len).for_each(|j| *out.add(j) = *va.add(j) - *vb.add(j)),
                    Op::Mul => (0..len).for_each(|j| *out.add(j) = *va.add(j) * *vb.add(j)),
                    Op::Div => (0..len).for_each(|j| *out.add(j) = *va.add(j) / *vb.add(j)),
                    Op::Neg => (0..len).for_each(|j| *out.add(j) = -*va.add(j)),
                    Op::PowC(c) if c == 2.0 => (0..len).for_each(|j| *out.add(j) = *va.add(j) * *va.add(j)),
                    Op::Sin => (0..len).for_each(|j| *out.add(j) = (*va.add(j)).sin()),
                    Op::Cos => (0..len).for_each(|j| *out.add(j) = (*va.add(j)).cos()),
                    Op::Exp => (0..len).for_each(|j| *out.add(j) = (*va.add(j)).exp()),
                    o if arity(o) == 1 => (0..len).for_each(|j| *out.add(j) = unary_val(o, *va.add(j))),
                    o => (0..len).for_each(|j| *out.add(j) = binary_val(o, *va.add(j), *vb.add(j))),
                }
            }
        }
    }

    /// Reverse sweep after `forward`: first-order adjoints in `ws.adj`, gradient by local
    /// variable in `ws.grad`.
    fn reverse(&self, ws: &mut Work, len: usize) {
        let n = self.ins.len();
        reset(&mut ws.adj, n * CH);
        reset(&mut ws.grad, self.k.max(1) * CH);
        let (val, adj, grad) = (ws.val.as_ptr(), ws.adj.as_mut_ptr(), ws.grad.as_mut_ptr());
        // SAFETY: as in `forward`; a != b for every binary instruction (distinct positions).
        unsafe {
            for j in 0..len {
                *adj.add((n - 1) * CH + j) = 1.0;
            }
            for p in (0..n).rev() {
                let ins = self.ins[p];
                let w = adj.add(p * CH) as *const f64;
                let (aa, ab) = (adj.add(ins.a as usize * CH), adj.add(ins.b as usize * CH));
                let (va, vb, v) = (val.add(ins.a as usize * CH), val.add(ins.b as usize * CH), val.add(p * CH));
                match ins.op {
                    Op::Const(_) => {}
                    Op::Var(l) => {
                        let g = grad.add(l as usize * CH);
                        (0..len).for_each(|j| *g.add(j) += *w.add(j));
                    }
                    Op::Add => (0..len).for_each(|j| {
                        *aa.add(j) += *w.add(j);
                        *ab.add(j) += *w.add(j);
                    }),
                    Op::Sub => (0..len).for_each(|j| {
                        *aa.add(j) += *w.add(j);
                        *ab.add(j) -= *w.add(j);
                    }),
                    Op::Mul => (0..len).for_each(|j| {
                        *aa.add(j) += *w.add(j) * *vb.add(j);
                        *ab.add(j) += *w.add(j) * *va.add(j);
                    }),
                    Op::Div => (0..len).for_each(|j| {
                        let b = *vb.add(j);
                        *aa.add(j) += *w.add(j) / b;
                        *ab.add(j) -= *w.add(j) * *v.add(j) / b;
                    }),
                    Op::Pow => (0..len).for_each(|j| {
                        let (a, b, vv) = (*va.add(j), *vb.add(j), *v.add(j));
                        *aa.add(j) += *w.add(j) * b * a.powf(b - 1.0);
                        if a > 0.0 {
                            *ab.add(j) += *w.add(j) * vv * a.ln();
                        }
                    }),
                    Op::Min | Op::Max => (0..len).for_each(|j| {
                        let (a, b) = (*va.add(j), *vb.add(j));
                        let pick_a = if ins.op == Op::Min { a <= b } else { a >= b };
                        *(if pick_a { aa } else { ab }).add(j) += *w.add(j);
                    }),
                    Op::Neg => (0..len).for_each(|j| *aa.add(j) -= *w.add(j)),
                    Op::PowC(c) if c == 2.0 => (0..len).for_each(|j| *aa.add(j) += 2.0 * *w.add(j) * *va.add(j)),
                    Op::Sin => (0..len).for_each(|j| *aa.add(j) += *w.add(j) * (*va.add(j)).cos()),
                    Op::Cos => (0..len).for_each(|j| *aa.add(j) -= *w.add(j) * (*va.add(j)).sin()),
                    Op::Exp => (0..len).for_each(|j| *aa.add(j) += *w.add(j) * *v.add(j)),
                    o => (0..len).for_each(|j| *aa.add(j) += *w.add(j) * unary_d(o, *va.add(j), *v.add(j)).0),
                }
            }
        }
    }

    /// Forward-over-reverse sweeps after `forward` and `reverse`: the local Hessian
    /// (`k x k`, entry `(a, b)` at `ws.hess[(a * k + b) * CH + j]`; rows of variables that enter
    /// only linearly are left at zero).
    fn second_order(&self, ws: &mut Work, len: usize) {
        let n = self.ins.len();
        let k = self.k;
        reset(&mut ws.hess, k * k * CH);
        if ws.tan.len() < n * CH {
            ws.tan.resize(n * CH, 0.0);
        }
        if ws.adjt.len() < n * CH {
            ws.adjt.resize(n * CH, 0.0);
        }
        let (val, adj) = (ws.val.as_ptr(), ws.adj.as_ptr());
        let (tan, adjt, hess) = (ws.tan.as_mut_ptr(), ws.adjt.as_mut_ptr(), ws.hess.as_mut_ptr());
        for d in 0..k {
            if !self.curved[d] {
                continue;
            }
            // SAFETY: as in `forward` and `reverse`.
            unsafe {
                // forward tangent along local variable d
                for (p, ins) in self.ins.iter().enumerate() {
                    let t = tan.add(p * CH);
                    let (ta, tb) = (tan.add(ins.a as usize * CH) as *const f64, tan.add(ins.b as usize * CH) as *const f64);
                    let (va, vb, v) = (val.add(ins.a as usize * CH), val.add(ins.b as usize * CH), val.add(p * CH));
                    match ins.op {
                        Op::Const(_) => (0..len).for_each(|j| *t.add(j) = 0.0),
                        Op::Var(l) => {
                            let s = if l as usize == d { 1.0 } else { 0.0 };
                            (0..len).for_each(|j| *t.add(j) = s);
                        }
                        Op::Add => (0..len).for_each(|j| *t.add(j) = *ta.add(j) + *tb.add(j)),
                        Op::Sub => (0..len).for_each(|j| *t.add(j) = *ta.add(j) - *tb.add(j)),
                        Op::Mul => (0..len).for_each(|j| *t.add(j) = *ta.add(j) * *vb.add(j) + *va.add(j) * *tb.add(j)),
                        Op::Div => (0..len).for_each(|j| *t.add(j) = (*ta.add(j) - *v.add(j) * *tb.add(j)) / *vb.add(j)),
                        Op::Pow => (0..len).for_each(|j| {
                            let (a, b, vv) = (*va.add(j), *vb.add(j), *v.add(j));
                            let mut r = b * a.powf(b - 1.0) * *ta.add(j);
                            if a > 0.0 {
                                r += vv * a.ln() * *tb.add(j);
                            }
                            *t.add(j) = r;
                        }),
                        Op::Min | Op::Max => (0..len).for_each(|j| {
                            let (a, b) = (*va.add(j), *vb.add(j));
                            let pick_a = if ins.op == Op::Min { a <= b } else { a >= b };
                            *t.add(j) = if pick_a { *ta.add(j) } else { *tb.add(j) };
                        }),
                        Op::Neg => (0..len).for_each(|j| *t.add(j) = -*ta.add(j)),
                        o => (0..len).for_each(|j| *t.add(j) = unary_d(o, *va.add(j), *v.add(j)).0 * *ta.add(j)),
                    }
                }
                // reverse sweep of the tangents of the adjoints
                for j in 0..n * CH {
                    *adjt.add(j) = 0.0;
                }
                for p in (0..n).rev() {
                    let ins = self.ins[p];
                    let wt = adjt.add(p * CH) as *const f64;
                    let w = adj.add(p * CH);
                    let (aa, ab) = (adjt.add(ins.a as usize * CH), adjt.add(ins.b as usize * CH));
                    let (va, vb, v) = (val.add(ins.a as usize * CH), val.add(ins.b as usize * CH), val.add(p * CH));
                    let (ta, tb) = (tan.add(ins.a as usize * CH) as *const f64, tan.add(ins.b as usize * CH) as *const f64);
                    match ins.op {
                        Op::Const(_) => {}
                        Op::Var(l) => {
                            let h = hess.add((d * k + l as usize) * CH);
                            (0..len).for_each(|j| *h.add(j) += *wt.add(j));
                        }
                        Op::Add => (0..len).for_each(|j| {
                            *aa.add(j) += *wt.add(j);
                            *ab.add(j) += *wt.add(j);
                        }),
                        Op::Sub => (0..len).for_each(|j| {
                            *aa.add(j) += *wt.add(j);
                            *ab.add(j) -= *wt.add(j);
                        }),
                        Op::Mul => (0..len).for_each(|j| {
                            *aa.add(j) += *wt.add(j) * *vb.add(j) + *w.add(j) * *tb.add(j);
                            *ab.add(j) += *wt.add(j) * *va.add(j) + *w.add(j) * *ta.add(j);
                        }),
                        Op::Div => (0..len).for_each(|j| {
                            let (a, b) = (*va.add(j), *vb.add(j));
                            let (tta, ttb) = (*ta.add(j), *tb.add(j));
                            let b2 = b * b;
                            let ga = 1.0 / b;
                            let gb = -a / b2;
                            let dga = -ttb / b2;
                            let dgb = -tta / b2 + 2.0 * a * ttb / (b2 * b);
                            *aa.add(j) += *wt.add(j) * ga + *w.add(j) * dga;
                            *ab.add(j) += *wt.add(j) * gb + *w.add(j) * dgb;
                        }),
                        Op::Pow => (0..len).for_each(|j| {
                            let (a, b, vv) = (*va.add(j), *vb.add(j), *v.add(j));
                            let (tta, ttb) = (*ta.add(j), *tb.add(j));
                            let ga = b * a.powf(b - 1.0);
                            let la = if a > 0.0 { a.ln() } else { 0.0 };
                            let gb = vv * la;
                            let dga = b * (b - 1.0) * a.powf(b - 2.0) * tta + (a.powf(b - 1.0) + ga * la) * ttb;
                            let dgb = (ga * la + a.powf(b - 1.0)) * tta + vv * la * la * ttb;
                            *aa.add(j) += *wt.add(j) * ga + *w.add(j) * dga;
                            *ab.add(j) += *wt.add(j) * gb + *w.add(j) * dgb;
                        }),
                        Op::Min | Op::Max => (0..len).for_each(|j| {
                            let (a, b) = (*va.add(j), *vb.add(j));
                            let pick_a = if ins.op == Op::Min { a <= b } else { a >= b };
                            *(if pick_a { aa } else { ab }).add(j) += *wt.add(j);
                        }),
                        Op::Neg => (0..len).for_each(|j| *aa.add(j) -= *wt.add(j)),
                        o => (0..len).for_each(|j| {
                            let (d1, d2) = unary_d(o, *va.add(j), *v.add(j));
                            *aa.add(j) += *wt.add(j) * d1 + *w.add(j) * d2 * *ta.add(j);
                        }),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::nl::Workspace;

    /// Tapes of several shapes, each over a few of 400 variables, with per-term constants.
    fn tapes() -> Vec<Tape> {
        let mut v = Vec::new();
        for i in 0..300usize {
            let (a, b, c) = (i % 400, (i * 7 + 3) % 400, (i * 13 + 5) % 400);
            let ci = 0.5 + (i as f64) * 0.01;
            // a*b*cos(theta_a - theta_b) with a per-term coefficient (AC power flow shape)
            let t = Tape::var(a)
                .binary(Op::Mul, Tape::var(b))
                .binary(Op::Mul, Tape::from_poly(0.0, &[(a, 1.0), (c, -1.0)], &[]).unary(Op::Cos))
                .binary(Op::Mul, Tape::constant(ci));
            v.push(t);
            // x^2 - 10 cos(2 pi x)  (Rastrigin shape)
            v.push(Tape::var(c).unary(Op::PowC(2.0)).binary(
                Op::Sub,
                Tape::constant(10.0).binary(Op::Mul, Tape::from_poly(0.0, &[(c, 6.283)], &[]).unary(Op::Cos)),
            ));
            // exp(a - b) / (1 + b^2) + sqrt(1 + a^2) * sin(a) + a^1.5 (division, sqrt, PowC)
            v.push(
                Tape::from_poly(0.0, &[(a, 1.0), (b, -1.0)], &[])
                    .unary(Op::Exp)
                    .binary(Op::Div, Tape::from_poly(1.0, &[], &[(b, b, 1.0)]))
                    .binary(Op::Add, Tape::from_poly(1.0, &[], &[(a, a, ci)]).unary(Op::Sqrt).binary(Op::Mul, Tape::var(a).unary(Op::Sin)))
                    .binary(Op::Add, Tape::from_poly(2.0, &[(a, 0.1)], &[]).unary(Op::PowC(1.5))),
            );
        }
        v
    }

    #[test]
    fn batched_derivatives_match_per_term_reverse_mode() {
        let n = 400;
        let x: Vec<f64> = (0..n).map(|i| 0.3 + 0.5 * ((i as f64) * 0.37).sin()).collect();
        let ts = tapes();
        // reference: per-term workspace (finite-difference tested in nl.rs)
        let mut ws = Workspace::default();
        let mut slot_of: HashMap<(usize, usize), u32> = HashMap::default();
        let mut hrow = Vec::new();
        let mut groups = Groups::default();
        let mut hslot = |i: usize, j: usize| -> u32 {
            let key = if i >= j { (i, j) } else { (j, i) };
            *slot_of.entry(key).or_insert_with(|| {
                hrow.push(key);
                (hrow.len() - 1) as u32
            })
        };
        for (q, t) in ts.iter().enumerate() {
            groups.add(t, 1.0 + q as f64 * 0.001, OBJ, &[], &mut hslot);
        }
        assert!((3..=8).contains(&groups.groups.len()), "a few templates, got {}", groups.groups.len());
        let nh = slot_of.len();

        let mut f_ref = 0.0;
        let mut g_ref = vec![0.0; n];
        let mut h_ref = vec![0.0; nh];
        for (q, t) in ts.iter().enumerate() {
            let c = 1.0 + q as f64 * 0.001;
            f_ref += c * ws.hessian(t, &x);
            let k = t.vars.len();
            for a in 0..k {
                g_ref[t.vars[a]] += c * ws.grad[a];
                for b in 0..=a {
                    let (i, j) = (t.vars[a], t.vars[b]);
                    let key = if i >= j { (i, j) } else { (j, i) };
                    if let Some(&s) = slot_of.get(&key) {
                        let _ = s;
                    }
                    let s = slot_of[&key] as usize;
                    // an off-diagonal pair of distinct model variables appears once per term
                    h_ref[s] += c * ws.hess[a * k + b];
                }
            }
        }
        let mut acc = Neumaier::new(0.0);
        groups.values(&x, &mut acc, &mut []);
        assert!((acc.sum() - f_ref).abs() <= 1e-9 * f_ref.abs().max(1.0), "{} vs {f_ref}", acc.sum());
        let mut g = vec![0.0; n];
        groups.gradients(&x, &mut g, &mut []);
        for i in 0..n {
            assert!((g[i] - g_ref[i]).abs() <= 1e-9 * g_ref[i].abs().max(1.0), "grad {i}: {} vs {}", g[i], g_ref[i]);
        }
        let mut h = vec![0.0; nh];
        groups.hessians(&x, 1.0, &[], &mut h);
        for s in 0..nh {
            assert!((h[s] - h_ref[s]).abs() <= 1e-8 * h_ref[s].abs().max(1.0), "hess {s} {:?}: {} vs {}", hrow[s], h[s], h_ref[s]);
        }
    }
}
