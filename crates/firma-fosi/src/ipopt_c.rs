//! Ipopt through its C interface (`IpStdCInterface.h`), with FIRMA's own derivatives.
//!
//! The model's functions, gradients, constraint Jacobian and Hessian of the Lagrangian are
//! evaluated by `firma_ir::NlpEvaluator` (reverse-mode and forward-over-reverse automatic
//! differentiation of the compiled expression tapes); Ipopt calls them back directly. The
//! sparsity structures are computed once when the problem is created.

use std::ffi::{c_void, CString};
use std::os::raw::c_char;
use std::time::Instant;

use firma_ir::{CompiledModel, NlpEvaluator, VarType};

use crate::native_libs::{self, IPOPT_LIB};
use crate::traits::{SolveResponse, SolveStatus, TelemetryPoint};

type Index = i32;
type Number = f64;
type Bool = i32;

type EvalF = unsafe extern "C" fn(Index, *const Number, Bool, *mut Number, *mut c_void) -> Bool;
type EvalGradF = unsafe extern "C" fn(Index, *const Number, Bool, *mut Number, *mut c_void) -> Bool;
type EvalG = unsafe extern "C" fn(Index, *const Number, Bool, Index, *mut Number, *mut c_void) -> Bool;
type EvalJacG =
    unsafe extern "C" fn(Index, *const Number, Bool, Index, Index, *mut Index, *mut Index, *mut Number, *mut c_void) -> Bool;
type EvalH = unsafe extern "C" fn(
    Index,
    *const Number,
    Bool,
    Number,
    Index,
    *const Number,
    Bool,
    Index,
    *mut Index,
    *mut Index,
    *mut Number,
    *mut c_void,
) -> Bool;
type Intermediate = unsafe extern "C" fn(
    Index,
    Index,
    Number,
    Number,
    Number,
    Number,
    Number,
    Number,
    Number,
    Number,
    Index,
    *mut c_void,
) -> Bool;

type CreateFn = unsafe extern "C" fn(
    Index,
    *const Number,
    *const Number,
    Index,
    *const Number,
    *const Number,
    Index,
    Index,
    Index,
    EvalF,
    EvalG,
    EvalGradF,
    EvalJacG,
    EvalH,
) -> *mut c_void;
type FreeFn = unsafe extern "C" fn(*mut c_void);
type StrOptFn = unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> Bool;
type NumOptFn = unsafe extern "C" fn(*mut c_void, *const c_char, Number) -> Bool;
type IntOptFn = unsafe extern "C" fn(*mut c_void, *const c_char, Index) -> Bool;
type SetCbFn = unsafe extern "C" fn(*mut c_void, Intermediate) -> Bool;
type SolveFn = unsafe extern "C" fn(
    *mut c_void,
    *mut Number,
    *mut Number,
    *mut Number,
    *mut Number,
    *mut Number,
    *mut Number,
    *mut c_void,
) -> i32;

/// Per-solve state reached from the callbacks through Ipopt's user-data pointer.
struct Ctx {
    ev: NlpEvaluator,
    iterations: usize,
    telemetry: Vec<TelemetryPoint>,
    t0: Instant,
}

unsafe fn ctx<'a>(p: *mut c_void) -> &'a mut Ctx {
    &mut *(p as *mut Ctx)
}

unsafe extern "C" fn eval_f(n: Index, x: *const Number, _new: Bool, obj: *mut Number, ud: *mut c_void) -> Bool {
    let c = ctx(ud);
    let x = std::slice::from_raw_parts(x, n as usize);
    *obj = c.ev.objective(x);
    obj.as_ref().map_or(0, |v| v.is_finite() as Bool)
}

unsafe extern "C" fn eval_grad_f(n: Index, x: *const Number, _new: Bool, g: *mut Number, ud: *mut c_void) -> Bool {
    let c = ctx(ud);
    let x = std::slice::from_raw_parts(x, n as usize);
    let g = std::slice::from_raw_parts_mut(g, n as usize);
    c.ev.objective_gradient(x, g);
    1
}

unsafe extern "C" fn eval_g(n: Index, x: *const Number, _new: Bool, m: Index, g: *mut Number, ud: *mut c_void) -> Bool {
    if m == 0 {
        return 1;
    }
    let c = ctx(ud);
    let x = std::slice::from_raw_parts(x, n as usize);
    let g = std::slice::from_raw_parts_mut(g, m as usize);
    c.ev.constraints(x, g);
    1
}

unsafe extern "C" fn eval_jac_g(
    n: Index,
    x: *const Number,
    _new: Bool,
    _m: Index,
    nele: Index,
    irow: *mut Index,
    jcol: *mut Index,
    values: *mut Number,
    ud: *mut c_void,
) -> Bool {
    let c = ctx(ud);
    if values.is_null() {
        std::ptr::copy_nonoverlapping(c.ev.jac_row.as_ptr(), irow, nele as usize);
        std::ptr::copy_nonoverlapping(c.ev.jac_col.as_ptr(), jcol, nele as usize);
    } else {
        let x = std::slice::from_raw_parts(x, n as usize);
        let v = std::slice::from_raw_parts_mut(values, nele as usize);
        c.ev.jacobian_values(x, v);
    }
    1
}

unsafe extern "C" fn eval_h(
    n: Index,
    x: *const Number,
    _new_x: Bool,
    obj_factor: Number,
    m: Index,
    lambda: *const Number,
    _new_l: Bool,
    nele: Index,
    irow: *mut Index,
    jcol: *mut Index,
    values: *mut Number,
    ud: *mut c_void,
) -> Bool {
    let c = ctx(ud);
    if values.is_null() {
        std::ptr::copy_nonoverlapping(c.ev.hess_row.as_ptr(), irow, nele as usize);
        std::ptr::copy_nonoverlapping(c.ev.hess_col.as_ptr(), jcol, nele as usize);
    } else {
        let x = std::slice::from_raw_parts(x, n as usize);
        let l: &[f64] = if m > 0 { std::slice::from_raw_parts(lambda, m as usize) } else { &[] };
        let v = std::slice::from_raw_parts_mut(values, nele as usize);
        c.ev.hessian_values(x, obj_factor, l, v);
    }
    1
}

unsafe extern "C" fn intermediate(
    _alg_mod: Index,
    iter: Index,
    obj: Number,
    inf_pr: Number,
    inf_du: Number,
    _mu: Number,
    _d_norm: Number,
    _reg: Number,
    _alpha_du: Number,
    _alpha_pr: Number,
    _ls: Index,
    ud: *mut c_void,
) -> Bool {
    let c = ctx(ud);
    c.iterations = iter.max(0) as usize;
    if c.telemetry.len() < 2000 {
        c.telemetry.push(TelemetryPoint {
            iteration: c.iterations,
            primal_bound: obj * c.ev.obj_sign,
            dual_bound: f64::NAN,
            gap: inf_du,
            cone_violation: inf_pr,
            time_ms: c.t0.elapsed().as_secs_f64() * 1e3,
        });
    }
    1
}

const INT_OPTIONS: &[&str] = &["max_iter", "print_level", "file_print_level", "acceptable_iter", "max_soc", "watchdog_shortened_iter_trigger"];

fn status_text(code: i32) -> (&'static str, SolveStatus) {
    match code {
        0 => ("Solve_Succeeded", SolveStatus::Optimal),
        1 => ("Solved_To_Acceptable_Level", SolveStatus::Suboptimal),
        2 => ("Infeasible_Problem_Detected", SolveStatus::Infeasible),
        3 => ("Search_Direction_Becomes_Too_Small", SolveStatus::Suboptimal),
        4 => ("Diverging_Iterates", SolveStatus::Unbounded),
        5 => ("User_Requested_Stop", SolveStatus::Error),
        6 => ("Feasible_Point_Found", SolveStatus::Suboptimal),
        -1 => ("Maximum_Iterations_Exceeded", SolveStatus::Suboptimal),
        -2 => ("Restoration_Failed", SolveStatus::Error),
        -3 => ("Error_In_Step_Computation", SolveStatus::Error),
        -4 => ("Maximum_CpuTime_Exceeded", SolveStatus::Suboptimal),
        -5 => ("Maximum_WallTime_Exceeded", SolveStatus::Suboptimal),
        -10 => ("Not_Enough_Degrees_Of_Freedom", SolveStatus::Error),
        -11 => ("Invalid_Problem_Definition", SolveStatus::Error),
        -12 => ("Invalid_Option", SolveStatus::Error),
        -13 => ("Invalid_Number_Detected", SolveStatus::Error),
        -100 => ("Unrecoverable_Exception", SolveStatus::Error),
        -101 => ("NonIpopt_Exception_Thrown", SolveStatus::Error),
        -102 => ("Insufficient_Memory", SolveStatus::Error),
        _ => ("Internal_Error", SolveStatus::Error),
    }
}

pub fn is_available() -> bool {
    native_libs::find_library(IPOPT_LIB).is_some()
}

/// Options for Ipopt: the defaults below, then the model's `solve ... { key: value }` options,
/// then `FOSI_IPOPT_OPTIONS` (a JSON object), then `FOSI_IPOPT_LOG` (an output file).
fn options(model: &CompiledModel, log: Option<&str>) -> Vec<(String, String)> {
    let mut o: Vec<(String, String)> = vec![
        ("print_level".into(), "0".into()),
        ("sb".into(), "yes".into()),
        ("max_iter".into(), "3000".into()),
        ("mu_strategy".into(), "adaptive".into()),
    ];
    for (k, v) in &model.solver_options {
        let key = match k.as_str() {
            "time_limit" => "max_wall_time",
            "mip_gap" | "threads" | "decompose" | "block_size" => continue,
            other => other,
        };
        o.push((key.to_string(), v.clone()));
    }
    if let Ok(js) = std::env::var("FOSI_IPOPT_OPTIONS") {
        if let Ok(serde_json::Value::Object(m)) = serde_json::from_str::<serde_json::Value>(&js) {
            for (k, v) in m {
                let s = match v {
                    serde_json::Value::String(s) => s,
                    other => other.to_string(),
                };
                o.push((k, s));
            }
        }
    }
    if let Some(f) = log {
        o.push(("output_file".into(), f.to_string()));
        o.push(("file_print_level".into(), "5".into()));
        o.push(("print_timing_statistics".into(), "yes".into()));
    }
    o
}

/// Controls pre-solve block decomposition before calling Ipopt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecomposeMode {
    /// Never decompose; always pass the undivided model to Ipopt.
    Off,
    /// Exact/GAMS-compatible default: only decompose when the model is provably convex.
    /// Nonconvex NLPs are kept undivided so Ipopt follows the exact same barrier path as GAMS/JuMP.
    Auto,
    /// Always decompose separable models above `2 * block_size`, including nonconvex NLPs.
    Force,
}

impl DecomposeMode {
    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "0" | "off" | "false" | "no" | "none" => Some(Self::Off),
            "auto" | "convex" | "exact" | "safe" => Some(Self::Auto),
            "1" | "on" | "true" | "yes" | "force" | "all" => Some(Self::Force),
            _ => None,
        }
    }

    fn resolve(model: &CompiledModel) -> Self {
        if let Some(v) = model
            .solver_options
            .iter()
            .rev()
            .find(|(k, _)| k == "decompose")
            .and_then(|(_, s)| Self::parse(s))
        {
            return v;
        }
        if let Ok(v) = std::env::var("FIRMA_DECOMPOSE") {
            if let Some(mode) = Self::parse(&v) {
                return mode;
            }
        }
        Self::Auto
    }
}

/// Solves `model` with Ipopt.
///
/// Pre-solve decomposition policy (`FIRMA_DECOMPOSE` or solver option `decompose`):
/// - `auto` (default): keeps general/nonconvex NLPs undivided so Ipopt follows the exact same
///   barrier path and reaches the same local optimum as GAMS/JuMP; only provably convex separable
///   models with at least `2 * block_size` variables are decomposed into independent blocks.
/// - `off` / `0`: disables decomposition completely.
/// - `force` / `1`: forces block decomposition on any separable model (v0.2.1 behavior).
pub fn solve(model: &CompiledModel) -> SolveResponse {
    let log = std::env::var("FOSI_IPOPT_LOG").ok();
    let mode = DecomposeMode::resolve(model);
    let target = model
        .solver_options
        .iter()
        .rev()
        .find(|(k, _)| k == "block_size")
        .and_then(|(_, v)| v.parse().ok())
        .or_else(|| std::env::var("FIRMA_BLOCK_SIZE").ok().and_then(|v| v.parse().ok()))
        .unwrap_or(DEFAULT_BLOCK);
    let large_enough = model.vars.len() >= 2 * target;
    let should_decompose = match mode {
        DecomposeMode::Off => false,
        DecomposeMode::Auto => large_enough && firma_ir::decompose::is_provably_convex(model),
        DecomposeMode::Force => large_enough,
    };
    if should_decompose {
        let t0 = Instant::now();
        if let Some(blocks) = firma_ir::decompose::decompose(model, target) {
            return solve_blocks(model, blocks, log.as_deref(), t0);
        }
    }
    let mut resp = solve_one(model, log.as_deref());
    if mode == DecomposeMode::Auto && large_enough && !firma_ir::decompose::is_provably_convex(model) {
        resp.logs.insert(
            0,
            "[Presolve] nonconvex NLP kept undivided for GAMS-consistent barrier path (set FIRMA_DECOMPOSE=force to enable block decomposition)".to_string(),
        );
    }
    resp
}

/// Default number of variables per block of a decomposed model.
const DEFAULT_BLOCK: usize = 20_000;

/// Parallel workers for the blocks of a decomposed model: `FIRMA_THREADS` (default 1, so the
/// blocks are solved one after another on one core).
fn block_threads() -> usize {
    std::env::var("FIRMA_THREADS").ok().and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).max(1)
}

/// Solves the blocks, `threads` at a time; the results are in block order. Each thread takes
/// the next unsolved block, so blocks that need more iterations do not hold up the others.
fn solve_block_models(blocks: &[firma_ir::decompose::Block], log: Option<&str>, threads: usize) -> Vec<SolveResponse> {
    let block_log = |b: usize| log.map(|l| format!("{l}.b{b}"));
    // one decomposed solve at a time in the process; its threads run the blocks
    let _turn = IPOPT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if threads <= 1 {
        return blocks.iter().enumerate().map(|(b, blk)| solve_inner(&blk.model, block_log(b).as_deref())).collect();
    }
    if let Some(exe) = BLOCK_WORKER.get() {
        match solve_in_processes(exe, blocks, log, threads) {
            Ok(r) => return r,
            Err(e) => eprintln!("[Decomposition] worker processes failed ({e}); solving the blocks in this process"),
        }
    }
    // load Ipopt (and its BLAS) before the threads start, then one BLAS thread per solve
    let _ = native_libs::load(IPOPT_LIB);
    let blas_before = native_libs::set_blas_threads(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: Vec<std::sync::Mutex<Option<SolveResponse>>> = blocks.iter().map(|_| std::sync::Mutex::new(None)).collect();
    std::thread::scope(|sc| {
        for _ in 0..threads {
            sc.spawn(|| loop {
                // the blocks already run in parallel: no nested parallel evaluation inside one
                firma_ir::nl_batch::set_serial(true);
                let b = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if b >= blocks.len() {
                    break;
                }
                let r = solve_inner(&blocks[b].model, block_log(b).as_deref());
                *slots[b].lock().unwrap() = Some(r);
            });
        }
    });
    if let Some(n) = blas_before {
        native_libs::set_blas_threads(n);
    }
    slots.into_iter().map(|m| m.into_inner().unwrap().expect("every block is solved")).collect()
}

/// Program that solves blocks in worker processes (`<exe> __ipopt-blocks <job> <result>`), set by
/// `firmac`. Solves in one process share the C and Fortran run-time libraries of Ipopt and
/// MUMPS, whose internal locks keep threads from running in parallel; separate processes do not
/// share them.
pub static BLOCK_WORKER: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

#[derive(serde::Serialize, serde::Deserialize)]
struct BlockJob {
    /// (block number, block model)
    blocks: Vec<(usize, CompiledModel)>,
    log: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct BlockResult {
    block: usize,
    status: SolveStatus,
    objective: Option<f64>,
    iterations: usize,
    logs: Vec<String>,
    x: Vec<f64>,
}

fn solve_in_processes(exe: &std::path::Path, blocks: &[firma_ir::decompose::Block], log: Option<&str>, workers: usize) -> Result<Vec<SolveResponse>, String> {
    let dir = std::env::temp_dir().join(format!("firma_blocks_{}", std::process::id()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let workers = workers.min(blocks.len());
    // round-robin: neighbouring blocks, which tend to be alike, go to different workers
    let jobs: Vec<Vec<usize>> = (0..workers).map(|w| (w..blocks.len()).step_by(workers).collect()).collect();
    let paths: Vec<(std::path::PathBuf, std::path::PathBuf)> =
        (0..workers).map(|w| (dir.join(format!("job{w}.json")), dir.join(format!("res{w}.json")))).collect();
    let written: Result<Vec<()>, String> = std::thread::scope(|sc| {
        let hs: Vec<_> = jobs
            .iter()
            .zip(&paths)
            .map(|(ids, (job, _))| {
                sc.spawn(move || {
                    let j = BlockJob { blocks: ids.iter().map(|&b| (b, blocks[b].model.clone())).collect(), log: log.map(String::from) };
                    let f = std::io::BufWriter::new(std::fs::File::create(job).map_err(|e| e.to_string())?);
                    serde_json::to_writer(f, &j).map_err(|e| e.to_string())
                })
            })
            .collect();
        hs.into_iter().map(|h| h.join().map_err(|_| "writer thread panicked".to_string())?).collect()
    });
    written?;
    let mut children = Vec::new();
    for (job, res) in &paths {
        let c = std::process::Command::new(exe)
            .arg("__ipopt-blocks")
            .arg(job)
            .arg(res)
            .env("FIRMA_THREADS", "1")
            .stdout(std::process::Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot start {}: {e}", exe.display()))?;
        children.push(c);
    }
    for mut c in children {
        let st = c.wait().map_err(|e| e.to_string())?;
        if !st.success() {
            return Err(format!("worker exited with {st}"));
        }
    }
    let mut out: Vec<Option<SolveResponse>> = (0..blocks.len()).map(|_| None).collect();
    for (_, res) in &paths {
        let f = std::io::BufReader::new(std::fs::File::open(res).map_err(|e| e.to_string())?);
        let rs: Vec<BlockResult> = serde_json::from_reader(f).map_err(|e| e.to_string())?;
        for r in rs {
            let mut sr = SolveResponse::error("Ipopt", blocks[r.block].model.problem_class, "");
            sr.status = r.status;
            sr.objective = r.objective;
            sr.iterations = r.iterations;
            sr.logs = r.logs;
            sr.primal_values = r.x;
            out[r.block] = Some(sr);
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    out.into_iter().enumerate().map(|(b, r)| r.ok_or_else(|| format!("block {b} has no result"))).collect()
}

/// Worker side of `solve_in_processes`: solves the blocks of a job file one after the other and
/// writes their results.
pub fn run_block_worker(job: &std::path::Path, result: &std::path::Path) -> Result<(), String> {
    let f = std::io::BufReader::new(std::fs::File::open(job).map_err(|e| e.to_string())?);
    let j: BlockJob = serde_json::from_reader(f).map_err(|e| e.to_string())?;
    let _ = native_libs::load(IPOPT_LIB);
    native_libs::set_blas_threads(1);
    firma_ir::nl_batch::set_serial(true);
    let mut out = Vec::with_capacity(j.blocks.len());
    for (b, m) in &j.blocks {
        let blog = j.log.as_ref().map(|l| format!("{l}.b{b}"));
        let r = solve_inner(m, blog.as_deref());
        out.push(BlockResult { block: *b, status: r.status, objective: r.objective, iterations: r.iterations, logs: r.logs, x: r.primal_values });
    }
    let f = std::io::BufWriter::new(std::fs::File::create(result).map_err(|e| e.to_string())?);
    serde_json::to_writer(f, &out).map_err(|e| e.to_string())
}

fn solve_blocks(model: &CompiledModel, blocks: Vec<firma_ir::decompose::Block>, log: Option<&str>, t0: Instant) -> SolveResponse {
    let split_ms = t0.elapsed().as_secs_f64() * 1e3;
    let nb = blocks.len();
    let mut xs = Vec::with_capacity(nb);
    let mut logs = vec![format!(
        "[Decomposition] {} variables in {nb} independent blocks (split in {split_ms:.1} ms); each block is solved on its own",
        model.vars.len()
    )];
    let (mut objective, mut status) = (Some(0.0), SolveStatus::Optimal);
    let (mut it_max, mut it_sum) = (0usize, 0usize);
    let mut setup_ms = 0.0;
    let mut combined_log = String::new();
    let threads = block_threads().min(nb);
    if threads > 1 {
        logs.push(format!("[Decomposition] blocks solved on {threads} threads"));
    }
    let results = solve_block_models(&blocks, log, threads);
    for (b, r) in results.into_iter().enumerate() {
        let blog = log.map(|l| format!("{l}.b{b}"));
        if let Some(p) = &blog {
            if let Ok(t) = std::fs::read_to_string(p) {
                combined_log.push_str(&t);
            }
            let _ = std::fs::remove_file(p);
        }
        it_max = it_max.max(r.iterations);
        it_sum += r.iterations;
        // "... (exact derivatives by FIRMA AD; setup 12.3 ms)" from the block's first log line
        if let Some(v) = r.logs.first().and_then(|l| l.split("setup ").nth(1)).and_then(|t| t.split(" ms").next()).and_then(|t| t.parse::<f64>().ok()) {
            setup_ms += v;
        }
        objective = match (objective, r.objective) {
            (Some(a), Some(v)) => Some(a + v),
            _ => None,
        };
        status = match (status, r.status) {
            (SolveStatus::Optimal, s) => s,
            (SolveStatus::Suboptimal, SolveStatus::Optimal) => SolveStatus::Suboptimal,
            (s, _) => s,
        };
        if !matches!(r.status, SolveStatus::Optimal) {
            logs.push(format!("[Decomposition] block {b}: {:?}", r.status));
            logs.extend(r.logs);
        }
        xs.push(r.primal_values);
    }
    if let Some(l) = log {
        // every block's Ipopt output, one after the other (timing statistics add up)
        let _ = std::fs::write(l, combined_log);
    }
    let x = firma_ir::decompose::assemble(model.vars.len(), &blocks, &xs);
    logs.push(format!(
        "[Decomposition] {nb} blocks solved: {it_sum} Ipopt iterations in all, at most {it_max} in one block (setup {setup_ms:.1} ms)"
    ));
    let has_point = matches!(status, SolveStatus::Optimal | SolveStatus::Suboptimal);
    SolveResponse {
        status,
        solver_used: "Ipopt".into(),
        model_class: model.problem_class,
        objective: if has_point { objective } else { None },
        var_solutions: SolveResponse::build_var_solutions(model, &x),
        primal_values: x,
        solve_time_ms: t0.elapsed().as_secs_f64() * 1e3,
        iterations: it_max,
        mip_gap: None,
        bridge_used: None,
        bridge_warning: None,
        telemetry: Vec::new(),
        logs,
        infeasible_constraints: vec![],
    }
}

/// Independent solves from different threads of the program (FIRMA Studio, tests) take turns;
/// only the blocks of one decomposed model are solved concurrently.
static IPOPT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn solve_one(model: &CompiledModel, log: Option<&str>) -> SolveResponse {
    let _turn = IPOPT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    solve_inner(model, log)
}

fn solve_inner(model: &CompiledModel, log: Option<&str>) -> SolveResponse {
    let t0 = Instant::now();
    let class = model.problem_class;
    if model.vars.iter().any(|v| matches!(v.var_type, VarType::Binary | VarType::Integer)) {
        return SolveResponse::error("Ipopt", class, "Ipopt solves continuous problems; this model has integer variables");
    }
    let lib = match native_libs::load(IPOPT_LIB) {
        Ok(l) => l,
        Err(e) => return SolveResponse::error("Ipopt", class, e),
    };
    macro_rules! sym {
        ($t:ty, $n:literal) => {
            // SAFETY: the symbol has this C signature in Ipopt 3.14's IpStdCInterface.h.
            match unsafe { lib.get::<$t>(concat!($n, "\0").as_bytes()) } {
                Ok(s) => *s,
                Err(e) => return SolveResponse::error("Ipopt", class, format!("{}: {e}", $n)),
            }
        };
    }
    let create: CreateFn = sym!(CreateFn, "CreateIpoptProblem");
    let free: FreeFn = sym!(FreeFn, "FreeIpoptProblem");
    let add_str: StrOptFn = sym!(StrOptFn, "AddIpoptStrOption");
    let add_num: NumOptFn = sym!(NumOptFn, "AddIpoptNumOption");
    let add_int: IntOptFn = sym!(IntOptFn, "AddIpoptIntOption");
    let set_cb: SetCbFn = sym!(SetCbFn, "SetIntermediateCallback");
    let ipopt_solve: SolveFn = sym!(SolveFn, "IpoptSolve");

    let t_setup = Instant::now();
    let ev = NlpEvaluator::new(model);
    let n = ev.n;
    let m = ev.m;
    let big = |b: f64| if b >= 1e15 { 1e19 } else if b <= -1e15 { -1e19 } else { b };
    let xl: Vec<f64> = model.vars.iter().map(|v| big(v.lower)).collect();
    let xu: Vec<f64> = model.vars.iter().map(|v| big(v.upper)).collect();
    let mut x: Vec<f64> = model
        .vars
        .iter()
        .zip(xl.iter().zip(&xu))
        .map(|(v, (&l, &u))| v.init.unwrap_or(0.0).clamp(l.min(u), u.max(l)))
        .collect();
    let (gl, gu) = (ev.g_lower.clone(), ev.g_upper.clone());
    let nj = ev.jac_row.len() as Index;
    let nh = ev.hess_row.len() as Index;
    let setup_ms = t_setup.elapsed().as_secs_f64() * 1e3;

    let mut c = Box::new(Ctx { ev, iterations: 0, telemetry: Vec::new(), t0: Instant::now() });
    // SAFETY: all arrays have the lengths Ipopt is told; the callbacks match the C signatures.
    let prob = unsafe {
        create(n as Index, xl.as_ptr(), xu.as_ptr(), m as Index, gl.as_ptr(), gu.as_ptr(), nj, nh, 0, eval_f, eval_g, eval_grad_f, eval_jac_g, eval_h)
    };
    if prob.is_null() {
        return SolveResponse::error("Ipopt", class, "CreateIpoptProblem failed (check the variable bounds)");
    }
    let mut logs = vec![format!(
        "[Ipopt C API] {n} variables, {m} constraints, {nj} Jacobian and {nh} Hessian nonzeros (exact derivatives by FIRMA AD; setup {setup_ms:.1} ms)"
    )];
    for (k, v) in options(model, log) {
        let (Ok(ck), Ok(cv)) = (CString::new(k.as_str()), CString::new(v.as_str())) else { continue };
        // SAFETY: valid problem handle and NUL-terminated strings.
        let ok = unsafe {
            if INT_OPTIONS.contains(&k.as_str()) && v.parse::<i32>().is_ok() {
                add_int(prob, ck.as_ptr(), v.parse::<i32>().unwrap())
            } else if let Ok(num) = v.parse::<f64>() {
                add_num(prob, ck.as_ptr(), num)
            } else {
                add_str(prob, ck.as_ptr(), cv.as_ptr())
            }
        };
        if ok == 0 {
            logs.push(format!("[Ipopt] option '{k}' = '{v}' was not accepted"));
        }
    }
    // SAFETY: valid handle and callback.
    unsafe { set_cb(prob, intermediate) };

    let mut g = vec![0.0; m];
    let mut obj = 0.0;
    let mut mult_g = vec![0.0; m];
    let mut mult_l = vec![0.0; n];
    let mut mult_u = vec![0.0; n];
    c.t0 = Instant::now();
    let t_solve = Instant::now();
    let ctx_ptr: *mut Ctx = &mut *c;
    // SAFETY: buffers sized n and m; `ctx_ptr` outlives the call.
    let code = unsafe {
        ipopt_solve(prob, x.as_mut_ptr(), g.as_mut_ptr(), &mut obj, mult_g.as_mut_ptr(), mult_l.as_mut_ptr(), mult_u.as_mut_ptr(), ctx_ptr as *mut c_void)
    };
    let solve_s = t_solve.elapsed().as_secs_f64();
    // SAFETY: handle from CreateIpoptProblem, freed once.
    unsafe { free(prob) };

    let (text, status) = status_text(code);
    logs.push(format!(
        "[Ipopt C API] {text} after {} iterations; {:.3} s in Ipopt, of which {:.3} s in FIRMA function and derivative evaluations",
        c.iterations, solve_s, c.ev.eval_seconds
    ));
    let has_point = matches!(status, SolveStatus::Optimal | SolveStatus::Suboptimal);
    SolveResponse {
        status,
        solver_used: "Ipopt".into(),
        model_class: class,
        objective: if has_point { Some(obj * c.ev.obj_sign) } else { None },
        var_solutions: SolveResponse::build_var_solutions(model, &x),
        primal_values: x,
        solve_time_ms: t0.elapsed().as_secs_f64() * 1e3,
        iterations: c.iterations,
        mip_gap: None,
        bridge_used: None,
        bridge_warning: None,
        telemetry: std::mem::take(&mut c.telemetry),
        logs,
        infeasible_constraints: vec![],
    }
}
