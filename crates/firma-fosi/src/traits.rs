use firma_ir::{CompiledModel, ProblemClass};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolverKind {
    NativeRust,
    OpenSource,
    CommercialPlugin,
    ExternalDriver,
    GpuCloud,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolverInfo {
    pub id: String,
    pub name: String,
    pub kind: SolverKind,
    pub available: bool,
    pub version: String,
    pub supported_classes: Vec<ProblemClass>,
    pub dll_path: Option<String>,
    pub description: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeConfig {
    pub enable_outer_approximation: bool,
    pub initial_facets: usize,
    pub tolerance: f64,
    pub max_iterations: usize,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            enable_outer_approximation: false,
            initial_facets: 16,
            tolerance: 1e-5,
            max_iterations: 35,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeWarning {
    pub model_class: ProblemClass,
    pub solver_id: String,
    pub solver_name: String,
    pub solver_capabilities: Vec<ProblemClass>,
    pub reason: String,
    pub recommended_solvers: Vec<String>,
    pub can_bridge_outer_approx: bool,
    pub bridge_description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SolveStatus {
    Optimal,
    Suboptimal,
    Infeasible,
    Unbounded,
    BridgeRequired,
    Error,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TelemetryPoint {
    pub iteration: usize,
    pub primal_bound: f64,
    pub dual_bound: f64,
    pub gap: f64,
    pub cone_violation: f64,
    pub time_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VarSolution {
    pub index: usize,
    pub name: String,
    pub base_name: String,
    pub indices: Vec<String>,
    pub var_type: String,
    pub value: f64,
    pub lower: f64,
    pub upper: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolveResponse {
    pub status: SolveStatus,
    pub solver_used: String,
    pub model_class: ProblemClass,
    pub objective: Option<f64>,
    pub primal_values: Vec<f64>,
    pub var_solutions: Vec<VarSolution>,
    pub solve_time_ms: f64,
    pub iterations: usize,
    pub mip_gap: Option<f64>,
    pub bridge_used: Option<String>,
    pub bridge_warning: Option<BridgeWarning>,
    pub telemetry: Vec<TelemetryPoint>,
    pub logs: Vec<String>,
    pub infeasible_constraints: Vec<String>,
}

impl SolveResponse {
    pub fn error(solver: &str, class: ProblemClass, msg: impl Into<String>) -> Self {
        let m = msg.into();
        Self {
            status: SolveStatus::Error,
            solver_used: solver.to_string(),
            model_class: class,
            objective: None,
            primal_values: Vec::new(),
            var_solutions: Vec::new(),
            solve_time_ms: 0.0,
            iterations: 0,
            mip_gap: None,
            bridge_used: None,
            bridge_warning: None,
            telemetry: Vec::new(),
            logs: vec![format!("[ERROR] {m}")],
            infeasible_constraints: Vec::new(),
        }
    }

    pub fn build_var_solutions(model: &CompiledModel, x: &[f64]) -> Vec<VarSolution> {
        model
            .vars
            .iter()
            .enumerate()
            .map(|(i, v)| VarSolution {
                index: i,
                name: v.name.clone(),
                base_name: v.base_name.clone(),
                indices: v.indices.clone(),
                var_type: format!("{:?}", v.var_type),
                value: x.get(i).copied().unwrap_or(0.0),
                lower: v.lower,
                upper: v.upper,
            })
            .collect()
    }
}
