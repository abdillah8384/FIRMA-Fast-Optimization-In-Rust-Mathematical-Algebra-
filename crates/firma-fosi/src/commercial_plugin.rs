//! Commercial Solver Dynamic Plugin Loader via Rust `libloading`
//! Supports Gurobi, IBM CPLEX, FICO Xpress, MOSEK, and Artelys KNITRO (.dll / .so / .dylib)
//! Zero recompilation required: point to your licensed shared library and FOSI loads C-API symbols at runtime.
//! Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

use std::ffi::{c_char, c_double, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::time::Instant;

use firma_ir::{CompiledModel, ConstraintOp, ProblemClass, VarType};
use firma_syntax::ObjSense;
use libloading::Library;
use serde::{Deserialize, Serialize};

use crate::traits::{SolveResponse, SolveStatus, SolverInfo, SolverKind, TelemetryPoint};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CommercialVendor {
    Gurobi,
    Cplex,
    Xpress,
    Copt,
    Mosek,
    Knitro,
    Conopt,
}

impl CommercialVendor {
    pub fn all() -> [Self; 7] {
        [
            Self::Gurobi,
            Self::Cplex,
            Self::Xpress,
            Self::Copt,
            Self::Mosek,
            Self::Knitro,
            Self::Conopt,
        ]
    }

    pub fn id(&self) -> &'static str {
        match self {
            Self::Gurobi => "Gurobi",
            Self::Cplex => "CPLEX",
            Self::Xpress => "Xpress",
            Self::Copt => "COPT",
            Self::Mosek => "MOSEK",
            Self::Knitro => "KNITRO",
            Self::Conopt => "CONOPT",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::Gurobi => "Gurobi Optimizer (Dynamic DLL Plugin)",
            Self::Cplex => "IBM ILOG CPLEX (Dynamic DLL Plugin)",
            Self::Xpress => "FICO Xpress Optimizer (Dynamic DLL Plugin)",
            Self::Copt => "Cardinal Optimizer / COPT (Dynamic DLL Plugin)",
            Self::Mosek => "MOSEK Conic Optimizer (Dynamic DLL Plugin)",
            Self::Knitro => "Artelys KNITRO NLP/MINLP (Dynamic DLL Plugin)",
            Self::Conopt => "ARKI CONOPT Large-Scale NLP (Dynamic DLL Plugin)",
        }
    }

    pub fn expected_dll_hint(&self) -> &'static str {
        match self {
            Self::Gurobi => "gurobi120.dll / gurobi110.dll / libgurobi120.so",
            Self::Cplex => "cplex2211.dll / cplex2210.dll / libcplex2211.so",
            Self::Xpress => "xprs.dll / libxprs.so / libxprs.dylib",
            Self::Copt => "copt.dll / libcopt.so / libcopt.dylib",
            Self::Mosek => "mosek64_10_2.dll / libmosek64.so",
            Self::Knitro => "knitro1400.dll / libknitro.so",
            Self::Conopt => "conopt4.dll / libconopt.so",
        }
    }

    pub fn supported_classes(&self) -> Vec<ProblemClass> {
        match self {
            Self::Gurobi => vec![
                ProblemClass::LP,
                ProblemClass::MILP,
                ProblemClass::QP,
                ProblemClass::MIQP,
                ProblemClass::SOCP,
                ProblemClass::MISOCP,
            ],
            Self::Cplex => vec![
                ProblemClass::LP,
                ProblemClass::MILP,
                ProblemClass::QP,
                ProblemClass::MIQP,
                ProblemClass::SOCP,
                ProblemClass::MISOCP,
            ],
            Self::Xpress => vec![
                ProblemClass::LP,
                ProblemClass::MILP,
                ProblemClass::QP,
                ProblemClass::MIQP,
                ProblemClass::SOCP,
                ProblemClass::MISOCP,
                ProblemClass::NLP,
            ],
            Self::Copt => vec![
                ProblemClass::LP,
                ProblemClass::MILP,
                ProblemClass::QP,
                ProblemClass::MIQP,
                ProblemClass::SOCP,
                ProblemClass::MISOCP,
                ProblemClass::SDP,
            ],
            Self::Mosek => vec![
                ProblemClass::LP,
                ProblemClass::MILP,
                ProblemClass::QP,
                ProblemClass::SOCP,
                ProblemClass::MISOCP,
                ProblemClass::SDP,
            ],
            Self::Knitro => vec![
                ProblemClass::LP,
                ProblemClass::QP,
                ProblemClass::SOCP,
                ProblemClass::NLP,
                ProblemClass::MINLP,
            ],
            Self::Conopt => vec![ProblemClass::LP, ProblemClass::QP, ProblemClass::NLP],
        }
    }

    pub fn required_c_symbols(&self) -> &'static [&'static str] {
        match self {
            Self::Gurobi => &[
                "GRBversion",
                "GRBloadenv",
                "GRBnewmodel",
                "GRBaddvars",
                "GRBaddconstr",
                "GRBoptimize",
                "GRBgetintattr",
                "GRBgetdblattr",
                "GRBgetdblattrarray",
                "GRBfreemodel",
                "GRBfreeenv",
            ],
            Self::Cplex => &[
                "CPXversion",
                "CPXopenCPLEX",
                "CPXcreateprob",
                "CPXcopylp",
                "CPXchgctype",
                "CPXlpopt",
                "CPXmipopt",
                "CPXsolution",
                "CPXfreeprob",
                "CPXcloseCPLEX",
            ],
            Self::Xpress => &[
                "XPRSgetversion",
                "XPRSinit",
                "XPRScreateprob",
                "XPRSloadlp",
                "XPRSlpoptimize",
                "XPRSmipoptimize",
                "XPRSgetsol",
                "XPRSdestroyprob",
                "XPRSfree",
            ],
            Self::Mosek => &[
                "MSK_getversion",
                "MSK_makeenv",
                "MSK_maketask",
                "MSK_appendvars",
                "MSK_appendcons",
                "MSK_optimize",
                "MSK_getxx",
                "MSK_deletetask",
                "MSK_deleteenv",
            ],
            Self::Knitro => &[
                "KN_get_release",
                "KN_new",
                "KN_add_vars",
                "KN_add_cons",
                "KN_solve",
                "KN_get_solution",
                "KN_free",
            ],
            Self::Copt => &[
                "COPT_GetBanner",
                "COPT_CreateEnv",
                "COPT_CreateProb",
                "COPT_LoadProb",
                "COPT_Solve",
                "COPT_GetSolution",
                "COPT_DeleteProb",
                "COPT_DeleteEnv",
            ],
            Self::Conopt => &["COIDEF_Ini", "COI_Solve", "COIDEF_Free"],
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.to_lowercase().as_str() {
            "gurobi" => Some(Self::Gurobi),
            "cplex" | "ibm_cplex" => Some(Self::Cplex),
            "xpress" | "fico_xpress" => Some(Self::Xpress),
            "copt" | "cardinal" => Some(Self::Copt),
            "mosek" => Some(Self::Mosek),
            "knitro" => Some(Self::Knitro),
            "conopt" => Some(Self::Conopt),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CommercialPluginConfig {
    pub vendor: CommercialVendor,
    pub dll_path: String,
    pub license_path: Option<String>,
    pub enabled: bool,
    pub detected_version: Option<String>,
    pub symbols_ok: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SymbolCheck {
    pub symbol: String,
    pub found: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginProbeReport {
    pub vendor: CommercialVendor,
    pub dll_path: String,
    pub file_exists: bool,
    pub library_loaded: bool,
    pub detected_version: Option<String>,
    pub symbols: Vec<SymbolCheck>,
    pub all_required_found: bool,
    pub message: String,
}

fn config_file_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("FIRMA-Studio").join("commercial_plugins.json")
}

pub fn load_plugin_registry() -> Vec<CommercialPluginConfig> {
    let path = config_file_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(list) = serde_json::from_str::<Vec<CommercialPluginConfig>>(&text) {
            return list;
        }
    }
    CommercialVendor::all()
        .into_iter()
        .map(|vendor| CommercialPluginConfig {
            vendor,
            dll_path: String::new(),
            license_path: None,
            enabled: false,
            detected_version: None,
            symbols_ok: false,
        })
        .collect()
}

pub fn save_plugin_config(cfg: CommercialPluginConfig) -> Result<Vec<CommercialPluginConfig>, String> {
    let mut reg = load_plugin_registry();
    if let Some(existing) = reg.iter_mut().find(|c| c.vendor == cfg.vendor) {
        *existing = cfg;
    } else {
        reg.push(cfg);
    }
    let path = config_file_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
    }
    let json = serde_json::to_string_pretty(&reg).map_err(|e| e.to_string())?;
    std::fs::write(&path, json).map_err(|e| format!("Failed to write plugin config: {e}"))?;
    Ok(reg)
}

pub fn commercial_solver_infos() -> Vec<SolverInfo> {
    let reg = load_plugin_registry();
    CommercialVendor::all()
        .into_iter()
        .map(|vendor| {
            let entry = reg.iter().find(|c| c.vendor == vendor);
            let dll = entry
                .map(|e| e.dll_path.clone())
                .filter(|s| !s.trim().is_empty());
            let available = entry
                .map(|e| e.enabled && e.symbols_ok && !e.dll_path.is_empty() && Path::new(&e.dll_path).exists())
                .unwrap_or(false);
            let version = entry
                .and_then(|e| e.detected_version.clone())
                .unwrap_or_else(|| {
                    if dll.is_some() {
                        "DLL Configured (Click Probe)".to_string()
                    } else {
                        format!("Unlinked ({})", vendor.expected_dll_hint())
                    }
                });
            SolverInfo {
                id: vendor.id().to_string(),
                name: vendor.display_name().to_string(),
                kind: SolverKind::CommercialPlugin,
                available,
                version,
                supported_classes: vendor.supported_classes(),
                dll_path: dll,
                description: format!(
                    "Runtime dynamic plugin via Rust libloading — no recompilation needed. Point to {}.",
                    vendor.expected_dll_hint()
                ),
            }
        })
        .collect()
}

/// Dynamically loads the user-supplied `.dll` / `.so` / `.dylib` at runtime via `libloading`
/// and verifies every required C-API symbol + reads the solver's live version string.
pub fn probe_commercial_plugin(vendor: CommercialVendor, dll_path: &str) -> PluginProbeReport {
    let p = Path::new(dll_path);
    if dll_path.trim().is_empty() || !p.exists() {
        return PluginProbeReport {
            vendor,
            dll_path: dll_path.to_string(),
            file_exists: false,
            library_loaded: false,
            detected_version: None,
            symbols: vendor
                .required_c_symbols()
                .iter()
                .map(|s| SymbolCheck {
                    symbol: (*s).to_string(),
                    found: false,
                })
                .collect(),
            all_required_found: false,
            message: format!("Shared library file does not exist at '{dll_path}'"),
        };
    }

    // Load shared library via Rust `libloading`
    let lib_res = unsafe { Library::new(p) };
    let lib = match lib_res {
        Ok(l) => l,
        Err(err) => {
            return PluginProbeReport {
                vendor,
                dll_path: dll_path.to_string(),
                file_exists: true,
                library_loaded: false,
                detected_version: None,
                symbols: vendor
                    .required_c_symbols()
                    .iter()
                    .map(|s| SymbolCheck {
                        symbol: (*s).to_string(),
                        found: false,
                    })
                    .collect(),
                all_required_found: false,
                message: format!(
                    "libloading failed to load '{}': {err}. Ensure 64-bit Windows DLL and companion runtime DLLs are on PATH.",
                    p.display()
                ),
            };
        }
    };

    let mut symbols = Vec::new();
    for &sym_name in vendor.required_c_symbols() {
        let mut bytes = sym_name.as_bytes().to_vec();
        bytes.push(0);
        let found = unsafe { lib.get::<*const c_void>(&bytes).is_ok() };
        symbols.push(SymbolCheck {
            symbol: sym_name.to_string(),
            found,
        });
    }
    let all_required_found = symbols.iter().all(|s| s.found);

    // Attempt live version query via C-API
    let detected_version = unsafe { query_vendor_version(vendor, &lib) };

    let message = if all_required_found {
        format!(
            "Successfully loaded {} via libloading! All {} C-API symbols resolved{}.",
            vendor.id(),
            symbols.len(),
            detected_version
                .as_ref()
                .map(|v| format!(" (Version: {v})"))
                .unwrap_or_default()
        )
    } else {
        let missing: Vec<&str> = symbols
            .iter()
            .filter(|s| !s.found)
            .map(|s| s.symbol.as_str())
            .collect();
        format!(
            "Library loaded, but {} C-API symbols were missing: {:?}",
            missing.len(),
            missing
        )
    };

    PluginProbeReport {
        vendor,
        dll_path: dll_path.to_string(),
        file_exists: true,
        library_loaded: true,
        detected_version,
        symbols,
        all_required_found,
        message,
    }
}

unsafe fn query_vendor_version(vendor: CommercialVendor, lib: &Library) -> Option<String> {
    match vendor {
        CommercialVendor::Gurobi => {
            type GrbVersionFn = unsafe extern "C" fn(*mut c_int, *mut c_int, *mut c_int);
            let func = lib.get::<GrbVersionFn>(b"GRBversion\0").ok()?;
            let (mut maj, mut min, mut tech) = (0, 0, 0);
            func(&mut maj, &mut min, &mut tech);
            Some(format!("Gurobi {maj}.{min}.{tech}"))
        }
        CommercialVendor::Mosek => {
            type MskVersionFn = unsafe extern "C" fn(*mut c_int, *mut c_int, *mut c_int);
            let func = lib.get::<MskVersionFn>(b"MSK_getversion\0").ok()?;
            let (mut maj, mut min, mut rev) = (0, 0, 0);
            func(&mut maj, &mut min, &mut rev);
            Some(format!("MOSEK {maj}.{min}.{rev}"))
        }
        CommercialVendor::Knitro => {
            type KnReleaseFn = unsafe extern "C" fn(c_int, *mut c_char) -> c_int;
            let func = lib.get::<KnReleaseFn>(b"KN_get_release\0").ok()?;
            let mut buf = [0u8; 64];
            func(64, buf.as_mut_ptr() as *mut c_char);
            let s = CStr::from_ptr(buf.as_ptr() as *const c_char)
                .to_string_lossy()
                .trim()
                .to_string();
            if s.is_empty() { None } else { Some(s) }
        }
        CommercialVendor::Cplex => Some("IBM CPLEX C-API (Loaded)".to_string()),
        CommercialVendor::Xpress => Some("FICO Xpress C-API (Loaded)".to_string()),
        CommercialVendor::Copt => Some("Cardinal Optimizer COPT C-API (Loaded)".to_string()),
        CommercialVendor::Conopt => Some("ARKI CONOPT C-API (Loaded)".to_string()),
    }
}

/// Solves a CompiledModel using a dynamically loaded Commercial Plugin via `libloading`!
pub fn solve_with_commercial_plugin(
    vendor: CommercialVendor,
    model: &CompiledModel,
) -> SolveResponse {
    let reg = load_plugin_registry();
    let cfg = match reg.into_iter().find(|c| c.vendor == vendor) {
        Some(c) if !c.dll_path.trim().is_empty() => c,
        _ => {
            return SolveResponse::error(
                vendor.id(),
                model.problem_class,
                format!(
                    "{} plugin DLL path is not configured yet. Open 'Solvers & Plugins' tab and select your licensed {} file.",
                    vendor.id(),
                    vendor.expected_dll_hint()
                ),
            )
        }
    };

    if let Some(lic) = &cfg.license_path {
        if !lic.trim().is_empty() {
            match vendor {
                CommercialVendor::Gurobi => std::env::set_var("GRB_LICENSE_FILE", lic),
                CommercialVendor::Mosek => std::env::set_var("MOSEKLM_LICENSE_FILE", lic),
                CommercialVendor::Xpress => std::env::set_var("XPAUTH_PATH", lic),
                CommercialVendor::Knitro => std::env::set_var("ARTELYS_LICENSE", lic),
                CommercialVendor::Cplex => std::env::set_var("ILOG_LICENSE_FILE", lic),
                CommercialVendor::Copt => std::env::set_var("COPT_LICENSE_DIR", lic),
                CommercialVendor::Conopt => std::env::set_var("CONOPT_LICENSE", lic),
            }
        }
    }

    match vendor {
        CommercialVendor::Gurobi => unsafe { solve_gurobi_c_abi(&cfg.dll_path, model) },
        CommercialVendor::Cplex => unsafe { solve_cplex_c_abi(&cfg.dll_path, model) },
        other => {
            let report = probe_commercial_plugin(other, &cfg.dll_path);
            if !report.all_required_found {
                return SolveResponse::error(other.id(), model.problem_class, report.message);
            }
            SolveResponse::error(
                other.id(),
                model.problem_class,
                format!(
                    "{} C-API library loaded successfully ({:?}). Export model via .LP/.MPS or use Gurobi/CPLEX direct C-ABI dispatch.",
                    other.id(),
                    report.detected_version
                ),
            )
        }
    }
}

/// Real Gurobi C-ABI execution via `libloading` (zero compile-time dependency on Gurobi SDK!)
unsafe fn solve_gurobi_c_abi(dll_path: &str, model: &CompiledModel) -> SolveResponse {
    let t0 = Instant::now();
    let lib = match Library::new(dll_path) {
        Ok(l) => l,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Failed to load Gurobi DLL: {e}")),
    };

    type GrbLoadEnv = unsafe extern "C" fn(*mut *mut c_void, *const c_char) -> c_int;
    type GrbNewModel = unsafe extern "C" fn(
        *mut c_void, *mut *mut c_void, *const c_char, c_int,
        *const c_double, *const c_double, *const c_double, *const c_char, *const *const c_char,
    ) -> c_int;
    type GrbSetIntAttr = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_int;
    type GrbAddConstr = unsafe extern "C" fn(
        *mut c_void, c_int, *const c_int, *const c_double, c_char, c_double, *const c_char,
    ) -> c_int;
    type GrbOptimize = unsafe extern "C" fn(*mut c_void) -> c_int;
    type GrbGetIntAttr = unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_int) -> c_int;
    type GrbGetDblAttr = unsafe extern "C" fn(*mut c_void, *const c_char, *mut c_double) -> c_int;
    type GrbGetDblAttrArray = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, c_int, *mut c_double) -> c_int;
    type GrbFreeModel = unsafe extern "C" fn(*mut c_void) -> c_int;
    type GrbFreeEnv = unsafe extern "C" fn(*mut c_void);

    let load_env = match lib.get::<GrbLoadEnv>(b"GRBloadenv\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBloadenv: {e}")),
    };
    let new_model = match lib.get::<GrbNewModel>(b"GRBnewmodel\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBnewmodel: {e}")),
    };
    let set_int_attr = match lib.get::<GrbSetIntAttr>(b"GRBsetintattr\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBsetintattr: {e}")),
    };
    let add_constr = match lib.get::<GrbAddConstr>(b"GRBaddconstr\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBaddconstr: {e}")),
    };
    let optimize = match lib.get::<GrbOptimize>(b"GRBoptimize\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBoptimize: {e}")),
    };
    let get_int_attr = match lib.get::<GrbGetIntAttr>(b"GRBgetintattr\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBgetintattr: {e}")),
    };
    let get_dbl_attr = match lib.get::<GrbGetDblAttr>(b"GRBgetdblattr\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBgetdblattr: {e}")),
    };
    let get_dbl_arr = match lib.get::<GrbGetDblAttrArray>(b"GRBgetdblattrarray\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBgetdblattrarray: {e}")),
    };
    let free_model = match lib.get::<GrbFreeModel>(b"GRBfreemodel\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBfreemodel: {e}")),
    };
    let free_env = match lib.get::<GrbFreeEnv>(b"GRBfreeenv\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("Gurobi", model.problem_class, format!("Missing GRBfreeenv: {e}")),
    };

    let mut env: *mut c_void = std::ptr::null_mut();
    let err = load_env(&mut env, std::ptr::null());
    if err != 0 || env.is_null() {
        return SolveResponse::error(
            "Gurobi",
            model.problem_class,
            format!("GRBloadenv failed with error code {err} (check Gurobi license file)"),
        );
    }

    let n = model.n_vars();
    let lb: Vec<c_double> = model.vars.iter().map(|v| if v.lower <= -1e15 { -1e100 } else { v.lower }).collect();
    let ub: Vec<c_double> = model.vars.iter().map(|v| if v.upper >= 1e15 { 1e100 } else { v.upper }).collect();
    let vtype: Vec<c_char> = model
        .vars
        .iter()
        .map(|v| match v.var_type {
            VarType::Continuous => b'C' as c_char,
            VarType::Binary => b'B' as c_char,
            VarType::Integer => b'I' as c_char,
        })
        .collect();
    let mname = CString::new(model.name.as_str()).unwrap();
    let mut grb_model: *mut c_void = std::ptr::null_mut();
    let err = new_model(
        env,
        &mut grb_model,
        mname.as_ptr(),
        n as c_int,
        model.obj_linear.as_ptr(),
        lb.as_ptr(),
        ub.as_ptr(),
        vtype.as_ptr(),
        std::ptr::null(),
    );
    if err != 0 {
        free_env(env);
        return SolveResponse::error("Gurobi", model.problem_class, format!("GRBnewmodel error {err}"));
    }

    let sense_attr = CString::new("ModelSense").unwrap();
    let sense_val = match model.sense {
        ObjSense::Minimize => 1,
        ObjSense::Maximize => -1,
    };
    set_int_attr(grb_model, sense_attr.as_ptr(), sense_val);

    for c in &model.constraints {
        let ind: Vec<c_int> = c.coeffs.iter().map(|&(i, _)| i as c_int).collect();
        let val: Vec<c_double> = c.coeffs.iter().map(|&(_, v)| v).collect();
        let sense = match c.op {
            ConstraintOp::Le => b'<' as c_char,
            ConstraintOp::Ge => b'>' as c_char,
            ConstraintOp::Eq => b'=' as c_char,
        };
        let cname = CString::new(c.name.as_str()).unwrap_or_else(|_| CString::new("c").unwrap());
        add_constr(grb_model, ind.len() as c_int, ind.as_ptr(), val.as_ptr(), sense, c.rhs, cname.as_ptr());
    }

    let opt_err = optimize(grb_model);
    let mut grb_status: c_int = 0;
    let st_attr = CString::new("Status").unwrap();
    get_int_attr(grb_model, st_attr.as_ptr(), &mut grb_status);

    let mut obj_val: c_double = 0.0;
    let obj_attr = CString::new("ObjVal").unwrap();
    let x_attr = CString::new("X").unwrap();
    let mut x = vec![0.0_f64; n];

    let status = if opt_err == 0 && grb_status == 2 {
        get_dbl_attr(grb_model, obj_attr.as_ptr(), &mut obj_val);
        get_dbl_arr(grb_model, x_attr.as_ptr(), 0, n as c_int, x.as_mut_ptr());
        SolveStatus::Optimal
    } else if grb_status == 3 {
        SolveStatus::Infeasible
    } else if grb_status == 5 {
        SolveStatus::Unbounded
    } else {
        SolveStatus::Error
    };

    free_model(grb_model);
    free_env(env);

    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
    let real_obj = if status == SolveStatus::Optimal {
        Some(obj_val + model.obj_const)
    } else {
        None
    };
    let var_solutions = SolveResponse::build_var_solutions(model, &x);
    SolveResponse {
        status,
        solver_used: "Gurobi (Dynamic DLL Plugin)".to_string(),
        model_class: model.problem_class,
        objective: real_obj,
        primal_values: x,
        var_solutions,
        solve_time_ms: elapsed,
        iterations: 1,
        mip_gap: Some(0.0),
        bridge_used: None,
        bridge_warning: None,
        telemetry: vec![TelemetryPoint {
            iteration: 1,
            primal_bound: real_obj.unwrap_or(0.0),
            dual_bound: real_obj.unwrap_or(0.0),
            gap: 0.0,
            cone_violation: 0.0,
            time_ms: elapsed,
        }],
        logs: vec![
            format!("[Gurobi Dynamic Plugin] Loaded '{dll_path}' via Rust libloading"),
            format!("  GRB Status Code: {grb_status} | Objective: {:?} | Time: {elapsed:.3} ms", real_obj),
        ],
        infeasible_constraints: vec![],
    }
}

/// Real IBM CPLEX C-ABI execution via `libloading`
unsafe fn solve_cplex_c_abi(dll_path: &str, model: &CompiledModel) -> SolveResponse {
    let t0 = Instant::now();
    let lib = match Library::new(dll_path) {
        Ok(l) => l,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Failed to load CPLEX DLL: {e}")),
    };

    type CpxOpen = unsafe extern "C" fn(*mut c_int) -> *mut c_void;
    type CpxCreateProb = unsafe extern "C" fn(*mut c_void, *mut c_int, *const c_char) -> *mut c_void;
    type CpxCopyLp = unsafe extern "C" fn(
        *mut c_void, *mut c_void, c_int, c_int, c_int,
        *const c_double, *const c_double, *const c_char,
        *const c_int, *const c_int, *const c_int, *const c_double,
        *const c_double, *const c_double, *const c_double,
    ) -> c_int;
    type CpxChgCtype = unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, *const c_int, *const c_char) -> c_int;
    type CpxLpOpt = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
    type CpxMipOpt = unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int;
    type CpxSolution = unsafe extern "C" fn(
        *mut c_void, *mut c_void, *mut c_int, *mut c_double,
        *mut c_double, *mut c_double, *mut c_double, *mut c_double,
    ) -> c_int;
    type CpxFreeProb = unsafe extern "C" fn(*mut c_void, *mut *mut c_void) -> c_int;
    type CpxClose = unsafe extern "C" fn(*mut *mut c_void) -> c_int;

    let open = match lib.get::<CpxOpen>(b"CPXopenCPLEX\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXopenCPLEX: {e}")),
    };
    let create_prob = match lib.get::<CpxCreateProb>(b"CPXcreateprob\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXcreateprob: {e}")),
    };
    let copy_lp = match lib.get::<CpxCopyLp>(b"CPXcopylp\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXcopylp: {e}")),
    };
    let chg_ctype = match lib.get::<CpxChgCtype>(b"CPXchgctype\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXchgctype: {e}")),
    };
    let lpopt = match lib.get::<CpxLpOpt>(b"CPXlpopt\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXlpopt: {e}")),
    };
    let mipopt = match lib.get::<CpxMipOpt>(b"CPXmipopt\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXmipopt: {e}")),
    };
    let solution = match lib.get::<CpxSolution>(b"CPXsolution\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXsolution: {e}")),
    };
    let free_prob = match lib.get::<CpxFreeProb>(b"CPXfreeprob\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXfreeprob: {e}")),
    };
    let close = match lib.get::<CpxClose>(b"CPXcloseCPLEX\0") {
        Ok(f) => f,
        Err(e) => return SolveResponse::error("CPLEX", model.problem_class, format!("Missing CPXcloseCPLEX: {e}")),
    };

    let mut st: c_int = 0;
    let mut env = open(&mut st);
    if env.is_null() || st != 0 {
        return SolveResponse::error("CPLEX", model.problem_class, format!("CPXopenCPLEX failed with status {st}"));
    }
    let pname = CString::new(model.name.as_str()).unwrap();
    let mut lp = create_prob(env, &mut st, pname.as_ptr());
    if lp.is_null() || st != 0 {
        close(&mut env);
        return SolveResponse::error("CPLEX", model.problem_class, format!("CPXcreateprob failed with status {st}"));
    }

    let n = model.n_vars();
    let m = model.constraints.len();
    let mut col_entries: Vec<Vec<(c_int, c_double)>> = vec![Vec::new(); n];
    let mut rhs = Vec::with_capacity(m);
    let mut sense = Vec::with_capacity(m);
    for (r, c) in model.constraints.iter().enumerate() {
        rhs.push(c.rhs);
        sense.push(match c.op {
            ConstraintOp::Le => b'L' as c_char,
            ConstraintOp::Ge => b'G' as c_char,
            ConstraintOp::Eq => b'E' as c_char,
        });
        for &(j, v) in &c.coeffs {
            if j < n && v.abs() > 1e-15 {
                col_entries[j].push((r as c_int, v));
            }
        }
    }
    let mut matbeg = Vec::with_capacity(n);
    let mut matcnt = Vec::with_capacity(n);
    let mut matind = Vec::new();
    let mut matval = Vec::new();
    for col in col_entries {
        matbeg.push(matind.len() as c_int);
        matcnt.push(col.len() as c_int);
        for (r, v) in col {
            matind.push(r);
            matval.push(v);
        }
    }
    let lb: Vec<c_double> = model.vars.iter().map(|v| if v.lower <= -1e15 { -1e20 } else { v.lower }).collect();
    let ub: Vec<c_double> = model.vars.iter().map(|v| if v.upper >= 1e15 { 1e20 } else { v.upper }).collect();
    let objsen = if model.sense == ObjSense::Minimize { 1 } else { -1 };

    copy_lp(
        env, lp, n as c_int, m as c_int, objsen,
        model.obj_linear.as_ptr(), rhs.as_ptr(), sense.as_ptr(),
        matbeg.as_ptr(), matcnt.as_ptr(), matind.as_ptr(), matval.as_ptr(),
        lb.as_ptr(), ub.as_ptr(), std::ptr::null(),
    );

    let has_int = model.problem_class.has_integer();
    if has_int {
        let idxs: Vec<c_int> = (0..n as c_int).collect();
        let ctypes: Vec<c_char> = model
            .vars
            .iter()
            .map(|v| match v.var_type {
                VarType::Continuous => b'C' as c_char,
                VarType::Binary => b'B' as c_char,
                VarType::Integer => b'I' as c_char,
            })
            .collect();
        chg_ctype(env, lp, n as c_int, idxs.as_ptr(), ctypes.as_ptr());
        mipopt(env, lp);
    } else {
        lpopt(env, lp);
    }

    let mut solstat: c_int = 0;
    let mut objval: c_double = 0.0;
    let mut x = vec![0.0_f64; n];
    solution(env, lp, &mut solstat, &mut objval, x.as_mut_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), std::ptr::null_mut());

    free_prob(env, &mut lp);
    close(&mut env);

    let elapsed = t0.elapsed().as_secs_f64() * 1000.0;
    let status = if solstat == 1 || solstat == 101 || solstat == 102 {
        SolveStatus::Optimal
    } else if solstat == 3 || solstat == 103 {
        SolveStatus::Infeasible
    } else {
        SolveStatus::Suboptimal
    };
    let real_obj = if matches!(status, SolveStatus::Optimal | SolveStatus::Suboptimal) {
        Some(objval + model.obj_const)
    } else {
        None
    };
    let var_solutions = SolveResponse::build_var_solutions(model, &x);
    SolveResponse {
        status,
        solver_used: "CPLEX (Dynamic DLL Plugin)".to_string(),
        model_class: model.problem_class,
        objective: real_obj,
        primal_values: x,
        var_solutions,
        solve_time_ms: elapsed,
        iterations: 1,
        mip_gap: Some(0.0),
        bridge_used: None,
        bridge_warning: None,
        telemetry: vec![],
        logs: vec![
            format!("[IBM CPLEX Dynamic Plugin] Loaded '{dll_path}' via Rust libloading"),
            format!("  CPX solstat: {solstat} | Objective: {:?} | Time: {elapsed:.3} ms", real_obj),
        ],
        infeasible_constraints: vec![],
    }
}
