//! Local stand-in for the `blas` crate (0.22 API) used by Clarabel's semidefinite cones.
//!
//! The routines are taken at run time from the LP64 OpenBLAS shared library that ships with
//! FIRMA's solvers (`solvers/bin/libopenblas.dll` or `libopenblas.so` / `.dylib`), found the same
//! way as the other solver libraries (`FIRMA_SOLVER_DIR`, then `solvers/bin` next to the program).
//! Nothing is linked at build time and no package is downloaded.
#![allow(clippy::too_many_arguments, clippy::missing_safety_doc)]

use std::path::PathBuf;
use std::sync::OnceLock;

#[cfg(windows)]
const NAMES: &[&str] = &["libopenblas.dll", "openblas.dll"];
#[cfg(target_os = "macos")]
const NAMES: &[&str] = &["libopenblas.dylib", "libopenblas.0.dylib"];
#[cfg(all(unix, not(target_os = "macos")))]
const NAMES: &[&str] = &["libopenblas.so.0", "libopenblas.so"];

fn dirs() -> Vec<PathBuf> {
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
    v.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../solvers/bin"));
    v
}

/// Path of the OpenBLAS library, if one is found.
pub fn library_path() -> Option<PathBuf> {
    dirs().into_iter().flat_map(|d| NAMES.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

fn library() -> &'static libloading::Library {
    static LIB: OnceLock<libloading::Library> = OnceLock::new();
    LIB.get_or_init(|| {
        let p = library_path().unwrap_or_else(|| {
            panic!("OpenBLAS ({}) not found in FIRMA_SOLVER_DIR or solvers/bin; it is needed for semidefinite cones", NAMES[0])
        });
        #[cfg(windows)]
        let lib = unsafe {
            use libloading::os::windows::{Library, LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR};
            Library::load_with_flags(&p, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS).map(Into::into)
        };
        #[cfg(not(windows))]
        let lib = unsafe { libloading::Library::new(&p) };
        lib.unwrap_or_else(|e| panic!("cannot load {}: {e}", p.display()))
    })
}

/// Address of a Fortran routine (`name` without the trailing underscore).
#[doc(hidden)]
pub fn symbol(name: &str) -> *const () {
    let mut s = Vec::with_capacity(name.len() + 2);
    s.extend_from_slice(name.as_bytes());
    s.extend_from_slice(b"_\0");
    // SAFETY: only the address is taken here; callers cast it to the routine's signature.
    let f: libloading::Symbol<*const ()> =
        unsafe { library().get(&s) }.unwrap_or_else(|e| panic!("OpenBLAS has no routine {name}: {e}"));
    *f
}

/// Declares a routine: argument kinds `c` (character), `i` (integer), `x` (scalar), `ai` / `mi`
/// (integer array, read / written), `a` / `m` (real array, read / written), `mi1` (written integer).
#[doc(hidden)]
#[macro_export]
macro_rules! fortran {
    ($T:ty, $name:ident, $( $arg:ident : $kind:ident ),* ; chars = $nc:literal) => {
        pub unsafe fn $name($( $arg: $crate::fortran!(@ty $T, $kind) ),*) {
            type F = unsafe extern "C" fn($( $crate::fortran!(@ffi $T, $kind) ),*, $crate::fortran!(@lens $nc));
            static P: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
            let p = *P.get_or_init(|| $crate::symbol(stringify!($name)) as usize);
            let f: F = std::mem::transmute(p);
            $( $crate::fortran!(@bind $arg, $kind); )*
            $crate::fortran!(@call f, ($( $crate::fortran!(@pass $arg, $kind) ),*), $nc);
        }
    };
    (@ty $T:ty, c) => { u8 };
    (@ty $T:ty, i) => { i32 };
    (@ty $T:ty, x) => { $T };
    (@ty $T:ty, a) => { &[$T] };
    (@ty $T:ty, m) => { &mut [$T] };
    (@ty $T:ty, ai) => { &[i32] };
    (@ty $T:ty, mi) => { &mut [i32] };
    (@ty $T:ty, mi1) => { &mut i32 };
    (@ffi $T:ty, c) => { *const u8 };
    (@ffi $T:ty, i) => { *const i32 };
    (@ffi $T:ty, x) => { *const $T };
    (@ffi $T:ty, a) => { *const $T };
    (@ffi $T:ty, m) => { *mut $T };
    (@ffi $T:ty, ai) => { *const i32 };
    (@ffi $T:ty, mi) => { *mut i32 };
    (@ffi $T:ty, mi1) => { *mut i32 };
    (@lens 0) => { usize };
    (@lens $n:literal) => { usize };
    (@bind $a:ident, c) => { let $a = $a; };
    (@bind $a:ident, i) => { let $a = $a; };
    (@bind $a:ident, x) => { let $a = $a; };
    (@bind $a:ident, $k:ident) => { };
    (@pass $a:ident, c) => { &$a as *const u8 };
    (@pass $a:ident, i) => { &$a as *const i32 };
    (@pass $a:ident, x) => { &$a as *const _ };
    (@pass $a:ident, a) => { $a.as_ptr() };
    (@pass $a:ident, m) => { $a.as_mut_ptr() };
    (@pass $a:ident, ai) => { $a.as_ptr() };
    (@pass $a:ident, mi) => { $a.as_mut_ptr() };
    (@pass $a:ident, mi1) => { $a as *mut i32 };
    // gfortran passes the length of every character argument after the others; each is 1 here
    (@call $f:ident, ($($e:expr),*), $nc:literal) => { $f($($e),*, 1usize) };
}

macro_rules! both {
    ($s:ident, $d:ident, $($rest:tt)*) => {
        fortran!(f32, $s, $($rest)*);
        fortran!(f64, $d, $($rest)*);
    };
}
both!(sgemm, dgemm, transa: c, transb: c, m: i, n: i, k: i, alpha: x, a: a, lda: i, b: a, ldb: i, beta: x, c: m, ldc: i; chars = 2);
both!(sgemv, dgemv, trans: c, m: i, n: i, alpha: x, a: a, lda: i, x: a, incx: i, beta: x, y: m, incy: i; chars = 1);
both!(ssymv, dsymv, uplo: c, n: i, alpha: x, a: a, lda: i, x: a, incx: i, beta: x, y: m, incy: i; chars = 1);
both!(ssyrk, dsyrk, uplo: c, trans: c, n: i, k: i, alpha: x, a: a, lda: i, beta: x, c: m, ldc: i; chars = 2);
both!(ssyr2k, dsyr2k, uplo: c, trans: c, n: i, k: i, alpha: x, a: a, lda: i, b: a, ldb: i, beta: x, c: m, ldc: i; chars = 2);
