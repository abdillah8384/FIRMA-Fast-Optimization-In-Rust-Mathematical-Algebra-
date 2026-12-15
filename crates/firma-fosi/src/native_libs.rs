//! Finding and loading the shared libraries of the solvers FIRMA calls through their C APIs
//! (HiGHS, Ipopt). No interpreter or bridge process is involved: the libraries are loaded into
//! the FIRMA process and the model is handed over as arrays.
//!
//! Search order for the folder that holds the libraries:
//! 1. `FIRMA_SOLVER_DIR`;
//! 2. `solvers/bin` next to the executable, under `resources/` (installed Studio), or one to
//!    three levels above it (development builds);
//! 3. the `solvers/bin` folder of the source tree this crate was built from.
//!
//! On Windows a library is loaded with its own folder on the dependency search path, so the
//! runtime libraries it needs (MUMPS, OpenBLAS, the GCC runtime, ...) are taken from the same
//! folder and never from other software on the PATH.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use libloading::Library;

#[cfg(windows)]
pub const IPOPT_LIB: &[&str] = &["libipopt-3.dll", "ipopt-3.dll", "ipopt.dll"];
#[cfg(target_os = "macos")]
pub const IPOPT_LIB: &[&str] = &["libipopt.3.dylib", "libipopt.dylib"];
#[cfg(all(unix, not(target_os = "macos")))]
pub const IPOPT_LIB: &[&str] = &["libipopt.so.3", "libipopt.so"];

#[cfg(windows)]
pub const HIGHS_LIB: &[&str] = &["libhighs.dll", "highs.dll"];
#[cfg(target_os = "macos")]
pub const HIGHS_LIB: &[&str] = &["libhighs.dylib"];
#[cfg(all(unix, not(target_os = "macos")))]
pub const HIGHS_LIB: &[&str] = &["libhighs.so"];

#[cfg(windows)]
const BLAS_TRAMPOLINE: &str = "libblastrampoline-5.dll";

/// libblastrampoline, once Ipopt has been loaded through it.
static TRAMPOLINE: OnceLock<&'static Library> = OnceLock::new();

/// Sets the number of BLAS threads and returns the previous number (None when the BLAS is not
/// reached through libblastrampoline). Solves that run in parallel use one BLAS thread each, so
/// that the BLAS threads of one solve do not compete with the other solves for the cores.
pub fn set_blas_threads(n: i32) -> Option<i32> {
    let lib = TRAMPOLINE.get()?;
    type Get = unsafe extern "C" fn() -> i32;
    type Set = unsafe extern "C" fn(i32);
    // SAFETY: these functions have these signatures in libblastrampoline 5.
    unsafe {
        let get: libloading::Symbol<Get> = lib.get(b"lbt_get_num_threads\0").ok()?;
        let set: libloading::Symbol<Set> = lib.get(b"lbt_set_num_threads\0").ok()?;
        let old = get();
        set(n);
        Some(old)
    }
}
#[cfg(windows)]
const LP64_BLAS: &[&str] = &["libopenblas.dll"];

/// Candidate folders, most specific first.
fn candidate_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(d) = std::env::var_os("FIRMA_SOLVER_DIR") {
        v.push(PathBuf::from(d));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            v.push(dir.join("solvers").join("bin"));
            v.push(dir.join("resources").join("solvers").join("bin"));
            let mut up = dir.to_path_buf();
            for _ in 0..3 {
                if !up.pop() {
                    break;
                }
                v.push(up.join("solvers").join("bin"));
            }
        }
    }
    v.push(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join("..").join("solvers").join("bin"));
    v
}

/// Full path of the first library named in `names` found in a candidate folder.
pub fn find_library(names: &[&str]) -> Option<PathBuf> {
    for d in candidate_dirs() {
        for n in names {
            let p = d.join(n);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    None
}

fn open(path: &Path) -> Result<Library, String> {
    #[cfg(windows)]
    {
        use libloading::os::windows::{Library as WinLib, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};
        // SAFETY: loading a solver library runs its initialisers; these libraries are trusted
        // parts of the FIRMA distribution.
        unsafe { WinLib::load_with_flags(path, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS) }
            .map(Library::from)
            .map_err(|e| format!("cannot load {}: {e}", path.display()))
    }
    #[cfg(not(windows))]
    {
        // SAFETY: as above.
        unsafe { Library::new(path) }.map_err(|e| format!("cannot load {}: {e}", path.display()))
    }
}

/// Loads (once per process) the library found under `names`; the handle lives until exit.
pub fn load(names: &'static [&'static str]) -> Result<&'static Library, String> {
    static CACHE: OnceLock<Mutex<HashMap<&'static str, Result<&'static Library, String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut guard = cache.lock().unwrap();
    if let Some(r) = guard.get(names[0]) {
        return r.clone();
    }
    let r = (|| {
        let path = find_library(names).ok_or_else(|| {
            format!("{} not found (looked in FIRMA_SOLVER_DIR and solvers/bin next to the program)", names[0])
        })?;
        if names == IPOPT_LIB {
            prepare_blas(&path)?;
        }
        open(&path).map(|l| &*Box::leak(Box::new(l)))
    })();
    guard.insert(names[0], r.clone());
    r
}

/// Ipopt builds that use libblastrampoline (such as the Julia Ipopt_jll build shipped with FIRMA)
/// need it pointed at an LP64 BLAS/LAPACK before the first solve.
#[cfg(windows)]
fn prepare_blas(ipopt: &Path) -> Result<(), String> {
    let dir = ipopt.parent().unwrap_or(Path::new("."));
    let lbt = dir.join(BLAS_TRAMPOLINE);
    if !lbt.is_file() {
        return Ok(()); // an Ipopt linked to a BLAS directly
    }
    let blas = LP64_BLAS
        .iter()
        .map(|n| dir.join(n))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("{} needs an LP64 BLAS ({}) in {}", BLAS_TRAMPOLINE, LP64_BLAS[0], dir.display()))?;
    let lib = open(&lbt)?;
    let lib: &'static Library = Box::leak(Box::new(lib));
    let _ = TRAMPOLINE.set(lib);
    type Forward = unsafe extern "C" fn(*const std::os::raw::c_char, i32, i32, *const std::os::raw::c_char) -> i32;
    // SAFETY: `lbt_forward` has this signature in libblastrampoline 5.
    let forward: libloading::Symbol<Forward> =
        unsafe { lib.get(b"lbt_forward\0") }.map_err(|e| format!("lbt_forward: {e}"))?;
    let c = std::ffi::CString::new(blas.to_string_lossy().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: valid NUL-terminated path; clear = 1, verbose = 0, no suffix hint.
    let n = unsafe { forward(c.as_ptr(), 1, 0, std::ptr::null()) };
    if n <= 0 {
        return Err(format!("libblastrampoline could not load {}", blas.display()));
    }
    Ok(())
}

#[cfg(not(windows))]
fn prepare_blas(_ipopt: &Path) -> Result<(), String> {
    Ok(())
}
