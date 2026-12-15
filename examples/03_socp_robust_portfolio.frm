// FIRMA Example 03 — Second-Order Cone Programming (SOCP) — Robust Portfolio / Risk Budget
// TIP: Try selecting 'HiGHS' or 'FIRMA_Native' to trigger FOSI Automatic Bridge System
//      with explicit Outer-Approximation (Cutting-Plane) SOCP -> LP Bridging!
model RobustSOCP

sets
  A = {Solar_ETF, Grid_Bond, Battery_Tech, Wind_Trust}

params
  ret[A] = [0.12, 0.05, 0.16, 0.1]
  sigma[A] = [0.18, 0.04, 0.28, 0.14]
  risk_cap = 0.11

vars
  w[A] in [0, 0.65]

maximize ExpectedReturn:
  sum[a in A] ret[a] * w[a]

subject to
  Budget:   sum[a in A] w[a] == 1
  // Second-Order Cone Risk Constraint: || diag(sigma) * w ||_2 <= risk_cap
  RiskCone: norm2(sigma["Solar_ETF"] * w["Solar_ETF"], sigma["Grid_Bond"] * w["Grid_Bond"], sigma["Battery_Tech"] * w["Battery_Tech"], sigma["Wind_Trust"] * w["Wind_Trust"]) <= risk_cap

end

solve RobustSOCP with Clarabel

// Charts (Charts & Graphs tab in FIRMA Studio, or firmac run --plots charts.html)
plot pie w[a] { title: "Portfolio weights" }
plot bar 100 * ret[a] * w[a] as "return", 100 * sigma[a] * w[a] as "risk" { title: "Return and risk contribution", ylabel: "%" }
