//! Closed-Loop Digital Twin & Industrial Hub Real-Time Optimization (RTO / MPC)
//!
//! Pipeline per telemetry event:
//!   Sensor/Hub Telemetry -> StreamPipeline (Hampel + Kalman Denoising)
//!   -> Parameter Hot-Patch -> Optional Robust/DRO Reformulation
//!   -> FOSI Solve -> Safety-Bounds & Slew-Rate Clamping -> Actuate / Webhook Push.

use std::collections::HashMap;
use std::io::Write;
use std::net::TcpStream;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use firma_data::{StreamEvent, StreamPipeline, StreamWindowConfig, WindowSnapshot};
use firma_fosi::{solve_with_fosi, BridgeConfig, SolveStatus};
use firma_ir::{compile_program, CompileContext};
use firma_syntax::parse_firma;
use firma_uncertainty::{reformulate_robust, RobustConfig};
use serde::{Deserialize, Serialize};

use crate::param_patch::apply_param_overrides;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SafetyBound {
    pub min: f64,
    pub max: f64,
    /// Optional max change per optimization cycle (ramp/slew rate limit).
    #[serde(default)]
    pub max_slew_rate: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwinRegistration {
    pub id: String,
    pub name: String,
    pub model_source: String,
    #[serde(default = "default_auto_solver")]
    pub solver: String,
    #[serde(default)]
    pub stream_config: StreamWindowConfig,
    #[serde(default)]
    pub robust_config: Option<RobustConfig>,
    /// Safety bounds applied to optimal control variables before pushing to physical/twin hub.
    #[serde(default)]
    pub safety_bounds: HashMap<String, SafetyBound>,
    /// Optional HTTP webhook URL (e.g. Digital Twin hub / SCADA REST gateway) to push setpoints.
    #[serde(default)]
    pub webhook_url: Option<String>,
}

fn default_auto_solver() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwinCycleResult {
    pub twin_id: String,
    pub cycle: u64,
    pub timestamp_ms: u64,
    pub solve_status: SolveStatus,
    pub solver_used: String,
    pub objective: Option<f64>,
    pub solve_time_ms: f64,
    pub fallback_used: bool,
    pub safety_clamped_vars: Vec<String>,
    pub setpoints: HashMap<String, f64>,
    pub stream_snapshot: WindowSnapshot,
    pub webhook_dispatched: bool,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TwinStateSummary {
    pub id: String,
    pub name: String,
    pub solver: String,
    pub cycles_completed: u64,
    pub last_status: Option<SolveStatus>,
    pub last_objective: Option<f64>,
    pub last_setpoints: HashMap<String, f64>,
    pub webhook_url: Option<String>,
}

struct TwinRuntime {
    reg: TwinRegistration,
    pipeline: StreamPipeline,
    cycles: u64,
    last_safe_setpoints: HashMap<String, f64>,
    last_result: Option<TwinCycleResult>,
    history: Vec<TwinCycleResult>,
}

/// Manages active Digital Twin instances and their closed-loop online optimization state.
#[derive(Default)]
pub struct DigitalTwinHub {
    twins: HashMap<String, TwinRuntime>,
}

impl DigitalTwinHub {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, reg: TwinRegistration) -> Result<TwinStateSummary, String> {
        // Validate syntax upfront
        parse_firma(&reg.model_source).map_err(|e| format!("Invalid FIRMA model for twin '{}': {e}", reg.id))?;
        let id = reg.id.clone();
        let pipeline = StreamPipeline::new(reg.stream_config.clone());
        let summary = TwinStateSummary {
            id: reg.id.clone(),
            name: reg.name.clone(),
            solver: reg.solver.clone(),
            cycles_completed: 0,
            last_status: None,
            last_objective: None,
            last_setpoints: HashMap::new(),
            webhook_url: reg.webhook_url.clone(),
        };
        self.twins.insert(
            id,
            TwinRuntime {
                reg,
                pipeline,
                cycles: 0,
                last_safe_setpoints: HashMap::new(),
                last_result: None,
                history: Vec::new(),
            },
        );
        Ok(summary)
    }

    pub fn list(&self) -> Vec<TwinStateSummary> {
        let mut out: Vec<TwinStateSummary> = self
            .twins
            .values()
            .map(|rt| TwinStateSummary {
                id: rt.reg.id.clone(),
                name: rt.reg.name.clone(),
                solver: rt.reg.solver.clone(),
                cycles_completed: rt.cycles,
                last_status: rt.last_result.as_ref().map(|r| r.solve_status),
                last_objective: rt.last_result.as_ref().and_then(|r| r.objective),
                last_setpoints: rt.last_safe_setpoints.clone(),
                webhook_url: rt.reg.webhook_url.clone(),
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    pub fn last_result(&self, twin_id: &str) -> Option<&TwinCycleResult> {
        self.twins.get(twin_id).and_then(|rt| rt.last_result.as_ref())
    }

    pub fn history(&self, twin_id: &str) -> Option<&[TwinCycleResult]> {
        self.twins.get(twin_id).map(|rt| rt.history.as_slice())
    }

    /// Executes one full closed-loop online optimization cycle for a Digital Twin.
    pub fn process_telemetry(
        &mut self,
        twin_id: &str,
        event: StreamEvent,
    ) -> Result<TwinCycleResult, String> {
        let rt = self
            .twins
            .get_mut(twin_id)
            .ok_or_else(|| format!("Digital Twin '{twin_id}' is not registered"))?;

        let t0 = Instant::now();
        rt.cycles += 1;
        let snap = rt.pipeline.ingest(event);

        // 1. Hot-patch denoised parameters into the FIRMA model
        let patched_src = apply_param_overrides(&rt.reg.model_source, &snap.denoised_params);
        let prog = parse_firma(&patched_src).map_err(|e| format!("Parse error after telemetry patch: {e}"))?;
        let mut model = compile_program(&prog, CompileContext::default())
            .map_err(|e| format!("Compile error after telemetry patch: {e}"))?;

        let mut notes = Vec::new();
        if snap.outliers_rejected_total > 0 {
            notes.push(format!(
                "Stream filter rejected {} outlier spike(s)",
                snap.outliers_rejected_total
            ));
        }

        // 2. Apply Robust/DRO reformulation if enabled on the twin
        if let Some(rob_cfg) = &rt.reg.robust_config {
            let (rob_model, rob_rep) = reformulate_robust(&model, rob_cfg);
            notes.extend(rob_rep.notes);
            model = rob_model;
        }

        // 3. Solve with FOSI
        let bridge_cfg = BridgeConfig {
            enable_outer_approximation: true,
            ..Default::default()
        };
        let resp = solve_with_fosi(&model, &rt.reg.solver, &bridge_cfg);

        // 4. Safety bounds, slew-rate clamping & fallback
        let mut fallback_used = false;
        let mut safety_clamped_vars = Vec::new();
        let mut setpoints = HashMap::new();

        if matches!(resp.status, SolveStatus::Optimal | SolveStatus::Suboptimal) {
            for vs in &resp.var_solutions {
                if vs.name.starts_with("__rob_") {
                    continue;
                }
                let mut val = vs.value;
                if let Some(bound) = rt.reg.safety_bounds.get(&vs.name) {
                    let clamped = val.clamp(bound.min, bound.max);
                    if (clamped - val).abs() > 1e-12 {
                        safety_clamped_vars.push(vs.name.clone());
                        val = clamped;
                    }
                    if let Some(max_slew) = bound.max_slew_rate {
                        if let Some(&prev) = rt.last_safe_setpoints.get(&vs.name) {
                            let lo = prev - max_slew;
                            let hi = prev + max_slew;
                            let slewed = val.clamp(lo, hi);
                            if (slewed - val).abs() > 1e-12 {
                                safety_clamped_vars.push(format!("{}(slew)", vs.name));
                                val = slewed;
                            }
                        }
                    }
                }
                setpoints.insert(vs.name.clone(), val);
            }
            rt.last_safe_setpoints = setpoints.clone();
        } else {
            fallback_used = true;
            setpoints = rt.last_safe_setpoints.clone();
            notes.push(format!(
                "Solver returned {:?}; holding last safe setpoints ({} vars).",
                resp.status,
                setpoints.len()
            ));
        }

        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);

        let mut cycle_res = TwinCycleResult {
            twin_id: twin_id.to_string(),
            cycle: rt.cycles,
            timestamp_ms: now_ms,
            solve_status: resp.status,
            solver_used: resp.solver_used,
            objective: resp.objective,
            solve_time_ms: t0.elapsed().as_secs_f64() * 1000.0,
            fallback_used,
            safety_clamped_vars,
            setpoints,
            stream_snapshot: snap,
            webhook_dispatched: false,
            notes,
        };

        // 5. Optional best-effort webhook push to external Digital Twin hub
        if let Some(url) = &rt.reg.webhook_url {
            if !url.trim().is_empty() {
                cycle_res.webhook_dispatched = push_webhook_best_effort(url, &cycle_res);
            }
        }

        rt.last_result = Some(cycle_res.clone());
        rt.history.push(cycle_res.clone());
        if rt.history.len() > 256 {
            rt.history.remove(0);
        }
        Ok(cycle_res)
    }
}

fn push_webhook_best_effort(url: &str, payload: &TwinCycleResult) -> bool {
    let stripped = url
        .strip_prefix("http://")
        .unwrap_or(url);
    let (host_port, path) = match stripped.find('/') {
        Some(pos) => (&stripped[..pos], &stripped[pos..]),
        None => (stripped, "/"),
    };
    let addr = if host_port.contains(':') {
        host_port.to_string()
    } else {
        format!("{host_port}:80")
    };
    let Ok(mut stream) = TcpStream::connect(&addr) else {
        return false;
    };
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    let body = serde_json::to_string(payload).unwrap_or_default();
    let req = format!(
        "POST {path} HTTP/1.1\r\nHost: {host_port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    stream.write_all(req.as_bytes()).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digital_twin_closed_loop_denoises_and_solves() {
        let mut hub = DigitalTwinHub::new();
        let src = r#"
model Microgrid
params
  demand = 50
vars
  gen1 >= 0, <= 100
  gen2 >= 0, <= 100
minimize Cost: 20 * gen1 + 45 * gen2
subject to
  Bal: gen1 + gen2 >= demand
end
solve Microgrid
"#;
        hub.register(TwinRegistration {
            id: "mg-01".into(),
            name: "Plant Microgrid Twin".into(),
            model_source: src.into(),
            solver: "FIRMA_Native".into(),
            stream_config: StreamWindowConfig::default(),
            robust_config: None,
            safety_bounds: HashMap::new(),
            webhook_url: None,
        })
        .unwrap();

        let mut vals = HashMap::new();
        vals.insert("demand".into(), 65.0);
        let res = hub
            .process_telemetry(
                "mg-01",
                StreamEvent {
                    timestamp_ms: 1000,
                    values: vals,
                    source: Some("pmu-1".into()),
                },
            )
            .unwrap();
        assert_eq!(res.solve_status, SolveStatus::Optimal);
        assert!((res.setpoints["gen1"] - 65.0).abs() < 1e-4);
    }
}
