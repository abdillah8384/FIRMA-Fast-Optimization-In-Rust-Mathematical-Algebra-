# Results & Visualization

After solving a model, FIRMA reports solver status, objective value, timing breakdown, and model dimensions. You can also declare **built-in `plot` statements** right inside your `.frm` file and export results to interactive HTML or CSV.

---

## Built-in plot statements

Place `plot` statements after `solve` in your `.frm` file. FIRMA Studio renders them directly in the **Charts & Graphs** tab, and `firmac` exports them to HTML or CSV.

### Bar chart

```text
plot bar p[g] { title: "Optimal dispatch", ylabel: "MW" }
plot bar 2 * a[g] * p[g] + b[g] { title: "Marginal cost at the optimum", ylabel: "$/MWh" }
```

Compare multiple series with `as "label"`:

```text
plot bar load[w] as "load", shortfall[w] as "shortfall" { title: "Load and shortfall per scenario", ylabel: "MW" }
```

### Line chart

```text
plot line demand[t] as "demand", sum[g in G] p[g, t] as "supply" { title: "Demand and supply", ylabel: "MW" }
```

### Stacked chart

```text
plot stacked p[g, t] over t by g { title: "Generation schedule", ylabel: "MW" }
```

### Pie chart

```text
plot pie p[g] { title: "Share of the load" }
plot pie prob[w] { title: "Scenario probabilities" }
```

### Heatmap

```text
plot heatmap u[g, t] over t by g { title: "Commitment (1 = on)" }
plot heatmap X[i, j] over j by i { title: "Optimal matrix X" }
```

---

## Exporting charts to HTML and CSV

Generate a standalone interactive HTML file (every chart includes a **Download CSV** button):

```powershell
firmac run examples/01_unit_commitment_milp.frm --plots uc_charts.html
```

Also export each chart's underlying table as a `.csv` file (ready for Python, matplotlib, MATLAB, or Excel):

```powershell
firmac run examples/01_unit_commitment_milp.frm --plots uc_charts.html --plots-csv charts_data/
```

---

## Recording benchmark CSV reports

To log solver timings and model statistics across runs (one CSV row per run), pass `--report`:

```powershell
firmac run examples/01_unit_commitment_milp.frm --report results.csv
```

Appended columns:

```text
file,parse_ms,compile_ms,solve_ms,status,objective,iterations,vars,constraints,peak_mb
```

This is the same reporting format used by the computational study in [`benchmarks/`](../benchmarks).

---

## Next steps

- **[CLI, Formatting & Debugging](debugging-and-cli.md)** — Measure compile time without solving, format files, and render LaTeX.
- **[I/O & Data Streaming](io-and-data.md)** — Load external CSV/Excel inputs and export `.lp`/`.mps`.
