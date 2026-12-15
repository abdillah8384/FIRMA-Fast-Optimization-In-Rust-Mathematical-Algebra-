// FIRMA Example 05 — Two-Stage Stochastic Programming with CVaR(95%) Risk Measure
// Compiler automatically linearizes CVaR via Rockafellar-Uryasev Deterministic Equivalent!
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

// Charts (Charts & Graphs tab in FIRMA Studio, or firmac run --plots charts.html)
plot bar load[w] as "load", shortfall[w] as "shortfall" { title: "Load and shortfall per scenario", ylabel: "MW" }
plot pie prob[w] { title: "Scenario probabilities" }
