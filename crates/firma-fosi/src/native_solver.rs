use std::time::Instant;

use firma_ir::{CompiledModel, ConstraintOp, VarType};
use firma_syntax::ObjSense;

use crate::traits::{SolveResponse, SolveStatus, TelemetryPoint};

const EPS: f64 = 1e-8;
const MAX_SIMPLEX_ITERS: usize = 20_000;
const MAX_BB_NODES: usize = 5_000;

#[derive(Debug, Clone)]
struct LpSubproblem {
    n_vars: usize,
    c: Vec<f64>,
    lb: Vec<f64>,
    ub: Vec<f64>,
    rows: Vec<(Vec<(usize, f64)>, ConstraintOp, f64)>,
}

enum LpResult {
    Optimal { obj: f64, x: Vec<f64>, iters: usize },
    Infeasible,
    Unbounded,
}

/// Solves a bounded LP: min c^T x s.t. A x {<=, >=, =} b, lb <= x <= ub
/// via shifted nonnegative variables + Two-Phase Simplex.
fn solve_lp_two_phase(lp: &LpSubproblem) -> LpResult {
    let n = lp.n_vars;
    // Handle shifted variables:
    // If lb[j] finite: x_j = lb_j + y_j, y_j >= 0 (and if ub_j finite, y_j <= ub_j - lb_j)
    // If lb[j] infinite (-inf): split x_j = x_j^+ - x_j^-
    let mut shifts = vec![0.0; n];
    let mut is_free = vec![false; n];
    let mut col_map: Vec<(usize, Option<usize>)> = Vec::with_capacity(n);
    let mut cur_col = 0usize;
    let mut obj_shift = 0.0;

    for j in 0..n {
        if lp.lb[j] > lp.ub[j] + EPS {
            return LpResult::Infeasible;
        }
        if lp.lb[j] > -1e12 {
            shifts[j] = lp.lb[j];
            obj_shift += lp.c[j] * lp.lb[j];
            col_map.push((cur_col, None));
            cur_col += 1;
        } else if lp.ub[j] < 1e12 {
            // x_j = ub_j - y_j, y_j >= 0 -> treat as free with upper bound
            is_free[j] = true;
            col_map.push((cur_col, Some(cur_col + 1)));
            cur_col += 2;
        } else {
            is_free[j] = true;
            col_map.push((cur_col, Some(cur_col + 1)));
            cur_col += 2;
        }
    }
    let n_orig_cols = cur_col;

    // Collect all constraints (including finite upper bounds)
    let mut all_rows: Vec<(Vec<(usize, f64)>, ConstraintOp, f64)> = Vec::new();
    for (coeffs, op, rhs) in &lp.rows {
        let mut adj_rhs = *rhs;
        let mut new_coeffs: Vec<(usize, f64)> = Vec::new();
        for &(j, a) in coeffs {
            if a.abs() <= 1e-15 {
                continue;
            }
            if !is_free[j] {
                adj_rhs -= a * shifts[j];
                new_coeffs.push((col_map[j].0, a));
            } else {
                new_coeffs.push((col_map[j].0, a));
                if let Some(neg_c) = col_map[j].1 {
                    new_coeffs.push((neg_c, -a));
                }
            }
        }
        all_rows.push((new_coeffs, *op, adj_rhs));
    }

    for j in 0..n {
        if !is_free[j] && lp.ub[j] < 1e12 {
            let cap = lp.ub[j] - shifts[j];
            all_rows.push((vec![(col_map[j].0, 1.0)], ConstraintOp::Le, cap));
        } else if is_free[j] && lp.ub[j] < 1e12 {
            let mut row = vec![(col_map[j].0, 1.0)];
            if let Some(neg_c) = col_map[j].1 {
                row.push((neg_c, -1.0));
            }
            all_rows.push((row, ConstraintOp::Le, lp.ub[j]));
        }
    }

    let m = all_rows.len();
    // Normalize every row to have rhs >= 0
    let mut norm_rows: Vec<(Vec<(usize, f64)>, ConstraintOp, f64)> = Vec::with_capacity(m);
    for (mut coeffs, mut op, mut rhs) in all_rows {
        if rhs < -1e-12 {
            rhs = -rhs;
            for (_, v) in &mut coeffs {
                *v = -*v;
            }
            op = match op {
                ConstraintOp::Le => ConstraintOp::Ge,
                ConstraintOp::Ge => ConstraintOp::Le,
                ConstraintOp::Eq => ConstraintOp::Eq,
            };
        } else if rhs < 0.0 {
            rhs = 0.0;
        }
        norm_rows.push((coeffs, op, rhs));
    }

    // Count slack/surplus/artificial columns
    let mut n_slack = 0usize;
    let mut n_art = 0usize;
    for (_, op, _) in &norm_rows {
        match op {
            ConstraintOp::Le => n_slack += 1,
            ConstraintOp::Ge => {
                n_slack += 1;
                n_art += 1;
            }
            ConstraintOp::Eq => n_art += 1,
        }
    }

    let total_cols = n_orig_cols + n_slack + n_art;
    let art_start = n_orig_cols + n_slack;

    // Dense tableau: (m + 1) rows x (total_cols + 1) cols; last row is objective, last col is RHS
    let width = total_cols + 1;
    let mut tab = vec![0.0_f64; (m + 1) * width];
    let mut basis = vec![0usize; m];

    let mut cur_slack = n_orig_cols;
    let mut cur_art = art_start;

    for (r, (coeffs, op, rhs)) in norm_rows.iter().enumerate() {
        let row_off = r * width;
        for &(col, val) in coeffs {
            tab[row_off + col] += val;
        }
        tab[row_off + total_cols] = *rhs;
        match op {
            ConstraintOp::Le => {
                tab[row_off + cur_slack] = 1.0;
                basis[r] = cur_slack;
                cur_slack += 1;
            }
            ConstraintOp::Ge => {
                tab[row_off + cur_slack] = -1.0;
                cur_slack += 1;
                tab[row_off + cur_art] = 1.0;
                basis[r] = cur_art;
                cur_art += 1;
            }
            ConstraintOp::Eq => {
                tab[row_off + cur_art] = 1.0;
                basis[r] = cur_art;
                cur_art += 1;
            }
        }
    }

    let mut total_iters = 0usize;

    // Phase 1: minimize sum of artificial variables
    if n_art > 0 {
        let obj_off = m * width;
        for col in art_start..total_cols {
            tab[obj_off + col] = 1.0;
        }
        // Eliminate basic artificial variables from Phase 1 objective row
        for r in 0..m {
            if basis[r] >= art_start {
                let r_off = r * width;
                for c in 0..width {
                    tab[obj_off + c] -= tab[r_off + c];
                }
            }
        }
        match run_simplex_loop(&mut tab, &mut basis, m, total_cols, &mut total_iters) {
            SimplexLoopStatus::Optimal => {}
            SimplexLoopStatus::Unbounded => return LpResult::Infeasible,
        }
        let phase1_val = -tab[m * width + total_cols];
        if phase1_val > 1e-5 {
            return LpResult::Infeasible;
        }
        // Pivot out any remaining artificial variables in basis at 0 level
        for r in 0..m {
            if basis[r] >= art_start {
                let r_off = r * width;
                if let Some(enter) = (0..art_start).find(|&c| tab[r_off + c].abs() > 1e-9) {
                    pivot(&mut tab, &mut basis, m, total_cols, r, enter);
                }
            }
        }
    }

    // Phase 2: install original objective (minimize c^T x -> reduced costs in row m)
    let obj_off = m * width;
    for c in 0..width {
        tab[obj_off + c] = 0.0;
    }
    let mut c_ext = vec![0.0; total_cols];
    for j in 0..n {
        c_ext[col_map[j].0] = lp.c[j];
        if let Some(neg_c) = col_map[j].1 {
            c_ext[neg_c] = -lp.c[j];
        }
    }
    for c in 0..art_start {
        tab[obj_off + c] = c_ext[c];
    }
    // Zero out basic variables in objective row
    for r in 0..m {
        let bv = basis[r];
        let coeff = tab[obj_off + bv];
        if coeff.abs() > 1e-15 {
            let r_off = r * width;
            for c in 0..width {
                tab[obj_off + c] -= coeff * tab[r_off + c];
            }
        }
    }

    // Run Phase 2 ignoring artificial columns (only enter columns < art_start)
    match run_simplex_loop(&mut tab, &mut basis, m, art_start, &mut total_iters) {
        SimplexLoopStatus::Optimal => {
            let mut y = vec![0.0; total_cols];
            for r in 0..m {
                y[basis[r]] = tab[r * width + total_cols].max(0.0);
            }
            let mut x = vec![0.0; n];
            for j in 0..n {
                if !is_free[j] {
                    x[j] = shifts[j] + y[col_map[j].0];
                } else {
                    let pos = y[col_map[j].0];
                    let neg = col_map[j].1.map(|c| y[c]).unwrap_or(0.0);
                    x[j] = pos - neg;
                }
            }
            let obj = -tab[m * width + total_cols] + obj_shift;
            LpResult::Optimal {
                obj,
                x,
                iters: total_iters,
            }
        }
        SimplexLoopStatus::Unbounded => LpResult::Unbounded,
    }
}

enum SimplexLoopStatus {
    Optimal,
    Unbounded,
}

fn run_simplex_loop(
    tab: &mut [f64],
    basis: &mut [usize],
    m: usize,
    active_cols: usize,
    iters: &mut usize,
) -> SimplexLoopStatus {
    let total_cols = tab.len() / (m + 1) - 1;
    let width = total_cols + 1;
    let obj_off = m * width;

    while *iters < MAX_SIMPLEX_ITERS {
        // Choose most negative reduced cost (Dantzig's rule with Bland fallback on tie)
        let mut enter = None;
        let mut best_rc = -1e-9;
        for c in 0..active_cols {
            let rc = tab[obj_off + c];
            if rc < best_rc {
                best_rc = rc;
                enter = Some(c);
            }
        }
        let Some(enter_col) = enter else {
            return SimplexLoopStatus::Optimal;
        };

        // Ratio test
        let mut leave = None;
        let mut best_ratio = f64::INFINITY;
        for r in 0..m {
            let a = tab[r * width + enter_col];
            if a > 1e-10 {
                let rhs = tab[r * width + total_cols];
                let ratio = rhs / a;
                if ratio < best_ratio - 1e-12
                    || ((ratio - best_ratio).abs() <= 1e-12 && leave.map(|l| basis[r] < basis[l]).unwrap_or(true))
                {
                    best_ratio = ratio;
                    leave = Some(r);
                }
            }
        }
        let Some(leave_row) = leave else {
            return SimplexLoopStatus::Unbounded;
        };

        pivot(tab, basis, m, total_cols, leave_row, enter_col);
        *iters += 1;
    }
    SimplexLoopStatus::Optimal
}

fn pivot(tab: &mut [f64], basis: &mut [usize], m: usize, total_cols: usize, pr: usize, pc: usize) {
    let width = total_cols + 1;
    let p_off = pr * width;
    let piv = tab[p_off + pc];
    for c in 0..width {
        tab[p_off + c] /= piv;
    }
    tab[p_off + pc] = 1.0;

    for r in 0..=m {
        if r == pr {
            continue;
        }
        let r_off = r * width;
        let factor = tab[r_off + pc];
        if factor.abs() > 1e-15 {
            for c in 0..width {
                tab[r_off + c] -= factor * tab[p_off + c];
            }
            tab[r_off + pc] = 0.0;
        }
    }
    basis[pr] = pc;
}

/// Pure-Rust FIRMA-Native LP/MILP Solver (Two-Phase Simplex + Best-First Branch-and-Bound)
pub fn solve_with_firma_native(model: &CompiledModel) -> SolveResponse {
    let t0 = Instant::now();
    let n = model.n_vars();
    if n == 0 {
        return SolveResponse::error("FIRMA_Native", model.problem_class, "Model has 0 variables");
    }

    let sense_sign = match model.sense {
        ObjSense::Minimize => 1.0,
        ObjSense::Maximize => -1.0,
    };
    let c: Vec<f64> = model.obj_linear.iter().map(|&v| sense_sign * v).collect();
    let lb: Vec<f64> = model.vars.iter().map(|v| v.lower).collect();
    let ub: Vec<f64> = model.vars.iter().map(|v| v.upper).collect();
    let rows: Vec<(Vec<(usize, f64)>, ConstraintOp, f64)> = model
        .constraints
        .iter()
        .map(|cn| (cn.coeffs.clone(), cn.op, cn.rhs))
        .collect();

    let int_vars: Vec<usize> = model
        .vars
        .iter()
        .enumerate()
        .filter(|(_, v)| matches!(v.var_type, VarType::Binary | VarType::Integer))
        .map(|(i, _)| i)
        .collect();

    let base_lp = LpSubproblem {
        n_vars: n,
        c,
        lb,
        ub,
        rows,
    };

    let mut logs = vec![
        "[FIRMA_Native Pure-Rust] Two-Phase Simplex + Branch-and-Bound Engine".to_string(),
        format!(
            "  Variables: {} ({} integer/binary) | Linear Constraints: {}",
            n,
            int_vars.len(),
            model.constraints.len()
        ),
    ];

    if int_vars.is_empty() {
        return match solve_lp_two_phase(&base_lp) {
            LpResult::Optimal { obj, x, iters } => {
                let real_obj = sense_sign * obj + model.obj_const;
                let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
                logs.push(format!(
                    "  LP Optimal: obj = {real_obj:.6} in {iters} simplex pivots ({elapsed:.3} ms)"
                ));
                let var_solutions = SolveResponse::build_var_solutions(model, &x);
                SolveResponse {
                    status: SolveStatus::Optimal,
                    solver_used: "FIRMA_Native (Pure Rust)".to_string(),
                    model_class: model.problem_class,
                    objective: Some(real_obj),
                    primal_values: x,
                    var_solutions,
                    solve_time_ms: elapsed,
                    iterations: iters,
                    mip_gap: Some(0.0),
                    bridge_used: None,
                    bridge_warning: None,
                    telemetry: vec![TelemetryPoint {
                        iteration: iters,
                        primal_bound: real_obj,
                        dual_bound: real_obj,
                        gap: 0.0,
                        cone_violation: 0.0,
                        time_ms: elapsed,
                    }],
                    logs,
                    infeasible_constraints: vec![],
                }
            }
            LpResult::Infeasible => SolveResponse {
                status: SolveStatus::Infeasible,
                solver_used: "FIRMA_Native (Pure Rust)".to_string(),
                model_class: model.problem_class,
                objective: None,
                primal_values: vec![],
                var_solutions: vec![],
                solve_time_ms: t0.elapsed().as_secs_f64() * 1000.0,
                iterations: 0,
                mip_gap: None,
                bridge_used: None,
                bridge_warning: None,
                telemetry: vec![],
                logs: vec!["[FIRMA_Native] LP is Primal Infeasible (Phase 1 > 0)".to_string()],
                infeasible_constraints: model.constraints.iter().take(5).map(|c| c.name.clone()).collect(),
            },
            LpResult::Unbounded => SolveResponse {
                status: SolveStatus::Unbounded,
                solver_used: "FIRMA_Native (Pure Rust)".to_string(),
                model_class: model.problem_class,
                objective: None,
                primal_values: vec![],
                var_solutions: vec![],
                solve_time_ms: t0.elapsed().as_secs_f64() * 1000.0,
                iterations: 0,
                mip_gap: None,
                bridge_used: None,
                bridge_warning: None,
                telemetry: vec![],
                logs: vec!["[FIRMA_Native] LP is Unbounded".to_string()],
                infeasible_constraints: vec![],
            },
        };
    }

    // MILP Branch-and-Bound (Best-Bound First)
    let mut best_obj = f64::INFINITY;
    let mut best_x: Option<Vec<f64>> = None;
    let mut nodes_explored = 0usize;
    let mut telemetry = Vec::new();

    // Stack of (lb, ub, parent_bound)
    let mut open_nodes: Vec<(Vec<f64>, Vec<f64>, f64)> =
        vec![(base_lp.lb.clone(), base_lp.ub.clone(), f64::NEG_INFINITY)];

    while !open_nodes.is_empty() && nodes_explored < MAX_BB_NODES {
        // Pick node with best (smallest) lower bound
        let best_idx = open_nodes
            .iter()
            .enumerate()
            .min_by(|a, b| a.1 .2.partial_cmp(&b.1 .2).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
            .unwrap();
        let (cur_lb, cur_ub, parent_bound) = open_nodes.swap_remove(best_idx);
        if parent_bound >= best_obj - 1e-6 {
            continue;
        }

        let sub = LpSubproblem {
            n_vars: base_lp.n_vars,
            c: base_lp.c.clone(),
            lb: cur_lb.clone(),
            ub: cur_ub.clone(),
            rows: base_lp.rows.clone(),
        };
        nodes_explored += 1;

        match solve_lp_two_phase(&sub) {
            LpResult::Infeasible | LpResult::Unbounded => continue,
            LpResult::Optimal { obj, x, .. } => {
                if obj >= best_obj - 1e-6 {
                    continue;
                }
                // Find most fractional integer variable
                let mut branch_var = None;
                let mut best_frac = 0.0_f64;
                for &idx in &int_vars {
                    let frac = (x[idx] - x[idx].round()).abs();
                    if frac > 1e-5 && frac > best_frac {
                        best_frac = frac;
                        branch_var = Some(idx);
                    }
                }
                if let Some(bv) = branch_var {
                    let v = x[bv];
                    let fl = v.floor();
                    let cl = v.ceil();

                    // Left child: x[bv] <= floor(v)
                    if fl >= cur_lb[bv] - EPS {
                        let mut l_ub = cur_ub.clone();
                        l_ub[bv] = l_ub[bv].min(fl);
                        open_nodes.push((cur_lb.clone(), l_ub, obj));
                    }
                    // Right child: x[bv] >= ceil(v)
                    if cl <= cur_ub[bv] + EPS {
                        let mut r_lb = cur_lb.clone();
                        r_lb[bv] = r_lb[bv].max(cl);
                        open_nodes.push((r_lb, cur_ub.clone(), obj));
                    }

                    if nodes_explored == 1 || nodes_explored % 10 == 0 {
                        let global_dual = open_nodes
                            .iter()
                            .map(|n| n.2)
                            .fold(obj, f64::min);
                        let p_real = if best_obj.is_finite() {
                            sense_sign * best_obj + model.obj_const
                        } else {
                            sense_sign * obj + model.obj_const
                        };
                        let d_real = sense_sign * global_dual + model.obj_const;
                        let gap = if best_obj.is_finite() && best_obj.abs() > 1e-9 {
                            ((best_obj - global_dual).abs() / best_obj.abs()).min(1.0)
                        } else {
                            1.0
                        };
                        telemetry.push(TelemetryPoint {
                            iteration: nodes_explored,
                            primal_bound: p_real,
                            dual_bound: d_real,
                            gap,
                            cone_violation: 0.0,
                            time_ms: t0.elapsed().as_secs_f64() * 1000.0,
                        });
                    }
                } else {
                    // Integer-feasible incumbent!
                    best_obj = obj;
                    best_x = Some(x);
                    let real_obj = sense_sign * best_obj + model.obj_const;
                    let global_dual = open_nodes
                        .iter()
                        .map(|n| n.2)
                        .fold(best_obj, f64::min);
                    let gap = if best_obj.abs() > 1e-9 {
                        ((best_obj - global_dual).abs() / best_obj.abs()).max(0.0)
                    } else {
                        0.0
                    };
                    telemetry.push(TelemetryPoint {
                        iteration: nodes_explored,
                        primal_bound: real_obj,
                        dual_bound: sense_sign * global_dual + model.obj_const,
                        gap,
                        cone_violation: 0.0,
                        time_ms: t0.elapsed().as_secs_f64() * 1000.0,
                    });
                }
            }
        }
    }

    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
    if let Some(mut x) = best_x {
        for &idx in &int_vars {
            x[idx] = x[idx].round();
        }
        let real_obj = sense_sign * best_obj + model.obj_const;
        let status = if open_nodes.is_empty() {
            SolveStatus::Optimal
        } else {
            SolveStatus::Suboptimal
        };
        let gap = if open_nodes.is_empty() {
            0.0
        } else {
            let dual = open_nodes.iter().map(|n| n.2).fold(best_obj, f64::min);
            if best_obj.abs() > 1e-9 {
                (best_obj - dual).abs() / best_obj.abs()
            } else {
                0.0
            }
        };
        logs.push(format!(
            "  MILP {:?}: obj = {real_obj:.6} | B&B Nodes: {nodes_explored} | Gap: {:.4}% | Time: {elapsed:.3} ms",
            status,
            gap * 100.0
        ));
        let var_solutions = SolveResponse::build_var_solutions(model, &x);
        SolveResponse {
            status,
            solver_used: "FIRMA_Native (Pure Rust)".to_string(),
            model_class: model.problem_class,
            objective: Some(real_obj),
            primal_values: x,
            var_solutions,
            solve_time_ms: elapsed,
            iterations: nodes_explored,
            mip_gap: Some(gap),
            bridge_used: None,
            bridge_warning: None,
            telemetry,
            logs,
            infeasible_constraints: vec![],
        }
    } else {
        SolveResponse {
            status: SolveStatus::Infeasible,
            solver_used: "FIRMA_Native (Pure Rust)".to_string(),
            model_class: model.problem_class,
            objective: None,
            primal_values: vec![],
            var_solutions: vec![],
            solve_time_ms: elapsed,
            iterations: nodes_explored,
            mip_gap: None,
            bridge_used: None,
            bridge_warning: None,
            telemetry,
            logs: vec![format!(
                "[FIRMA_Native] MILP Infeasible after exploring {nodes_explored} B&B nodes"
            )],
            infeasible_constraints: model.constraints.iter().take(5).map(|c| c.name.clone()).collect(),
        }
    }
}
