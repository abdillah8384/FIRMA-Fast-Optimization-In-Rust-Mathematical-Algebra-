# Quickstart

This tutorial builds and solves a small optimization model step by step using **FIRMA** (`.frm`). By the end, you will be able to declare sets, parameters, variables, constraints, and an objective, then run the solver and inspect charts.

If you have not installed `firmac` yet, see [Installation](installation.md).

---

## 1. Understand the model

We will solve a classic **Transportation Linear Program (LP)** that ships goods from two plants to three markets at minimum total cost:

$$\begin{aligned}
\min_{x} \quad & \sum_{i \in I}\sum_{j \in J} c_{i,j}\, x_{i,j} \\
\text{s.t.} \quad & \sum_{j \in J} x_{i,j} \le a_i && \forall i \in I \quad \text{(Supply)} \\
& \sum_{i \in I} x_{i,j} \ge b_j && \forall j \in J \quad \text{(Demand)} \\
& x_{i,j} \ge 0 && \forall i \in I, j \in J
\end{aligned}$$

- **Plants ($I$):** `Seattle` (supply 350), `SanDiego` (supply 600)
- **Markets ($J$):** `NewYork` (demand 325), `Chicago` (demand 300), `Topeka` (demand 275)
- **Unit cost ($c_{i,j}$):** `0.09` per case

---

## 2. Create `transport.frm`

Start a new file named `transport.frm` and open the model block:

```text
model Transport
```

### Declare sets and parameters

```text
sets
  I = {Seattle, SanDiego}
  J = {NewYork, Chicago, Topeka}

params
  a[I] = {Seattle: 350, SanDiego: 600}            // supply
  b[J] = {NewYork: 325, Chicago: 300, Topeka: 275} // demand
  c[I, J] = 0.09                                   // cost per case
```

### Declare decision variables

```text
vars
  x[I, J] >= 0
```

### Add the objective and constraints

```text
minimize Cost: sum[i in I, j in J] c[i, j] * x[i, j]

subject to
  Supply[i in I]: sum[j in J] x[i, j] <= a[i]
  Demand[j in J]: sum[i in I] x[i, j] >= b[j]

end
```

### Tell FIRMA to solve the model

```text
solve Transport
```

FIRMA automatically classifies `Transport` as an **LP** and dispatches it to **HiGHS**. You can also pick a solver explicitly and pass options:

```text
solve Transport with HiGHS { mip_gap: 0.0001 }
```

---

## 3. Check and run the model

First, inspect parse time, compile time, model dimensions, and detected problem class without invoking a solver:

```powershell
firmac check transport.frm
```

Now compile and solve it:

```powershell
firmac run transport.frm
```

Override the solver from the command line anytime:

```powershell
firmac run transport.frm --solver Clarabel
```

---

## 4. Add a visualization (optional)

Append a `plot` statement to the bottom of `transport.frm`:

```text
plot heatmap x[i, j] over j by i { title: "Optimal shipments", ylabel: "Plant" }
```

Run with `--plots` to generate a standalone interactive HTML report (with built-in **Download CSV** buttons):

```powershell
firmac run transport.frm --plots transport_report.html
```

---

## 5. Export to LaTeX or LP/MPS (optional)

Render the textbook LaTeX formulation:

```powershell
firmac latex transport.frm
```

Export to standard CPLEX `.lp` or `.mps` format:

```powershell
firmac export transport.frm --format lp
firmac export transport.frm --format mps
```

---

## 6. Try a mixed-integer example

FIRMA ships with verified examples in `examples/`. Try the multi-period **Unit Commitment (MILP)** model:

```powershell
firmac run examples/01_unit_commitment_milp.frm --plots uc_charts.html
```

This solves a 6-period generation schedule with binary commitment variables (`u[G, T] binary`), ramping filters (`t > 1`), and three embedded charts (`stacked`, `line`, and `heatmap`).

---

## Next steps

- **[Modeling Guide](modeling.md)** — Sets, data formulas, CSV/XLSX loading, Unicode notation, QP/SOCP/SDP.
- **[Solvers](solvers.md)** — Auto-detection, HiGHS, Ipopt + AD, Clarabel, and commercial plugins.
- **[Results & Visualization](results-and-plotting.md)** — All `plot` types and CSV exports.
- **[Advanced Optimization](advanced-optimization.md)** — Stochastic `CVaR`, Bilevel `follower`, Robust/DRO, and Digital Twins.
