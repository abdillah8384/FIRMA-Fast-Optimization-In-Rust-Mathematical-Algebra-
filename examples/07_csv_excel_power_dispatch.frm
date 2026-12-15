// FIRMA Example 07 — External CSV / Excel Driven Economic Dispatch Model
// Reads generator data directly from CSV and hourly demand from Excel (.xlsx)!
model PowerSystemFromExcelCSV

sets
  G = csv("data/generators.csv", "generator")
  T = csv("data/load_profile_24h.csv", "hour")

params
  cost[G] = csv("data/generators.csv", "var_cost")
  p_min[G] = csv("data/generators.csv", "p_min")
  p_max[G] = csv("data/generators.csv", "p_max")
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

// Charts (Charts & Graphs tab in FIRMA Studio, or firmac run --plots charts.html)
plot stacked p[g, t] over t by g { title: "24-hour dispatch", ylabel: "MW" }
plot line demand[t] { title: "Load profile", ylabel: "MW" }
plot heatmap u[g, t] over t by g { title: "Commitment (1 = on)" }
