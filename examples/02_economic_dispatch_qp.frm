// FIRMA Example 02 — Economic Dispatch with Quadratic Generation Cost (QP)
// Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina
model EconomicDispatchQP

sets
  G = {Thermal_A, CCGT_B, Hydro_C, Solar_D}

params
  a[G] = [0.04, 0.06, 0.01, 0.005]
  b[G] = [18, 24, 10, 4]
  p_min[G] = [20, 15, 10, 0]
  p_max[G] = [150, 120, 80, 60]
  total_load = 260

vars
  p[G] >= 0

minimize FuelCost:
  sum[g in G] (a[g] * p[g]^2 + b[g] * p[g])

subject to
  LoadBalance:    sum[g in G] p[g] == total_load
  Limits[g in G]: p_min[g] <= p[g] <= p_max[g]

end

solve EconomicDispatchQP with Clarabel

// Charts (Charts & Graphs tab in FIRMA Studio, or firmac run --plots charts.html)
plot bar p[g] { title: "Optimal dispatch", ylabel: "MW" }
plot pie p[g] { title: "Share of the load" }
plot bar 2 * a[g] * p[g] + b[g] { title: "Marginal cost at the optimum", ylabel: "$/MWh" }
