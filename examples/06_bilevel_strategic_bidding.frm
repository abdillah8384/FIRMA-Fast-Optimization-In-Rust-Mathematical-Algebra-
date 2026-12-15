// FIRMA Example 06 — Bi-Level Optimization (Leader-Follower Electricity Market Bidding)
// Compiler automatically derives KKT + Fortuny-Amat Big-M MPEC MILP!
model StrategicBiddingBiLevel

params
  marginal_cost = 18
  price_cap = 85

// Upper-Level Leader Variable
vars
  bid_price in [18, 85]

// Lower-Level Convex Follower (ISO Market Clearing)
follower MarketClearing sees bid_price
  vars
    dispatch >= 0
  minimize
    bid_price * dispatch
  subject to
    Cap: dispatch <= 100 dual mu_max
    Req: dispatch >= 40 dual mu_min
end

// Leader linear proxy profit objective (using optimal follower dispatch)
maximize LeaderRevenue:
  (price_cap - marginal_cost) * MarketClearing.dispatch - 0.5 * bid_price

end

solve StrategicBiddingBiLevel with HiGHS

// Charts (Charts & Graphs tab in FIRMA Studio, or firmac run --plots charts.html)
plot bar bid_price as "bid price", MarketClearing.dispatch as "dispatch" { title: "Leader bid and market dispatch" }
