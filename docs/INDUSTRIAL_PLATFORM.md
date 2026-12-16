# FIRMA v0.3.0 — World-Leading Industrial Optimization Platform

FIRMA extends its high-speed Rust algebraic modeling language (`firmac` + FIRMA Studio) into a full industrial optimization platform inspired by **GAMS** (GAMS Engine, GAMS MIRO, GAMS Connect) and **AMPL** (AMPL MP Solver Drivers, AMPL AI / MCP, AMPL Cloud).

## 1. Architecture Overview

| Crate | Industrial Role | GAMS / AMPL Reference Equivalent |
|---|---|---|
| `crates/firma-fosi` | Unified solver interface: Native Rust (`Clarabel`, `FIRMA_Native`), C-API (`HiGHS`, `Ipopt`), Dynamic Commercial Plugins (`Gurobi`, `CPLEX`, `Xpress`, `COPT`, `MOSEK`, `KNITRO`, `CONOPT`), Universal MP Drivers (`SCIP`, `CBC`, `GLPK`, `BARON`, `SHOT`, `Bonmin`), GPU Cloud (`NVIDIA cuOpt`) | AMPL MP Solver Drivers & GAMS Solver Suite |
| `crates/firma-uncertainty` | Real-time signal denoising (`Hampel`, `EWMA`, `KalmanFilter1D`, `MovingMedian`, `SavitzkyGolay`, `HampelKalman`), Monte Carlo / Latin Hypercube scenario generation, K-Medoids scenario reduction, VaR/CVaR, and exact Robust / DRO reformulations (`Box`, `Budgeted` Bertsimas-Sim, `Ellipsoidal` Ben-Tal-Nemirovski SOCP, `ChanceGaussian`, `DistributionallyRobust`) | GAMS EMP / Stochastic & Robust Counterparts |
| `crates/firma-data` | Out-of-core O(1)-memory streaming CSV/TSV & NDJSON/JSONL aggregation with Welford online statistics, group-by summarization, and sliding-window telemetry pipelines (`StreamPipeline`) | GAMS Connect & AMPL Data Connectors |
| `crates/firma-engine` | Online Optimization HTTP/1.1 REST Server, Multi-Tenant Job Queue, Versioned Model Repository, Closed-Loop Digital Twin Hub (Sense → Denoise → Optimize → Safety Clamp → Webhook Push), HPC Hypercube Sweeps & Slurm/PBS/Kubernetes Manifests, Grounded AI Validator & MCP JSON-RPC 2.0 Server | GAMS Engine / Engine K / MIRO & AMPL Cloud / AMPL AI MCP |

## 2. Quickstart Commands

### List All Linked & Discoverable World-Leading Solvers
```powershell
firmac solvers
```

### Launch the Online Optimization Engine, Digital Twin Hub & Web Dashboard
```powershell
firmac serve --host 127.0.0.1 --port 8080
```
Open `http://127.0.0.1:8080/` in your browser for the interactive console, or call the REST/MCP APIs:
- `GET  /api/v1/health` — Engine telemetry, threads, active twins, jobs
- `GET  /api/v1/solvers` — Live solver registry
- `POST /api/v1/solve` — Synchronous nominal or robust solve
- `POST /api/v1/jobs` & `GET /api/v1/jobs/{id}` — Async multi-tenant job execution
- `POST /api/v1/models` & `GET /api/v1/models` — Versioned model repository
- `POST /api/v1/twins` — Register a Digital Twin with noise filters, robust config & safety bounds
- `POST /api/v1/twins/{id}/telemetry` — Closed-loop online optimization cycle
- `POST /api/v1/sweep` — Parallel multi-core HPC Hypercube scenario sweep
- `POST /api/v1/hpc/manifest` — Generate Slurm / PBS / Kubernetes job manifests
- `POST /api/v1/denoise` & `POST /api/v1/scenarios` — Uncertainty & noise processing APIs
- `POST /api/v1/ai/validate` & `POST /api/v1/mcp` — Grounded AI verification & MCP JSON-RPC 2.0

### Closed-Loop Digital Twin Simulation (Noisy Telemetry + Hampel/Kalman Denoising)
```powershell
firmac twin-sim examples/industrial_digital_twin_microgrid.frm --param demand_mw --nominal 85 --noise 4.0 --steps 12
```

### Robust & Distributionally Robust Optimization Under Uncertainty
```powershell
# Bertsimas & Sim Budgeted Robust Counterpart (preserves LP/MILP)
firmac robust examples/industrial_digital_twin_microgrid.frm --set budgeted --delta 0.05 --gamma 2.0

# Ben-Tal & Nemirovski Ellipsoidal Counterpart (upgrades to exact SOCP solved by Clarabel/MOSEK/Gurobi)
firmac robust examples/industrial_digital_twin_microgrid.frm --set ellipsoidal --delta 0.08 --radius 1.5

# Distributionally Robust Chance Constraint (Wasserstein / Cantelli SOCP)
firmac robust examples/industrial_digital_twin_microgrid.frm --set dro --delta 0.05 --epsilon 0.05
```

### HPC Cluster Manifest Generation & Parallel Hypercube Sweeps
```powershell
firmac hpc-manifest examples/industrial_digital_twin_microgrid.frm --backend slurm --nodes 4 --cpus 16 --mem-gb 64
firmac hpc-manifest examples/industrial_digital_twin_microgrid.frm --backend k8s --nodes 8 --cpus 8 --mem-gb 32
```

### Out-of-Core Big Data Streaming Aggregation
```powershell
firmac bigdata path/to/large_dataset.csv --group-by region --cols demand,price
```
