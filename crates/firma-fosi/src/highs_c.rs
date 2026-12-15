//! HiGHS through its C interface (`interfaces/highs_c_api.h`): LP, MILP and convex QP.
//!
//! The compiled model is converted once into compressed sparse column form and passed with
//! `Highs_passModel`; no file or intermediate process is used.

use std::ffi::{c_void, CString};
use std::os::raw::c_char;
use std::time::Instant;

use firma_ir::{CompiledModel, ConstraintOp, VarType};
use firma_syntax::ObjSense;

use crate::native_libs::{self, HIGHS_LIB};
use crate::traits::{SolveResponse, SolveStatus};

pub fn is_available() -> bool {
    native_libs::find_library(HIGHS_LIB).is_some()
}

/// HiGHS integers are 32- or 64-bit depending on the build.
trait HInt: Copy + Default + 'static {
    fn from_usize(v: usize) -> Self;
    fn from_i64(v: i64) -> Self;
    fn to_i64(self) -> i64;
}
impl HInt for i32 {
    fn from_usize(v: usize) -> Self {
        v as i32
    }
    fn from_i64(v: i64) -> Self {
        v as i32
    }
    fn to_i64(self) -> i64 {
        self as i64
    }
}
impl HInt for i64 {
    fn from_usize(v: usize) -> Self {
        v as i64
    }
    fn from_i64(v: i64) -> Self {
        v
    }
    fn to_i64(self) -> i64 {
        self
    }
}

pub fn solve(model: &CompiledModel) -> SolveResponse {
    let class = model.problem_class;
    let lib = match native_libs::load(HIGHS_LIB) {
        Ok(l) => l,
        Err(e) => return SolveResponse::error("HiGHS", class, e),
    };
    if model.obj_nl.is_some() || !model.nlp_constraints.is_empty() || !model.soc_cones.is_empty() || !model.psd_cones.is_empty() {
        return SolveResponse::error("HiGHS", class, "HiGHS solves LP, MILP and convex QP models only");
    }
    type SizeFn = unsafe extern "C" fn(*const c_void) -> i32;
    // SAFETY: `Highs_getSizeofHighsInt(const void*)`; a null handle is allowed.
    let size = match unsafe { lib.get::<SizeFn>(b"Highs_getSizeofHighsInt\0") } {
        Ok(f) => unsafe { f(std::ptr::null()) },
        Err(_) => 4,
    };
    if size == 8 {
        run::<i64>(lib, model)
    } else {
        run::<i32>(lib, model)
    }
}

fn run<I: HInt>(lib: &'static libloading::Library, model: &CompiledModel) -> SolveResponse {
    let t0 = Instant::now();
    let class = model.problem_class;
    type Create = unsafe extern "C" fn() -> *mut c_void;
    type Destroy = unsafe extern "C" fn(*mut c_void);
    type Run = unsafe extern "C" fn(*mut c_void) -> i32;
    macro_rules! sym {
        ($t:ty, $n:literal) => {
            // SAFETY: symbol with this signature in the HiGHS C API.
            match unsafe { lib.get::<$t>(concat!($n, "\0").as_bytes()) } {
                Ok(s) => *s,
                Err(e) => return SolveResponse::error("HiGHS", class, format!("{}: {e}", $n)),
            }
        };
    }
    #[allow(clippy::type_complexity)]
    let pass: unsafe extern "C" fn(
        *mut c_void,
        I,
        I,
        I,
        I,
        I,
        I,
        I,
        f64,
        *const f64,
        *const f64,
        *const f64,
        *const f64,
        *const f64,
        *const I,
        *const I,
        *const f64,
        *const I,
        *const I,
        *const f64,
        *const I,
    ) -> I = {
        // SAFETY: `Highs_passModel` signature for HighsInt = I.
        match unsafe { lib.get(b"Highs_passModel\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, format!("Highs_passModel: {e}")),
        }
    };
    let create: Create = sym!(Create, "Highs_create");
    let destroy: Destroy = sym!(Destroy, "Highs_destroy");
    let run_fn: Run = sym!(Run, "Highs_run");
    let set_bool: unsafe extern "C" fn(*mut c_void, *const c_char, I) -> I = {
        // SAFETY: HiGHS C API signature.
        match unsafe { lib.get(b"Highs_setBoolOptionValue\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
        }
    };
    let set_int: unsafe extern "C" fn(*mut c_void, *const c_char, I) -> I =
        match unsafe { lib.get(b"Highs_setIntOptionValue\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
        };
    let set_dbl: unsafe extern "C" fn(*mut c_void, *const c_char, f64) -> I =
        match unsafe { lib.get(b"Highs_setDoubleOptionValue\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
        };
    let set_str: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> I =
        match unsafe { lib.get(b"Highs_setStringOptionValue\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
        };
    let model_status: unsafe extern "C" fn(*const c_void) -> I = match unsafe { lib.get(b"Highs_getModelStatus\0") } {
        Ok(s) => *s,
        Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
    };
    let obj_value: unsafe extern "C" fn(*const c_void) -> f64 = match unsafe { lib.get(b"Highs_getObjectiveValue\0") } {
        Ok(s) => *s,
        Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
    };
    let get_solution: unsafe extern "C" fn(*const c_void, *mut f64, *mut f64, *mut f64, *mut f64) -> I =
        match unsafe { lib.get(b"Highs_getSolution\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
        };
    let int_info: unsafe extern "C" fn(*const c_void, *const c_char, *mut I) -> I =
        match unsafe { lib.get(b"Highs_getIntInfoValue\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
        };
    let dbl_info: unsafe extern "C" fn(*const c_void, *const c_char, *mut f64) -> I =
        match unsafe { lib.get(b"Highs_getDoubleInfoValue\0") } {
            Ok(s) => *s,
            Err(e) => return SolveResponse::error("HiGHS", class, e.to_string()),
        };

    // ---- model in column form ------------------------------------------------------------
    let t_build = Instant::now();
    let n = model.vars.len();
    let m = model.constraints.len();
    let inf = f64::INFINITY;
    let big = |b: f64| if b >= 1e15 { inf } else if b <= -1e15 { -inf } else { b };
    let col_lower: Vec<f64> = model.vars.iter().map(|v| big(v.lower)).collect();
    let col_upper: Vec<f64> = model.vars.iter().map(|v| big(v.upper)).collect();
    let mut row_lower = Vec::with_capacity(m);
    let mut row_upper = Vec::with_capacity(m);
    let mut count = vec![0usize; n + 1];
    for c in &model.constraints {
        for &(j, _) in &c.coeffs {
            count[j + 1] += 1;
        }
        let (lo, hi) = match c.op {
            ConstraintOp::Le => (-inf, c.rhs),
            ConstraintOp::Ge => (c.rhs, inf),
            ConstraintOp::Eq => (c.rhs, c.rhs),
        };
        row_lower.push(lo);
        row_upper.push(hi);
    }
    for j in 0..n {
        count[j + 1] += count[j];
    }
    let nnz = count[n];
    let mut next = count.clone();
    let mut a_index = vec![I::default(); nnz];
    let mut a_value = vec![0.0; nnz];
    for (r, c) in model.constraints.iter().enumerate() {
        for &(j, v) in &c.coeffs {
            let p = next[j];
            next[j] += 1;
            a_index[p] = I::from_usize(r);
            a_value[p] = v;
        }
    }
    let a_start: Vec<I> = count[..n].iter().map(|&s| I::from_usize(s)).collect();
    // Hessian of 0.5 x'Qx, lower triangle by columns: c x_i x_j gives Q_ij = c (i != j), Q_ii = 2c
    let mut q: Vec<(usize, usize, f64)> = model
        .obj_quad
        .iter()
        .map(|&(i, j, c)| {
            let (r, col) = if i >= j { (i, j) } else { (j, i) };
            (col, r, if i == j { 2.0 * c } else { c })
        })
        .collect();
    q.sort_unstable_by_key(|t| (t.0, t.1));
    let mut q_start = vec![I::default(); if q.is_empty() { 0 } else { n }];
    let mut q_index = Vec::with_capacity(q.len());
    let mut q_value = Vec::with_capacity(q.len());
    if !q.is_empty() {
        let mut p = 0;
        for col in 0..n {
            q_start[col] = I::from_usize(q_index.len());
            while p < q.len() && q[p].0 == col {
                q_index.push(I::from_usize(q[p].1));
                q_value.push(q[p].2);
                p += 1;
            }
        }
    }
    let integral = model.vars.iter().any(|v| matches!(v.var_type, VarType::Binary | VarType::Integer));
    let integrality: Vec<I> = model
        .vars
        .iter()
        .map(|v| I::from_usize(matches!(v.var_type, VarType::Binary | VarType::Integer) as usize))
        .collect();
    let sense = if matches!(model.sense, ObjSense::Maximize) { -1 } else { 1 };
    let build_ms = t_build.elapsed().as_secs_f64() * 1e3;

    // SAFETY: Highs_create returns a fresh handle, destroyed below.
    let h = unsafe { create() };
    let opt = |s: &str| CString::new(s).unwrap();
    // SAFETY: valid handle and strings.
    unsafe {
        set_bool(h, opt("output_flag").as_ptr(), I::from_usize(std::env::var_os("FOSI_HIGHS_LOG").is_some() as usize));
    }
    let mut logs = Vec::new();
    for (k, v) in &model.solver_options {
        let key = match k.as_str() {
            "mip_gap" => "mip_rel_gap",
            other => other,
        };
        let ck = opt(key);
        // SAFETY: valid handle and NUL-terminated strings; a wrong type is rejected by HiGHS.
        let ok = unsafe {
            if let Ok(i) = v.parse::<i64>() {
                set_int(h, ck.as_ptr(), I::from_i64(i)).to_i64() == 0
                    || set_dbl(h, ck.as_ptr(), i as f64).to_i64() == 0
            } else if let Ok(d) = v.parse::<f64>() {
                set_dbl(h, ck.as_ptr(), d).to_i64() == 0
            } else if v == "true" || v == "false" {
                set_bool(h, ck.as_ptr(), I::from_usize((v == "true") as usize)).to_i64() == 0
            } else {
                set_str(h, ck.as_ptr(), opt(v).as_ptr()).to_i64() == 0
            }
        };
        if !ok {
            logs.push(format!("[HiGHS] option '{k}' = '{v}' was not accepted"));
        }
    }
    let null_i: *const I = std::ptr::null();
    let null_f: *const f64 = std::ptr::null();
    // SAFETY: every array has the length HiGHS is told; unused arrays are null.
    let st = unsafe {
        pass(
            h,
            I::from_usize(n),
            I::from_usize(m),
            I::from_usize(nnz),
            I::from_usize(q_value.len()),
            I::from_usize(1), // column-wise matrix
            I::from_usize(1), // triangular Hessian
            I::from_i64(sense),
            model.obj_const,
            model.obj_linear.as_ptr(),
            col_lower.as_ptr(),
            col_upper.as_ptr(),
            row_lower.as_ptr(),
            row_upper.as_ptr(),
            if nnz > 0 { a_start.as_ptr() } else { null_i },
            if nnz > 0 { a_index.as_ptr() } else { null_i },
            if nnz > 0 { a_value.as_ptr() } else { null_f },
            if q_value.is_empty() { null_i } else { q_start.as_ptr() },
            if q_value.is_empty() { null_i } else { q_index.as_ptr() },
            if q_value.is_empty() { null_f } else { q_value.as_ptr() },
            if integral { integrality.as_ptr() } else { null_i },
        )
    };
    if st.to_i64() < 0 {
        unsafe { destroy(h) };
        return SolveResponse::error("HiGHS", class, "Highs_passModel rejected the model");
    }
    let t_run = Instant::now();
    // SAFETY: valid handle.
    unsafe { run_fn(h) };
    let run_s = t_run.elapsed().as_secs_f64();
    let ms = unsafe { model_status(h) }.to_i64();
    let mut x = vec![0.0; n];
    let mut col_dual = vec![0.0; n];
    let mut row_value = vec![0.0; m];
    let mut row_dual = vec![0.0; m];
    let mut primal_status = I::default();
    let mut iters = I::default();
    let mut gap = f64::NAN;
    // SAFETY: buffers sized n and m.
    unsafe {
        get_solution(h, x.as_mut_ptr(), col_dual.as_mut_ptr(), row_value.as_mut_ptr(), row_dual.as_mut_ptr());
        int_info(h, opt("primal_solution_status").as_ptr(), &mut primal_status);
        let key = if integral { "mip_node_count" } else { "simplex_iteration_count" };
        let mut it64 = 0i64;
        if integral {
            // mip_node_count is a 64-bit info value
            type I64Info = unsafe extern "C" fn(*const c_void, *const c_char, *mut i64) -> i32;
            if let Ok(f) = lib.get::<I64Info>(b"Highs_getInt64InfoValue\0") {
                f(h, opt(key).as_ptr(), &mut it64);
            }
            dbl_info(h, opt("mip_gap").as_ptr(), &mut gap);
        } else {
            int_info(h, opt(key).as_ptr(), &mut iters);
            it64 = iters.to_i64();
        }
        iters = I::from_usize(it64.max(0) as usize);
    }
    let obj = unsafe { obj_value(h) };
    unsafe { destroy(h) };

    let feasible = primal_status.to_i64() == 2;
    let (status, text) = match ms {
        7 => (SolveStatus::Optimal, "Optimal"),
        8 => (SolveStatus::Infeasible, "Infeasible"),
        9 => (SolveStatus::Infeasible, "Unbounded or infeasible"),
        10 => (SolveStatus::Unbounded, "Unbounded"),
        11 | 12 | 13 | 14 | 16 | 17 if feasible => (SolveStatus::Suboptimal, "Stopped at a limit with a feasible point"),
        13 => (SolveStatus::Error, "Time limit reached without a feasible point"),
        14 => (SolveStatus::Error, "Iteration limit reached without a feasible point"),
        _ => (SolveStatus::Error, "Solver error"),
    };
    logs.insert(
        0,
        format!(
            "[HiGHS C API] {n} columns, {m} rows, {nnz} nonzeros{}; model handed over in {build_ms:.1} ms",
            if q_value.is_empty() { String::new() } else { format!(", {} Hessian nonzeros", q_value.len()) }
        ),
    );
    logs.push(format!("[HiGHS C API] {text} in {run_s:.3} s"));
    let has_point = matches!(status, SolveStatus::Optimal | SolveStatus::Suboptimal);
    SolveResponse {
        status,
        solver_used: "HiGHS".into(),
        model_class: class,
        objective: if has_point { Some(obj) } else { None },
        var_solutions: SolveResponse::build_var_solutions(model, &x),
        primal_values: x,
        solve_time_ms: t0.elapsed().as_secs_f64() * 1e3,
        iterations: iters.to_i64().max(0) as usize,
        mip_gap: if integral && gap.is_finite() { Some(gap) } else { None },
        bridge_used: None,
        bridge_warning: None,
        telemetry: vec![],
        logs,
        infeasible_constraints: vec![],
    }
}
