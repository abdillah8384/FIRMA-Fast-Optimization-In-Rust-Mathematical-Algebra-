//! FIRMA Open Solver Interface (FOSI)
//! Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

pub mod bridge;
pub mod clarabel_solver;
pub mod commercial_plugin;
pub mod external_solvers;
pub mod highs_c;
pub mod ipopt_c;
pub mod mp_driver;
pub mod native_libs;
pub mod native_solver;
pub mod traits;

pub use bridge::{auto_select_solver, check_compatibility, is_auto_solver, solve_with_fosi};
pub use commercial_plugin::{
    load_plugin_registry, probe_commercial_plugin, save_plugin_config, CommercialPluginConfig,
    CommercialVendor, PluginProbeReport, SymbolCheck,
};
pub use external_solvers::discover_all_solvers;
pub use mp_driver::{external_driver_infos, solve_with_external_driver, ExternalDriverKind};
pub use traits::*;
