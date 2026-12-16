//! FIRMA Uncertainty, Noise Filtering & Robust/DRO Optimization Engine
//! Handles noisy industrial telemetry streams, scenario generation/reduction,
//! and exact robust optimization reformulations (Box, Bertsimas-Sim Budgeted,
//! Ben-Tal-Nemirovski Ellipsoidal SOCP, and Chance-Constraint / Wasserstein DRO).

pub mod denoise;
pub mod robust;
pub mod scenarios;

pub use denoise::{
    DenoiseConfig, DenoiseMethod, DenoiseReport, EwmaFilter, HampelFilter, KalmanFilter1D,
    denoise_series, estimate_noise_stats, NoiseStats,
};
pub use robust::{
    RobustConfig, RobustReport, UncertaintySet, reformulate_robust,
};
pub use scenarios::{
    Scenario, ScenarioConfig, ScenarioGenerator, ScenarioSet, DistributionKind,
    generate_scenarios, reduce_scenarios_kmedoids, compute_cvar,
};
