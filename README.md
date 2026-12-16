# FIRMA — Fast Optimization in Rust for Mathematics and Algebra

FIRMA is an algebraic modeling language for mathematical optimization, written in Rust.
Models are written the way they appear in an operations-research textbook and compiled
directly into the data structures of the solvers, which FIRMA calls through their C interfaces.

This repository contains the compiler, the command-line tool `firmac` and the computational
study of the accompanying paper submitted to *Mathematical Programming Computation*.

**Developer:** Muhammad Abdillah, Electrical Engineering Study Program, Universitas Pertamina

```
model Transport

sets
  I = {Seattle, SanDiego}
  J = {NewYork, Chicago, Topeka}

params
  a[I] = {Seattle: 350, SanDiego: 600}            // supply
  b[J] = {NewYork: 325, Chicago: 300, Topeka: 275} // demand
  c[I, J] = 0.09                                  // cost per case

vars
  x[I, J] >= 0

minimize Cost: sum[i in I, j in J] c[i, j] * x[i, j]

subject to
  Supply[i in I]: sum[j in J] x[i, j] <= a[i]
  Demand[j in J]: sum[i in I] x[i, j] >= b[j]

end

solve Transport
```

## Features

* **Language** (`.frm`): `model … end` with `sets`, `params`, `vars`, `minimize`/`maximize`
  and `subject to`; indexed constraint families `Supply[i in I]: …` with filters
  `[i in I | condition]`; data formulas `c[i in I, j in J] = …`; data from `csv(…)` and `xlsx(…)`;
  ASCII or Unicode notation (`Σ`, `∈`, `≤`, `≥`, `⪰`).
* **Problem classes:** LP, MILP, QP, MIQP, SOCP, SDP, NLP and MINLP, two-stage stochastic
  programs (`E[]`, `CVaR`) and bilevel programs (`follower`, reformulated with KKT conditions).
  FIRMA detects the class and picks a solver.
* **Solvers:** HiGHS 1.13 (LP, MILP, QP) and Ipopt 3.14 with MUMPS (NLP), loaded from
  `solvers/bin`; Clarabel (LP, QP, SOCP, SDP) compiled in; a native simplex and branch-and-bound;
  dynamic C-API commercial plugins (**Gurobi, CPLEX, Xpress, COPT, MOSEK, KNITRO, CONOPT**);
  AMPL-MP-style external drivers (**SCIP, CBC, GLPK, BARON, SHOT, Bonmin**); and **NVIDIA cuOpt** GPU microservice.
  First and second derivatives for Ipopt come from FIRMA's own automatic differentiation.
* **Industrial Online Optimization, Digital Twins & HPC (0.3.0):** Built-in REST/Web/MCP server
  (`firmac serve`), closed-loop Digital Twin hub with Hampel+Kalman noisy-stream denoising & safety bounds
  (`firmac twin-sim`), parallel HPC Hypercube sweeps & Slurm/PBS/Kubernetes manifests (`firmac sweep`,
  `firmac hpc-manifest`), out-of-core Big Data streaming aggregation (`firmac bigdata`), and exact
  Robust/DRO reformulations (`firmac robust`). See [docs/INDUSTRIAL_PLATFORM.md](docs/INDUSTRIAL_PLATFORM.md).
* **Presolve (0.2.1):** data formulas and linear sums are evaluated by position, and a model whose
  variables fall into independent groups is solved block by block.
* **Command-line tool:** `firmac run`, `check` (timings and model size), `latex`, `export`
  (`.lp`/`.mps`), `fmt` and `migrate`; `plot` statements are written to an HTML report.
* **Examples:** one model per problem class in [`examples/`](examples), used by the tests.

## Download

A prebuilt `firmac` for Windows x64 with the solver libraries (`firmac-<version>-windows-x64.zip`),
the FIRMA Studio desktop environment (Windows installers) and the tutorial book are attached to the
[Releases](../../releases) of this repository.

## Building from source

Requirements: Rust (tested with 1.100).
The solver libraries for Windows x64 are in `solvers/bin`.

```powershell
# command-line compiler
cargo build --release -p firma-cli
target\release\firmac.exe run examples\01_unit_commitment_milp.frm

# tests
cargo test --workspace
```

`firmac --help` lists the commands: `run`, `check` (timings and model size), `latex`,
`export` (`.lp`/`.mps`), `fmt`, `migrate` and `solvers`.

## Repository layout

| Folder | Contents |
|---|---|
| `crates/firma-syntax` | Lexer, parser and syntax tree of the language |
| `crates/firma-ir` | Compiler to the internal model, automatic differentiation, presolve |
| `crates/firma-fosi` | Solver interface (HiGHS, Ipopt, Clarabel, native) |
| `crates/firma-cli` | The `firmac` command-line compiler |
| `examples` | One example model per problem class (used by the tests) |
| `solvers` | HiGHS, Ipopt and their dependencies for Windows x64, with their licenses |
| `tools` | MATPOWER-to-FIRMA converters, used by the OPF instance generator |
| `benchmarks` | Models, instances, scripts and raw results of the computational study (see [REPRODUCE.md](REPRODUCE.md)) |

## Computational study

The [`benchmarks`](benchmarks) folder holds everything behind the computational results of the
accompanying paper: the FIRMA, GAMS and JuMP models, the instance generators, the scripts that
run the benchmarks and the raw results, one line per run. [REPRODUCE.md](REPRODUCE.md) lists the
software versions and the commands.

## License

FIRMA is released under the [MIT License](LICENSE), © 2026 Muhammad Abdillah.
The solver libraries in `solvers/bin` keep their own licenses (HiGHS: MIT; Ipopt: EPL-2.0;
MUMPS: CeCILL-C; OpenBLAS: BSD-3-Clause; others), listed in [`solvers/LICENSES`](solvers/LICENSES).

## Contributing

Bug reports and suggestions are welcome as issues. Changes are accepted as pull requests,
which the maintainer reviews before merging; see [CONTRIBUTING.md](CONTRIBUTING.md).
