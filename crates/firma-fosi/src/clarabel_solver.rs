use std::time::Instant;

use clarabel::algebra::CscMatrix;
use clarabel::solver::{
    DefaultSettingsBuilder, DefaultSolver, IPSolver, SolverStatus, SupportedConeT,
};
use firma_ir::{CompiledModel, ConstraintOp, ProblemClass};
use firma_syntax::ObjSense;

use crate::traits::{SolveResponse, SolveStatus, TelemetryPoint};

/// Native Rust Clarabel.rs interior-point conic solver (LP, QP, SOCP, SDP) — ZERO FFI overhead!
pub fn solve_with_clarabel_native(model: &CompiledModel) -> SolveResponse {
    let t0 = Instant::now();
    let n = model.n_vars();
    if n == 0 {
        return SolveResponse::error("Clarabel (Native Rust)", model.problem_class, "Model has 0 variables");
    }
    if model.problem_class.has_integer() {
        return SolveResponse::error(
            "Clarabel (Native Rust)",
            model.problem_class,
            "Clarabel is a continuous conic solver and does not natively support integer/binary variables. Use HiGHS, SCIP, or FIRMA_Native.",
        );
    }

    let sense_sign = match model.sense {
        ObjSense::Minimize => 1.0,
        ObjSense::Maximize => -1.0,
    };

    // Build linear objective q
    let q: Vec<f64> = model.obj_linear.iter().map(|&c| sense_sign * c).collect();

    // Build symmetric upper-triangular P for 0.5 * x^T P x
    // In CompiledModel, obj_quad stores (i, j, coeff) representing coeff * x_i * x_j (i <= j).
    // In 0.5 * x^T P x: diagonal contribution is 0.5 * P_ii * x_i^2 => P_ii = 2 * coeff;
    // off-diagonal contribution is P_ij * x_i * x_j => P_ij = coeff.
    let mut p_triplets: Vec<(usize, usize, f64)> = Vec::new();
    for &(i, j, coeff) in &model.obj_quad {
        let p_val = if i == j {
            sense_sign * 2.0 * coeff
        } else {
            sense_sign * coeff
        };
        if p_val.abs() > 1e-15 {
            let (r, c) = if i <= j { (i, j) } else { (j, i) };
            p_triplets.push((r, c, p_val));
        }
    }
    let p_mat = triplets_to_csc(n, n, &p_triplets);

    // Build A * x + s = b, s in K
    let mut a_rows: Vec<Vec<(usize, f64)>> = Vec::new();
    let mut b_vec: Vec<f64> = Vec::new();
    let mut cones: Vec<SupportedConeT<f64>> = Vec::new();

    // 1. Equality constraints (ZeroConeT): a^T x = rhs  =>  a^T x + s = rhs, s = 0
    let mut n_eq = 0usize;
    for c in &model.constraints {
        if c.op == ConstraintOp::Eq {
            a_rows.push(c.coeffs.clone());
            b_vec.push(c.rhs);
            n_eq += 1;
        }
    }
    if n_eq > 0 {
        cones.push(SupportedConeT::ZeroConeT(n_eq));
    }

    // 2. Inequality constraints + Variable Bounds (NonnegativeConeT): A_in x + s = b_in, s >= 0
    let mut n_nonneg = 0usize;
    for c in &model.constraints {
        match c.op {
            ConstraintOp::Le => {
                // a^T x <= rhs  =>  a^T x + s = rhs, s >= 0
                a_rows.push(c.coeffs.clone());
                b_vec.push(c.rhs);
                n_nonneg += 1;
            }
            ConstraintOp::Ge => {
                // a^T x >= rhs  =>  -a^T x + s = -rhs, s >= 0
                let neg: Vec<(usize, f64)> = c.coeffs.iter().map(|&(j, v)| (j, -v)).collect();
                a_rows.push(neg);
                b_vec.push(-c.rhs);
                n_nonneg += 1;
            }
            ConstraintOp::Eq => {}
        }
    }
    for (j, v) in model.vars.iter().enumerate() {
        if v.lower > -1e15 {
            // x_j >= lb => -x_j + s = -lb
            a_rows.push(vec![(j, -1.0)]);
            b_vec.push(-v.lower);
            n_nonneg += 1;
        }
        if v.upper < 1e15 {
            // x_j <= ub => x_j + s = ub
            a_rows.push(vec![(j, 1.0)]);
            b_vec.push(v.upper);
            n_nonneg += 1;
        }
    }
    if n_nonneg > 0 {
        cones.push(SupportedConeT::NonnegativeConeT(n_nonneg));
    }

    // 3. Second-Order Cone constraints: ||[u_1, ..., u_k]||_2 <= t
    //    In Clarabel: (s_0, s_1, ..., s_k) in SOC <=> s_0 >= ||(s_1, ..., s_k)||_2
    //    Set s_0 = t(x) = t_const + t_lin^T x  =>  -t_lin^T x + s_0 = t_const
    //    Set s_r = u_r(x) = u_const + u_lin^T x => -u_lin^T x + s_r = u_const
    for soc in &model.soc_cones {
        let dim = 1 + soc.args.len();
        let rhs_row: Vec<(usize, f64)> = soc.rhs.terms.iter().map(|&(j, v)| (j, -v)).collect();
        a_rows.push(rhs_row);
        b_vec.push(soc.rhs.constant);
        for arg in &soc.args {
            let row: Vec<(usize, f64)> = arg.terms.iter().map(|&(j, v)| (j, -v)).collect();
            a_rows.push(row);
            b_vec.push(arg.constant);
        }
        cones.push(SupportedConeT::SecondOrderConeT(dim));
    }

    // 4. Semidefinite cones: the upper triangle of M(x) by columns, off-diagonal entries scaled
    //    by sqrt(2) (Clarabel's PSDTriangleConeT); BLAS/LAPACK come from the shipped OpenBLAS.
    let s2 = std::f64::consts::SQRT_2;
    for psd in &model.psd_cones {
        for col in 0..psd.dim {
            for r in 0..=col {
                let scale = if r == col { 1.0 } else { s2 };
                let aff = &psd.entries[r][col];
                a_rows.push(aff.terms.iter().map(|&(j, v)| (j, -scale * v)).collect());
                b_vec.push(scale * aff.constant);
            }
        }
        cones.push(SupportedConeT::PSDTriangleConeT(psd.dim));
    }

    let m = a_rows.len();
    let mut a_triplets = Vec::new();
    for (r, row) in a_rows.iter().enumerate() {
        for &(c, v) in row {
            if v.abs() > 1e-15 {
                a_triplets.push((r, c, v));
            }
        }
    }
    let a_mat = triplets_to_csc(m, n, &a_triplets);

    let settings = DefaultSettingsBuilder::default()
        .verbose(false)
        .max_iter(200)
        .tol_gap_abs(1e-8)
        .tol_gap_rel(1e-8)
        .tol_feas(1e-8)
        .build()
        .unwrap();

    let mut solver = match DefaultSolver::new(&p_mat, &q, &a_mat, &b_vec, &cones, settings) {
        Ok(s) => s,
        Err(e) => {
            return SolveResponse::error(
                "Clarabel (Native Rust)",
                model.problem_class,
                format!("Clarabel setup error: {e:?}"),
            )
        }
    };
    solver.solve();
    let sol = &solver.solution;
    let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

    let status = match sol.status {
        SolverStatus::Solved => SolveStatus::Optimal,
        SolverStatus::AlmostSolved => SolveStatus::Suboptimal,
        SolverStatus::PrimalInfeasible | SolverStatus::AlmostPrimalInfeasible => SolveStatus::Infeasible,
        SolverStatus::DualInfeasible | SolverStatus::AlmostDualInfeasible => SolveStatus::Unbounded,
        _ => SolveStatus::Error,
    };

    let obj = if matches!(status, SolveStatus::Optimal | SolveStatus::Suboptimal) {
        Some(sense_sign * sol.obj_val + model.obj_const)
    } else {
        None
    };

    let x = sol.x.clone();
    let var_solutions = SolveResponse::build_var_solutions(model, &x);

    let gap = if sol.obj_val.abs() > 1e-9 {
        ((sol.obj_val - sol.obj_val_dual).abs() / sol.obj_val.abs()).min(1.0)
    } else {
        (sol.obj_val - sol.obj_val_dual).abs()
    };

    let telemetry = vec![
        TelemetryPoint {
            iteration: 0,
            primal_bound: 0.0,
            dual_bound: 0.0,
            gap: 1.0,
            cone_violation: 0.0,
            time_ms: 0.0,
        },
        TelemetryPoint {
            iteration: sol.iterations as usize,
            primal_bound: obj.unwrap_or(0.0),
            dual_bound: sense_sign * sol.obj_val_dual + model.obj_const,
            gap,
            cone_violation: sol.r_prim.max(sol.r_dual),
            time_ms: elapsed_ms,
        },
    ];

    let logs = vec![
        format!("[Clarabel.rs Native Rust] Interior-point conic solver (Zero FFI Overhead)"),
        format!(
            "  Problem: {} ({} vars, {} linear rows, {} SOC cones, {} PSD cones)",
            model.problem_class.as_str(),
            n,
            model.constraints.len(),
            model.soc_cones.len(),
            model.psd_cones.len()
        ),
        format!(
            "  Status: {:?} | Iterations: {} | Primal Res: {:.2e} | Dual Res: {:.2e}",
            sol.status, sol.iterations, sol.r_prim, sol.r_dual
        ),
        format!(
            "  Objective: {} | Solve Time: {:.3} ms",
            obj.map(|v| format!("{v:.6}")).unwrap_or_else(|| "N/A".into()),
            elapsed_ms
        ),
    ];

    SolveResponse {
        status,
        solver_used: "Clarabel (Native Rust)".to_string(),
        model_class: model.problem_class,
        objective: obj,
        primal_values: x,
        var_solutions,
        solve_time_ms: elapsed_ms,
        iterations: sol.iterations as usize,
        mip_gap: Some(gap),
        bridge_used: None,
        bridge_warning: None,
        telemetry,
        logs,
        infeasible_constraints: if status == SolveStatus::Infeasible {
            model.constraints.iter().take(5).map(|c| c.name.clone()).collect()
        } else {
            vec![]
        },
    }
}

fn triplets_to_csc(m: usize, n: usize, triplets: &[(usize, usize, f64)]) -> CscMatrix<f64> {
    let mut cols: Vec<Vec<(usize, f64)>> = vec![Vec::new(); n];
    for &(r, c, v) in triplets {
        if r < m && c < n && v.abs() > 1e-15 {
            if let Some(existing) = cols[c].iter_mut().find(|(row, _)| *row == r) {
                existing.1 += v;
            } else {
                cols[c].push((r, v));
            }
        }
    }
    let mut colptr = Vec::with_capacity(n + 1);
    let mut rowval = Vec::new();
    let mut nzval = Vec::new();
    colptr.push(0usize);
    for mut col in cols {
        col.sort_by_key(|&(r, _)| r);
        for (r, v) in col {
            if v.abs() > 1e-15 {
                rowval.push(r);
                nzval.push(v);
            }
        }
        colptr.push(rowval.len());
    }
    CscMatrix::new(m, n, colptr, rowval, nzval)
}

#[allow(dead_code)]
pub fn clarabel_supported_classes() -> Vec<ProblemClass> {
    vec![
        ProblemClass::LP,
        ProblemClass::QP,
        ProblemClass::SOCP,
        ProblemClass::SDP,
    ]
}
