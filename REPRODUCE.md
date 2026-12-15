# Reproducing the computational results

This repository accompanies the manuscript *"FIRMA: a compiled algebraic modeling language with
batched automatic differentiation and direct solver interfaces"*, submitted to Mathematical
Programming Computation. FIRMA stands for *Fast Optimization in Rust for Mathematics and
Algebra*; models are written in plain-text `.frm` files. FIRMA is released under the MIT license.

## Contents

| Path | What it holds |
|---|---|
| `crates/`, `solvers/`, `tools/` | FIRMA source code, the HiGHS and Ipopt libraries it loads, and the MATPOWER converters (see [README.md](README.md)) |
| `benchmarks/opf/` | DC-OPF and AC-OPF models in FIRMA, GAMS and JuMP, the generated MATPOWER instances, `generate.py` and the runner `run_benchmarks.py` |
| `benchmarks/nlp/` | The five large-scale NLP problems (Rastrigin, Styblinski–Tang, Rosenbrock, Dixon–Price, Lukšan–Vlček) and three COPS 3.0 problems (hanging chain, Goddard rocket, cam shape) in FIRMA, GAMS and JuMP (JuMP with its current and its legacy nonlinear interface); `run_nlp.py`; `run_firma_settings.py` (FIRMA's decomposition settings) |
| `benchmarks/validation/` | Correctness checks of the SOCP, SDP, stochastic and bilevel features against independent references (`validate.py`, needs SciPy) |
| `benchmarks/lqcp/` | The linear-quadratic control family (lqcp) and `run_lqcp.py` |
| `benchmarks/facility/` | Capacitated facility location: instance generator, models and `run_fl.py` |
| `benchmarks/jump/` | Julia project (`Project.toml`, `Manifest.toml`) with the exact JuMP and Ipopt versions |
| `benchmarks/results/` | Raw results, one CSV line per run, as reported in the paper |
| `benchmarks/results/nlp_jump_legacy.csv` | JuMP with its legacy nonlinear interface on the five NLP problems |
| `benchmarks/results/opf_jump_acnl.csv` | JuMP with its legacy nonlinear interface on the AC-OPF |
| `benchmarks/results/nlp_cops.csv` | The COPS problems, all three systems |
| `benchmarks/results/nlp_firma_settings.csv` | FIRMA with `FIRMA_DECOMPOSE=0` and with block sizes 5,000–100,000 |
| `benchmarks/results/feature_validation.csv` | The feature checks of `benchmarks/validation` |
| `benchmarks/results/nlp_gams_adaptive.csv`, `opf_gams_*_adaptive.csv` | GAMS with its default `mu_strategy adaptive` (not used in the paper's comparisons, see below) |
| `benchmarks/results/nlp_cops_camshape_large_n.csv` | Cam shape runs with n = 1,000–10,000, set aside: the model becomes badly conditioned for large n, and the paper uses the COPS sizes n ≤ 800 |
| `reproduce.ps1` | Runs every benchmark; the results are appended to `benchmarks/results` |

## Software used for the paper

| Component | Version |
|---|---|
| FIRMA | 0.2.1 (this repository), Rust 1.100.1 |
| Ipopt (FIRMA and JuMP) | 3.14.19 with MUMPS and OpenBLAS (Ipopt_jll build), called through its C interface |
| HiGHS | 1.13.1, called through its C interface |
| GAMS | 37.1 (its own Ipopt 3.14.3 with MUMPS 5.4.1; CBC for the facility-location check) |
| Julia / JuMP / Ipopt.jl | 1.13.4 / 1.32.1 / 1.16.0 |
| Python (benchmark scripts only) | 3.11 |
| SciPy (feature checks only) | 1.17 |
| Hardware | Intel Core Ultra 7 258V (8 cores), 32 GB RAM, Windows 11 Pro, *Balanced* power plan; `FIRMA_THREADS` and `OPENBLAS_NUM_THREADS` not set |

FIRMA itself needs no interpreter or runtime: it loads HiGHS and Ipopt directly through their
C interfaces. Python is used only by the benchmark runners.

## Getting `firmac`

Either download `firmac-0.2.1-windows-x64.zip` from the Releases page and unpack it into `bin\`
(giving `bin\firmac.exe` and `bin\solvers\bin`), or build it from source:

```powershell
cargo build --release -p firma-cli          # target\release\firmac.exe
cargo test --release -p firma-syntax -p firma-ir -p firma-fosi
```

The runners use `bin\firmac.exe` if it exists, otherwise `target\release\firmac.exe`.
`firmac` looks for the solver libraries in `FIRMA_SOLVER_DIR`, then in `solvers\bin` next to the
program or one folder above it, then in the `solvers\bin` of the source tree it was built from;
`firmac solvers` lists what it found.

## Trying FIRMA

```powershell
bin\firmac.exe run examples\01_unit_commitment_milp.frm
bin\firmac.exe check benchmarks\opf\instances\case_ACTIVSg10k\acopf.frm
```

## Reproducing the computational results

GAMS (with a license for models of these sizes) and Julia must be installed; the FIRMA and
JuMP parts use open-source software only.

```powershell
julia --project=benchmarks\jump -e "import Pkg; Pkg.instantiate()"
powershell -ExecutionPolicy Bypass -File reproduce.ps1 -Gams C:\GAMS\37\gams.exe
```

Each runner can also be run alone; `--help` lists its options (tools, sizes, repeats).
Results are appended to `benchmarks/results/*.csv`, and a runner resumes where it stopped; to
repeat a measurement from scratch, move the CSV files of the paper away first.

### What is measured

* **T_gen** — FIRMA: parse and compile (`firmac`, fresh process, *cold*); GAMS: compilation
  (including reading data) plus generation, from the listing file; JuMP: model construction in
  a session where the code is already compiled, *excluding* reading the data.
* **T_solve** — the solver call including hand-over; **T_eval** — time Ipopt spends in the
  modeling system's callbacks (Ipopt `print_timing_statistics`, identical for all three).
* **Peak memory** — FIRMA: peak working set; JuMP: `Sys.maxrss`; GAMS: listing file (without
  the solver process).
* Medians of five runs; at n = 10^6 the NLP runs are made three times. Every run has a time limit
  of 30 minutes (`run_nlp.py` stops a JuMP run that exceeds it).
* **Ipopt options**: `tol 1e-8`, `max_iter 3000` and `mu_strategy monotone` for all three systems.
  `monotone` is Ipopt's own default, which FIRMA and JuMP use; the IPOPT link of GAMS changes the
  default to `adaptive`, so the runners set it explicitly. The earlier GAMS runs with `adaptive`
  are kept in the `*_adaptive.csv` files.
* **JuMP interfaces**: the problem names ending in `_nl` (for example `lvcr_nl`) use JuMP's legacy
  nonlinear interface. The paper compares FIRMA with the faster of the two interfaces on each
  instance. The AC-OPF is run in JuMP with both interfaces as well (`opf_jump_ac.csv`: current,
  `opf_jump_acnl.csv`: legacy, model kind `acnl` in `opf.jl`); the paper uses the legacy one.
* All experiments of all three systems were made in one session, with the same build of FIRMA.

## Model preprocessing

Before the solver is called, data formulas and linear sums are
evaluated by position, and a model whose variables fall into independent groups is solved block by
block (`FIRMA_BLOCK_SIZE`, default 20,000 variables per block; models below 40,000 variables are
solved whole) and its solution put back in the original order. Everything runs on one thread;
`FIRMA_THREADS=n` solves the blocks in n worker processes (not used in the paper).
`FIRMA_DECOMPOSE=0` turns the decomposition off. `run_firma_settings.py` measures both
(`nlp_firma_settings.csv`); without decomposition the Rastrigin problem at n = 10^6 reaches the same
optimum as GAMS and JuMP.

## Platform

FIRMA has been built and tested on Windows only. The source names the solver libraries of Linux and
macOS as well, but the solver libraries in `solvers/bin` are Windows builds.

## Notes

* The GAMS timer has a resolution of about 16 ms on Windows.
* Timings depend on the machine; run the benchmark on an otherwise idle computer.
