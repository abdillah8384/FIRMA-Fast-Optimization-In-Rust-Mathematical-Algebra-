//! Local stand-in for the `lapack` crate (0.19 API); see the `blas` stand-in for how the
//! routines are found.
#![allow(clippy::too_many_arguments, clippy::missing_safety_doc)]
use blas::fortran;

macro_rules! both {
    ($s:ident, $d:ident, $($rest:tt)*) => {
        fortran!(f32, $s, $($rest)*);
        fortran!(f64, $d, $($rest)*);
    };
}
both!(ssyevr, dsyevr, jobz: c, range: c, uplo: c, n: i, a: m, lda: i, vl: x, vu: x, il: i, iu: i, abstol: x, m: mi1, w: m, z: m, ldz: i, isuppz: mi, work: m, lwork: i, iwork: mi, liwork: i, info: mi1; chars = 3);
both!(spotrf, dpotrf, uplo: c, n: i, a: m, lda: i, info: mi1; chars = 1);
both!(spotrs, dpotrs, uplo: c, n: i, nrhs: i, a: a, lda: i, b: m, ldb: i, info: mi1; chars = 1);
both!(sgesdd, dgesdd, jobz: c, m: i, n: i, a: m, lda: i, s: m, u: m, ldu: i, vt: m, ldvt: i, work: m, lwork: i, iwork: mi, info: mi1; chars = 1);
both!(sgesvd, dgesvd, jobu: c, jobvt: c, m: i, n: i, a: m, lda: i, s: m, u: m, ldu: i, vt: m, ldvt: i, work: m, lwork: i, info: mi1; chars = 2);
both!(sgesv, dgesv, n: i, nrhs: i, a: m, lda: i, ipiv: mi, b: m, ldb: i, info: mi1; chars = 0);
