<div align="center">

# FIRMA

### Fast Optimization in Rust for Mathematics and Algebra

**Write textbook-style optimization models. Compile straight to native solver C-APIs with automatic differentiation, auto-classification, and industrial Digital Twin & HPC execution.**

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Version](https://img.shields.io/badge/version-0.3.0-emerald.svg)](CHANGELOG.md)
[![Rust](https://img.shields.io/badge/Rust-2021%20edition-orange.svg)](https://www.rust-lang.org/)
[![Solvers](https://img.shields.io/badge/solvers-HiGHS%20%7C%20Ipopt%20%7C%20Clarabel%20%7C%2015%2B-purple.svg)](docs/solvers.md)

[Get Started](docs/installation.md) · [Quickstart](docs/quickstart.md) · [Modeling Guide](docs/modeling.md) · [Solvers](docs/solvers.md) · [Releases](../../releases) · [Paper Benchmarks](REPRODUCE.md)

```bash
firmac run examples/01_unit_commitment_milp.frm
```

</div>

---

FIRMA is an open-source algebraic modeling language (`.frm`), Rust compiler (`firmac`), industrial online optimization engine, and desktop IDE (FIRMA Studio) for mathematical optimization. Models are written the way they appear in an operations-research textbook and compiled directly into solver data structures—no heavy runtime interpreter.

This repository contains the compiler workspace, the `firmac` CLI, example models across problem classes, and the computational study for the accompanying FIRMA paper submitted for publication.

**Developer:** Muhammad Abdillah — Electrical Engineering Study Program, Universitas Pertamina, Jakarta, Indonesia

---

## Math to Code

Write mathematical notation once; FIRMA detects the problem class, computes exact first and second derivatives where needed, and dispatches directly to the right solver.

<table>
<tr>
<th width="45%">Mathematical Model (Transportation LP)</th>
<th width="55%">FIRMA Code (<code>transport.frm</code>)</th>
</tr>
<tr>
<td valign="top">

$$\begin{aligned}
\min_{x} \quad & \sum_{i \in I}\sum_{j \in J} c_{i,j} x_{i,j} \\
\text{s.t.} \quad & \sum_{j \in J} x_{i,j} \le a_i && \forall i \in I \\
& \sum_{i \in I} x_{i,j} \ge b_j && \forall j \in J \\
& x_{i,j} \ge 0 && \forall i \in I, j \in J
\end{aligned}$$

**Sets:**
- $I = \{\text{Seattle}, \text{SanDiego}\}$
- $J = \{\text{NewYork}, \text{Chicago}, \text{Topeka}\}$

**Auto-detected class:** `LP`  
**Default solver:** `HiGHS 1.13`

</td>
<td valign="top">

```text
model Transport

sets
  I = {Seattle, SanDiego}
  J = {NewYork, Chicago, Topeka}

params
  a[I] = {Seattle: 350, SanDiego: 600}            // supply
  b[J] = {NewYork: 325, Chicago: 300, Topeka: 275} // demand
  c[I, J] = 0.09                                   // cost per case

vars
  x[I, J] >= 0

minimize Cost: sum[i in I, j in J] c[i, j] * x[i, j]

subject to
  Supply[i in I]: sum[j in J] x[i, j] <= a[i]
  Demand[j in J]: sum[i in I] x[i, j] >= b[j]

end

solve Transport
```

</td>
</tr>
</table>

Run it from the terminal:

```powershell
firmac run transport.frm
```

> **Tip:** FIRMA also accepts Unicode math notation directly in `.frm` files (`Σ`, `∈`, `≤`, `≥`, `⪰`), and can render any model back to publication-ready LaTeX with `firmac latex transport.frm`.

---

## Guides

Follow the documentation step by step—from installation to production Digital Twin deployment.

| Guide | What you'll learn |
|---|---|
| **[Installation](docs/installation.md)** | Download prebuilt `firmac` & FIRMA Studio (Windows x64) or build from source with Cargo. |
| **[Quickstart](docs/quickstart.md)** | Build, check, solve, and visualize your first optimization model in under 2 minutes. |
| **[Modeling Guide](docs/modeling.md)** | Sets, parameters, data formulas, CSV/XLSX loading, variables, indexed constraints with filters, ASCII/Unicode syntax, and nonlinear expressions. |
| **[Solvers](docs/solvers.md)** | Problem-class auto-detection, bundled solvers (`HiGHS`, `Ipopt`, `Clarabel`, `FIRMA_Native`), commercial plugins, external MP drivers, and `NVIDIA cuOpt`. |
| **[Results & Visualization](docs/results-and-plotting.md)** | Inspect solver output, generate interactive HTML charts (`plot bar`, `line`, `stacked`, `pie`, `heatmap`), and export plot/benchmark CSVs. |
| **[CLI, Formatting & Debugging](docs/debugging-and-cli.md)** | Measure parse/compile/solve timings (`check`), format code (`fmt`), render LaTeX (`latex`), and migrate FIRMA 1/2 models (`migrate`). |
| **[I/O & Data Streaming](docs/io-and-data.md)** | Import `csv()` / `xlsx()`, export CPLEX `.lp` / `.mps`, and aggregate huge CSV/TSV/NDJSON datasets with $O(1)$ memory (`bigdata`). |
| **[Advanced: Stochastic, Bilevel, Robust & Digital Twins](docs/advanced-optimization.md)** | Two-stage stochastic programming (`E[]`, `CVaR`), bilevel KKT reformulation (`follower`), Robust/DRO, closed-loop Digital Twins, HPC sweeps, and REST/MCP server. |
| **[Industrial Platform Reference](docs/INDUSTRIAL_PLATFORM.md)** | Full API endpoints and architecture for FIRMA Engine v0.3.0 (`firmac serve`, `/api/v1/*`, MCP JSON-RPC 2.0). |
| **[Contributing](CONTRIBUTING.md)** | Report bugs, improve documentation, submit PRs, and run the test suite. |

---

## Why FIRMA?

- **Textbook-style `.frm` language:** `model … end` blocks with `sets`, `params`, `vars`, `minimize`/`maximize`, and `subject to`, plus indexed constraint families (`Supply[i in I | cond]`).
- **Auto-classification across 10 problem classes:** `LP`, `MILP`, `QP`, `MIQP`, `SOCP`, `SDP`, `NLP`, `MINLP`, two-stage stochastic (`E[]`, `CVaR`), and bilevel (`follower` → KKT/Big-M MPEC).
- **Exact automatic differentiation:** Template-based first and second derivatives generated for `Ipopt` without external AD overhead.
- **Presolve & block decomposition (0.2.1+):** Positional evaluation of data formulas and linear sums, plus automatic block-by-block solving for separable models.
- **15+ solver backends:** Native Rust (`Clarabel`, `FIRMA_Native`), C-API bundled (`HiGHS 1.13`, `Ipopt 3.14` + MUMPS), dynamic commercial plugins (`Gurobi`, `CPLEX`, `Xpress`, `COPT`, `MOSEK`, `KNITRO`, `CONOPT`), AMPL-MP-style external drivers (`SCIP`, `CBC`, `GLPK`, `BARON`, `SHOT`, `Bonmin`), and GPU microservice (`NVIDIA cuOpt`).
- **Built-in Industrial Platform (0.3.0):** REST/Web/MCP server (`firmac serve`), closed-loop Digital Twin hub with Hampel+Kalman denoising (`firmac twin-sim`), exact Robust/DRO reformulations (`firmac robust`), parallel HPC Hypercube sweeps (`firmac sweep`), Slurm/PBS/Kubernetes manifest generator (`firmac hpc-manifest`), and out-of-core streaming aggregation (`firmac bigdata`).

---

## Example Gallery

All examples live in [`examples/`](examples) and are verified by the test suite.

| File | Class | Solver | Highlights |
|---|---|---|---|
| [`01_unit_commitment_milp.frm`](examples/01_unit_commitment_milp.frm) | MILP | `HiGHS` | Multi-period power dispatch, ramping filters (`t > 1`), stacked/line/heatmap plots |
| [`02_economic_dispatch_qp.frm`](examples/02_economic_dispatch_qp.frm) | QP | `Clarabel` | Quadratic fuel cost, marginal cost bar chart |
| [`03_socp_robust_portfolio.frm`](examples/03_socp_robust_portfolio.frm) | SOCP | `Clarabel` | Second-order cone `norm2(...) <= risk_cap` (try `HiGHS` for OA bridging) |
| [`04_sdp_maxcut_psd.frm`](examples/04_sdp_maxcut_psd.frm) | SDP | `Clarabel` | Symmetric PSD cone `X >=_psd 0`, `trace(C * X)` |
| [`05_stochastic_cvar_dispatch.frm`](examples/05_stochastic_cvar_dispatch.frm) | Stochastic LP | `HiGHS` | Two-stage `stage 1` / `stage 2`, `E[]` and `CVaR(0.9)` linearization |
| [`06_bilevel_strategic_bidding.frm`](examples/06_bilevel_strategic_bidding.frm) | Bilevel → MILP | `HiGHS` | Leader–follower market bidding with automatic KKT + Big-M MPEC |
| [`07_csv_excel_power_dispatch.frm`](examples/07_csv_excel_power_dispatch.frm) | MILP + I/O | `HiGHS` | Data loaded directly via `csv(...)` / `xlsx(...)` |
| [`08_robust_capacity_expansion_milp.frm`](examples/08_robust_capacity_expansion_milp.frm) | Robust MILP | `HiGHS` | Capacity expansion under uncertainty |
| [`industrial_digital_twin_microgrid.frm`](examples/industrial_digital_twin_microgrid.frm) | Digital Twin | `auto` | Ready for `twin-sim`, `robust`, `sweep`, and `hpc-manifest` |

---

## Quick Install & Build

### Option A — Prebuilt binaries (Windows x64)
Download `firmac-<version>-windows-x64.zip`, the **FIRMA Studio** desktop installer, and the tutorial book from [Releases](../../releases).

### Option B — Build from source
Requirements: Rust toolchain (tested with Rust 1.100). Windows x64 solver libraries are included in `solvers/bin`.

```powershell
# Build the CLI compiler
cargo build --release -p firma-cli

# Run an example
target\release\firmac.exe run examples\01_unit_commitment_milp.frm

# Verify all workspace tests
cargo test --workspace
```

See the full [Installation Guide](docs/installation.md) for solver discovery and optional commercial plugins.

---

## Repository Layout

| Path | Contents |
|---|---|
| `crates/firma-syntax` | Lexer, parser, AST, formatter, LaTeX renderer, and FIRMA 1/2 migrator |
| `crates/firma-ir` | Compiler to internal IR, automatic differentiation, presolve, plot engine, LP/MPS export |
| `crates/firma-fosi` | Unified solver interface (`HiGHS`, `Ipopt`, `Clarabel`, `FIRMA_Native`, plugins, MP drivers, `cuOpt`) |
| `crates/firma-uncertainty` | Signal denoising (Hampel, Kalman, EWMA, Savitzky-Golay), scenarios, VaR/CVaR, Robust/DRO |
| `crates/firma-data` | Out-of-core $O(1)$-memory streaming CSV/TSV/NDJSON aggregation |
| `crates/firma-engine` | REST/Web/MCP server, Digital Twin hub, HPC sweeps & cluster manifests |
| `crates/firma-cli` | The `firmac` command-line tool |
| `examples/` | Verified example models covering every supported problem class |
| `solvers/` | Bundled HiGHS, Ipopt, and dependencies (Windows x64) with [`LICENSES`](solvers/LICENSES) |
| `tools/` | MATPOWER-to-FIRMA converters for AC-OPF instance generation |
| `benchmarks/` | Models, instances, scripts, and raw results (see [REPRODUCE.md](REPRODUCE.md)) |

---

## Computational Study & Citation

The [`benchmarks/`](benchmarks) folder holds the FIRMA, GAMS, and JuMP models, instance generators, benchmark scripts, and raw per-run results behind the paper. See [REPRODUCE.md](REPRODUCE.md) for software versions and exact reproduction commands.

If you use FIRMA in your research or engineering workflows, please cite it using [`CITATION.cff`](CITATION.cff):

```bibtex
@software{abdillah2026firma,
  author       = {Abdillah, Muhammad},
  title        = {{FIRMA: Fast Optimization in Rust for Mathematics and Algebra}},
  year         = {2026},
  version      = {0.3.0},
  url          = {https://github.com/abdillah8384/FIRMA-Fast-Optimization-In-Rust-for-Mathematics-and-Algebra-},
  license      = {MIT}
}
```

---

## Resources

- **Source & Issue Tracker:** [GitHub Repository](../../issues)
- **Releases & FIRMA Studio:** [GitHub Releases](../../releases)
- **Paper Reproduction:** [REPRODUCE.md](REPRODUCE.md)
- **Changelog:** [CHANGELOG.md](CHANGELOG.md)
- **Contributing:** [CONTRIBUTING.md](CONTRIBUTING.md)

## License

FIRMA is released under the [MIT License](LICENSE), © 2026 Muhammad Abdillah.  
Bundled solver libraries in `solvers/bin` retain their respective licenses (HiGHS: MIT; Ipopt: EPL-2.0; MUMPS: CeCILL-C; OpenBLAS: BSD-3-Clause; others), listed in [`solvers/LICENSES`](solvers/LICENSES).
