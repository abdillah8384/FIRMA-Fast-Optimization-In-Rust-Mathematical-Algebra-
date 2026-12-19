# Modeling Guide

This guide covers the core syntax and modeling constructs of the **FIRMA (`.frm`)** algebraic modeling language.

---

## Model structure

Every `.frm` model lives inside a `model <Name> … end` block followed by one or more `solve` statements (and optional `plot` statements):

```text
model MyModel

sets
  ...

params
  ...

vars
  ...

minimize ObjectiveName:   // or maximize
  ...

subject to
  ...

end

solve MyModel
```

Single-line comments start with `//`.

---

## ASCII and Unicode notation

FIRMA supports both plain ASCII and textbook Unicode symbols seamlessly:

| Concept | ASCII | Unicode |
|---|---|---|
| Summation | `sum[i in I]` | `Σ[i ∈ I]` |
| Membership | `in` | `∈` |
| Less/greater or equal | `<=`, `>=` | `≤`, `≥` |
| Positive semidefinite cone | `>=_psd` | `⪰` |

---

## Sets

Sets can be symbolic lists, integer ranges, or loaded directly from CSV/Excel files:

```text
sets
  G = {Coal_1, Gas_CCGT, Peaker_GT}          // symbolic set
  T = 1..6                                    // integer range
  N = csv("data/generators.csv", "generator") // external CSV column
```

---

## Parameters

Parameters can be scalars, indexed vectors/arrays, key-value maps, computed formulas, or loaded from external files:

```text
params
  total_load = 260
  demand[T] = [110, 165, 210, 235, 190, 140]
  a[I] = {Seattle: 350, SanDiego: 600}
  c[I, J] = 0.09                                // broadcast scalar across (I, J)
  C[1..3, 1..3] = [[0, -1, -1],
                   [-1, 0, -1],
                   [-1, -1, 0]]
  cost[G] = csv("data/generators.csv", "var_cost")
```

Data formulas and linear sums are evaluated by position in FIRMA's presolve (v0.2.1+), keeping compile times low for large instances.

---

## Decision variables

FIRMA supports continuous, bounded, binary, and symmetric matrix variables:

```text
vars
  x[I, J] >= 0             // non-negative continuous
  p_gas >= 10, <= 90       // comma-separated lower/upper bounds
  w[A] in [0, 0.65]        // interval bound syntax
  u[G, T] binary           // binary (0/1) variable
  X[1..3, 1..3] symmetric  // symmetric matrix for SDP
```

---

## Objectives and constraints

Use `minimize` or `maximize` followed by a descriptive name:

```text
minimize FuelCost:
  sum[g in G] (a[g] * p[g]^2 + b[g] * p[g])
```

Define single constraints or indexed constraint families with optional conditional filters (`| condition`):

```text
subject to
  LoadBalance:
    sum[g in G] p[g] == total_load

  GenLimits[g in G, t in T]:
    p_min[g] * u[g, t] <= p[g, t] <= p_max[g] * u[g, t]

  RampUp[g in G, t in T | t > 1]:
    p[g, t] - p[g, t - 1] <= ramp[g]

  RampDown[g in G, t in T | t > 1]:
    p[g, t - 1] - p[g, t] <= ramp[g]
```

Double-sided inequalities (`lb <= expr <= ub`) are supported natively.

---

## Conic programming (SOCP & SDP)

### Second-Order Cone Programming (`SOCP`)

Use `norm2(...)` inside a constraint:

```text
subject to
  Budget:   sum[a in A] w[a] == 1
  RiskCone: norm2(
    sigma["Solar_ETF"] * w["Solar_ETF"],
    sigma["Grid_Bond"] * w["Grid_Bond"],
    sigma["Battery_Tech"] * w["Battery_Tech"],
    sigma["Wind_Trust"] * w["Wind_Trust"]
  ) <= risk_cap
```

Solve natively with `Clarabel`, or try `HiGHS` to trigger FIRMA's automatic outer-approximation (cutting-plane) SOCP→LP bridge.

### Semidefinite Programming (`SDP`)

Declare a symmetric matrix variable and use `trace(...)` and `>=_psd`:

```text
vars
  X[1..3, 1..3] symmetric

minimize TraceObj:
  trace(C * X)

subject to
  PSD_Cone: X >=_psd 0
  Diag1:    X[1, 1] == 1
  Diag2:    X[2, 2] == 1
  Diag3:    X[3, 3] == 1
```

See [`examples/04_sdp_maxcut_psd.frm`](../examples/04_sdp_maxcut_psd.frm).

---

## Stochastic & bilevel modeling

FIRMA includes first-class syntax for:
- **Two-stage stochastic programming** (`stage 1`, `stage 2 for w in Omega`, `E[...]`, `CVaR(alpha)[...]`)
- **Bilevel optimization** (`follower ... sees ... dual ...`, auto-reformulated via KKT + Fortuny-Amat Big-M into a MILP)

Walk through complete examples in the [Advanced Optimization Guide](advanced-optimization.md).

---

## Next steps

- **[Solvers](solvers.md)** — Pick or override solvers and tune options.
- **[Results & Visualization](results-and-plotting.md)** — Add `plot` charts to your models.
- **[I/O & Data Streaming](io-and-data.md)** — Connect `.frm` models to CSV/Excel and export `.lp`/`.mps`.
