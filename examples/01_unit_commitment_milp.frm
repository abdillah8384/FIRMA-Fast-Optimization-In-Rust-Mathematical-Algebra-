// FIRMA Example 01 — Multi-Period Unit Commitment (MILP)
// Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina
model UnitCommitment

sets
  G = {Coal_1, Gas_CCGT, Peaker_GT}
  T = 1..6

params
  var_cost[G] = [22, 38, 65]
  fixed_cost[G] = [180, 95, 40]
  p_min[G] = [30, 20, 10]
  p_max[G] = [120, 90, 60]
  ramp[G] = [45, 60, 60]
  demand[T] = [110, 165, 210, 235, 190, 140]

vars
  p[G, T] >= 0
  u[G, T] binary

minimize TotalOperatingCost:
  sum[g in G, t in T] (var_cost[g] * p[g, t] + fixed_cost[g] * u[g, t])

subject to
  PowerBalance[t in T]:      sum[g in G] p[g, t] == demand[t]
  GenLimits[g in G, t in T]: p_min[g] * u[g, t] <= p[g, t] <= p_max[g] * u[g, t]
  RampUp[g in G, t in T | t > 1]: p[g, t] - p[g, t - 1] <= ramp[g]
  RampDown[g in G, t in T | t > 1]: p[g, t - 1] - p[g, t] <= ramp[g]

end

solve UnitCommitment with HiGHS { mip_gap: 0.0001 }

// Charts (Charts & Graphs tab in FIRMA Studio, or firmac run --plots charts.html)
plot stacked p[g, t] over t by g { title: "Generation schedule", ylabel: "MW" }
plot line demand[t] as "demand", sum[g in G] p[g, t] as "supply" { title: "Demand and supply", ylabel: "MW" }
plot heatmap u[g, t] over t by g { title: "Commitment (1 = on)" }
