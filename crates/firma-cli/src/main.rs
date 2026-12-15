//! FIRMA CLI (`firmac`) — Fast Optimization in Rust for Mathematics and Algebra
//! Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use firma_fosi::{
    discover_all_solvers, probe_commercial_plugin, solve_with_fosi, BridgeConfig, CommercialVendor,
    SolveStatus,
};
use firma_ir::{compile_program, export_lp, export_mps, plots_to_html, CompileContext};
use firma_syntax::{format_source, migrate, parse_firma, render_latex};

#[global_allocator]
static GLOBAL: firma_ir::alloc::FirmaAlloc = firma_ir::alloc::FirmaAlloc;

#[derive(Parser)]
#[command(
    name = "firmac",
    version = "0.2.1",
    about = "FIRMA — Fast Optimization in Rust for Mathematics and Algebra\nDeveloper: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina"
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
        #[arg(long, default_value_t = false)]
        outer_approx: bool,
        /// Write the model's `plot` charts to this HTML file
        #[arg(long, value_name = "FILE.html")]
        plots: Option<PathBuf>,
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
    println!(" FIRMA v0.2.1 — Fast Optimization in Rust for Mathematics and Algebra");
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
                eprintln!("Unknown vendor '{vendor}'. Use: Gurobi, CPLEX, Xpress, MOSEK, KNITRO");
                std::process::exit(1);
            };
            let rep = probe_commercial_plugin(v, &dll_path);
            println!("{}", serde_json::to_string_pretty(&rep).unwrap());
        }
        Commands::Latex { file } => {
            let src = std::fs::read_to_string(&file).unwrap_or_else(|e| fail(format!("cannot read {}: {e}", file.display())));
            let prog = parse_firma(&src).unwrap_or_else(|e| fail(format!("{}: syntax error, {e}", file.display())));
            println!("{}", render_latex(&prog));
        }
        Commands::Export { file, format } => {
            let src = std::fs::read_to_string(&file).unwrap_or_else(|e| fail(format!("cannot read {}: {e}", file.display())));
            let prog = parse_firma(&src).unwrap_or_else(|e| fail(format!("{}: syntax error, {e}", file.display())));
            let ctx = CompileContext {
                base_dir: file.parent().map(|p| p.to_path_buf()),
                bindings: vec![],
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
            outer_approx,
            plots,
            report,
        } => {
            let t_parse = std::time::Instant::now();
            let src = std::fs::read_to_string(&file).unwrap_or_else(|e| fail(format!("cannot read {}: {e}", file.display())));
            let prog = parse_firma(&src).unwrap_or_else(|e| fail(format!("{}: syntax error, {e}", file.display())));
            let parse_ms = t_parse.elapsed().as_secs_f64() * 1e3;
            let t_compile = std::time::Instant::now();
            let ctx = CompileContext {
                base_dir: file.parent().map(|p| p.to_path_buf()),
                bindings: vec![],
            };
            let model = compile_program(&prog, ctx).unwrap_or_else(|e| fail(format!("{}: {e}", file.display())));
            let compile_ms = t_compile.elapsed().as_secs_f64() * 1e3;
            // --solver overrides the model's `solve ... with X;`; without either FIRMA picks one.
            let chosen = solver
                .or_else(|| model.requested_solver.clone())
                .unwrap_or_else(|| "auto".to_string());
            let cfg = BridgeConfig {
                enable_outer_approximation: outer_approx,
                ..Default::default()
            };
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
            if !model.plots.is_empty() {
                let x = (!resp.primal_values.is_empty()).then_some(resp.primal_values.as_slice());
                let data: Vec<_> = model.plots.iter().map(|p| p.evaluate(x)).collect();
                println!("\nPlots     : {}", data.len());
                for (i, p) in data.iter().enumerate() {
                    println!("  #{} {:<9} {} ({} series x {} points)", i + 1, p.kind, p.title, p.series.len(), p.x.len());
                }
                match &plots {
                    Some(path) => {
                        let sub = format!(
                            "{:?} | {} | objective {} | solver {}",
                            resp.status,
                            resp.model_class.as_str(),
                            resp.objective.map(|o| format!("{o:.6}")).unwrap_or_else(|| "-".into()),
                            resp.solver_used
                        );
                        std::fs::write(path, plots_to_html(&model.name, &sub, &data))
                            .unwrap_or_else(|e| fail(format!("cannot write {}: {e}", path.display())));
                        println!("  written to {}", path.display());
                    }
                    None => println!("  (add --plots charts.html to save them as an HTML page)"),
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
        let ctx = CompileContext { base_dir: file.parent().map(|p| p.to_path_buf()), bindings: vec![] };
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
