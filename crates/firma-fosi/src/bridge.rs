//! Automatic FOSI Bridge System
//! Detects problem-class vs solver capability mismatches and explicitly offers
//! Iterative Polyhedral Outer-Approximation (Cutting-Plane) Bridging (e.g., SOCP/MISOCP -> LP/MILP).
//! Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

use std::f64::consts::PI;
use std::time::Instant;

use firma_ir::{CompiledModel, ConstraintOp, LinearConstraint, ProblemClass};

use crate::clarabel_solver::solve_with_clarabel_native;
use crate::commercial_plugin::{solve_with_commercial_plugin, CommercialVendor};
use crate::external_solvers::discover_all_solvers;
use crate::mp_driver::{solve_with_external_driver, ExternalDriverKind};
use crate::native_solver::solve_with_firma_native;
use crate::traits::{BridgeConfig, BridgeWarning, SolveResponse, SolveStatus, SolverInfo, TelemetryPoint};

pub fn check_compatibility(
    model: &CompiledModel,
    solver: &SolverInfo,
    all_solvers: &[SolverInfo],
) -> Option<BridgeWarning> {
    if solver.supported_classes.contains(&model.problem_class) {
        return None;
    }

    let recommended: Vec<String> = all_solvers
        .iter()
        .filter(|s| s.available && s.supported_classes.contains(&model.problem_class))
        .map(|s| s.id.clone())
        .collect();

    let solver_supports_lp = solver.supported_classes.contains(&ProblemClass::LP);
    let solver_supports_milp = solver.supported_classes.contains(&ProblemClass::MILP);

    let can_bridge_outer_approx = match model.problem_class {
        ProblemClass::SOCP => solver_supports_lp,
        ProblemClass::MISOCP => solver_supports_milp,
        _ => false,
    };

    let caps: Vec<&str> = solver.supported_classes.iter().map(|c| c.as_str()).collect();
    let reason = format!(
        "Model '{}' is classified as {}, which is not natively supported by '{}' (supports: {}).",
        model.name,
        model.problem_class.as_str(),
        solver.name,
        caps.join(", ")
    );

    let bridge_description = if can_bridge_outer_approx {
        format!(
            "FOSI Outer-Approximation Bridge can convert all {} Second-Order Cone(s) into iterative polyhedral tangent-plane LP/MILP cuts (Cauchy-Schwarz supporting hyperplanes) and solve directly with '{}'.",
            model.soc_cones.len(),
            solver.id
        )
    } else {
        format!(
            "No automatic linear bridge is available from {} to '{}'. Switch to a recommended native solver: {}.",
            model.problem_class.as_str(),
            solver.id,
            if recommended.is_empty() {
                "Clarabel / HiGHS / Ipopt".to_string()
            } else {
                recommended.join(", ")
            }
        )
    };

    Some(BridgeWarning {
        model_class: model.problem_class,
        solver_id: solver.id.clone(),
        solver_name: solver.name.clone(),
        solver_capabilities: solver.supported_classes.clone(),
        reason,
        recommended_solvers: recommended,
        can_bridge_outer_approx,
        bridge_description,
    })
}

/// Dispatches directly to the underlying solver without bridge interception
fn dispatch_direct(solver_id: &str, model: &CompiledModel) -> SolveResponse {
    match solver_id.to_lowercase().as_str() {
        "clarabel" | "clarabel_native" => solve_with_clarabel_native(model),
        "firma_native" | "native" => solve_with_firma_native(model),
        "highs" => crate::highs_c::solve(model),
        "ipopt" => crate::ipopt_c::solve(model),
        other => {
            if let Some(vendor) = CommercialVendor::from_id(other) {
                solve_with_commercial_plugin(vendor, model)
            } else if let Some(ext) = ExternalDriverKind::from_id(other) {
                solve_with_external_driver(ext, model)
            } else {
                SolveResponse::error(solver_id, model.problem_class, format!("Unknown solver '{solver_id}'"))
            }
        }
    }
}

/// Entry point for solving ANY FIRMA model via FOSI with Automatic Bridge System!
/// Preferred solvers per problem class, best first (open-source / native first, then commercial).
fn preference(class: ProblemClass) -> &'static [&'static str] {
    match class {
        ProblemClass::LP => &["HiGHS", "Clarabel", "Gurobi", "CPLEX", "COPT", "cuOpt", "SCIP", "CBC", "GLPK", "FIRMA_Native"],
        ProblemClass::MILP => &["HiGHS", "Gurobi", "CPLEX", "COPT", "Xpress", "cuOpt", "SCIP", "CBC", "GLPK", "FIRMA_Native"],
        ProblemClass::QP => &["Clarabel", "HiGHS", "Gurobi", "COPT", "Ipopt", "SCIP"],
        ProblemClass::MIQP => &["Gurobi", "CPLEX", "COPT", "Xpress", "SCIP"],
        ProblemClass::SOCP => &["Clarabel", "MOSEK", "Gurobi", "COPT", "Ipopt"],
        ProblemClass::MISOCP => &["Gurobi", "MOSEK", "COPT", "CPLEX", "Xpress"],
        ProblemClass::SDP => &["Clarabel", "MOSEK", "COPT"],
        ProblemClass::NLP => &["Ipopt", "KNITRO", "CONOPT", "BARON"],
        ProblemClass::MINLP => &["KNITRO", "BARON", "SCIP", "SHOT", "Bonmin"],
    }
}

/// True when `solver_id` asks FIRMA to choose (`auto`, or empty).
pub fn is_auto_solver(solver_id: &str) -> bool {
    let s = solver_id.trim();
    s.is_empty() || s.eq_ignore_ascii_case("auto")
}

/// Picks the best available solver for the model's problem class.
/// Returns (solver id, needs SOCP->LP outer approximation, explanation).
pub fn auto_select_solver(model: &CompiledModel, all_solvers: &[SolverInfo]) -> (String, bool, String) {
    let class = model.problem_class;
    let ready = |id: &str| {
        all_solvers
            .iter()
            .find(|s| s.id.eq_ignore_ascii_case(id) && s.available && s.supported_classes.contains(&class))
    };
    if let Some(s) = preference(class).iter().find_map(|id| ready(id)) {
        return (s.id.clone(), false, format!("problem class {} -> {}", class.as_str(), s.name));
    }
    if let Some(s) = all_solvers.iter().find(|s| s.available && s.supported_classes.contains(&class)) {
        return (s.id.clone(), false, format!("problem class {} -> {}", class.as_str(), s.name));
    }
    // No native support: (MI)SOCP can still be solved by an (MI)LP solver via outer approximation.
    let target = if class.has_integer() { ProblemClass::MILP } else { ProblemClass::LP };
    if matches!(class, ProblemClass::SOCP | ProblemClass::MISOCP) {
        if let Some(s) = preference(target).iter().find_map(|id| {
            all_solvers.iter().find(|s| s.id.eq_ignore_ascii_case(id) && s.available && s.supported_classes.contains(&target))
        }) {
            return (
                s.id.clone(),
                true,
                format!("problem class {} has no native solver -> {} with outer approximation", class.as_str(), s.name),
            );
        }
    }
    ("HiGHS".to_string(), false, format!("no installed solver supports {}; trying HiGHS", class.as_str()))
}

pub fn solve_with_fosi(
    model: &CompiledModel,
    solver_id: &str,
    bridge_cfg: &BridgeConfig,
) -> SolveResponse {
    let all_solvers = discover_all_solvers();
    if is_auto_solver(solver_id) {
        let (chosen, outer, why) = auto_select_solver(model, &all_solvers);
        let mut cfg = bridge_cfg.clone();
        cfg.enable_outer_approximation |= outer;
        let mut resp = solve_with_fosi(model, &chosen, &cfg);
        resp.logs.insert(0, format!("[FOSI Auto Solver] {why}"));
        return resp;
    }
    let solver_info = all_solvers
        .iter()
        .find(|s| s.id.eq_ignore_ascii_case(solver_id))
        .cloned();

    let Some(info) = solver_info else {
        return SolveResponse::error(
            solver_id,
            model.problem_class,
            format!("Unknown solver '{solver_id}'. Available solvers: {:?}", all_solvers.iter().map(|s| &s.id).collect::<Vec<_>>()),
        );
    };

    if !info.available {
        return SolveResponse::error(
            &info.id,
            model.problem_class,
            format!(
                "Solver '{}' is currently unavailable ({}). Configure its DLL plugin or install its runtime.",
                info.name, info.version
            ),
        );
    }

    // Check compatibility via Automatic Bridge System
    if let Some(warning) = check_compatibility(model, &info, &all_solvers) {
        if warning.can_bridge_outer_approx && bridge_cfg.enable_outer_approximation {
            return solve_socp_via_outer_approximation(model, &info.id, bridge_cfg);
        }
        return SolveResponse {
            status: SolveStatus::BridgeRequired,
            solver_used: info.name.clone(),
            model_class: model.problem_class,
            objective: None,
            primal_values: vec![],
            var_solutions: vec![],
            solve_time_ms: 0.0,
            iterations: 0,
            mip_gap: None,
            bridge_used: None,
            logs: vec![
                format!("[FOSI Bridge System] Compatibility mismatch detected!"),
                format!("  {}", warning.reason),
                format!("  {}", warning.bridge_description),
            ],
            bridge_warning: Some(warning),
            telemetry: vec![],
            infeasible_constraints: vec![],
        };
    }

    dispatch_direct(&info.id, model)
}

/// Iterative Polyhedral Outer-Approximation Bridge: SOCP / MISOCP -> LP / MILP
/// Approximates every cone `||u(x)||_2 <= t(x)` by tangent hyperplanes `v^T u(x) <= t(x)` with `||v||_2 = 1`.
/// At each iteration, adds the exact most-violated supporting hyperplane `v* = u(x*) / ||u(x*)||_2`.
fn solve_socp_via_outer_approximation(
    model: &CompiledModel,
    target_solver_id: &str,
    cfg: &BridgeConfig,
) -> SolveResponse {
    let t0 = Instant::now();
    let mut relaxed = model.clone();
    relaxed.soc_cones.clear();
    relaxed.problem_class = if model.problem_class.has_integer() {
        ProblemClass::MILP
    } else {
        ProblemClass::LP
    };

    let mut logs = vec![
        format!(
            "[FOSI Outer-Approximation Bridge] SOCP/MISOCP -> {} via '{}'",
            relaxed.problem_class.as_str(),
            target_solver_id
        ),
        format!(
            "  Cones bridged: {} | Initial facets/cone: {} | Tolerance: {:.1e} | Max cuts: {}",
            model.soc_cones.len(),
            cfg.initial_facets,
            cfg.tolerance,
            cfg.max_iterations
        ),
    ];

    // 1. Seed initial polyhedral outer approximation hyperplanes
    let mut initial_cuts = 0usize;
    for (cone_idx, soc) in model.soc_cones.iter().enumerate() {
        let d = soc.args.len();
        if d == 0 {
            continue;
        }
        // Always include nonnegativity t(x) >= 0 and axis bounds +/- u_k(x) <= t(x)
        let mut directions: Vec<Vec<f64>> = Vec::new();
        if d == 2 {
            let k_facets = cfg.initial_facets.max(8);
            for k in 0..k_facets {
                let theta = 2.0 * PI * (k as f64) / (k_facets as f64);
                directions.push(vec![theta.cos(), theta.sin()]);
            }
        } else {
            // Axis-aligned unit normals +/- e_i
            for i in 0..d {
                let mut pos = vec![0.0; d];
                pos[i] = 1.0;
                directions.push(pos);
                let mut neg = vec![0.0; d];
                neg[i] = -1.0;
                directions.push(neg);
            }
            // Pairwise diagonal unit normals (+/- e_i +/- e_j) / sqrt(2)
            let inv_s2 = 1.0 / std::f64::consts::SQRT_2;
            let limit = d.min(6);
            for i in 0..limit {
                for j in (i + 1)..limit {
                    for &(si, sj) in &[(1.0, 1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, -1.0)] {
                        let mut v = vec![0.0; d];
                        v[i] = si * inv_s2;
                        v[j] = sj * inv_s2;
                        directions.push(v);
                    }
                }
            }
        }

        for (dir_idx, v) in directions.iter().enumerate() {
            relaxed.constraints.push(build_soc_tangent_cut(
                &format!("OA_Init_C{cone_idx}_F{dir_idx}"),
                soc,
                v,
            ));
            initial_cuts += 1;
        }
    }
    logs.push(format!("  Seeded {initial_cuts} initial polyhedral tangent cuts."));

    // 2. Iterative Cutting-Plane Refinement Loop
    let mut telemetry = Vec::new();
    let mut last_resp = SolveResponse::error(target_solver_id, model.problem_class, "OA failed to start");
    let mut total_dynamic_cuts = 0usize;

    for iter in 1..=cfg.max_iterations.max(1) {
        let resp = dispatch_direct(target_solver_id, &relaxed);
        if !matches!(resp.status, SolveStatus::Optimal | SolveStatus::Suboptimal) {
            logs.push(format!("  Iter {iter}: Relaxed subproblem status {:?}", resp.status));
            let mut out = resp;
            out.bridge_used = Some(format!("Outer-Approximation Bridge -> {target_solver_id}"));
            out.logs.splice(0..0, logs);
            return out;
        }

        let x = &resp.primal_values;
        let obj = resp.objective.unwrap_or(0.0);
        let mut max_viol = 0.0_f64;
        let mut added_this_iter = 0usize;

        for (cone_idx, soc) in model.soc_cones.iter().enumerate() {
            let u_vals: Vec<f64> = soc.args.iter().map(|a| a.eval(x)).collect();
            let t_val = soc.rhs.eval(x);
            let norm_u = u_vals.iter().map(|v| v * v).sum::<f64>().sqrt();
            let viol = norm_u - t_val;
            if viol > max_viol {
                max_viol = viol;
            }
            if viol > cfg.tolerance && norm_u > 1e-12 {
                let unit_dir: Vec<f64> = u_vals.iter().map(|v| v / norm_u).collect();
                relaxed.constraints.push(build_soc_tangent_cut(
                    &format!("OA_Cut_I{iter}_C{cone_idx}"),
                    soc,
                    &unit_dir,
                ));
                added_this_iter += 1;
                total_dynamic_cuts += 1;
            }
        }

        let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
        telemetry.push(TelemetryPoint {
            iteration: iter,
            primal_bound: obj,
            dual_bound: obj,
            gap: max_viol.max(0.0),
            cone_violation: max_viol.max(0.0),
            time_ms: elapsed,
        });
        logs.push(format!(
            "  OA Iter {iter:02}: obj = {obj:.6} | max SOC violation = {max_viol:.3e} | cuts added = {added_this_iter}"
        ));

        last_resp = resp;
        if max_viol <= cfg.tolerance {
            logs.push(format!(
                "  Converged! SOC violation {max_viol:.2e} <= {:.1e} in {iter} iterations ({initial_cuts} init + {total_dynamic_cuts} dynamic cuts).",
                cfg.tolerance
            ));
            break;
        }
    }

    last_resp.model_class = model.problem_class;
    last_resp.solve_time_ms = t0.elapsed().as_secs_f64() * 1000.0;
    last_resp.iterations = telemetry.len();
    last_resp.telemetry = telemetry;
    last_resp.bridge_used = Some(format!(
        "Outer-Approximation Bridge ({} init + {} dynamic cuts) -> {}",
        initial_cuts, total_dynamic_cuts, target_solver_id
    ));
    last_resp.logs = logs;
    last_resp
}

/// Builds linear constraint: `sum_k v_k * u_k(x) - t(x) <= 0`
fn build_soc_tangent_cut(
    name: &str,
    soc: &firma_ir::SocConstraint,
    unit_dir: &[f64],
) -> LinearConstraint {
    let mut expr = firma_ir::AffineExpr::zero();
    for (u_k, &v_k) in soc.args.iter().zip(unit_dir.iter()) {
        if v_k.abs() > 1e-15 {
            expr.add_scaled(u_k, v_k);
        }
    }
    expr.add_scaled(&soc.rhs, -1.0);
    LinearConstraint {
        name: name.to_string(),
        coeffs: expr.terms,
        op: ConstraintOp::Le,
        rhs: -expr.constant,
    }
}
