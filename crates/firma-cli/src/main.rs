//! FIRMA CLI (`firmac`) — Fast Optimization in Rust for Mathematics and Algebra
//! Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

use std::collections::HashMap;
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use firma_data::{aggregate_csv_stream, aggregate_ndjson_stream, StreamEvent, StreamWindowConfig};
use firma_engine::{
    generate_hpc_manifest, run_hypercube_sweep, serve_online_engine, DigitalTwinHub, EngineConfig,
    HpcBackend, HpcJobSpec, SweepRequest, TwinRegistration,
};
use firma_fosi::{
    discover_all_solvers, probe_commercial_plugin, solve_with_fosi, BridgeConfig, CommercialVendor,
    SolveStatus,
};
use firma_ir::{
    compile_cross_model_plots, compile_model, compile_program, export_lp, export_mps,
    load_program_file, plots_to_html, write_plots_csv, CompileContext, SolvedModelSnapshot,
};
use firma_syntax::{format_source, migrate, parse_firma, render_latex};
use firma_uncertainty::{reformulate_robust, RobustConfig, ScenarioGenerator, UncertaintySet};

#[global_allocator]
static GLOBAL: firma_ir::alloc::FirmaAlloc = firma_ir::alloc::FirmaAlloc;

#[derive(Parser)]
#[command(
    name = "firmac",
    version = "0.3.0",
    about = "FIRMA — Fast Optimization in Rust for Mathematics and Algebra (Industrial Cloud, Digital Twin & HPC Platform)\nDeveloper: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Compile and solve a .frm model
    Run {
        file: PathBuf,
        /// Solver id (HiGHS, Ipopt, ...) or `auto`; overrides `solve ... with X;`
        #[arg(short, long)]
        solver: Option<String>,
        /// Pre-solve block decomposition mode for Ipopt: `auto` (default, convex-only / GAMS-consistent), `off`, or `force`
        #[arg(long, value_name = "MODE")]
        decompose: Option<String>,
        #[arg(long, default_value_t = false)]
        outer_approx: bool,
        /// Write the model's `plot` charts to this HTML file (includes Download CSV buttons)
        #[arg(long, value_name = "FILE.html")]
        plots: Option<PathBuf>,
        /// Also export each `plot` chart's data as a `.csv` file into this directory (for Python, MATLAB, etc.)
        #[arg(long, value_name = "DIR")]
        plots_csv: Option<PathBuf>,
        /// Append one CSV line with the timings and the result to this file (for benchmarks):
        /// file,parse_ms,compile_ms,solve_ms,status,objective,iterations,vars,constraints,peak_mb
        #[arg(long, value_name = "FILE.csv")]
        report: Option<PathBuf>,
    },
    /// Render a .frm model to LaTeX
    Latex { file: PathBuf },
    /// Export a .frm model to CPLEX .LP or .MPS
    Export {
        file: PathBuf,
        #[arg(short, long, default_value = "lp")]
        format: String,
    },
    /// List all discovered native, open-source, and commercial plugin solvers
    Solvers,
    /// Convert FIRMA 1 and FIRMA 2 files to the current syntax (`model ... sets / params / vars / minimize / subject to ... end`)
    Migrate {
        /// One or more .frm files
        files: Vec<PathBuf>,
        /// Rewrite the files in place (a copy of each original is kept as FILE.frm1)
        #[arg(short, long, default_value_t = false)]
        write: bool,
    },
    /// Parse and compile a model and report the time of each phase and the model size
    Check {
        file: PathBuf,
        /// Repeat the measurement in one process and report the median run
        #[arg(long, default_value_t = 1)]
        repeat: usize,
        /// One CSV line: file,parse_ms,compile_ms,vars,constraints,nnz,class
        #[arg(long, default_value_t = false)]
        csv: bool,
    },
    /// Re-print FIRMA files in the standard layout
    Fmt {
        files: Vec<PathBuf>,
        /// Rewrite the files in place
        #[arg(short, long, default_value_t = false)]
        write: bool,
    },
    /// Probe a commercial solver shared library (.dll / .so / .dylib) via Rust libloading
    ProbePlugin {
        vendor: String,
        dll_path: String,
    },
    /// Launch the FIRMA Online Optimization Engine, Digital Twin Hub, HPC & MCP HTTP server
    Serve {
        #[arg(long, default_value = "127.0.0.1")]
        host: String,
        #[arg(long, default_value_t = 8080)]
        port: u16,
        /// Optional API key required in X-API-Key or Authorization: Bearer <key>
        #[arg(long)]
        api_key: Option<String>,
    },
    /// Solve a .frm model under parameter uncertainty (Box, Budgeted, Ellipsoidal, Chance, DRO)
    Robust {
        file: PathBuf,
        /// Uncertainty set: box, budgeted, ellipsoidal, chance, dro
        #[arg(long, default_value = "budgeted")]
        set: String,
        /// Relative coefficient perturbation δ (e.g. 0.05 = ±5%)
        #[arg(long, default_value_t = 0.05)]
        delta: f64,
        /// Relative RHS perturbation (e.g. 0.02 = ±2%)
        #[arg(long, default_value_t = 0.02)]
        rhs_delta: f64,
        /// Bertsimas-Sim budget Γ
        #[arg(long, default_value_t = 2.0)]
        gamma: f64,
        /// Ellipsoidal protection radius Ω
        #[arg(long, default_value_t = 1.5)]
        radius: f64,
        /// Violation risk ε for chance/DRO constraints
        #[arg(long, default_value_t = 0.05)]
        epsilon: f64,
        #[arg(short, long, default_value = "auto")]
        solver: String,
    },
    /// Run a parallel multi-core HPC Hypercube scenario sweep from a JSON array of parameter maps
    Sweep {
        file: PathBuf,
        #[arg(long)]
        scenarios: PathBuf,
        #[arg(short, long, default_value = "auto")]
        solver: String,
    },
    /// Generate an HPC cluster job manifest (slurm, pbs, k8s, local)
    HpcManifest {
        file: PathBuf,
        #[arg(long, default_value = "slurm")]
        backend: String,
        #[arg(long, default_value_t = 4)]
        nodes: usize,
        #[arg(long, default_value_t = 16)]
        cpus: usize,
        #[arg(long, default_value_t = 64)]
        mem_gb: usize,
        #[arg(short, long, default_value = "auto")]
        solver: String,
    },
    /// Stream and aggregate a Big Data CSV/TSV/NDJSON file with O(1) memory
    Bigdata {
        file: PathBuf,
        #[arg(long)]
        group_by: Option<String>,
        /// Comma-separated numeric columns to aggregate
        #[arg(long)]
        cols: Option<String>,
    },
    /// Simulate closed-loop Digital Twin online optimization with noisy sensor streams & Kalman denoising
    TwinSim {
        file: PathBuf,
        /// Scalar parameter name in the .frm model driven by live telemetry
        #[arg(long)]
        param: String,
        #[arg(long)]
        nominal: f64,
        /// Sensor noise standard deviation
        #[arg(long, default_value_t = 3.0)]
        noise: f64,
        #[arg(long, default_value_t = 10)]
        steps: usize,
        #[arg(short, long, default_value = "auto")]
        solver: String,
    },
}

fn main() {
    // worker process of a decomposed solve: `firmac __ipopt-blocks <job> <result>`
    let args: Vec<String> = std::env::args().collect();
    if args.len() == 4 && args[1] == "__ipopt-blocks" {
        if let Err(e) = firma_fosi::ipopt_c::run_block_worker(args[2].as_ref(), args[3].as_ref()) {
            eprintln!("firmac block worker: {e}");
            std::process::exit(1);
        }
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = firma_fosi::ipopt_c::BLOCK_WORKER.set(exe);
    }
    // FIRMA_THREADS caps the threads of the parallel parts (decomposed blocks, evaluation of
    // large templates); by default all cores are used.
    if let Some(t) = std::env::var("FIRMA_THREADS").ok().and_then(|v| v.parse::<usize>().ok()).filter(|&t| t > 0) {
        let _ = rayon::ThreadPoolBuilder::new().num_threads(t).build_global();
    }
    // Large models build deep expression trees; give the compiler a big stack.
    let worker = std::thread::Builder::new()
        .name("firmac".into())
        .stack_size(512 * 1024 * 1024)
        .spawn(real_main)
        .expect("failed to start firmac worker thread");
    if worker.join().is_err() {
        std::process::exit(101);
    }
}

fn real_main() {
    let cli = Cli::parse();
    // Source-to-source commands print only the converted text, so they can be piped.
    match &cli.cmd {
        Commands::Migrate { files, write } => return rewrite_files(files, *write, true),
        Commands::Fmt { files, write } => return rewrite_files(files, *write, false),
        Commands::Check { file, repeat, csv } => return check_file(file, (*repeat).max(1), *csv),
        _ => {}
    }
    println!("========================================================================");
    println!(" FIRMA v0.3.0 — Industrial Online Optimization, Digital Twin & HPC");
    println!(" Developer: Muhammad Abdillah - Electrical Engineering - Univ. Pertamina");
    println!("========================================================================");

    match cli.cmd {
        Commands::Solvers => {
            let solvers = discover_all_solvers();
            for s in solvers {
                let status = if s.available { "READY" } else { "UNLINKED" };
                let caps: Vec<&str> = s.supported_classes.iter().map(|c| c.as_str()).collect();
                println!(
                    " [{status:8}] {:<15} | {:<38} | {:?} | [{}]",
                    s.id,
                    s.name,
                    s.kind,
                    caps.join(", ")
                );
            }
        }
        Commands::Migrate { .. } | Commands::Fmt { .. } | Commands::Check { .. } => unreachable!(),
        Commands::ProbePlugin { vendor, dll_path } => {
            let Some(v) = CommercialVendor::from_id(&vendor) else {
                eprintln!("Unknown vendor '{vendor}'. Use: Gurobi, CPLEX, Xpress, COPT, MOSEK, KNITRO, CONOPT");
                std::process::exit(1);
            };
            let rep = probe_commercial_plugin(v, &dll_path);
            println!("{}", serde_json::to_string_pretty(&rep).unwrap());
        }
        Commands::Serve { host, port, api_key } => {
            if let Err(e) = serve_online_engine(EngineConfig { host, port, api_key }) {
                fail(e);
            }
        }
        Commands::Robust {
            file,
            set,
            delta,
            rhs_delta,
            gamma,
            radius,
            epsilon,
            solver,
        } => {
            let uset = match set.to_lowercase().as_str() {
                "box" | "soyster" => UncertaintySet::Box,
                "budget" | "budgeted" | "bertsimas" => UncertaintySet::Budgeted,
                "ellipsoid" | "ellipsoidal" | "socp" => UncertaintySet::Ellipsoidal,
                "chance" | "gaussian" => UncertaintySet::ChanceGaussian,
                "dro" | "wasserstein" => UncertaintySet::DistributionallyRobust,
                other => fail(format!(
                    "Unknown uncertainty set '{other}'. Use: box, budgeted, ellipsoidal, chance, dro"
                )),
            };
            let prog = load_program_file(&file).unwrap_or_else(|e| fail(format!("{e}")));
            let ctx = CompileContext {
                base_dir: file.parent().map(|p| p.to_path_buf()),
                ..Default::default()
            };
            let nominal = compile_program(&prog, ctx)
                .unwrap_or_else(|e| fail(format!("{}: {e}", file.display())));
            let rcfg = RobustConfig {
                uncertainty_set: uset,
                relative_perturbation: delta,
                rhs_perturbation: rhs_delta,
                gamma,
                ellipsoid_radius: radius,
                risk_epsilon: epsilon,
            };
            let (rob_model, rep) = reformulate_robust(&nominal, &rcfg);
            for note in &rep.notes {
                println!(" [ROBUST] {note}");
            }
            let bridge = BridgeConfig {
                enable_outer_approximation: true,
                ..Default::default()
            };
            let resp = solve_with_fosi(&rob_model, &solver, &bridge);
            println!(
                " Status: {:?} | Solver: {} | Robust Objective: {:?} | Time: {:.2} ms",
                resp.status, resp.solver_used, resp.objective, resp.solve_time_ms
            );
            for vs in resp.var_solutions.iter().filter(|v| !v.name.starts_with("__rob_")).take(25) {
                println!("   {:<20} = {:.6}", vs.name, vs.value);
            }
        }
        Commands::Sweep {
            file,
            scenarios,
            solver,
        } => {
            let model_source = std::fs::read_to_string(&file)
                .unwrap_or_else(|e| fail(format!("Failed to read '{}': {e}", file.display())));
            let scen_text = std::fs::read_to_string(&scenarios)
                .unwrap_or_else(|e| fail(format!("Failed to read '{}': {e}", scenarios.display())));
            let scen_list: Vec<HashMap<String, f64>> = serde_json::from_str(&scen_text)
                .unwrap_or_else(|e| fail(format!("Invalid scenarios JSON: {e}")));
            let sum = run_hypercube_sweep(&SweepRequest {
                model_source,
                solver,
                scenarios: scen_list,
                robust_config: None,
            });
            println!("{}", serde_json::to_string_pretty(&sum).unwrap());
        }
        Commands::HpcManifest {
            file,
            backend,
            nodes,
            cpus,
            mem_gb,
            solver,
        } => {
            let b = match backend.to_lowercase().as_str() {
                "slurm" => HpcBackend::Slurm,
                "pbs" | "torque" => HpcBackend::PbsTorque,
                "k8s" | "kubernetes" => HpcBackend::Kubernetes,
                "local" | "rayon" => HpcBackend::LocalRayon,
                other => fail(format!("Unknown HPC backend '{other}'. Use: slurm, pbs, k8s, local")),
            };
            let script = generate_hpc_manifest(&HpcJobSpec {
                backend: b,
                model_file: file.display().to_string(),
                solver,
                nodes,
                cpus_per_task: cpus,
                memory_gb: mem_gb,
                ..Default::default()
            });
            println!("{script}");
        }
        Commands::Bigdata {
            file,
            group_by,
            cols,
        } => {
            let value_cols: Vec<String> = cols
                .map(|c| c.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
                .unwrap_or_default();
            let ext = file.extension().and_then(|e| e.to_str()).unwrap_or("").to_lowercase();
            let res = if ext == "ndjson" || ext == "jsonl" {
                aggregate_ndjson_stream(&file, group_by.as_deref(), &value_cols)
            } else {
                aggregate_csv_stream(&file, group_by.as_deref(), &value_cols)
            };
            match res {
                Ok(sum) => println!("{}", serde_json::to_string_pretty(&sum).unwrap()),
                Err(e) => fail(e),
            }
        }
        Commands::TwinSim {
            file,
            param,
            nominal,
            noise,
            steps,
            solver,
        } => {
            let model_source = std::fs::read_to_string(&file)
                .unwrap_or_else(|e| fail(format!("Failed to read '{}': {e}", file.display())));
            let mut hub = DigitalTwinHub::new();
            hub.register(TwinRegistration {
                id: "sim-twin".into(),
                name: format!("Digital Twin ({})", file.display()),
                model_source,
                solver,
                stream_config: StreamWindowConfig::default(),
                robust_config: None,
                safety_bounds: HashMap::new(),
                webhook_url: None,
            })
            .unwrap_or_else(|e| fail(e));
            let mut rng = ScenarioGenerator::new(2026);
            println!(" Step | Raw Sensor | Denoised (Kalman) | Status    | Objective    | Solve (ms)");
            println!("------+------------+-------------------+-----------+--------------+-----------");
            for step in 1..=steps {
                let mut raw = nominal + noise * rng.next_normal();
                if step == (steps / 2).max(3) {
                    raw += 12.0 * noise; // Inject sensor outlier spike
                }
                let mut values = HashMap::new();
                values.insert(param.clone(), raw);
                let res = hub
                    .process_telemetry(
                        "sim-twin",
                        StreamEvent {
                            timestamp_ms: step as u64 * 1000,
                            values,
                            source: Some("sim-scada".into()),
                        },
                    )
                    .unwrap_or_else(|e| fail(e));
                let clean = res.stream_snapshot.denoised_params.get(&param).copied().unwrap_or(raw);
                println!(
                    " {:>4} | {:>10.3} | {:>17.3} | {:<9?} | {:>12.4} | {:>9.2}",
                    step,
                    raw,
                    clean,
                    res.solve_status,
                    res.objective.unwrap_or(f64::NAN),
                    res.solve_time_ms
                );
            }
        }
        Commands::Latex { file } => {
            let prog = load_program_file(&file).unwrap_or_else(|e| fail(format!("{e}")));
            println!("{}", render_latex(&prog));
        }
        Commands::Export { file, format } => {
            let prog = load_program_file(&file).unwrap_or_else(|e| fail(format!("{e}")));
            let ctx = CompileContext {
                base_dir: file.parent().map(|p| p.to_path_buf()),
                ..Default::default()
            };
            let model = compile_program(&prog, ctx).unwrap_or_else(|e| fail(format!("{}: {e}", file.display())));
            let out = if format.eq_ignore_ascii_case("mps") {
                export_mps(&model)
            } else {
                export_lp(&model)
            };
            println!("{out}");
        }
        Commands::Run {
            file,
            solver,
            decompose,
            outer_approx,
            plots,
            plots_csv,
            report,
        } => {
            if let Some(mode) = &decompose {
                // SAFETY: called before spawning solver threads.
                std::env::set_var("FIRMA_DECOMPOSE", mode);
            }
            let t_parse = std::time::Instant::now();
            let prog = load_program_file(&file).unwrap_or_else(|e| fail(format!("{e}")));
            let parse_ms = t_parse.elapsed().as_secs_f64() * 1e3;

            let solve_order: Vec<String> = if !prog.solves.is_empty() {
                prog.solves.iter().map(|s| s.model.clone()).collect()
            } else {
                prog.models.iter().map(|m| m.name.clone()).collect()
            };
            if solve_order.is_empty() {
                fail(format!("{}: no `model` block found", file.display()));
            }
            let multi_model = solve_order.len() > 1;
            let cfg = BridgeConfig {
                enable_outer_approximation: outer_approx,
                ..Default::default()
            };
            let mut snapshots = firma_ir::fxhash::HashMap::default();
            let mut last_model = None;
            let mut last_resp = None;

            for model_name in &solve_order {
                if multi_model {
                    println!("\n--- Model: {model_name} ---");
                }
                let t_compile = std::time::Instant::now();
                let ctx = CompileContext {
                    base_dir: file.parent().map(|p| p.to_path_buf()),
                    bindings: vec![],
                    model_results: snapshots.clone(),
                };
                let model = compile_model(&prog, model_name, ctx)
                    .unwrap_or_else(|e| fail(format!("{}: {e}", file.display())));
                let compile_ms = t_compile.elapsed().as_secs_f64() * 1e3;
                // --solver overrides the model's `solve ... with X;`; without either FIRMA picks one.
                let chosen = solver
                    .clone()
                    .or_else(|| model.requested_solver.clone())
                    .unwrap_or_else(|| "auto".to_string());
                let t_solve = std::time::Instant::now();
                let resp = solve_with_fosi(&model, &chosen, &cfg);
                let solve_ms = t_solve.elapsed().as_secs_f64() * 1e3;
                if let Some(path) = &report {
                    use std::io::Write;
                    let line = format!(
                        "{},{parse_ms:.3},{compile_ms:.3},{solve_ms:.3},{:?},{},{},{},{},{:.1}\n",
                        file.display(),
                        resp.status,
                        resp.objective.map(|v| format!("{v:.12e}")).unwrap_or_else(|| "NaN".into()),
                        resp.iterations,
                        model.vars.len(),
                        model.constraints.len() + model.nlp_constraints.len() + model.soc_cones.len() + model.psd_cones.len(),
                        peak_memory_mb()
                    );
                    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path)
                        .unwrap_or_else(|e| fail(format!("cannot write {}: {e}", path.display())));
                    let _ = f.write_all(line.as_bytes());
                }
                for line in &resp.logs {
                    println!("{line}");
                }
                println!("\nStatus    : {:?}", resp.status);
                println!("Class     : {}", resp.model_class.as_str());
                if let Some(b) = &resp.bridge_used {
                    println!("Bridge    : {b}");
                }
                if let Some(obj) = resp.objective {
                    println!("Objective : {obj:.6}");
                }
                if resp.status == SolveStatus::BridgeRequired {
                    if let Some(w) = &resp.bridge_warning {
                        println!("\nWARNING: {}", w.reason);
                        println!("HINT   : Re-run with --outer-approx or use one of: {:?}", w.recommended_solvers);
                    }
                }
                for v in resp.var_solutions.iter().take(25) {
                    if v.value.abs() > 1e-7 {
                        println!("  {:<24} = {:>12.6}", v.name, v.value);
                    }
                }
                snapshots.insert(
                    model.name.clone(),
                    SolvedModelSnapshot::from_solve(&model, resp.objective, &resp.primal_values),
                );
                last_model = Some(model);
                last_resp = Some(resp);
            }

            if !prog.plots.is_empty() {
                let model = last_model.as_ref().unwrap();
                let resp = last_resp.as_ref().unwrap();
                let data: Vec<_> = if !multi_model && !model.plots.is_empty() && model.plots.len() == prog.plots.len() {
                    let x = (!resp.primal_values.is_empty()).then_some(resp.primal_values.as_slice());
                    model.plots.iter().map(|p| p.evaluate(x)).collect()
                } else {
                    compile_cross_model_plots(&prog.plots, &snapshots, Some(model.name.as_str()))
                        .unwrap_or_else(|e| fail(format!("{}: {e}", file.display())))
                };
                println!("\nPlots     : {}", data.len());
                for (i, p) in data.iter().enumerate() {
                    println!("  #{} {:<9} {} ({} series x {} points)", i + 1, p.kind, p.title, p.series.len(), p.x.len());
                }
                match &plots {
                    Some(path) => {
                        let title = if multi_model {
                            solve_order.join(" vs ")
                        } else {
                            model.name.clone()
                        };
                        let sub = if multi_model {
                            format!("{} models solved", solve_order.len())
                        } else {
                            format!(
                                "{:?} | {} | objective {} | solver {}",
                                resp.status,
                                resp.model_class.as_str(),
                                resp.objective.map(|o| format!("{o:.6}")).unwrap_or_else(|| "-".into()),
                                resp.solver_used
                            )
                        };
                        std::fs::write(path, plots_to_html(&title, &sub, &data))
                            .unwrap_or_else(|e| fail(format!("cannot write {}: {e}", path.display())));
                        println!("  written to {}", path.display());
                    }
                    None => println!("  (add --plots charts.html or --plots-csv ./csv_out to export charts/data)"),
                }
                if let Some(dir) = &plots_csv {
                    let written = write_plots_csv(&data, dir).unwrap_or_else(|e| fail(e));
                    println!("  exported {} CSV file(s) to {}", written.len(), dir.display());
                }
            }
        }
    }
}

/// Prints a user-facing error and exits with status 1 (no Rust panic trace).
fn fail(msg: String) -> ! {
    eprintln!("error: {msg}");
    std::process::exit(1)
}

/// `firmac migrate` (FIRMA 1 / FIRMA 2 -> current syntax) and `firmac fmt` (standard layout).
fn rewrite_files(files: &[PathBuf], write: bool, legacy: bool) {
    if files.is_empty() {
        fail("give one or more .frm files".to_string());
    }
    let mut failed = 0;
    for file in files {
        let src = match std::fs::read_to_string(file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("error: {}: {e}", file.display());
                failed += 1;
                continue;
            }
        };
        let result = if legacy { migrate(&src) } else { format_source(&src) };
        match result {
            Ok(text) => {
                if write {
                    if legacy {
                        let backup = file.with_extension("frm.bak");
                        if let Err(e) = std::fs::write(&backup, &src) {
                            fail(format!("{}: {e}", backup.display()));
                        }
                    }
                    if let Err(e) = std::fs::write(file, &text) {
                        fail(format!("{}: {e}", file.display()));
                    }
                    eprintln!("{} {}", if legacy { "migrated" } else { "formatted" }, file.display());
                } else {
                    print!("{text}");
                }
            }
            Err(e) => {
                eprintln!("error: {}: {e}", file.display());
                failed += 1;
            }
        }
    }
    if failed > 0 {
        std::process::exit(1);
    }
}

fn median(v: &mut [f64]) -> f64 {
    v.sort_by(|a, b| a.total_cmp(b));
    let n = v.len();
    if n % 2 == 1 { v[n / 2] } else { 0.5 * (v[n / 2 - 1] + v[n / 2]) }
}

/// `firmac check`: parse + compile timings (median of `repeat` runs) and model size.
fn check_file(file: &PathBuf, repeat: usize, csv: bool) {
    let src = std::fs::read_to_string(file).unwrap_or_else(|e| fail(format!("cannot read {}: {e}", file.display())));
    let (mut parse_ms, mut compile_ms) = (Vec::with_capacity(repeat), Vec::with_capacity(repeat));
    let mut last = None;
    for _ in 0..repeat {
        let t0 = std::time::Instant::now();
        let prog = parse_firma(&src).unwrap_or_else(|e| fail(format!("{}: syntax error, {e}", file.display())));
        let t1 = std::time::Instant::now();
        let ctx = CompileContext {
            base_dir: file.parent().map(|p| p.to_path_buf()),
            ..Default::default()
        };
        let model = compile_program(&prog, ctx).unwrap_or_else(|e| fail(format!("{}: {e}", file.display())));
        let t2 = std::time::Instant::now();
        parse_ms.push((t1 - t0).as_secs_f64() * 1e3);
        compile_ms.push((t2 - t1).as_secs_f64() * 1e3);
        last = Some(model);
    }
    let m = last.unwrap();
    let (best_parse, best_compile) = (median(&mut parse_ms), median(&mut compile_ms));
    let nnz: usize = m.constraints.iter().map(|c| c.coeffs.len()).sum();
    if csv {
        println!(
            "{},{:.2},{:.2},{},{},{},{}",
            file.display(),
            best_parse,
            best_compile,
            m.n_vars(),
            m.n_constraints(),
            nnz,
            m.problem_class.as_str()
        );
    } else {
        println!("{}: {} ({})", file.display(), m.name, m.problem_class.as_str());
        println!("  parse    {best_parse:10.2} ms");
        println!("  compile  {best_compile:10.2} ms");
        println!("  size     {} variables, {} constraints, {} linear nonzeros", m.n_vars(), m.n_constraints(), nnz);
    }
}

/// Peak working set of this process in MiB (Windows); NaN elsewhere.
#[cfg(windows)]
fn peak_memory_mb() -> f64 {
    #[repr(C)]
    #[allow(non_snake_case)]
    struct ProcessMemoryCounters {
        cb: u32,
        PageFaultCount: u32,
        PeakWorkingSetSize: usize,
        WorkingSetSize: usize,
        QuotaPeakPagedPoolUsage: usize,
        QuotaPagedPoolUsage: usize,
        QuotaPeakNonPagedPoolUsage: usize,
        QuotaNonPagedPoolUsage: usize,
        PagefileUsage: usize,
        PeakPagefileUsage: usize,
    }
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn K32GetProcessMemoryInfo(process: isize, counters: *mut ProcessMemoryCounters, cb: u32) -> i32;
    }
    let mut c: ProcessMemoryCounters = unsafe { std::mem::zeroed() };
    c.cb = std::mem::size_of::<ProcessMemoryCounters>() as u32;
    // SAFETY: a valid pseudo-handle and a correctly sized, writable structure.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) };
    if ok != 0 {
        c.PeakWorkingSetSize as f64 / (1024.0 * 1024.0)
    } else {
        f64::NAN
    }
}

#[cfg(not(windows))]
fn peak_memory_mb() -> f64 {
    f64::NAN
}
