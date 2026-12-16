//! Exact Robust & Distributionally Robust Optimization (RO / DRO) Reformulations
//! directly on FIRMA's `CompiledModel` IR.
//!
//! Supported uncertainty sets:
//! - Box (Soyster worst-case): exact LP/MILP counterpart
//! - Budgeted (Bertsimas & Sim Γ-robustness): exact linear dual counterpart (LP/MILP)
//! - Ellipsoidal (Ben-Tal & Nemirovski): exact SOCP/MISOCP counterpart (solvable by Clarabel/MOSEK/Gurobi)
//! - Chance-Constraint / Wasserstein DRO: safe Gaussian or Cantelli/Wasserstein SOCP counterpart

use firma_ir::{
    AffineExpr, CompiledModel, ConstraintOp, LinearConstraint, ProblemClass, SocConstraint,
    VarInfo, VarType,
};
use serde::{Deserialize, Serialize};

use crate::scenarios::inverse_normal_cdf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UncertaintySet {
    /// Soyster worst-case box: |Δa_ij| <= delta * |a_ij|
    Box,
    /// Bertsimas & Sim budgeted uncertainty: sum_j |z_ij| <= gamma
    Budgeted,
    /// Ben-Tal & Nemirovski ellipsoidal uncertainty: ||z_i||_2 <= radius -> SOCP
    Ellipsoidal,
    /// Gaussian chance constraint P(a_i^T x <= b_i) >= 1 - epsilon -> SOCP with Ω = Φ⁻¹(1-ε)
    ChanceGaussian,
    /// Distributionally Robust (Cantelli / Wasserstein) chance constraint -> SOCP with Ω = sqrt((1-ε)/ε)
    DistributionallyRobust,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RobustConfig {
    pub uncertainty_set: UncertaintySet,
    /// Relative perturbation level δ >= 0 on constraint coefficients (e.g. 0.05 = ±5% noise).
    pub relative_perturbation: f64,
    /// Relative perturbation level on constraint RHS values (e.g. 0.02 = ±2% demand/supply noise).
    pub rhs_perturbation: f64,
    /// Budget parameter Γ for Bertsimas & Sim (number of simultaneously worst-case coefficients per row).
    pub gamma: f64,
    /// Ellipsoid radius Ω for Ben-Tal & Nemirovski (typically 1.0 - 3.0).
    pub ellipsoid_radius: f64,
    /// Risk violation probability ε in (0, 0.5) for ChanceGaussian / DistributionallyRobust.
    pub risk_epsilon: f64,
}

impl Default for RobustConfig {
    fn default() -> Self {
        Self {
            uncertainty_set: UncertaintySet::Budgeted,
            relative_perturbation: 0.05,
            rhs_perturbation: 0.02,
            gamma: 2.0,
            ellipsoid_radius: 1.5,
            risk_epsilon: 0.05,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RobustReport {
    pub uncertainty_set: UncertaintySet,
    pub original_class: ProblemClass,
    pub robust_class: ProblemClass,
    pub constraints_robustified: usize,
    pub added_vars: usize,
    pub added_linear_constraints: usize,
    pub added_soc_cones: usize,
    pub effective_protection_radius: f64,
    pub notes: Vec<String>,
}

/// Reformulates a `CompiledModel` into its exact deterministic Robust Counterpart.
pub fn reformulate_robust(model: &CompiledModel, cfg: &RobustConfig) -> (CompiledModel, RobustReport) {
    let mut robust = model.clone();
    let orig_class = model.problem_class;
    let orig_vars = robust.vars.len();
    let orig_cons = robust.constraints.len();
    let orig_socs = robust.soc_cones.len();

    let delta = cfg.relative_perturbation.max(0.0);
    let rhs_delta = cfg.rhs_perturbation.max(0.0);

    // Helper: create auxiliary variable y_j >= |x_j| for each original variable j that appears
    // in any inequality constraint. If x_j >= 0, we reuse x_j directly (no extra variable!).
    let mut abs_var_idx: Vec<Option<usize>> = vec![None; orig_vars];
    let mut ensure_abs_var = |m: &mut CompiledModel, j: usize| -> usize {
        if m.vars[j].lower >= 0.0 {
            return j;
        }
        if let Some(y_idx) = abs_var_idx[j] {
            return y_idx;
        }
        let y_idx = m.vars.len();
        m.vars.push(VarInfo {
            index: y_idx,
            name: format!("__rob_abs_{}", m.vars[j].name),
            base_name: "__rob_abs".to_string(),
            indices: vec![m.vars[j].name.clone()],
            var_type: VarType::Continuous,
            lower: 0.0,
            upper: f64::INFINITY,
            init: None,
        });
        m.obj_linear.push(0.0);
        // x_j - y_j <= 0  and  -x_j - y_j <= 0
        m.constraints.push(LinearConstraint {
            name: format!("__rob_abs_pos_{j}"),
            coeffs: vec![(j, 1.0), (y_idx, -1.0)],
            op: ConstraintOp::Le,
            rhs: 0.0,
        });
        m.constraints.push(LinearConstraint {
            name: format!("__rob_abs_neg_{j}"),
            coeffs: vec![(j, -1.0), (y_idx, -1.0)],
            op: ConstraintOp::Le,
            rhs: 0.0,
        });
        abs_var_idx[j] = Some(y_idx);
        y_idx
    };

    let mut constraints_robustified = 0usize;
    let mut new_constraints: Vec<LinearConstraint> = Vec::new();

    let effective_radius = match cfg.uncertainty_set {
        UncertaintySet::Box => 1.0,
        UncertaintySet::Budgeted => cfg.gamma.max(0.0),
        UncertaintySet::Ellipsoidal => cfg.ellipsoid_radius.max(0.0),
        UncertaintySet::ChanceGaussian => inverse_normal_cdf(1.0 - cfg.risk_epsilon.clamp(1e-6, 0.49)),
        UncertaintySet::DistributionallyRobust => {
            let eps = cfg.risk_epsilon.clamp(1e-4, 0.49);
            ((1.0 - eps) / eps).sqrt()
        }
    };

    // Only inequality constraints (Le / Ge) have a directional worst-case; equality constraints
    // are kept as nominal balances.
    let mut base_constraints = std::mem::take(&mut robust.constraints);
    for (row_idx, con) in base_constraints.iter_mut().enumerate() {
        if con.op == ConstraintOp::Eq || con.coeffs.is_empty() {
            continue;
        }
        // Normalize direction: Le -> a^T x <= b; Ge -> (-a)^T x <= -b
        let sign = match con.op {
            ConstraintOp::Le => 1.0,
            ConstraintOp::Ge => -1.0,
            ConstraintOp::Eq => unreachable!(),
        };

        // Tighten RHS for RHS uncertainty
        if rhs_delta > 0.0 {
            let rhs_shift = rhs_delta * con.rhs.abs();
            if con.op == ConstraintOp::Le {
                con.rhs -= rhs_shift;
            } else {
                con.rhs += rhs_shift;
            }
        }

        if delta <= 0.0 {
            constraints_robustified += 1;
            continue;
        }

        match cfg.uncertainty_set {
            UncertaintySet::Box => {
                // Worst-case: sum_j a_j x_j + sum_j (delta * |a_j|) y_j <= b (for Le)
                let orig_terms = con.coeffs.clone();
                for (j, a_ij) in orig_terms {
                    let hat = delta * a_ij.abs();
                    if hat <= 1e-15 {
                        continue;
                    }
                    let y_idx = ensure_abs_var(&mut robust, j);
                    let add_coeff = sign * hat;
                    if let Some(existing) = con.coeffs.iter_mut().find(|(idx, _)| *idx == y_idx) {
                        existing.1 += add_coeff;
                    } else {
                        con.coeffs.push((y_idx, add_coeff));
                    }
                }
                constraints_robustified += 1;
            }
            UncertaintySet::Budgeted => {
                // Bertsimas & Sim (2004) exact linear dual:
                //   sum_j a_ij x_j + Gamma * z_i + sum_j p_ij <= b_i  (for Le)
                //   z_i + p_ij >= hat_a_ij * y_j,  z_i >= 0, p_ij >= 0
                let z_idx = robust.vars.len();
                robust.vars.push(VarInfo {
                    index: z_idx,
                    name: format!("__rob_z_{row_idx}"),
                    base_name: "__rob_z".to_string(),
                    indices: vec![row_idx.to_string()],
                    var_type: VarType::Continuous,
                    lower: 0.0,
                    upper: f64::INFINITY,
                    init: None,
                });
                robust.obj_linear.push(0.0);

                let gamma = cfg.gamma.max(0.0);
                if gamma > 0.0 {
                    con.coeffs.push((z_idx, sign * gamma));
                }

                let orig_terms = con.coeffs.clone();
                for (j, a_ij) in orig_terms {
                    if j >= orig_vars {
                        continue;
                    }
                    let hat = delta * a_ij.abs();
                    if hat <= 1e-15 {
                        continue;
                    }
                    let y_idx = ensure_abs_var(&mut robust, j);
                    let p_idx = robust.vars.len();
                    robust.vars.push(VarInfo {
                        index: p_idx,
                        name: format!("__rob_p_{row_idx}_{j}"),
                        base_name: "__rob_p".to_string(),
                        indices: vec![row_idx.to_string(), j.to_string()],
                        var_type: VarType::Continuous,
                        lower: 0.0,
                        upper: f64::INFINITY,
                        init: None,
                    });
                    robust.obj_linear.push(0.0);
                    con.coeffs.push((p_idx, sign));

                    // z_i + p_ij - hat * y_j >= 0
                    new_constraints.push(LinearConstraint {
                        name: format!("__rob_bs_{row_idx}_{j}"),
                        coeffs: vec![(z_idx, 1.0), (p_idx, 1.0), (y_idx, -hat)],
                        op: ConstraintOp::Ge,
                        rhs: 0.0,
                    });
                }
                constraints_robustified += 1;
            }
            UncertaintySet::Ellipsoidal
            | UncertaintySet::ChanceGaussian
            | UncertaintySet::DistributionallyRobust => {
                // Exact SOCP counterpart:
                //   || [Omega * delta * |a_ij| * x_j] ||_2 <= sign * (b_i - sum_j a_ij x_j)
                let mut args = Vec::with_capacity(con.coeffs.len());
                let mut rhs_expr = AffineExpr::constant(sign * con.rhs);
                for &(j, a_ij) in &con.coeffs {
                    let hat = effective_radius * delta * a_ij.abs();
                    if hat > 1e-15 {
                        args.push(AffineExpr::var(j, hat));
                    }
                    rhs_expr.terms.push((j, -sign * a_ij));
                }
                robust.soc_cones.push(SocConstraint {
                    name: format!("__rob_soc_{}", con.name),
                    args,
                    rhs: rhs_expr,
                });
                constraints_robustified += 1;
            }
        }
    }

    // For SOCP-based uncertainty sets, the SOCP cone dominates the nominal linear inequality
    // (since ||u||_2 >= 0 => rhs_expr >= 0 => nominal constraint holds automatically),
    // while keeping equality constraints intact.
    if matches!(
        cfg.uncertainty_set,
        UncertaintySet::Ellipsoidal
            | UncertaintySet::ChanceGaussian
            | UncertaintySet::DistributionallyRobust
    ) && delta > 0.0
    {
        base_constraints.retain(|c| c.op == ConstraintOp::Eq);
    }

    robust.constraints.extend(base_constraints);
    robust.constraints.extend(new_constraints);

    // Update ProblemClass if SOCP cones were added
    if robust.soc_cones.len() > orig_socs {
        robust.problem_class = match robust.problem_class {
            ProblemClass::LP | ProblemClass::QP => ProblemClass::SOCP,
            ProblemClass::MILP | ProblemClass::MIQP => ProblemClass::MISOCP,
            other => other,
        };
    }

    let added_vars = robust.vars.len().saturating_sub(orig_vars);
    let added_linear_constraints = robust.constraints.len().saturating_sub(orig_cons);
    let added_soc_cones = robust.soc_cones.len().saturating_sub(orig_socs);

    let notes = vec![
        format!(
            "Robust counterpart ({:?}): δ={:.2}%, rhs_δ={:.2}%, protection={:.3}",
            cfg.uncertainty_set,
            delta * 100.0,
            rhs_delta * 100.0,
            effective_radius
        ),
        format!(
            "Class: {} -> {} | +{} vars, +{} linear cons, +{} SOC cones",
            orig_class.as_str(),
            robust.problem_class.as_str(),
            added_vars,
            added_linear_constraints,
            added_soc_cones
        ),
    ];
    robust.reformulation_notes.extend(notes.clone());

    let report = RobustReport {
        uncertainty_set: cfg.uncertainty_set,
        original_class: orig_class,
        robust_class: robust.problem_class,
        constraints_robustified,
        added_vars,
        added_linear_constraints,
        added_soc_cones,
        effective_protection_radius: effective_radius,
        notes,
    };

    (robust, report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use firma_ir::{compile_program, CompileContext};
    use firma_syntax::parse_firma;

    fn sample_lp() -> CompiledModel {
        let src = r#"
model Prod
vars
  x >= 0
  y >= 0
maximize Profit: 3 * x + 5 * y
subject to
  Cap: 2 * x + 4 * y <= 40
  Lab: x + y <= 12
end
solve Prod
"#;
        let prog = parse_firma(src).unwrap();
        compile_program(&prog, CompileContext::default()).unwrap()
    }

    #[test]
    fn budgeted_robust_stays_lp() {
        let m = sample_lp();
        let (rm, rep) = reformulate_robust(&m, &RobustConfig::default());
        assert_eq!(rep.robust_class, ProblemClass::LP);
        assert_eq!(rm.problem_class, ProblemClass::LP);
        assert_eq!(rep.constraints_robustified, 2);
        assert!(rep.added_vars > 0);
    }

    #[test]
    fn ellipsoidal_robust_upgrades_to_socp() {
        let m = sample_lp();
        let cfg = RobustConfig {
            uncertainty_set: UncertaintySet::Ellipsoidal,
            relative_perturbation: 0.1,
            ellipsoid_radius: 1.5,
            ..Default::default()
        };
        let (rm, rep) = reformulate_robust(&m, &cfg);
        assert_eq!(rep.robust_class, ProblemClass::SOCP);
        assert_eq!(rm.soc_cones.len(), 2);
    }
}
