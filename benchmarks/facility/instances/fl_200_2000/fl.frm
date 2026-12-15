// Capacitated facility location benchmark (same model as fl.gms and fl.jl).
// Warehouses and customers at random points of the unit square; unit cost = distance.
model FacilityLocation

sets
  W = csv("warehouses.csv", "id")
  C = csv("customers.csv", "id")

params
  xw[W] = csv("warehouses.csv", "x")
  yw[W] = csv("warehouses.csv", "y")
  fixed[W] = csv("warehouses.csv", "fixed")
  cap[W] = csv("warehouses.csv", "cap")
  xc[C] = csv("customers.csv", "x")
  yc[C] = csv("customers.csv", "y")
  demand[C] = csv("customers.csv", "demand")
  cost[w in W, c in C] = sqrt((xw[w] - xc[c])^2 + (yw[w] - yc[c])^2)

vars
  open[W] binary
  serve[W, C] >= 0

minimize TotalCost:
  sum[w in W] fixed[w] * open[w] + sum[w in W, c in C] cost[w, c] * serve[w, c]

subject to
  MeetDemand[c in C]: sum[w in W] serve[w, c] == demand[c]
  Capacity[w in W]:   sum[c in C] serve[w, c] <= cap[w] * open[w]

end

solve FacilityLocation { mip_gap: 1e-6 }
