# Changelog

All notable changes to FIRMA are documented in this file.

## [0.3.0] - 2026-12-16

### Added
- **Online Optimization Engine, Digital Twin Hub & HPC Orchestrator (`crates/firma-engine`):**
  - Built-in pure-Rust HTTP/1.1 REST API & Web Console (`firmac serve`) with multi-tenant async job queue, versioned model repository, API key authentication, and CORS.
  - Closed-loop Digital Twin real-time optimization (`firmac twin-sim`, `/api/v1/twins`) combining Hampel–Kalman telemetry denoising, parameter hot-patching, safety-box and slew-rate actuator projections, last-safe-setpoint fallback, and webhook push.
  - Parallel multi-core Rayon Hypercube scenario sweeps (`firmac sweep`, `/api/v1/sweep`) with empirical $\mathrm{VaR}_{95}$ / $\mathrm{CVaR}_{95}$ reporting, plus **Slurm**, **PBS/Torque**, and **Kubernetes IndexedJob** manifest generation (`firmac hpc-manifest`).
  - Grounded AI compiler verification (`/api/v1/ai/validate`) and **JSON-RPC 2.0 Model Context Protocol (MCP)** endpoint (`/api/v1/mcp`).
- **Uncertainty, Noise Filtering & Robust/DRO Optimization (`crates/firma-uncertainty`):**
  - Real-time signal denoising (`Hampel`, `EWMA`, `KalmanFilter1D`, `MovingMedian`, `SavitzkyGolay`, and cascaded `HampelKalman`) with live SNR/noise estimation.
  - Monte Carlo, Latin Hypercube Sampling (LHS), empirical bootstrap, and farthest-point K-Medoids scenario reduction.
  - Exact IR-level robust counterparts (`firmac robust`): Box (Soyster), Budgeted (Bertsimas–Sim), Ellipsoidal (Ben-Tal–Nemirovski SOCP), Gaussian Chance Constraints, and Distributionally Robust (Cantelli/Wasserstein SOCP).
- **Big Data & Real-Time Data Streams (`crates/firma-data`):**
  - Constant-memory $O(1)$ streaming CSV/TSV and NDJSON/JSONL ingestion with Welford online statistics and group-by aggregation (`firmac bigdata`).
  - Sliding-window `StreamPipeline` with integrated Hampel–Kalman filtering.
- **Expanded 18-Solver Unified FOSI Suite (`crates/firma-fosi`):**
  - Added **COPT** and **CONOPT** dynamic C-API commercial plugins alongside Gurobi, CPLEX, Xpress, MOSEK, and KNITRO.
  - Added AMPL-MP-style external solver drivers for **SCIP**, **CBC**, **GLPK**, **BARON**, **SHOT**, **Bonmin**, and **NVIDIA cuOpt** GPU microservice (`FIRMA_CUOPT_URL`).
- **Industrial Example & Documentation:**
  - Added `examples/industrial_digital_twin_microgrid.frm`, `docs/INDUSTRIAL_PLATFORM.md`, `CHANGELOG.md`, and `CITATION.cff`.

## [0.2.2] - 2026-12-16
- Maintenance release with updated FIRMA Studio packaging and compiler refinements.

## [0.2.1] - 2026-04-12
- Initial public release accompanying the *Mathematical Programming Computation* manuscript (batched AD, connected-component presolve decomposition, direct HiGHS/Ipopt/Clarabel interfaces, and 67 MATPOWER + NLP + COPS + LQCP + Facility Location benchmarks).
