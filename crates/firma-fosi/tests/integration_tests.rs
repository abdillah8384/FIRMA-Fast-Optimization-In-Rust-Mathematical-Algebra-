use std::path::PathBuf;

use firma_fosi::{
    discover_all_solvers, probe_commercial_plugin, solve_with_fosi, BridgeConfig, CommercialVendor,
    SolveStatus,
};
use firma_ir::{compile_program, load_tabular_file, CompileContext, ProblemClass};
use firma_syntax::parse_firma;

fn examples_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("examples")
}

#[test]
fn test_unit_commitment_milp_highs_and_native() {
    let src = std::fs::read_to_string(examples_dir().join("01_unit_commitment_milp.frm")).unwrap();
    let prog = parse_firma(&src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    assert_eq!(model.problem_class, ProblemClass::MILP);

    let r_highs = solve_with_fosi(&model, "HiGHS", &BridgeConfig::default());
    assert_eq!(r_highs.status, SolveStatus::Optimal, "HiGHS logs: {:?}", r_highs.logs);
    let obj_highs = r_highs.objective.unwrap();
    assert!(obj_highs > 10000.0 && obj_highs < 60000.0, "obj={obj_highs}");
}

#[test]
fn test_economic_dispatch_qp_clarabel_native() {
    let src = std::fs::read_to_string(examples_dir().join("02_economic_dispatch_qp.frm")).unwrap();
    let prog = parse_firma(&src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    assert_eq!(model.problem_class, ProblemClass::QP);

    let r = solve_with_fosi(&model, "Clarabel", &BridgeConfig::default());
    assert_eq!(r.status, SolveStatus::Optimal, "Clarabel logs: {:?}", r.logs);
    assert!(r.objective.unwrap() > 1000.0);
}

#[test]
fn test_socp_automatic_bridge_warning_and_outer_approx_convergence() {
    let src = std::fs::read_to_string(examples_dir().join("03_socp_robust_portfolio.frm")).unwrap();
    let prog = parse_firma(&src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    assert_eq!(model.problem_class, ProblemClass::SOCP);

    // 1. Native Clarabel.rs solves SOCP directly
    let r_clarabel = solve_with_fosi(&model, "Clarabel", &BridgeConfig::default());
    assert_eq!(r_clarabel.status, SolveStatus::Optimal, "Clarabel logs: {:?}", r_clarabel.logs);
    let exact_obj = r_clarabel.objective.unwrap();

    // 2. Selecting HiGHS without enabling Outer-Approximation triggers explicit BridgeRequired alert
    let r_warn = solve_with_fosi(&model, "HiGHS", &BridgeConfig::default());
    assert_eq!(r_warn.status, SolveStatus::BridgeRequired);
    let warn = r_warn.bridge_warning.expect("must return BridgeWarning");
    assert!(warn.can_bridge_outer_approx);

    // 3. Enabling Outer-Approximation Bridge solves SOCP via HiGHS LP cutting planes to exact match!
    let oa_cfg = BridgeConfig {
        enable_outer_approximation: true,
        initial_facets: 16,
        tolerance: 1e-5,
        max_iterations: 40,
    };
    let r_oa = solve_with_fosi(&model, "HiGHS", &oa_cfg);
    assert_eq!(r_oa.status, SolveStatus::Optimal, "OA logs: {:?}", r_oa.logs);
    assert!(r_oa.bridge_used.is_some());
    let oa_obj = r_oa.objective.unwrap();
    assert!(
        (oa_obj - exact_obj).abs() < 1e-3,
        "OA obj ({oa_obj}) should match Clarabel exact SOCP obj ({exact_obj})"
    );
}

#[test]
fn test_sdp_maxcut_clarabel_native() {
    let src = std::fs::read_to_string(examples_dir().join("04_sdp_maxcut_psd.frm")).unwrap();
    let prog = parse_firma(&src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    assert_eq!(model.problem_class, ProblemClass::SDP);

    let r = solve_with_fosi(&model, "Clarabel", &BridgeConfig::default());
    assert_eq!(r.status, SolveStatus::Optimal, "SDP logs: {:?}", r.logs);
    // For 3-node triangle Max-Cut SDP: min tr(C X) with C = -(J - I), X_ii = 1, X >= 0 => optimal is +3.0 (Wait: sum_{i!=j} (-1)*X_ij; min of -2*(X12+X13+X23) -> max sum X_ij = 3 -> -6; or min -sum -> -6 when X=J!)
    // Actually C has -1 off-diagonals and X = ones(3,3) is PSD with diag 1, so tr(C*X) = -6.0!
    assert!((r.objective.unwrap() - (-6.0)).abs() < 1e-3, "SDP obj={:?}", r.objective);
}

#[test]
fn test_stochastic_cvar_and_bilevel_kkt() {
    let s5 = std::fs::read_to_string(examples_dir().join("05_stochastic_cvar_dispatch.frm")).unwrap();
    let m5 = compile_program(&parse_firma(&s5).unwrap(), CompileContext::default()).unwrap();
    let r5 = solve_with_fosi(&m5, "HiGHS", &BridgeConfig::default());
    assert_eq!(r5.status, SolveStatus::Optimal, "CVaR logs: {:?}", r5.logs);

    let s6 = std::fs::read_to_string(examples_dir().join("06_bilevel_strategic_bidding.frm")).unwrap();
    let m6 = compile_program(&parse_firma(&s6).unwrap(), CompileContext::default()).unwrap();
    assert_eq!(m6.problem_class, ProblemClass::MILP);
    let r6 = solve_with_fosi(&m6, "HiGHS", &BridgeConfig::default());
    assert_eq!(r6.status, SolveStatus::Optimal, "BiLevel logs: {:?}", r6.logs);
}

#[test]
fn test_csv_excel_loader_and_dispatch() {
    let xlsx_path = examples_dir().join("data").join("power_system_data.xlsx");
    let ds = load_tabular_file(&xlsx_path, Some("Generators")).unwrap();
    assert_eq!(ds.sheets.len(), 2);
    assert_eq!(ds.total_rows, 6);

    let s7 = std::fs::read_to_string(examples_dir().join("07_csv_excel_power_dispatch.frm")).unwrap();
    let ctx = CompileContext {
        base_dir: Some(examples_dir()),
        ..Default::default()
    };
    let m7 = compile_program(&parse_firma(&s7).unwrap(), ctx).unwrap();
    let r7 = solve_with_fosi(&m7, "HiGHS", &BridgeConfig::default());
    assert_eq!(r7.status, SolveStatus::Optimal, "CSV dispatch logs: {:?}", r7.logs);
}

#[test]
fn test_solver_discovery_and_commercial_plugin_probe() {
    let solvers = discover_all_solvers();
    assert!(solvers.iter().any(|s| s.id == "Clarabel" && s.available));
    assert!(solvers.iter().any(|s| s.id == "HiGHS" && s.available));
    assert!(solvers.iter().any(|s| s.id == "Gurobi"));
    assert!(solvers.iter().any(|s| s.id == "CPLEX"));

    // Probe non-existent DLL cleanly returns structured report without panic
    let rep = probe_commercial_plugin(CommercialVendor::Gurobi, "C:\\nonexistent_gurobi.dll");
    assert!(!rep.file_exists);
    assert!(!rep.all_required_found);
}

#[test]
fn test_unary_minus_binds_looser_than_power() {
    // -2^2 must be -(2^2) = -4, so x >= 4 and the minimum is 4 (it was 0 when parsed as (-2)^2).
    let src = r#"
problem Prec {
    decide
        x in [0, 10]
    min Obj = x
    such that
        C: -2^2 + x >= 0
}

solve Prec with Clarabel
"#;
    let prog = parse_firma(src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    let r = solve_with_fosi(&model, "Clarabel", &BridgeConfig::default());
    assert_eq!(r.status, SolveStatus::Optimal, "logs: {:?}", r.logs);
    assert!((r.objective.unwrap() - 4.0).abs() < 1e-6, "obj={:?}", r.objective);
}

#[test]
fn test_matpower_case14_acopf_ipopt_matches_matpower() {
    // MATPOWER 8.1 runopf('case14') reports 8081.53 $/h.
    let src = std::fs::read_to_string(examples_dir().join("matpower_ac").join("case14.frm")).unwrap();
    let prog = parse_firma(&src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    let r = solve_with_fosi(&model, "Ipopt", &BridgeConfig::default());
    if r.status == SolveStatus::Error {
        eprintln!("Ipopt/CasADi not available, skipping: {:?}", r.logs);
        return;
    }
    assert_eq!(r.status, SolveStatus::Optimal, "Ipopt logs: {:?}", r.logs);
    let obj = r.objective.unwrap();
    assert!((obj - 8081.53).abs() < 0.05, "obj={obj}");
}

#[test]
fn test_variable_start_values_are_compiled_per_index() {
    let src = r#"
problem InitTest {
    index
        I = {3, 7}
    given
        x0[I] = [0.25, 0.75]
    decide
        x[i in I] in [0, 1] start x0[i]
        y free start 2 * 3
    min Obj = x[3] + x[7] + y
}
"#;
    let prog = parse_firma(src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    let init: Vec<(String, Option<f64>)> = model.vars.iter().map(|v| (v.name.clone(), v.init)).collect();
    assert_eq!(
        init,
        vec![("x[3]".into(), Some(0.25)), ("x[7]".into(), Some(0.75)), ("y".into(), Some(6.0))]
    );
}

#[test]
fn test_solve_without_solver_picks_one_by_problem_class() {
    let src = r#"
        problem Tiny {
            index
                I = 1..3
            given
                c[I] = [3, 1, 2]
            decide
                x[I] in [0, 10]
            min Cost = sum[i in I] c[i] * x[i]
            such that
                Need: sum[i in I] x[i] >= 12
        }

        solve Tiny
    "#;
    let prog = parse_firma(src).unwrap();
    assert_eq!(prog.solves[0].solver, "auto");
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    assert_eq!(model.requested_solver.as_deref(), Some("auto"));
    let r = solve_with_fosi(&model, "auto", &BridgeConfig::default());
    assert_eq!(r.status, SolveStatus::Optimal, "logs: {:?}", r.logs);
    assert!((r.objective.unwrap() - 14.0).abs() < 1e-6, "obj={:?}", r.objective);
    assert!(r.logs[0].starts_with("[FOSI Auto Solver] problem class LP"), "{}", r.logs[0]);

    // `with auto` is the same as leaving the solver out
    let prog2 = parse_firma(&src.replace("solve Tiny\n", "solve Tiny with auto\n")).unwrap();
    assert_eq!(prog2.solves[0].solver, "auto");
}

#[test]
fn test_plot_statements_infer_axes_and_evaluate_after_solve() {
    let mut src = std::fs::read_to_string(examples_dir().join("01_unit_commitment_milp.frm")).unwrap();
    if let Some(k) = src.find("\nplot ") {
        src.truncate(k); // the example's own charts
    }
    src.push_str(
        r#"
        plot stacked p[g, t] { title: "Dispatch", ylabel: "MW" }
        plot line demand[t] as "Demand", sum[g in G] p[g, t] as "Supply"
        plot bar sum[t in T] var_cost[g] * p[g, t] over g
        plot line demand[t]
        "#,
    );
    let prog = parse_firma(&src).unwrap();
    assert_eq!(prog.plots.len(), 4);
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    let stacked = &model.plots[0];
    assert_eq!(stacked.x, vec!["1", "2", "3", "4", "5", "6"]); // last index runs along x
    assert_eq!(stacked.series.len(), 3); // one series per generator
    assert_eq!(stacked.series[0].name, "Coal_1");
    assert_eq!((stacked.title.as_str(), stacked.ylabel.as_str(), stacked.xlabel.as_str()), ("Dispatch", "MW", "T"));
    // Data-only charts are complete before solving; charts of variables are not.
    assert!(model.plots[3].evaluate(None).complete);
    assert!(!model.plots[0].evaluate(None).complete);

    let r = solve_with_fosi(&model, "HiGHS", &BridgeConfig::default());
    assert_eq!(r.status, SolveStatus::Optimal);
    let balance = model.plots[1].evaluate(Some(&r.primal_values));
    assert!(balance.complete);
    for (d, s) in balance.series[0].values.iter().zip(&balance.series[1].values) {
        assert!((d.unwrap() - s.unwrap()).abs() < 1e-6, "supply must meet demand");
    }
    let cost = model.plots[2].evaluate(Some(&r.primal_values));
    let total: f64 = cost.series[0].values.iter().map(|v| v.unwrap()).sum();
    let fixed: f64 = (0..r.primal_values.len())
        .filter(|&i| model.vars[i].base_name == "u")
        .map(|i| model.obj_linear[i] * r.primal_values[i])
        .sum();
    assert!((total + fixed - r.objective.unwrap()).abs() < 1e-6, "energy + fixed cost = objective");
}

#[test]
fn test_plot_nonlinear_expressions_and_errors() {
    let src = r#"
        problem Curve {
            index
                K = 1..4
            given
                a[K] = [0, 1, 2, 3]
            decide
                x[K] in [0, 5]
            min Obj = (sum[k in K] (x[k] - a[k]))^2
            such that
                Dummy: x[1] >= 0
        }

        solve Curve with Ipopt

        plot line sqrt(x[k]) * cos(0) + x[k]^3 / 2 { title: "Nonlinear" }
    "#;
    let prog = parse_firma(src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    let x = [0.0, 1.0, 4.0, 9.0];
    let d = model.plots[0].evaluate(Some(&x));
    let want: Vec<f64> = x.iter().map(|v: &f64| v.sqrt() + v.powi(3) / 2.0).collect();
    for (got, w) in d.series[0].values.iter().zip(want) {
        assert!((got.unwrap() - w).abs() < 1e-9, "{got:?} vs {w}");
    }

    let bad = |extra: &str| {
        let p = parse_firma(&format!("{src}\n{extra}")).unwrap();
        compile_program(&p, CompileContext::default()).unwrap_err().to_string()
    };
    assert!(bad("plot bar y[k]").contains("'y' is not a declared variable or parameter"));
    assert!(bad("plot bar x[k] over j").contains("does not appear"));
    assert!(parse_firma(&format!("{src}\nplot bars x[k]")).unwrap_err().to_string().contains("Unknown plot kind"));
}

#[test]
fn test_firma2_keyed_and_formula_data() {
    // keyed tables (unlisted entries are 0), 2-D keys, formulas over index sets, filters
    let src = r#"
problem Transport {
    index
        I = {seattle, "san diego"}
        J = {new_york, chicago, topeka}
    given
        f = 90
        a[I] = {seattle: 350, "san diego": 600}
        b[J] = [325, 300, 275]
        d[I, J] = {(seattle, new_york): 2.5, (seattle, chicago): 1.7, (seattle, topeka): 1.8,
                   ("san diego", new_york): 2.5, ("san diego", chicago): 1.8, ("san diego", topeka): 1.4}
        c[i in I, j in J] = f * d[i, j] / 1000
        none[J] = {chicago: 1}
    decide
        x[I, J] >= 0
    min Cost = sum[i in I, j in J] c[i, j] * x[i, j] + sum[j in J | none[j] > 0] 0 * x["seattle", j]
    such that
        Supply: sum[j in J] x[i, j] <= a[i]      for i in I
        Demand: sum[i in I] x[i, j] >= b[j]      ∀ j in J
}
solve Transport with HiGHS
"#;
    let prog = parse_firma(src).unwrap();
    let model = compile_program(&prog, CompileContext::default()).unwrap();
    let r = solve_with_fosi(&model, "HiGHS", &BridgeConfig::default());
    assert_eq!(r.status, SolveStatus::Optimal, "logs: {:?}", r.logs);
    assert!((r.objective.unwrap() - 153.675).abs() < 1e-6, "obj={:?}", r.objective);

    let bad = compile_program(&parse_firma(&src.replace("seattle: 350", "boston: 350")).unwrap(), CompileContext::default());
    assert!(bad.unwrap_err().to_string().contains("'boston' is not an element"));
}

#[test]
fn test_firma2_subset_indices_and_indexed_bounds() {
    // data indexed by an index that ranges over another set are looked up by element, not by
    // position; variable bounds may use the variable's own indices
    let src = r#"
problem Sub {
    index
        J = 0..4
        Ji = 1..3
        Kall = {a, b, c}
        K = {b, c}
    given
        w[J] = [10, 20, 30, 40, 50]
        lo[Kall] = [1, 2, 3]
        owner[Kall] = [7, 8, 8]
    decide
        y[j in J] in [0, w[j]]
        z[k in K] in [lo[k], 100]
    min Cost = sum[k in K] z[k] - sum[j in Ji] y[j]
    such that
        Cap: y[j] <= w[j] / 10   for j in Ji
        Two: sum[k in K | owner[k] == 8] z[k] >= 10
}
solve Sub with HiGHS
"#;
    let model = compile_program(&parse_firma(src).unwrap(), CompileContext::default()).unwrap();
    let r = solve_with_fosi(&model, "HiGHS", &BridgeConfig::default());
    assert_eq!(r.status, SolveStatus::Optimal, "logs: {:?}", r.logs);
    // z[b] + z[c] = 10 (both owned by 8), y[1..3] = 2 + 3 + 4
    assert!((r.objective.unwrap() - 1.0).abs() < 1e-6, "obj={:?}", r.objective);
}

#[test]
fn test_firma1_files_are_detected_and_migrated() {
    let old = r#"
model Tiny {
    set I = 1..3;
    param c[I] = [3, 1, 2];
    var x[i in I] >= 0, <= 10;   // bounded
    minimize Cost: sum(i in I) c[i] * x[i];
    subject to {
        Need: sum(i in I) x[i] >= 12;
        Each[i in I where i > 1]: x[i] >= 1;
    }
}
solve Tiny with HiGHS;
"#;
    let err = parse_firma(old).unwrap_err().to_string();
    assert!(err.contains("firmac migrate"), "{err}");
    assert!(firma_syntax::is_legacy_source(old));

    let new = firma_syntax::migrate(old).unwrap();
    assert!(new.contains("model Tiny\n") && new.contains("Each[i in I | i > 1]:") && new.contains("// bounded"), "{new}");
    assert!(new.contains("\nsubject to\n") && new.trim_end().contains("\nend\n"), "{new}");
    assert!(!firma_syntax::is_legacy_source(&new));
    // the formatter is stable on its own output
    assert_eq!(firma_syntax::format_source(&new).unwrap(), new);

    let solve = |src: &str| {
        let m = compile_program(&parse_firma_any(src), CompileContext::default()).unwrap();
        solve_with_fosi(&m, "HiGHS", &BridgeConfig::default()).objective.unwrap()
    };
    assert!((solve(old) - solve(&new)).abs() < 1e-9);
}

fn parse_firma_any(src: &str) -> firma_syntax::Program {
    parse_firma(src).or_else(|_| firma_syntax::parse_firma_legacy(src)).unwrap()
}

#[test]
fn test_rejects_foreign_syntax_with_clear_messages() {
    for (src, want) in [
        ("model P\n  set I = 1..3\nend", "sets"),
        ("model P\n  var x >= 0\nend", "vars"),
        ("model P\nParameters\n  c 1\nend", "params"),
        ("model P\nvars\n  x >= 0\nminimize x\nsubject to\n  C: x =l= 1\nend", "write `<=`"),
        ("model P\nvars\n  x >= 0\nMinimize z: x\nend", "minimize Name: expression"),
        ("model P\nvars\n  x >= 0\nminimize x\nsubject to\n  C: 0 <= x >= 1\nend", "chained"),
        ("model P\nvars\n  x >= 0\nminimize x\n", "`end`"),
        ("model P\nvars\n  x >= 0\nminimize x\nsubject to { C: x >= 1; }\nend", "Expected"),
    ] {
        let e = parse_firma(src).unwrap_err().to_string();
        assert!(e.contains(want), "{src}: {e}");
    }
}

#[test]
fn test_textbook_layout_matches_firma2_layout() {
    let new = r#"
model Shop
sets
  I = {a, b, c}
params
  cost[I] = [4, 6, 9]
  cap[I] = {a: 60, b: 50}
vars
  x[I] >= 0
  open[I] binary
minimize Cost:
  sum[i in I] cost[i] * x[i] + 10 * sum[i in I] open[i]
subject to
  Demand:                  sum[i in I] x[i] == 100
  Cap[i in I | cap[i] > 0]: x[i] <= cap[i] * open[i]
  Off[i in I | cap[i] == 0]: x[i] == 0
end
solve Shop
"#;
    let old = r#"
problem Shop {
    index  I = {a, b, c}
    given  cost[I] = [4, 6, 9]
           cap[I] = {a: 60, b: 50}
    decide x[I] >= 0
           open[I] binary
    min Cost = sum[i in I] cost[i] * x[i] + 10 * sum[i in I] open[i]
    such that
        Demand: sum[i in I] x[i] = 100
        Cap: x[i] <= cap[i] * open[i]   for i in I | cap[i] > 0
        Off: x[i] = 0   for i in I | cap[i] == 0
}
solve Shop
"#;
    let solve = |src: &str| {
        let m = compile_program(&parse_firma(src).unwrap(), CompileContext::default()).unwrap();
        solve_with_fosi(&m, "HiGHS", &BridgeConfig::default()).objective.unwrap()
    };
    assert!((solve(new) - 500.0).abs() < 1e-6, "{}", solve(new)); // 60*4 + 40*6 + 2 opened * 10
    assert!((solve(old) - solve(new)).abs() < 1e-9);
    // FIRMA 2 files are rewritten in the textbook layout, and the result is stable
    assert!(firma_syntax::is_legacy_source(old) && !firma_syntax::is_legacy_source(new));
    let migrated = firma_syntax::migrate(old).unwrap();
    assert!(migrated.starts_with("model Shop\n"), "{migrated}");
    assert_eq!(firma_syntax::format_source(&migrated).unwrap(), migrated);
    assert!((solve(&migrated) - 500.0).abs() < 1e-6);
}


#[test]
fn test_presolve_keeps_nonconvex_nlp_undivided_by_default() {
    // Separable nonconvex Rastrigin with 20 variables and block_size=5 (so n >= 2 * block_size).
    // In default `auto` mode, pre-solve must keep the nonconvex NLP undivided (no block splitting)
    // so Ipopt follows the exact same barrier path as GAMS/JuMP.
    let src = r#"
model RastriginPresolve
params
  pi = 3.141592653589793
sets
  I = 1..20
vars
  x[i in I] in [-5.12, 5.12] start 1.5 + sin(i)
minimize F:
  200 + sum[i in I] (x[i]^2 - 10 * cos(2 * pi * x[i]))
end
solve RastriginPresolve with Ipopt { tol: 1e-8, block_size: 5 }
"#;
    let model = compile_program(&parse_firma(src).unwrap(), CompileContext::default()).unwrap();
    let r = solve_with_fosi(&model, "Ipopt", &BridgeConfig::default());
    if r.status == SolveStatus::Error {
        eprintln!("Ipopt not available, skipping: {:?}", r.logs);
        return;
    }
    assert_eq!(r.status, SolveStatus::Optimal, "Ipopt logs: {:?}", r.logs);
    assert!(
        r.logs.iter().any(|l| l.contains("[Presolve] nonconvex NLP kept undivided")),
        "expected presolve log, got: {:?}",
        r.logs
    );
    assert!(
        !r.logs.iter().any(|l| l.contains("[Decomposition]")),
        "default mode must not decompose nonconvex NLP: {:?}",
        r.logs
    );
    assert!(
        !r.logs.iter().any(|l| l.contains("was not accepted")),
        "presolve options must not leak to Ipopt: {:?}",
        r.logs
    );
}


#[test]
fn test_include_import_inter_model_communication_and_cross_model_plot() {
    use firma_ir::{compile_cross_model_plots, compile_model, load_program_file, SolvedModelSnapshot};

    let tmp = std::env::temp_dir().join(format!("firma_include_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).unwrap();

    // 1. Shared sets/params fragment included inside a model
    std::fs::write(
        tmp.join("shared.frm"),
        r#"
sets
  I = 1..3
params
  c[I] = [2, 3, 4]
"#,
    )
    .unwrap();

    // 2. External model file (Stage1)
    std::fs::write(
        tmp.join("stage1.frm"),
        r#"
model Stage1
  include "shared.frm"
vars
  x[I] in [0, 10]
minimize Cost1:
  sum[i in I] c[i] * x[i]
subject to
  MinTotal: sum[i in I] x[i] >= 6
end
solve Stage1 with HiGHS
"#,
    )
    .unwrap();

    // 3. Another external model file imported with alias `Alt`
    std::fs::write(
        tmp.join("other.frm"),
        r#"
model OriginalName
  include "shared.frm"
vars
  x[I] in [0, 10]
minimize CostAlt:
  sum[i in I] (c[i] + 1) * x[i]
subject to
  MinTotal: sum[i in I] x[i] >= 6
end
solve OriginalName with HiGHS
"#,
    )
    .unwrap();

    // 4. Main file: includes stage1.frm, imports other.frm as Alt, defines Stage2 that uses
    //    Stage1.x[i] and Stage1.objective, and plots across models!
    let main_path = tmp.join("main.frm");
    std::fs::write(
        &main_path,
        r#"
include "stage1.frm"
import "other.frm" as Alt

model Stage2
  include "shared.frm"
params
  prev_x[i in I] = Stage1.x[i]
  prev_obj = Stage1.objective
vars
  x[I] in [0, 10]
minimize Cost2:
  sum[i in I] c[i] * x[i]
subject to
  AtLeastPrev[i in I]: x[i] >= prev_x[i]
  HigherTotal: sum[i in I] x[i] >= 9
end

solve Stage2 with HiGHS

plot line Stage1.x[i] as "Stage 1", Stage2.x[i] as "Stage 2", Alt.x[i] as "Alt" { title: "Cross-Model Dispatch" }
plot bar Stage1.objective as "Stage 1", Stage2.objective as "Stage 2", Alt.objective as "Alt" { title: "Total Cost" }
plot line Stage2.x[i] - Stage1.x[i] as "Delta"
"#,
    )
    .unwrap();

    let prog = load_program_file(&main_path).expect("load_program_file with includes");
    assert_eq!(prog.models.len(), 3);
    assert_eq!(prog.solves.len(), 3);
    assert_eq!(prog.plots.len(), 3);

    let mut snapshots = firma_ir::fxhash::HashMap::default();
    for s in &prog.solves {
        let ctx = CompileContext {
            base_dir: Some(tmp.clone()),
            bindings: vec![],
            model_results: snapshots.clone(),
        };
        let m = compile_model(&prog, &s.model, ctx).expect("compile_model");
        let r = solve_with_fosi(&m, &s.solver, &BridgeConfig::default());
        assert_eq!(r.status, SolveStatus::Optimal, "{}: {:?}", m.name, r.logs);
        snapshots.insert(
            m.name.clone(),
            SolvedModelSnapshot::from_solve(&m, r.objective, &r.primal_values),
        );
    }

    // Stage1: min 2*x1 + 3*x2 + 4*x3 s.t. sum x >= 6, x <= 10 => x1=6, obj=12
    assert!((snapshots["Stage1"].objective.unwrap() - 12.0).abs() < 1e-6);
    // Alt: min 3*x1 + 4*x2 + 5*x3 s.t. sum x >= 6 => x1=6, obj=18
    assert!((snapshots["Alt"].objective.unwrap() - 18.0).abs() < 1e-6);
    // Stage2: x >= Stage1.x and sum x >= 9 => x1=9, obj=18
    assert!((snapshots["Stage2"].objective.unwrap() - 18.0).abs() < 1e-6);

    let plot_data = compile_cross_model_plots(&prog.plots, &snapshots, Some("Stage2"))
        .expect("cross-model plots");
    assert_eq!(plot_data.len(), 3);
    // Plot 1: 3 series x 3 points (I = 1..3)
    assert_eq!(plot_data[0].series.len(), 3);
    assert_eq!(plot_data[0].x, vec!["1", "2", "3"]);
    assert!((plot_data[0].series[0].values[0].unwrap() - 6.0).abs() < 1e-6);
    assert!((plot_data[0].series[1].values[0].unwrap() - 9.0).abs() < 1e-6);
    // Plot 2: objective comparison (12, 18, 18)
    assert!((plot_data[1].series[0].values[0].unwrap() - 12.0).abs() < 1e-6);
    assert!((plot_data[1].series[1].values[0].unwrap() - 18.0).abs() < 1e-6);
    assert!((plot_data[1].series[2].values[0].unwrap() - 18.0).abs() < 1e-6);
    // Plot 3: Delta x[1] = 9 - 6 = 3
    assert!((plot_data[2].series[0].values[0].unwrap() - 3.0).abs() < 1e-6);

    // 5. Circular include detection
    let cyc_a = tmp.join("cyc_a.frm");
    let cyc_b = tmp.join("cyc_b.frm");
    std::fs::write(&cyc_a, "include \"cyc_b.frm\"\n").unwrap();
    std::fs::write(&cyc_b, "include \"cyc_a.frm\"\n").unwrap();
    let err = load_program_file(&cyc_a).unwrap_err().to_string();
    assert!(err.contains("Circular include"), "{err}");

    let _ = std::fs::remove_dir_all(&tmp);
}
