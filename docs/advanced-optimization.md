# Advanced Optimization: Stochastic, Bilevel, Robust & Digital Twins

Beyond deterministic LP/MILP/QP/SOCP/SDP/NLP, FIRMA provides first-class compiler support for **stochastic programming**, **bilevel optimization**, **robust & distributionally robust optimization (DRO)**, **closed-loop Digital Twins**, **parallel HPC sweeps**, and an **online REST/MCP server**.

---

## 1. Two-stage stochastic programming (`E[]` and `CVaR`)

Declare first-stage investment decisions in `stage 1` and scenario-dependent recourse decisions in `stage 2 for w in Omega`. FIRMA automatically linearizes `CVaR(alpha)` using the Rockafellar–Uryasev deterministic equivalent:

```text
model StochasticCVaRDispatch

sets
  Omega = {LowWind, Nominal, HighWind, Storm}

params
  prob[Omega] = [0.25, 0.4, 0.25, 0.1]
  load[Omega] = [180, 145, 110, 230]

stage 1
  vars
    cap_invest in [0, 300]
end

stage 2 for w in Omega
  vars
    shortfall[w] >= 0
  subject to
    MeetLoad: cap_invest + shortfall[w] >= load[w]
end

minimize RiskAverseCost:
  100 * cap_invest + 0.7 * E[w in Omega] 320 * shortfall[w]
  + 0.3 * CVaR(0.9)[w in Omega] 320 * shortfall[w]

end

solve StochasticCVaRDispatch with HiGHS
```

Run it:

```powershell
firmac run examples/05_stochastic_cvar_dispatch.frm --plots stochastic.html
```

---

## 2. Bilevel optimization (`follower` → KKT MPEC)

Model Stackelberg / leader–follower games directly. FIRMA derives the KKT optimality conditions of the convex lower-level problem and applies Fortuny-Amat Big-M linearization to produce a solvable MILP:

```text
model StrategicBiddingBiLevel

params
  marginal_cost = 18
  price_cap = 85

vars
  bid_price in [18, 85]

follower MarketClearing sees bid_price
  vars
    dispatch >= 0
  minimize
    bid_price * dispatch
  subject to
    Cap: dispatch <= 100 dual mu_max
    Req: dispatch >= 40 dual mu_min
end

maximize LeaderRevenue:
  (price_cap - marginal_cost) * MarketClearing.dispatch - 0.5 * bid_price

end

solve StrategicBiddingBiLevel with HiGHS
```

Run it:

```powershell
firmac run examples/06_bilevel_strategic_bidding.frm --plots bilevel.html
```

---

## 3. Robust & Distributionally Robust Optimization (`firmac robust`)

Protect any `.frm` model against parameter uncertainty without rewriting its equations:

```powershell
# Bertsimas & Sim Budgeted Robust Counterpart (preserves LP/MILP)
firmac robust examples/industrial_digital_twin_microgrid.frm --set budgeted --delta 0.05 --gamma 2.0

# Ben-Tal & Nemirovski Ellipsoidal Counterpart (upgrades to exact SOCP)
firmac robust examples/industrial_digital_twin_microgrid.frm --set ellipsoidal --delta 0.08 --radius 1.5

# Distributionally Robust Chance Constraint (Wasserstein / Cantelli SOCP)
firmac robust examples/industrial_digital_twin_microgrid.frm --set dro --delta 0.05 --epsilon 0.05
```

Available uncertainty sets: `box`, `budgeted`, `ellipsoidal`, `chance`, and `dro`.

---

## 4. Closed-loop Digital Twin simulation (`firmac twin-sim`)

Simulate live noisy SCADA/sensor telemetry through FIRMA's denoising pipeline (**Hampel + Kalman filter**), re-optimize in real time, and apply safety clamps:

```powershell
firmac twin-sim examples/industrial_digital_twin_microgrid.frm --param demand_mw --nominal 85 --noise 4.0 --steps 12
```

---

## 5. HPC Hypercube sweeps & cluster manifests

Run parallel multi-core parameter sweeps from a JSON array of scenario maps:

```powershell
firmac sweep examples/industrial_digital_twin_microgrid.frm --scenarios scenarios.json --solver auto
```

Generate ready-to-submit cluster job manifests for **Slurm**, **PBS**, or **Kubernetes**:

```powershell
firmac hpc-manifest examples/industrial_digital_twin_microgrid.frm --backend slurm --nodes 4 --cpus 16 --mem-gb 64
firmac hpc-manifest examples/industrial_digital_twin_microgrid.frm --backend k8s --nodes 8 --cpus 8 --mem-gb 32
```

---

## 6. Online Optimization Engine, Web Console & MCP server (`firmac serve`)

Launch the built-in HTTP/1.1 REST server, interactive Web dashboard, Digital Twin Hub, and MCP JSON-RPC 2.0 endpoint:

```powershell
firmac serve --host 127.0.0.1 --port 8080
```

Open `http://127.0.0.1:8080/` in your browser. Optional API-key authentication is supported via `--api-key <key>`.

See the complete REST/MCP endpoint reference in [INDUSTRIAL_PLATFORM.md](INDUSTRIAL_PLATFORM.md).
