//! Decomposition of a model into independent blocks.
//!
//! Two variables are linked when they appear together in a constraint, in a quadratic objective
//! term or in one nonlinear objective term. The connected components of this graph are
//! independent subproblems: the Jacobian and the Hessian of the Lagrangian are block diagonal,
//! so the KKT conditions of the whole model are the KKT conditions of the components taken
//! together, and each component can be solved on its own, in its own (smaller) dimension.
//! Components are grouped into blocks of similar size; a block is a model of its own with its
//! variables renumbered from 0. `assemble` maps the block solutions back to the original
//! variable order.

use firma_syntax::ObjSense;

use crate::model::{CompiledModel, LinearConstraint, NlpConstraint, SparsityStats};
use crate::nl::{NlFunc, Tape};

/// Returns `true` only when `model` is provably convex so that solving independent connected
/// components separately is mathematically guaranteed to yield the same optimum as solving the
/// undivided model (matching GAMS/JuMP).
///
/// Specifically, returns `true` only when:
/// - there are no nonlinear constraints, SOC cones, or PSD cones;
/// - the objective has no general nonlinear expression tapes (`obj_nl.terms` is empty); and
/// - any quadratic objective terms are purely diagonal with the right sign for the optimization
///   sense (`q >= 0` for `Minimize`, `q <= 0` for `Maximize`).
///
/// Any general nonlinear or potentially nonconvex model returns `false`, because block
/// decomposition gives each block its own interior-point barrier parameter and line search,
/// which can converge to a different local minimum than the undivided problem.
pub fn is_provably_convex(model: &CompiledModel) -> bool {
    if !model.nlp_constraints.is_empty() || !model.soc_cones.is_empty() || !model.psd_cones.is_empty() {
        return false;
    }
    if let Some(f) = &model.obj_nl {
        if !f.terms.is_empty() {
            return false;
        }
    }
    let sign = match model.sense {
        ObjSense::Minimize => 1.0,
        ObjSense::Maximize => -1.0,
    };
    let mut diag = crate::fxhash::HashMap::default();
    let mut check_quad = |quad: &[(usize, usize, f64)]| -> bool {
        for &(i, j, c) in quad {
            if c == 0.0 {
                continue;
            }
            if i != j {
                return false;
            }
            *diag.entry(i).or_insert(0.0) += c;
        }
        true
    };
    if !check_quad(&model.obj_quad) {
        return false;
    }
    if let Some(f) = &model.obj_nl {
        if !check_quad(&f.quad) {
            return false;
        }
    }
    diag.values().all(|&q| sign * q >= -1e-15)
}

/// One block of a decomposed model.
pub struct Block {
    /// The block as a model of its own (variables renumbered from 0).
    pub model: CompiledModel,
    /// Original index of each block variable.
    pub vars: Vec<usize>,
}

struct Dsu {
    parent: Vec<u32>,
}

impl Dsu {
    fn new(n: usize) -> Dsu {
        Dsu { parent: (0..n as u32).collect() }
    }

    fn find(&mut self, mut a: u32) -> u32 {
        while self.parent[a as usize] != a {
            let p = self.parent[a as usize];
            self.parent[a as usize] = self.parent[p as usize]; // path halving
            a = p;
        }
        a
    }

    fn union(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a as u32), self.find(b as u32));
        if ra != rb {
            let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
            self.parent[hi as usize] = lo;
        }
    }

    fn union_all(&mut self, vars: impl Iterator<Item = usize>) {
        let mut first = None;
        for v in vars {
            match first {
                None => first = Some(v),
                Some(f) => self.union(f, v),
            }
        }
    }
}

fn func_vars(f: &NlFunc) -> impl Iterator<Item = usize> + '_ {
    f.lin
        .iter()
        .map(|t| t.0)
        .chain(f.quad.iter().flat_map(|t| [t.0, t.1]))
        .chain(f.terms.iter().flat_map(|(_, t)| t.vars.iter().copied()))
}

/// Splits `model` into independent blocks of about `target` variables each. Returns `None` when
/// the model is connected (one component) or has constraints this module does not handle.
pub fn decompose(model: &CompiledModel, target: usize) -> Option<Vec<Block>> {
    let n = model.vars.len();
    if n < 2 || !model.soc_cones.is_empty() || !model.psd_cones.is_empty() {
        return None;
    }
    let mut dsu = Dsu::new(n);
    for c in &model.constraints {
        dsu.union_all(c.coeffs.iter().map(|t| t.0));
    }
    for c in &model.nlp_constraints {
        dsu.union_all(func_vars(&c.func));
    }
    for &(i, j, _) in &model.obj_quad {
        dsu.union(i, j);
    }
    if let Some(f) = &model.obj_nl {
        for &(i, j, _) in &f.quad {
            dsu.union(i, j);
        }
        for (_, t) in &f.terms {
            dsu.union_all(t.vars.iter().copied());
        }
    }

    // component of each variable, numbered in order of first appearance
    let mut comp_of_root = vec![u32::MAX; n];
    let mut comp = vec![0u32; n];
    let mut comp_size: Vec<usize> = Vec::new();
    for v in 0..n {
        let r = dsu.find(v as u32) as usize;
        if comp_of_root[r] == u32::MAX {
            comp_of_root[r] = comp_size.len() as u32;
            comp_size.push(0);
        }
        comp[v] = comp_of_root[r];
        comp_size[comp[v] as usize] += 1;
    }
    if comp_size.len() < 2 {
        return None;
    }

    // group consecutive components into blocks of about `target` variables
    let target = target.max(1);
    let mut block_of_comp = vec![0u32; comp_size.len()];
    let (mut nb, mut fill) = (0u32, 0usize);
    for (c, &s) in comp_size.iter().enumerate() {
        if fill > 0 && fill + s > target {
            nb += 1;
            fill = 0;
        }
        block_of_comp[c] = nb;
        fill += s;
    }
    let nblocks = nb as usize + 1;
    if nblocks < 2 {
        return None;
    }

    // block and local index of every variable
    let mut block_of = vec![0u32; n];
    let mut local = vec![0u32; n];
    let mut vars: Vec<Vec<usize>> = vec![Vec::new(); nblocks];
    for v in 0..n {
        let b = block_of_comp[comp[v] as usize];
        block_of[v] = b;
        local[v] = vars[b as usize].len() as u32;
        vars[b as usize].push(v);
    }
    let loc = |v: usize| local[v] as usize;
    let remap_tape = |t: &Tape| Tape { vars: t.vars.iter().map(|&v| loc(v)).collect(), ops: t.ops.clone() };
    let remap_func = |f: &NlFunc| NlFunc {
        constant: f.constant,
        lin: f.lin.iter().map(|&(i, c)| (loc(i), c)).collect(),
        quad: f.quad.iter().map(|&(i, j, c)| (loc(i), loc(j), c)).collect(),
        terms: f.terms.iter().map(|(c, t)| (*c, remap_tape(t))).collect(),
    };

    let mut blocks: Vec<CompiledModel> = (0..nblocks)
        .map(|b| CompiledModel {
            name: format!("{}#{}", model.name, b),
            sense: model.sense.clone(),
            problem_class: model.problem_class,
            model_tags: Vec::new(),
            reformulation_notes: Vec::new(),
            vars: vars[b].iter().map(|&v| model.vars[v].clone()).collect(),
            obj_linear: vars[b].iter().map(|&v| model.obj_linear.get(v).copied().unwrap_or(0.0)).collect(),
            obj_const: if b == 0 { model.obj_const } else { 0.0 },
            obj_quad: Vec::new(),
            obj_nl: None,
            constraints: Vec::new(),
            soc_cones: Vec::new(),
            psd_cones: Vec::new(),
            nlp_constraints: Vec::new(),
            sparsity: SparsityStats::default(),
            compile_time_ms: 0.0,
            requested_solver: model.requested_solver.clone(),
            solver_options: model.solver_options.clone(),
            plots: Vec::new(),
        })
        .collect();

    // a constraint or term goes to the block of its first variable (all its variables share it)
    let block_of_vars = |mut it: Box<dyn Iterator<Item = usize> + '_>| it.next().map(|v| block_of[v] as usize).unwrap_or(0);
    for c in &model.constraints {
        let b = block_of_vars(Box::new(c.coeffs.iter().map(|t| t.0)));
        blocks[b].constraints.push(LinearConstraint {
            name: c.name.clone(),
            coeffs: c.coeffs.iter().map(|&(i, a)| (loc(i), a)).collect(),
            op: c.op,
            rhs: c.rhs,
        });
    }
    for c in &model.nlp_constraints {
        let b = block_of_vars(Box::new(func_vars(&c.func)));
        blocks[b].nlp_constraints.push(NlpConstraint { name: c.name.clone(), func: remap_func(&c.func), op: c.op, rhs: c.rhs });
    }
    for &(i, j, q) in &model.obj_quad {
        blocks[block_of[i] as usize].obj_quad.push((loc(i), loc(j), q));
    }
    if let Some(f) = &model.obj_nl {
        let mut parts: Vec<NlFunc> = vec![NlFunc::default(); nblocks];
        parts[0].constant = f.constant;
        for &(i, c) in &f.lin {
            parts[block_of[i] as usize].lin.push((loc(i), c));
        }
        for &(i, j, c) in &f.quad {
            parts[block_of[i] as usize].quad.push((loc(i), loc(j), c));
        }
        for (c, t) in &f.terms {
            let b = t.vars.first().map(|&v| block_of[v] as usize).unwrap_or(0);
            parts[b].terms.push((*c, remap_tape(t)));
        }
        for (b, p) in parts.into_iter().enumerate() {
            if p.constant != 0.0 || !p.lin.is_empty() || !p.quad.is_empty() || !p.terms.is_empty() {
                blocks[b].obj_nl = Some(p);
            }
        }
    }
    Some(blocks.into_iter().zip(vars).map(|(model, vars)| Block { model, vars }).collect())
}

/// The solution of the original model from the solutions of its blocks.
pub fn assemble(n: usize, blocks: &[Block], block_x: &[Vec<f64>]) -> Vec<f64> {
    let mut x = vec![0.0; n];
    for (b, xb) in blocks.iter().zip(block_x) {
        for (&v, &val) in b.vars.iter().zip(xb) {
            x[v] = val;
        }
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{compile_program, CompileContext};
    use firma_syntax::parse_firma;

    fn compile(src: &str) -> CompiledModel {
        let prog = parse_firma(src).expect("valid FIRMA source");
        compile_program(&prog, CompileContext::default()).expect("compiled model")
    }

    #[test]
    fn convex_linear_and_diagonal_qp_are_safe_to_decompose() {
        let lp = compile(
            r#"
model LP
sets
  I = 1..4
vars
  x[I] in [0, 10]
minimize F:
  sum[i in I] x[i]
end
"#,
        );
        assert!(is_provably_convex(&lp));

        let qp = compile(
            r#"
model ConvexQP
sets
  I = 1..4
vars
  x[I] in [-5, 5]
minimize F:
  sum[i in I] (x[i]^2 - 2 * x[i])
end
"#,
        );
        assert!(is_provably_convex(&qp));
    }

    #[test]
    fn nonconvex_qp_and_nonlinear_models_are_not_provably_convex() {
        let nonconvex_qp = compile(
            r#"
model NonconvexQP
sets
  I = 1..4
vars
  x[I] in [-5, 5]
minimize F:
  sum[i in I] (-x[i]^2)
end
"#,
        );
        assert!(!is_provably_convex(&nonconvex_qp));

        let rastrigin = compile(
            r#"
model RastriginSmall
params
  pi = 3.141592653589793
sets
  I = 1..4
vars
  x[i in I] in [-5.12, 5.12] start 1.5 + sin(i)
minimize F:
  40 + sum[i in I] (x[i]^2 - 10 * cos(2 * pi * x[i]))
end
"#,
        );
        assert!(!is_provably_convex(&rastrigin));
    }
}
