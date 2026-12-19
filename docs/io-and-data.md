# I/O & Data Streaming

FIRMA connects directly to tabular files (`.csv` and `.xlsx`), exports industry-standard optimization formats (`.lp` and `.mps`), and includes an out-of-core streaming aggregator for very large datasets.

---

## Loading external data in `.frm` models

Use `csv("path", "column")` or `xlsx(...)` directly inside `sets` and `params`:

```text
model PowerSystemFromExcelCSV

sets
  G = csv("data/generators.csv", "generator")
  T = csv("data/load_profile_24h.csv", "hour")

params
  cost[G]   = csv("data/generators.csv", "var_cost")
  p_min[G]  = csv("data/generators.csv", "p_min")
  p_max[G]  = csv("data/generators.csv", "p_max")
  demand[T] = csv("data/load_profile_24h.csv", "demand_mw")

vars
  p[G, T] >= 0
  u[G, T] binary

minimize TotalSystemCost:
  sum[g in G, t in T] cost[g] * p[g, t]

subject to
  Balance[t in T]:        sum[g in G] p[g, t] == demand[t]
  Bounds[g in G, t in T]: p_min[g] * u[g, t] <= p[g, t] <= p_max[g] * u[g, t]

end

solve PowerSystemFromExcelCSV with HiGHS
```

See the full runnable example at [`examples/07_csv_excel_power_dispatch.frm`](../examples/07_csv_excel_power_dispatch.frm).

---

## Exporting to `.lp` and `.mps`

Export a compiled FIRMA model to standard solver file formats for archival, debugging, or submission to external solvers:

```powershell
# Export as CPLEX .lp
firmac export examples/01_unit_commitment_milp.frm --format lp

# Export as standard .mps
firmac export examples/01_unit_commitment_milp.frm --format mps
```

---

## Out-of-core Big Data streaming (`bigdata`)

Powered by `crates/firma-data`, `firmac bigdata` aggregates huge CSV, TSV, or NDJSON/JSONL files in **$O(1)$ memory** using Welford online statistics and group-by summarization:

```powershell
firmac bigdata path/to/large_dataset.csv --group-by region --cols demand,price
```

This lets you summarize multi-gigabyte telemetry or load logs before feeding aggregated parameters into your optimization models.

---

## Next steps

- **[Results & Visualization](results-and-plotting.md)** — Export chart data as CSV and HTML reports.
- **[Advanced Optimization](advanced-optimization.md)** — Stream live telemetry into closed-loop Digital Twins.
