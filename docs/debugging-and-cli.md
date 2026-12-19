# CLI, Formatting & Debugging

The `firmac` command-line tool includes utilities for inspecting model dimensions, benchmarking compilation speed, formatting `.frm` files, rendering LaTeX, and migrating older syntax.

---

## Command reference

| Command | Purpose |
|---|---|
| `firmac run <file.frm>` | Compile and solve a model |
| `firmac check <file.frm>` | Parse & compile only; report timings, model size, and problem class |
| `firmac latex <file.frm>` | Render the model to textbook LaTeX |
| `firmac export <file.frm> --format lp\|mps` | Export to CPLEX `.lp` or `.mps` |
| `firmac fmt <files...>` | Format `.frm` files in the standard layout |
| `firmac migrate <files...>` | Upgrade FIRMA 1 / 2 files to the current syntax |
| `firmac solvers` | List all discovered native, open-source, and commercial solvers |
| `firmac probe-plugin <vendor> <dll>` | Probe a commercial solver shared library |
| `firmac robust <file.frm>` | Solve under parameter uncertainty (Box, Budgeted, Ellipsoidal, Chance, DRO) |
| `firmac twin-sim <file.frm>` | Run a closed-loop Digital Twin simulation with noisy telemetry |
| `firmac sweep <file.frm> --scenarios <json>` | Run parallel multi-core Hypercube scenario sweeps |
| `firmac hpc-manifest <file.frm>` | Generate Slurm, PBS, or Kubernetes job manifests |
| `firmac bigdata <file>` | Out-of-core $O(1)$-memory streaming aggregation for CSV/TSV/NDJSON |
| `firmac serve` | Start the online REST, Web dashboard, and MCP server |

Run `firmac --help` or `firmac <subcommand> --help` for all flags.

---

## Checking model size & compile speed (`check`)

When debugging a large model or verifying presolve performance, use `check` to inspect parse time, compile time, variables, constraints, nonzeros (`nnz`), and detected class without invoking a solver:

```powershell
firmac check examples/01_unit_commitment_milp.frm
```

For reproducible median measurements across multiple iterations in one process:

```powershell
firmac check examples/01_unit_commitment_milp.frm --repeat 10
```

Print a single CSV line (`file,parse_ms,compile_ms,vars,constraints,nnz,class`):

```powershell
firmac check examples/01_unit_commitment_milp.frm --repeat 5 --csv
```

---

## Rendering to LaTeX (`latex`)

Turn any `.frm` file into LaTeX equations for papers, slides, or reports:

```powershell
firmac latex examples/02_economic_dispatch_qp.frm
```

---

## Formatting source files (`fmt`)

Re-print `.frm` files in the canonical FIRMA layout:

```powershell
# Preview formatted output
firmac fmt transport.frm

# Rewrite files in place
firmac fmt --write transport.frm examples/*.frm
```

---

## Migrating FIRMA 1 / 2 models (`migrate`)

Upgrade legacy FIRMA 1 or FIRMA 2 syntax to the current `model … sets / params / vars / minimize / subject to … end` format:

```powershell
# Preview migrated code
firmac migrate legacy.frm

# Rewrite in place (automatically saves backup as legacy.frm1)
firmac migrate --write legacy.frm
```

---

## Next steps

- **[I/O & Data Streaming](io-and-data.md)** — Export `.lp`/`.mps` and stream big datasets.
- **[Advanced Optimization](advanced-optimization.md)** — Robust, Digital Twin, HPC, and REST/MCP commands.
