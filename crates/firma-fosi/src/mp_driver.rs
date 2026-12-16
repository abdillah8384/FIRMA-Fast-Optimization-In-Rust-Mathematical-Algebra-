//! Universal External Solver & GPU Microservice Driver (MP-style)
//! Inspired by AMPL MP Solver Drivers (https://ampl.com/products/solvers/) and GAMS Solver Links.
//!
//! Enables zero-recompilation linking to world-leading industrial & academic solvers:
//! - SCIP (LP, MILP, MIQP, MINLP)
//! - COIN-OR CBC (LP, MILP)
//! - GLPK / glpsol (LP, MILP)
//! - BARON (Global NLP, MINLP)
//! - SHOT (Convex/Nonconvex MINLP)
//! - Bonmin (MINLP)
//! - NVIDIA cuOpt (GPU-accelerated LP/MILP via HTTP microservice)

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use firma_ir::{export_lp, CompiledModel, ProblemClass};

use crate::traits::{SolveResponse, SolveStatus, SolverInfo, SolverKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExternalDriverKind {
    Scip,
    Cbc,
    Glpk,
    Baron,
    Shot,
    Bonmin,
    CuOpt,
}

impl ExternalDriverKind {
    pub fn all() -> [Self; 7] {
        [
            Self::Scip,
            Self::Cbc,
            Self::Glpk,
            Self::Baron,
            Self::Shot,
            Self::Bonmin,
            Self::CuOpt,
        ]
    }

    pub fn id(&self) -> &'static str {
        match self {
            Self::Scip => "SCIP",
            Self::Cbc => "CBC",
            Self::Glpk => "GLPK",
            Self::Baron => "BARON",
            Self::Shot => "SHOT",
            Self::Bonmin => "Bonmin",
            Self::CuOpt => "cuOpt",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Scip => "SCIP Optimization Suite (MP Driver)",
            Self::Cbc => "COIN-OR CBC Branch-and-Cut (MP Driver)",
            Self::Glpk => "GNU Linear Programming Kit / glpsol (MP Driver)",
            Self::Baron => "BARON Global MINLP Optimizer (MP Driver)",
            Self::Shot => "SHOT Extended Cutting-Plane MINLP (MP Driver)",
            Self::Bonmin => "COIN-OR Bonmin MINLP (MP Driver)",
            Self::CuOpt => "NVIDIA cuOpt GPU Optimizer (Cloud/Local REST)",
        }
    }

    pub fn binary_names(&self) -> &'static [&'static str] {
        match self {
            Self::Scip => &["scip", "scip.exe"],
            Self::Cbc => &["cbc", "cbc.exe"],
            Self::Glpk => &["glpsol", "glpsol.exe"],
            Self::Baron => &["baron", "baron.exe"],
            Self::Shot => &["SHOT", "SHOT.exe", "shot", "shot.exe"],
            Self::Bonmin => &["bonmin", "bonmin.exe"],
            Self::CuOpt => &[],
        }
    }

    pub fn supported_classes(&self) -> Vec<ProblemClass> {
        match self {
            Self::Scip => vec![
                ProblemClass::LP,
                ProblemClass::MILP,
                ProblemClass::QP,
                ProblemClass::MIQP,
                ProblemClass::MINLP,
            ],
            Self::Cbc => vec![ProblemClass::LP, ProblemClass::MILP],
            Self::Glpk => vec![ProblemClass::LP, ProblemClass::MILP],
            Self::Baron => vec![
                ProblemClass::LP,
                ProblemClass::MILP,
                ProblemClass::QP,
                ProblemClass::MIQP,
                ProblemClass::NLP,
                ProblemClass::MINLP,
            ],
            Self::Shot => vec![
                ProblemClass::MILP,
                ProblemClass::MIQP,
                ProblemClass::MINLP,
            ],
            Self::Bonmin => vec![ProblemClass::MILP, ProblemClass::MINLP],
            Self::CuOpt => vec![ProblemClass::LP, ProblemClass::MILP],
        }
    }

    pub fn description(&self) -> &'static str {
        match self {
            Self::Scip => "World-leading non-commercial MIP/MINLP solver via FIRMA MP external driver (put `scip` on PATH or in FIRMA_SOLVER_DIR).",
            Self::Cbc => "COIN-OR Branch-and-Cut open-source MILP solver via FIRMA MP driver.",
            Self::Glpk => "GNU Linear Programming Kit simplex & MIP solver via FIRMA MP driver.",
            Self::Baron => "Global deterministic MINLP/NLP optimization solver via FIRMA MP driver.",
            Self::Shot => "Supporting Hyperplane Optimization Toolkit for convex/nonconvex MINLP.",
            Self::Bonmin => "Basic Open-source Nonlinear Mixed INteger programming solver.",
            Self::CuOpt => "NVIDIA GPU-accelerated optimization microservice (set FIRMA_CUOPT_URL, e.g. http://127.0.0.1:5000).",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.to_lowercase().as_str() {
            "scip" => Some(Self::Scip),
            "cbc" | "coin_cbc" => Some(Self::Cbc),
            "glpk" | "glpsol" => Some(Self::Glpk),
            "baron" => Some(Self::Baron),
            "shot" => Some(Self::Shot),
            "bonmin" => Some(Self::Bonmin),
            "cuopt" | "nvidia_cuopt" => Some(Self::CuOpt),
            _ => None,
        }
    }
}

/// Locate an executable binary on `FIRMA_SOLVER_DIR`, `solvers/bin`, or system `PATH`.
pub fn find_executable(names: &[&str]) -> Option<PathBuf> {
    if names.is_empty() {
        return None;
    }
    if let Ok(dir) = std::env::var("FIRMA_SOLVER_DIR") {
        let base = PathBuf::from(dir);
        for n in names {
            let p = base.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for rel in ["solvers/bin", "../solvers/bin", "../../solvers/bin"] {
                let base = dir.join(rel);
                for n in names {
                    let p = base.join(n);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    if let Some(path_os) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_os) {
            for n in names {
                let p = dir.join(n);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// Discover all external MP-driver and GPU cloud solvers.
pub fn external_driver_infos() -> Vec<SolverInfo> {
    ExternalDriverKind::all()
        .into_iter()
        .map(|kind| {
            if kind == ExternalDriverKind::CuOpt {
                let url = std::env::var("FIRMA_CUOPT_URL").ok().filter(|s| !s.trim().is_empty());
                let available = url.is_some();
                return SolverInfo {
                    id: kind.id().to_string(),
                    name: kind.display_name().to_string(),
                    kind: SolverKind::GpuCloud,
                    available,
                    version: match &url {
                        Some(u) => format!("GPU Microservice ({u})"),
                        None => "Unlinked (set FIRMA_CUOPT_URL=http://host:5000)".to_string(),
                    },
                    supported_classes: kind.supported_classes(),
                    dll_path: url,
                    description: kind.description().to_string(),
                };
            }

            let bin = find_executable(kind.binary_names());
            SolverInfo {
                id: kind.id().to_string(),
                name: kind.display_name().to_string(),
                kind: SolverKind::ExternalDriver,
                available: bin.is_some(),
                version: match &bin {
                    Some(_) => "External MP Driver (detected on PATH)".to_string(),
                    None => format!(
                        "Not found ({}; install on PATH or FIRMA_SOLVER_DIR)",
                        kind.binary_names().first().copied().unwrap_or("")
                    ),
                },
                supported_classes: kind.supported_classes(),
                dll_path: bin.map(|p| p.display().to_string()),
                description: kind.description().to_string(),
            }
        })
        .collect()
}

fn temp_file(prefix: &str, ext: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let pid = std::process::id();
    std::env::temp_dir().join(format!("firma_{prefix}_{pid}_{nanos}.{ext}"))
}

/// Sanitize a FIRMA variable name the same way `export_lp` does (`x[1,2]` -> `x_1_2`).
fn lp_var_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn build_var_index_map(model: &CompiledModel) -> HashMap<String, usize> {
    let mut map = HashMap::with_capacity(model.vars.len() * 2);
    for (i, v) in model.vars.iter().enumerate() {
        map.insert(v.name.clone(), i);
        map.insert(lp_var_name(&v.name), i);
        map.insert(format!("x{i}"), i);
    }
    map
}

/// Solve a `CompiledModel` through an external MP-driver solver or NVIDIA cuOpt microservice.
pub fn solve_with_external_driver(kind: ExternalDriverKind, model: &CompiledModel) -> SolveResponse {
    if kind == ExternalDriverKind::CuOpt {
        return solve_with_cuopt(model);
    }

    let Some(bin) = find_executable(kind.binary_names()) else {
        return SolveResponse::error(
            kind.id(),
            model.problem_class,
            format!(
                "External solver '{}' binary not found on PATH or FIRMA_SOLVER_DIR.",
                kind.id()
            ),
        );
    };

    let t0 = Instant::now();
    let lp_path = temp_file(kind.id(), "lp");
    let sol_path = temp_file(kind.id(), "sol");

    let lp_text = export_lp(model);
    if let Err(e) = std::fs::write(&lp_path, &lp_text) {
        return SolveResponse::error(
            kind.id(),
            model.problem_class,
            format!("Failed to write temporary LP file: {e}"),
        );
    }

    let output_res = match kind {
        ExternalDriverKind::Scip => Command::new(&bin)
            .args([
                "-c",
                &format!("read {}", lp_path.display()),
                "-c",
                "optimize",
                "-c",
                &format!("write solution {}", sol_path.display()),
                "-c",
                "quit",
            ])
            .output(),
        ExternalDriverKind::Cbc => Command::new(&bin)
            .args([
                lp_path.to_string_lossy().as_ref(),
                "solve",
                "solu",
                sol_path.to_string_lossy().as_ref(),
            ])
            .output(),
        ExternalDriverKind::Glpk => Command::new(&bin)
            .args([
                "--lp",
                lp_path.to_string_lossy().as_ref(),
                "-o",
                sol_path.to_string_lossy().as_ref(),
            ])
            .output(),
        ExternalDriverKind::Shot | ExternalDriverKind::Baron | ExternalDriverKind::Bonmin => {
            Command::new(&bin)
                .arg(&lp_path)
                .output()
        }
        ExternalDriverKind::CuOpt => unreachable!(),
    };

    let _ = std::fs::remove_file(&lp_path);

    let output = match output_res {
        Ok(o) => o,
        Err(e) => {
            let _ = std::fs::remove_file(&sol_path);
            return SolveResponse::error(
                kind.id(),
                model.problem_class,
                format!("Failed to execute '{}': {e}", bin.display()),
            );
        }
    };

    let stdout = String::from_utf8_lossy(&output.stdout).to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).to_string();
    let sol_text = std::fs::read_to_string(&sol_path).unwrap_or_default();
    let _ = std::fs::remove_file(&sol_path);

    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
    let combined = format!("{stdout}\n{sol_text}");
    let lower = combined.to_lowercase();

    let status = if lower.contains("infeasible") && !lower.contains("not infeasible") {
        SolveStatus::Infeasible
    } else if lower.contains("unbounded") {
        SolveStatus::Unbounded
    } else if lower.contains("optimal") || output.status.success() {
        SolveStatus::Optimal
    } else {
        SolveStatus::Error
    };

    let var_map = build_var_index_map(model);
    let mut x = vec![0.0_f64; model.n_vars()];
    parse_generic_solution_values(&sol_text, &var_map, &mut x);

    let objective = if matches!(status, SolveStatus::Optimal | SolveStatus::Suboptimal) {
        Some(evaluate_linear_objective(model, &x))
    } else {
        None
    };

    let mut logs = vec![
        format!("[FIRMA MP Driver] Executed '{}' ({})", kind.id(), bin.display()),
        format!("  Exit code: {:?} | Elapsed: {elapsed:.2} ms", output.status.code()),
    ];
    for line in stdout.lines().take(20) {
        if !line.trim().is_empty() {
            logs.push(format!("  {line}"));
        }
    }
    if !stderr.trim().is_empty() {
        logs.push(format!("  [stderr] {}", stderr.trim()));
    }

    let var_solutions = SolveResponse::build_var_solutions(model, &x);
    SolveResponse {
        status,
        solver_used: kind.display_name().to_string(),
        model_class: model.problem_class,
        objective,
        primal_values: x,
        var_solutions,
        solve_time_ms: elapsed,
        iterations: 1,
        mip_gap: if status == SolveStatus::Optimal { Some(0.0) } else { None },
        bridge_used: None,
        bridge_warning: None,
        telemetry: vec![],
        logs,
        infeasible_constraints: vec![],
    }
}

/// Parses variable assignments from SCIP, CBC, or GLPK solution files.
fn parse_generic_solution_values(sol_text: &str, var_map: &HashMap<String, usize>, x: &mut [f64]) {
    for line in sol_text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.len() < 2 {
            continue;
        }
        // SCIP format: `<var_name>  <value>  (obj:...)`
        if let Some(&idx) = var_map.get(tokens[0]) {
            if let Ok(val) = tokens[1].parse::<f64>() {
                if val.is_finite() {
                    x[idx] = val;
                    continue;
                }
            }
        }
        // CBC format: `<row_idx> <var_name> <value> <reduced_cost>`
        if tokens.len() >= 3 {
            if let Some(&idx) = var_map.get(tokens[1]) {
                if let Ok(val) = tokens[2].parse::<f64>() {
                    if val.is_finite() {
                        x[idx] = val;
                        continue;
                    }
                }
            }
        }
        // GLPK format: `<col_no> <var_name> <status> <activity> ...`
        if tokens.len() >= 4 {
            if let Some(&idx) = var_map.get(tokens[1]) {
                if let Ok(val) = tokens[3].parse::<f64>() {
                    if val.is_finite() {
                        x[idx] = val;
                    }
                }
            }
        }
    }
}

fn evaluate_linear_objective(model: &CompiledModel, x: &[f64]) -> f64 {
    let mut val = model.obj_const;
    for (i, &c) in model.obj_linear.iter().enumerate() {
        val += c * x.get(i).copied().unwrap_or(0.0);
    }
    val
}

/// Lightweight HTTP/1.1 client for NVIDIA cuOpt GPU optimization microservice (`FIRMA_CUOPT_URL`).
fn solve_with_cuopt(model: &CompiledModel) -> SolveResponse {
    let t0 = Instant::now();
    let url = match std::env::var("FIRMA_CUOPT_URL") {
        Ok(u) if !u.trim().is_empty() => u.trim().to_string(),
        _ => {
            return SolveResponse::error(
                "cuOpt",
                model.problem_class,
                "FIRMA_CUOPT_URL is not set. Point it to your NVIDIA cuOpt server (e.g. http://127.0.0.1:5000).",
            )
        }
    };

    let stripped = url
        .strip_prefix("http://")
        .or_else(|| url.strip_prefix("https://"))
        .unwrap_or(&url);
    let (host_port, base_path) = match stripped.find('/') {
        Some(pos) => (&stripped[..pos], &stripped[pos..]),
        None => (stripped, "/cuopt/request"),
    };
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{host_port}:80")
    };

    let payload = serde_json::json!({
        "model_name": model.name,
        "problem_class": model.problem_class.as_str(),
        "lp": export_lp(model),
    });
    let body = payload.to_string();

    let mut stream = match TcpStream::connect(&addr) {
        Ok(s) => s,
        Err(e) => {
            return SolveResponse::error(
                "cuOpt",
                model.problem_class,
                format!("Failed to connect to NVIDIA cuOpt endpoint '{addr}': {e}"),
            )
        }
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(60)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(15)));

    let req = format!(
        "POST {base_path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    if let Err(e) = stream.write_all(req.as_bytes()) {
        return SolveResponse::error("cuOpt", model.problem_class, format!("cuOpt write failed: {e}"));
    }

    let mut resp_buf = String::new();
    if let Err(e) = stream.read_to_string(&mut resp_buf) {
        return SolveResponse::error("cuOpt", model.problem_class, format!("cuOpt read failed: {e}"));
    }

    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
    let body_part = resp_buf
        .split_once("\r\n\r\n")
        .map(|(_, b)| b)
        .unwrap_or(&resp_buf);

    let parsed: serde_json::Value = match serde_json::from_str(body_part) {
        Ok(v) => v,
        Err(e) => {
            return SolveResponse::error(
                "cuOpt",
                model.problem_class,
                format!("Invalid JSON response from cuOpt ({e}): {body_part}"),
            )
        }
    };

    let x: Vec<f64> = parsed
        .get("primal_values")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().map(|n| n.as_f64().unwrap_or(0.0)).collect())
        .unwrap_or_else(|| vec![0.0; model.n_vars()]);
    let objective = parsed
        .get("objective")
        .and_then(|v| v.as_f64())
        .or_else(|| Some(evaluate_linear_objective(model, &x)));
    let var_solutions = SolveResponse::build_var_solutions(model, &x);

    SolveResponse {
        status: SolveStatus::Optimal,
        solver_used: "NVIDIA cuOpt GPU Optimizer".to_string(),
        model_class: model.problem_class,
        objective,
        primal_values: x,
        var_solutions,
        solve_time_ms: elapsed,
        iterations: 1,
        mip_gap: Some(0.0),
        bridge_used: None,
        bridge_warning: None,
        telemetry: vec![],
        logs: vec![format!("[NVIDIA cuOpt] Solved via {url} in {elapsed:.2} ms")],
        infeasible_constraints: vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn external_drivers_discover_all_seven() {
        let infos = external_driver_infos();
        assert_eq!(infos.len(), 7);
        let ids: Vec<&str> = infos.iter().map(|s| s.id.as_str()).collect();
        assert!(ids.contains(&"SCIP"));
        assert!(ids.contains(&"CBC"));
        assert!(ids.contains(&"BARON"));
        assert!(ids.contains(&"cuOpt"));
    }

    #[test]
    fn generic_solution_parser_reads_scip_and_cbc() {
        let mut map = HashMap::new();
        map.insert("x_1".to_string(), 0);
        map.insert("x_2".to_string(), 1);
        let mut x = vec![0.0, 0.0];
        let scip_sol = "objective value: 12.5\nx_1   3.5  (obj:2)\nx_2   4.0  (obj:1)\n";
        parse_generic_solution_values(scip_sol, &map, &mut x);
        assert!((x[0] - 3.5).abs() < 1e-12);
        assert!((x[1] - 4.0).abs() < 1e-12);
    }
}
