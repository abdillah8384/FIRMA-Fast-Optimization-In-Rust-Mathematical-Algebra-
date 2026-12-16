//! Solver discovery: the solvers compiled into FIRMA, the open-source solvers called through
//! their C APIs (HiGHS, Ipopt; see `native_libs`), and the commercial solvers loaded as plugins.
//! FIRMA starts no interpreter or helper process to solve a model.

use firma_ir::ProblemClass;

use crate::commercial_plugin::commercial_solver_infos;
use crate::native_libs::{self, HIGHS_LIB, IPOPT_LIB};
use crate::traits::{SolverInfo, SolverKind};

fn c_api_solver(id: &str, name: &str, lib: &'static [&'static str], classes: Vec<ProblemClass>, description: &str) -> SolverInfo {
    let path = native_libs::find_library(lib);
    SolverInfo {
        id: id.to_string(),
        name: name.to_string(),
        kind: SolverKind::OpenSource,
        available: path.is_some(),
        version: match &path {
            Some(_) => "C API (shared library shipped with FIRMA)".to_string(),
            None => format!("Not found: {} (put it in solvers/bin or set FIRMA_SOLVER_DIR)", lib[0]),
        },
        supported_classes: classes,
        dll_path: path.map(|p| p.display().to_string()),
        description: description.to_string(),
    }
}

pub fn discover_all_solvers() -> Vec<SolverInfo> {
    let mut solvers = vec![
        SolverInfo {
            id: "Clarabel".to_string(),
            name: "Clarabel.rs (Native Rust Interior-Point)".to_string(),
            kind: SolverKind::NativeRust,
            available: true,
            version: "0.11 (compiled into FIRMA)".to_string(),
            supported_classes: if blas::library_path().is_some() {
                vec![ProblemClass::LP, ProblemClass::QP, ProblemClass::SOCP, ProblemClass::SDP]
            } else {
                vec![ProblemClass::LP, ProblemClass::QP, ProblemClass::SOCP]
            },
            dll_path: None,
            description: "Interior-point conic solver (LP, QP, SOCP; SDP with the shipped OpenBLAS) compiled into FIRMA.".to_string(),
        },
        SolverInfo {
            id: "FIRMA_Native".to_string(),
            name: "FIRMA-Native (Pure Rust Simplex + B&B)".to_string(),
            kind: SolverKind::NativeRust,
            available: true,
            version: "0.2.0 (compiled into FIRMA)".to_string(),
            supported_classes: vec![ProblemClass::LP, ProblemClass::MILP],
            dll_path: None,
            description: "Dependency-free two-phase simplex and branch-and-bound for small LP and MILP models.".to_string(),
        },
        c_api_solver(
            "HiGHS",
            "HiGHS (C API)",
            HIGHS_LIB,
            vec![ProblemClass::LP, ProblemClass::MILP, ProblemClass::QP],
            "HiGHS simplex, interior-point, MIP and QP solver, called in-process through its C API.",
        ),
        c_api_solver(
            "Ipopt",
            "Ipopt (C API, FIRMA derivatives)",
            IPOPT_LIB,
            vec![ProblemClass::NLP, ProblemClass::QP, ProblemClass::SOCP, ProblemClass::LP],
            "Ipopt interior-point NLP solver, called in-process through its C API with exact first and second derivatives computed by FIRMA's automatic differentiation.",
        ),
    ];
    solvers.extend(commercial_solver_infos());
    solvers.extend(crate::mp_driver::external_driver_infos());
    solvers
}
