//! FIRMA Online Optimization Engine HTTP/1.1 Server
//! Zero-dependency pure-Rust REST + CORS + Web Console + Digital Twin Hub + HPC + MCP Server.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use firma_data::StreamEvent;
use firma_fosi::{discover_all_solvers, solve_with_fosi, BridgeConfig, SolveResponse};
use firma_ir::{compile_program, CompileContext};
use firma_syntax::parse_firma;
use firma_uncertainty::{
    denoise_series, generate_scenarios, reformulate_robust, DenoiseConfig, RobustConfig,
    ScenarioConfig,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ai_mcp::{handle_mcp_jsonrpc, validate_model_source};
use crate::digital_twin::{DigitalTwinHub, TwinRegistration};
use crate::hpc::{generate_hpc_manifest, run_hypercube_sweep, HpcJobSpec, SweepRequest, WorkerNode};
use crate::param_patch::apply_param_overrides;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineConfig {
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub api_key: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8080,
            api_key: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum JobStatus {
    Queued,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub job_id: String,
    pub namespace: String,
    pub solver: String,
    pub status: JobStatus,
    pub submitted_at_ms: u64,
    pub completed_at_ms: Option<u64>,
    pub result: Option<SolveResponse>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredModel {
    pub name: String,
    pub version: u64,
    pub namespace: String,
    pub source: String,
    pub updated_at_ms: u64,
}

#[derive(Default)]
pub struct EngineState {
    pub twins: Mutex<DigitalTwinHub>,
    pub jobs: Mutex<HashMap<String, JobRecord>>,
    pub models: Mutex<HashMap<String, StoredModel>>,
    pub workers: Mutex<HashMap<String, WorkerNode>>,
    next_job_seq: AtomicU64,
}

impl EngineState {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn next_job_id(&self) -> String {
        let seq = self.next_job_seq.fetch_add(1, Ordering::Relaxed) + 1;
        format!("job-{seq:06}")
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Deserialize)]
struct SolveRequest {
    model_source: String,
    #[serde(default = "default_auto")]
    solver: String,
    #[serde(default)]
    namespace: Option<String>,
    #[serde(default)]
    param_overrides: HashMap<String, f64>,
    #[serde(default)]
    robust_config: Option<RobustConfig>,
}

fn default_auto() -> String {
    "auto".to_string()
}

fn execute_solve(req: &SolveRequest) -> Result<(SolveResponse, Option<Value>), String> {
    let patched = apply_param_overrides(&req.model_source, &req.param_overrides);
    let prog = parse_firma(&patched).map_err(|e| format!("Parse error: {e}"))?;
    let mut model =
        compile_program(&prog, CompileContext::default()).map_err(|e| format!("Compile error: {e}"))?;

    let mut robust_report = None;
    if let Some(rc) = &req.robust_config {
        let (rm, rep) = reformulate_robust(&model, rc);
        model = rm;
        robust_report = Some(serde_json::to_value(rep).unwrap_or(Value::Null));
    }

    let bridge = BridgeConfig {
        enable_outer_approximation: true,
        ..Default::default()
    };
    let resp = solve_with_fosi(&model, &req.solver, &bridge);
    Ok((resp, robust_report))
}

/// Starts the blocking FIRMA Online Optimization Engine HTTP server.
pub fn serve_online_engine(cfg: EngineConfig) -> Result<(), String> {
    let addr = format!("{}:{}", cfg.host, cfg.port);
    let listener = TcpListener::bind(&addr)
        .map_err(|e| format!("Failed to bind FIRMA Engine to {addr}: {e}"))?;
    let state = EngineState::new();
    let api_key = cfg.api_key.clone();

    println!("FIRMA Online Optimization Engine v0.3.0 listening on http://{addr}");
    println!("  Dashboard : http://{addr}/");
    println!("  REST API  : http://{addr}/api/v1/health | /solvers | /solve | /jobs | /twins | /sweep");
    println!("  MCP / AI  : http://{addr}/api/v1/mcp | /api/v1/ai/validate");

    for stream_res in listener.incoming() {
        let Ok(stream) = stream_res else {
            continue;
        };
        let st = Arc::clone(&state);
        let key = api_key.clone();
        let _ = std::thread::Builder::new()
            .name("firma-http".into())
            .stack_size(64 * 1024 * 1024)
            .spawn(move || {
                handle_connection(stream, st, key.as_deref());
            });
    }
    Ok(())
}

fn handle_connection(mut stream: TcpStream, state: Arc<EngineState>, api_key: Option<&str>) {
    let mut reader = BufReader::new(match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    });

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let parts: Vec<&str> = req_line.split_whitespace().collect();
    if parts.len() < 2 {
        return;
    }
    let method = parts[0];
    let raw_path = parts[1];
    let path = raw_path.split('?').next().unwrap_or(raw_path);

    let mut content_length = 0usize;
    let mut auth_header: Option<String> = None;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            if kl == "content-length" {
                content_length = v.trim().parse().unwrap_or(0);
            } else if kl == "x-api-key" || kl == "authorization" {
                auth_header = Some(v.trim().to_string());
            }
        }
    }

    if method == "OPTIONS" {
        write_response(&mut stream, "204 No Content", "text/plain", "");
        return;
    }

    if let Some(expected) = api_key {
        if path.starts_with("/api/") && path != "/api/v1/health" {
            let ok = auth_header
                .as_deref()
                .map(|h| h == expected || h == format!("Bearer {expected}"))
                .unwrap_or(false);
            if !ok {
                write_json(
                    &mut stream,
                    "401 Unauthorized",
                    &json!({"error": "Invalid or missing API key"}),
                );
                return;
            }
        }
    }

    let mut body_bytes = vec![0u8; content_length.min(32 * 1024 * 1024)];
    if content_length > 0 && reader.read_exact(&mut body_bytes).is_err() {
        write_json(&mut stream, "400 Bad Request", &json!({"error": "Truncated request body"}));
        return;
    }
    let body = String::from_utf8_lossy(&body_bytes);

    route_request(&mut stream, method, path, &body, &state);
}

pub fn route_request(
    stream: &mut TcpStream,
    method: &str,
    path: &str,
    body: &str,
    state: &Arc<EngineState>,
) {
    match (method, path) {
        ("GET", "/") => {
            write_response(stream, "200 OK", "text/html; charset=utf-8", DASHBOARD_HTML);
        }
        ("GET", "/api/v1/health") => {
            let n_twins = state.twins.lock().map(|t| t.list().len()).unwrap_or(0);
            let n_jobs = state.jobs.lock().map(|j| j.len()).unwrap_or(0);
            let n_workers = state.workers.lock().map(|w| w.len()).unwrap_or(0);
            let ready_solvers = discover_all_solvers().into_iter().filter(|s| s.available).count();
            write_json(
                stream,
                "200 OK",
                &json!({
                    "service": "FIRMA Online Optimization Engine",
                    "version": "0.3.0",
                    "status": "ok",
                    "cpu_threads": rayon::current_num_threads(),
                    "ready_solvers": ready_solvers,
                    "active_digital_twins": n_twins,
                    "total_jobs": n_jobs,
                    "hpc_workers": n_workers,
                }),
            );
        }
        ("GET", "/api/v1/solvers") => {
            let solvers = discover_all_solvers();
            write_json(stream, "200 OK", &json!({ "solvers": solvers }));
        }
        ("POST", "/api/v1/solve") => match serde_json::from_str::<SolveRequest>(body) {
            Ok(req) => match execute_solve(&req) {
                Ok((resp, robust_report)) => write_json(
                    stream,
                    "200 OK",
                    &json!({ "solution": resp, "robust_report": robust_report }),
                ),
                Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": e })),
            },
            Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
        },
        ("POST", "/api/v1/jobs") => match serde_json::from_str::<SolveRequest>(body) {
            Ok(req) => {
                let job_id = state.next_job_id();
                let rec = JobRecord {
                    job_id: job_id.clone(),
                    namespace: req.namespace.clone().unwrap_or_else(|| "default".into()),
                    solver: req.solver.clone(),
                    status: JobStatus::Queued,
                    submitted_at_ms: now_ms(),
                    completed_at_ms: None,
                    result: None,
                    error: None,
                };
                if let Ok(mut jobs) = state.jobs.lock() {
                    jobs.insert(job_id.clone(), rec.clone());
                }
                let st = Arc::clone(state);
                let jid = job_id.clone();
                let _ = std::thread::Builder::new()
                    .name(format!("firma-{jid}"))
                    .stack_size(256 * 1024 * 1024)
                    .spawn(move || {
                        if let Ok(mut jobs) = st.jobs.lock() {
                            if let Some(j) = jobs.get_mut(&jid) {
                                j.status = JobStatus::Running;
                            }
                        }
                        match execute_solve(&req) {
                            Ok((resp, _)) => {
                                if let Ok(mut jobs) = st.jobs.lock() {
                                    if let Some(j) = jobs.get_mut(&jid) {
                                        j.status = JobStatus::Completed;
                                        j.completed_at_ms = Some(now_ms());
                                        j.result = Some(resp);
                                    }
                                }
                            }
                            Err(e) => {
                                if let Ok(mut jobs) = st.jobs.lock() {
                                    if let Some(j) = jobs.get_mut(&jid) {
                                        j.status = JobStatus::Failed;
                                        j.completed_at_ms = Some(now_ms());
                                        j.error = Some(e);
                                    }
                                }
                            }
                        }
                    });
                write_json(stream, "202 Accepted", &json!(rec));
            }
            Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
        },
        ("GET", "/api/v1/jobs") => {
            let list: Vec<JobRecord> = state
                .jobs
                .lock()
                .map(|j| j.values().cloned().collect())
                .unwrap_or_default();
            write_json(stream, "200 OK", &json!({ "jobs": list }));
        }
        ("GET", p) if p.starts_with("/api/v1/jobs/") => {
            let jid = p.trim_start_matches("/api/v1/jobs/");
            let found = state.jobs.lock().ok().and_then(|j| j.get(jid).cloned());
            match found {
                Some(rec) => write_json(stream, "200 OK", &json!(rec)),
                None => write_json(stream, "404 Not Found", &json!({ "error": "Job not found" })),
            }
        }
        ("POST", "/api/v1/models") => {
            #[derive(Deserialize)]
            struct PutModel {
                name: String,
                #[serde(default = "default_ns")]
                namespace: String,
                source: String,
            }
            fn default_ns() -> String {
                "default".into()
            }
            match serde_json::from_str::<PutModel>(body) {
                Ok(pm) => {
                    let val = validate_model_source(&pm.source);
                    if !val.valid {
                        write_json(stream, "400 Bad Request", &json!({ "validation": val }));
                        return;
                    }
                    let key = format!("{}/{}", pm.namespace, pm.name);
                    let mut models = state.models.lock().unwrap();
                    let next_ver = models.get(&key).map(|m| m.version + 1).unwrap_or(1);
                    let stored = StoredModel {
                        name: pm.name,
                        version: next_ver,
                        namespace: pm.namespace,
                        source: pm.source,
                        updated_at_ms: now_ms(),
                    };
                    models.insert(key, stored.clone());
                    write_json(stream, "201 Created", &json!({ "model": stored, "validation": val }));
                }
                Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
            }
        }
        ("GET", "/api/v1/models") => {
            let list: Vec<StoredModel> = state
                .models
                .lock()
                .map(|m| m.values().cloned().collect())
                .unwrap_or_default();
            write_json(stream, "200 OK", &json!({ "models": list }));
        }
        ("POST", "/api/v1/twins") => match serde_json::from_str::<TwinRegistration>(body) {
            Ok(reg) => match state.twins.lock().unwrap().register(reg) {
                Ok(sum) => write_json(stream, "201 Created", &json!(sum)),
                Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": e })),
            },
            Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
        },
        ("GET", "/api/v1/twins") => {
            let list = state.twins.lock().unwrap().list();
            write_json(stream, "200 OK", &json!({ "twins": list }));
        }
        ("POST", p) if p.starts_with("/api/v1/twins/") && p.ends_with("/telemetry") => {
            let id = p
                .trim_start_matches("/api/v1/twins/")
                .trim_end_matches("/telemetry");
            match serde_json::from_str::<StreamEvent>(body) {
                Ok(ev) => match state.twins.lock().unwrap().process_telemetry(id, ev) {
                    Ok(res) => write_json(stream, "200 OK", &json!(res)),
                    Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": e })),
                },
                Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
            }
        }
        ("GET", p) if p.starts_with("/api/v1/twins/") && p.ends_with("/setpoints") => {
            let id = p
                .trim_start_matches("/api/v1/twins/")
                .trim_end_matches("/setpoints");
            let hub = state.twins.lock().unwrap();
            match hub.last_result(id) {
                Some(res) => write_json(stream, "200 OK", &json!(res)),
                None => write_json(stream, "404 Not Found", &json!({ "error": "No setpoints yet for twin" })),
            }
        }
        ("POST", "/api/v1/sweep") => match serde_json::from_str::<SweepRequest>(body) {
            Ok(req) => {
                let sum = run_hypercube_sweep(&req);
                write_json(stream, "200 OK", &json!(sum));
            }
            Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
        },
        ("POST", "/api/v1/hpc/manifest") => match serde_json::from_str::<HpcJobSpec>(body) {
            Ok(spec) => {
                let script = generate_hpc_manifest(&spec);
                write_json(stream, "200 OK", &json!({ "backend": spec.backend, "manifest": script }));
            }
            Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
        },
        ("POST", "/api/v1/hpc/workers") => match serde_json::from_str::<WorkerNode>(body) {
            Ok(node) => {
                state.workers.lock().unwrap().insert(node.worker_id.clone(), node.clone());
                write_json(stream, "201 Created", &json!(node));
            }
            Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
        },
        ("GET", "/api/v1/hpc/workers") => {
            let list: Vec<WorkerNode> = state
                .workers
                .lock()
                .map(|w| w.values().cloned().collect())
                .unwrap_or_default();
            write_json(stream, "200 OK", &json!({ "workers": list }));
        }
        ("POST", "/api/v1/denoise") => {
            #[derive(Deserialize)]
            struct DenoiseReq {
                series: Vec<f64>,
                #[serde(default)]
                config: DenoiseConfig,
            }
            match serde_json::from_str::<DenoiseReq>(body) {
                Ok(req) => {
                    let rep = denoise_series(&req.series, &req.config);
                    write_json(stream, "200 OK", &json!(rep));
                }
                Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
            }
        }
        ("POST", "/api/v1/scenarios") => {
            #[derive(Deserialize)]
            struct ScenReq {
                parameter_names: Vec<String>,
                means: Vec<f64>,
                stds: Vec<f64>,
                #[serde(default)]
                config: ScenarioConfig,
            }
            match serde_json::from_str::<ScenReq>(body) {
                Ok(req) => {
                    let set = generate_scenarios(req.parameter_names, &req.means, &req.stds, None, &req.config);
                    write_json(stream, "200 OK", &json!(set));
                }
                Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
            }
        }
        ("POST", "/api/v1/ai/validate") => {
            #[derive(Deserialize)]
            struct ValReq {
                source: String,
            }
            match serde_json::from_str::<ValReq>(body) {
                Ok(req) => {
                    let rep = validate_model_source(&req.source);
                    write_json(stream, "200 OK", &json!(rep));
                }
                Err(e) => write_json(stream, "400 Bad Request", &json!({ "error": format!("Invalid JSON: {e}") })),
            }
        }
        ("POST", "/api/v1/mcp") => match serde_json::from_str::<Value>(body) {
            Ok(req) => {
                let resp = handle_mcp_jsonrpc(&req);
                write_json(stream, "200 OK", &resp);
            }
            Err(e) => write_json(
                stream,
                "400 Bad Request",
                &json!({"jsonrpc":"2.0","error":{"code":-32700,"message":format!("Parse error: {e}")}}),
            ),
        },
        _ => write_json(
            stream,
            "404 Not Found",
            &json!({ "error": format!("Route not found: {method} {path}") }),
        ),
    }
}

fn write_json(stream: &mut TcpStream, status: &str, val: &Value) {
    let body = serde_json::to_string_pretty(val).unwrap_or_else(|_| "{}".to_string());
    write_response(stream, status, "application/json", &body);
}

fn write_response(stream: &mut TcpStream, status: &str, content_type: &str, body: &str) {
    let header = format!(
        "HTTP/1.1 {status}\r\n\
Content-Type: {content_type}\r\n\
Content-Length: {}\r\n\
Access-Control-Allow-Origin: *\r\n\
Access-Control-Allow-Methods: GET, POST, PUT, DELETE, OPTIONS\r\n\
Access-Control-Allow-Headers: Content-Type, Authorization, X-API-Key\r\n\
Connection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(header.as_bytes());
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

const DASHBOARD_HTML: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8"/>
<title>FIRMA Online Optimization Engine & Digital Twin Hub</title>
<style>
  body { font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, sans-serif; background:#0b1020; color:#e6edf7; margin:0; padding:24px; }
  h1 { margin:0 0 6px; font-size:22px; color:#7dd3fc; }
  .sub { color:#94a3b8; font-size:13px; margin-bottom:20px; }
  .grid { display:grid; grid-template-columns: repeat(auto-fit, minmax(340px, 1fr)); gap:16px; }
  .card { background:#131b31; border:1px solid #243252; border-radius:10px; padding:16px; }
  .card h2 { margin:0 0 10px; font-size:15px; color:#38bdf8; }
  textarea { width:100%; height:150px; background:#090d1a; color:#e2e8f0; border:1px solid #334155; border-radius:6px; padding:8px; font-family:Consolas, monospace; font-size:12px; box-sizing:border-box; }
  button { background:#0284c7; color:white; border:none; border-radius:6px; padding:8px 14px; cursor:pointer; font-weight:600; margin-top:8px; }
  button:hover { background:#0369a1; }
  pre { background:#090d1a; border:1px solid #1e293b; border-radius:6px; padding:10px; font-size:12px; overflow:auto; max-height:240px; }
  .badge { display:inline-block; padding:2px 8px; border-radius:999px; font-size:11px; margin-right:6px; background:#1e293b; }
  .ok { background:#065f46; color:#a7f3d0; }
</style>
</head>
<body>
  <h1>FIRMA Online Optimization Engine v0.3.0</h1>
  <div class="sub">Industrial Cloud Service &bull; Digital Twin Hub &bull; HPC Hypercube &bull; Uncertainty &amp; Robust Optimization &bull; MCP / AI Grounded Verification</div>
  <div class="grid">
    <div class="card">
      <h2>Engine &amp; Linked Solvers</h2>
      <div id="health">Loading...</div>
      <pre id="solvers">Loading solvers...</pre>
    </div>
    <div class="card">
      <h2>Online Optimization &amp; Robust Solve</h2>
      <textarea id="model">model Microgrid
params
  demand = 85
vars
  g1 >= 0, <= 100
  g2 >= 0, <= 100
minimize Cost: 22 * g1 + 48 * g2
subject to
  Balance: g1 + g2 >= demand
end
solve Microgrid</textarea>
      <div>
        <button onclick="runSolve(false)">Solve Nominal</button>
        <button onclick="runSolve(true)">Solve Robust (Bertsimas-Sim &Gamma;=1.5, &delta;=5%)</button>
      </div>
      <pre id="solveOut">Click Solve to run on FIRMA Engine...</pre>
    </div>
  </div>
<script>
async function refresh() {
  const h = await fetch('/api/v1/health').then(r=>r.json());
  document.getElementById('health').innerHTML =
    `<span class="badge ok">${h.status.toUpperCase()}</span>` +
    `<span class="badge">Threads: ${h.cpu_threads}</span>` +
    `<span class="badge">Ready Solvers: ${h.ready_solvers}</span>` +
    `<span class="badge">Digital Twins: ${h.active_digital_twins}</span>`;
  const s = await fetch('/api/v1/solvers').then(r=>r.json());
  document.getElementById('solvers').textContent = s.solvers.map(x =>
    `[${x.available ? 'READY   ' : 'UNLINKED'}] ${x.id.padEnd(13)} | ${x.kind.padEnd(16)} | ${x.supported_classes.join(', ')}`
  ).join('\n');
}
async function runSolve(robust) {
  const body = { model_source: document.getElementById('model').value, solver: 'auto' };
  if (robust) body.robust_config = { uncertainty_set: 'Budgeted', relative_perturbation: 0.05, rhs_perturbation: 0.03, gamma: 1.5, ellipsoid_radius: 1.5, risk_epsilon: 0.05 };
  const res = await fetch('/api/v1/solve', { method:'POST', headers:{'Content-Type':'application/json'}, body: JSON.stringify(body) }).then(r=>r.json());
  document.getElementById('solveOut').textContent = JSON.stringify(res, null, 2);
}
refresh();
</script>
</body>
</html>
"#;
