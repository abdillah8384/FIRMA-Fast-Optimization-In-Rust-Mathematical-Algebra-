//! FIRMA Online Optimization Engine, Digital Twin Hub, HPC Orchestrator & AI/MCP Service
//! Inspired by GAMS Engine / MIRO / Connect and AMPL Cloud / AI / MP.

pub mod ai_mcp;
pub mod digital_twin;
pub mod hpc;
pub mod param_patch;
pub mod server;

pub use ai_mcp::{handle_mcp_jsonrpc, validate_model_source, ModelValidationReport};
pub use digital_twin::{
    DigitalTwinHub, SafetyBound, TwinCycleResult, TwinRegistration, TwinStateSummary,
};
pub use hpc::{
    generate_hpc_manifest, run_hypercube_sweep, HpcBackend, HpcJobSpec, SweepRequest,
    SweepScenarioResult, SweepSummary, WorkerNode,
};
pub use param_patch::apply_param_overrides;
pub use server::{serve_online_engine, EngineConfig, EngineState, JobRecord, JobStatus};
