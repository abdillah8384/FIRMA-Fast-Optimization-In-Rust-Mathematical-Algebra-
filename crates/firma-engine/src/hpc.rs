//! HPC & Distributed Optimization Orchestrator
//! Inspired by GAMS Engine K (Kubernetes / Hypercube) and HPC Cluster Schedulers (Slurm, PBS).

use std::collections::HashMap;
use std::time::Instant;

use firma_fosi::{solve_with_fosi, BridgeConfig, SolveStatus};
use firma_ir::{compile_program, CompileContext};
use firma_syntax::parse_firma;
use firma_uncertainty::{compute_cvar, reformulate_robust, RobustConfig};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::param_patch::apply_param_overrides;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HpcBackend {
    LocalRayon,
    Slurm,
    PbsTorque,
    Kubernetes,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkerNode {
    pub worker_id: String,
    pub endpoint: String,
    pub cores: usize,
    pub gpu_available: bool,
    pub solvers: Vec<String>,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SweepRequest {
    pub model_source: String,
    #[serde(default = "default_auto")]
    pub solver: String,
    /// List of scenario parameter maps to evaluate in parallel across HPC cores.
    pub scenarios: Vec<HashMap<String, f64>>,
    #[serde(default)]
    pub robust_config: Option<RobustConfig>,
}

fn default_auto() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SweepScenarioResult {
    pub scenario_id: usize,
    pub params: HashMap<String, f64>,
    pub status: SolveStatus,
    pub solver_used: String,
    pub objective: Option<f64>,
    pub solve_time_ms: f64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SweepSummary {
    pub total_scenarios: usize,
    pub optimal_count: usize,
    pub infeasible_count: usize,
    pub error_count: usize,
    pub wall_time_ms: f64,
    pub total_cpu_time_ms: f64,
    pub parallel_speedup: f64,
    pub obj_min: Option<f64>,
    pub obj_max: Option<f64>,
    pub obj_mean: Option<f64>,
    pub obj_var_95: Option<f64>,
    pub obj_cvar_95: Option<f64>,
    pub results: Vec<SweepScenarioResult>,
}

/// Executes a parallel Hypercube / Scenario Sweep across all available CPU cores via `rayon`.
pub fn run_hypercube_sweep(req: &SweepRequest) -> SweepSummary {
    let t0 = Instant::now();
    let results: Vec<SweepScenarioResult> = req
        .scenarios
        .par_iter()
        .enumerate()
        .map(|(idx, params)| {
            let s0 = Instant::now();
            let patched = apply_param_overrides(&req.model_source, params);
            let prog = match parse_firma(&patched) {
                Ok(p) => p,
                Err(e) => {
                    return SweepScenarioResult {
                        scenario_id: idx,
                        params: params.clone(),
                        status: SolveStatus::Error,
                        solver_used: req.solver.clone(),
                        objective: None,
                        solve_time_ms: s0.elapsed().as_secs_f64() * 1000.0,
                        error: Some(format!("Parse error: {e}")),
                    }
                }
            };
            let mut model = match compile_program(&prog, CompileContext::default()) {
                Ok(m) => m,
                Err(e) => {
                    return SweepScenarioResult {
                        scenario_id: idx,
                        params: params.clone(),
                        status: SolveStatus::Error,
                        solver_used: req.solver.clone(),
                        objective: None,
                        solve_time_ms: s0.elapsed().as_secs_f64() * 1000.0,
                        error: Some(format!("Compile error: {e}")),
                    }
                }
            };
            if let Some(rc) = &req.robust_config {
                let (rm, _) = reformulate_robust(&model, rc);
                model = rm;
            }
            let bridge = BridgeConfig {
                enable_outer_approximation: true,
                ..Default::default()
            };
            let resp = solve_with_fosi(&model, &req.solver, &bridge);
            SweepScenarioResult {
                scenario_id: idx,
                params: params.clone(),
                status: resp.status,
                solver_used: resp.solver_used,
                objective: resp.objective,
                solve_time_ms: s0.elapsed().as_secs_f64() * 1000.0,
                error: if resp.status == SolveStatus::Error {
                    resp.logs.last().cloned()
                } else {
                    None
                },
            }
        })
        .collect();

    let wall_time_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let total_cpu_time_ms: f64 = results.iter().map(|r| r.solve_time_ms).sum();
    let optimal_count = results.iter().filter(|r| r.status == SolveStatus::Optimal).count();
    let infeasible_count = results.iter().filter(|r| r.status == SolveStatus::Infeasible).count();
    let error_count = results.iter().filter(|r| r.status == SolveStatus::Error).count();

    let objs: Vec<f64> = results.iter().filter_map(|r| r.objective).collect();
    let (obj_min, obj_max, obj_mean, obj_var_95, obj_cvar_95) = if !objs.is_empty() {
        let mn = objs.iter().copied().fold(f64::INFINITY, f64::min);
        let mx = objs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let mean = objs.iter().sum::<f64>() / objs.len() as f64;
        let (var95, cvar95) = compute_cvar(&objs, 0.95);
        (Some(mn), Some(mx), Some(mean), Some(var95), Some(cvar95))
    } else {
        (None, None, None, None, None)
    };

    SweepSummary {
        total_scenarios: results.len(),
        optimal_count,
        infeasible_count,
        error_count,
        wall_time_ms,
        total_cpu_time_ms,
        parallel_speedup: if wall_time_ms > 1e-6 {
            total_cpu_time_ms / wall_time_ms
        } else {
            1.0
        },
        obj_min,
        obj_max,
        obj_mean,
        obj_var_95,
        obj_cvar_95,
        results,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HpcJobSpec {
    pub job_name: String,
    pub backend: HpcBackend,
    pub model_file: String,
    pub solver: String,
    pub nodes: usize,
    pub cpus_per_task: usize,
    pub memory_gb: usize,
    pub walltime: String,
    pub scenarios_file: Option<String>,
    pub container_image: String,
}

impl Default for HpcJobSpec {
    fn default() -> Self {
        Self {
            job_name: "firma-industrial-opt".to_string(),
            backend: HpcBackend::Slurm,
            model_file: "model.frm".to_string(),
            solver: "auto".to_string(),
            nodes: 4,
            cpus_per_task: 16,
            memory_gb: 64,
            walltime: "02:00:00".to_string(),
            scenarios_file: None,
            container_image: "ghcr.io/firma-opt/firma-engine:0.3.0".to_string(),
        }
    }
}

/// Generates production-ready HPC cluster scripts (Slurm `sbatch`, PBS `qsub`, or Kubernetes `IndexedJob`).
pub fn generate_hpc_manifest(spec: &HpcJobSpec) -> String {
    let run_cmd = match &spec.scenarios_file {
        Some(sc) => format!(
            "firmac sweep {} --scenarios {} --solver {}",
            spec.model_file, sc, spec.solver
        ),
        None => format!("firmac run {} --solver {}", spec.model_file, spec.solver),
    };

    match spec.backend {
        HpcBackend::Slurm => format!(
            "#!/bin/bash\n\
#SBATCH --job-name={}\n\
#SBATCH --nodes={}\n\
#SBATCH --ntasks-per-node=1\n\
#SBATCH --cpus-per-task={}\n\
#SBATCH --mem={}G\n\
#SBATCH --time={}\n\
#SBATCH --output=firma_%j.out\n\
#SBATCH --error=firma_%j.err\n\n\
export FIRMA_THREADS=$SLURM_CPUS_PER_TASK\n\
export OMP_NUM_THREADS=$SLURM_CPUS_PER_TASK\n\n\
srun {run_cmd}\n",
            spec.job_name, spec.nodes, spec.cpus_per_task, spec.memory_gb, spec.walltime
        ),
        HpcBackend::PbsTorque => format!(
            "#!/bin/bash\n\
#PBS -N {}\n\
#PBS -l select={}:ncpus={}:mem={}gb\n\
#PBS -l walltime={}\n\
#PBS -j oe\n\n\
cd $PBS_O_WORKDIR\n\
export FIRMA_THREADS={}\n\n\
{run_cmd}\n",
            spec.job_name, spec.nodes, spec.cpus_per_task, spec.memory_gb, spec.walltime, spec.cpus_per_task
        ),
        HpcBackend::Kubernetes => format!(
            "apiVersion: batch/v1\n\
kind: Job\n\
metadata:\n\
  name: {}\n\
spec:\n\
  completionMode: Indexed\n\
  completions: {}\n\
  parallelism: {}\n\
  template:\n\
    spec:\n\
      restartPolicy: OnFailure\n\
      containers:\n\
        - name: firma-worker\n\
          image: {}\n\
          env:\n\
            - name: FIRMA_THREADS\n\
              value: \"{}\"\n\
          resources:\n\
            requests:\n\
              cpu: \"{}\"\n\
              memory: \"{}Gi\"\n\
          command: [\"sh\", \"-c\", \"{run_cmd}\"]\n",
            spec.job_name,
            spec.nodes,
            spec.nodes,
            spec.container_image,
            spec.cpus_per_task,
            spec.cpus_per_task,
            spec.memory_gb
        ),
        HpcBackend::LocalRayon => format!(
            "# Local multi-core Rayon execution\nFIRMA_THREADS={} {run_cmd}\n",
            spec.cpus_per_task
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parallel_hypercube_sweep_solves_all_scenarios() {
        let src = r#"
model Dispatch
params
  demand = 50
vars
  x >= 0, <= 200
minimize Cost: 10 * x
subject to
  D: x >= demand
end
solve Dispatch
"#;
        let scenarios: Vec<HashMap<String, f64>> = [30.0, 50.0, 70.0, 90.0]
            .into_iter()
            .map(|d| {
                let mut m = HashMap::new();
                m.insert("demand".into(), d);
                m
            })
            .collect();
        let sum = run_hypercube_sweep(&SweepRequest {
            model_source: src.into(),
            solver: "FIRMA_Native".into(),
            scenarios,
            robust_config: None,
        });
        assert_eq!(sum.total_scenarios, 4);
        assert_eq!(sum.optimal_count, 4);
        assert!((sum.obj_min.unwrap() - 300.0).abs() < 1e-6);
        assert!((sum.obj_max.unwrap() - 900.0).abs() < 1e-6);
    }

    #[test]
    fn slurm_and_k8s_manifests_render() {
        let slurm = generate_hpc_manifest(&HpcJobSpec::default());
        assert!(slurm.contains("#SBATCH --nodes=4"));
        let k8s = generate_hpc_manifest(&HpcJobSpec {
            backend: HpcBackend::Kubernetes,
            ..Default::default()
        });
        assert!(k8s.contains("completionMode: Indexed"));
    }
}
