# Solvers

FIRMA automatically classifies every compiled model across problem tiers—from **LP** to **MINLP**, **SDP**, **Stochastic**, and **Bilevel**—and dispatches directly to the appropriate solver via `crates/firma-fosi` (FIRMA Open Solver Interface).

---

## Discovering installed solvers

Run:

```powershell
firmac solvers
```

This prints all bundled, compiled-in, external MP-driver, and commercial plugin solvers currently reachable on your machine.

---

## Supported solvers overview

| Category | Solvers | Problem Classes | Integration |
|---|---|---|---|
| **Compiled in (Pure Rust)** | `Clarabel` | LP, QP, SOCP, SDP | Bundled crate (uses OpenBLAS in `solvers/bin` for SDP) |
| **Compiled in (Native)** | `FIRMA_Native` | LP, MILP | Built-in simplex & branch-and-bound |
| **Bundled C-API** | `HiGHS 1.13` | LP, MILP, QP | Loaded from `solvers/bin` |
| **Bundled C-API + AD** | `Ipopt 3.14` (with MUMPS) | NLP | Loaded from `solvers/bin`; exact 1st/2nd derivatives from FIRMA's AD |
| **Commercial Plugins (Dynamic C-API)** | `Gurobi`, `CPLEX`, `Xpress`, `COPT`, `MOSEK`, `KNITRO`, `CONOPT` | LP, MILP, QP, MIQP, SOCP, SDP, NLP, MINLP *(varies by vendor)* | Runtime `libloading` of vendor `.dll`/`.so`/`.dylib` |
| **External Drivers (AMPL-MP style)** | `SCIP`, `CBC`, `GLPK`, `BARON`, `SHOT`, `Bonmin` | LP, MILP, NLP, MINLP | External solver executables |
| **GPU Microservice** | `NVIDIA cuOpt` | Large-scale LP / routing | External GPU service |

> For bundled solver licenses (`HiGHS`: MIT, `Ipopt`: EPL-2.0, `MUMPS`: CeCILL-C, `OpenBLAS`: BSD-3-Clause), see [`solvers/LICENSES`](../solvers/LICENSES).

---

## Selecting a solver

### Automatic selection

Omit `with <Solver>` and FIRMA chooses the best available backend based on the detected problem class:

```text
solve Transport
```

### Explicit selection in the `.frm` file

```text
solve UnitCommitment with HiGHS { mip_gap: 0.0001 }
solve EconomicDispatchQP with Clarabel
```

### Command-line override

Override the solver in any model without editing the file:

```powershell
firmac run examples/02_economic_dispatch_qp.frm --solver HiGHS
firmac run examples/02_economic_dispatch_qp.frm --solver Clarabel
firmac run examples/02_economic_dispatch_qp.frm --solver auto
```

---

## Automatic outer-approximation bridging

If you solve a conic model (such as `SOCP`) with a linear/MIP solver like `HiGHS` or `FIRMA_Native`, FIRMA can automatically bridge the cone via cutting-plane outer approximation:

```powershell
firmac run examples/03_socp_robust_portfolio.frm --solver HiGHS --outer-approx
```

---

## Block decomposition (Ipopt)

For separable nonlinear models whose variables fall into independent blocks, control FIRMA's presolve block decomposition with `--decompose`:

```powershell
firmac run model.frm --solver Ipopt --decompose auto   # default (convex-only)
firmac run model.frm --solver Ipopt --decompose off    # solve as one block
firmac run model.frm --solver Ipopt --decompose force  # force decomposition
```

---

## Probing commercial solver libraries

If you hold a commercial solver license, verify that FIRMA can load its shared library:

```powershell
firmac probe-plugin gurobi "C:\gurobi\win64\bin\gurobi110.dll"
```

---

## Next steps

- **[Results & Visualization](results-and-plotting.md)** — Inspect solution status, plots, and benchmark reports.
- **[Advanced Optimization](advanced-optimization.md)** — Robust/DRO counterparts that automatically upgrade LP to SOCP.
