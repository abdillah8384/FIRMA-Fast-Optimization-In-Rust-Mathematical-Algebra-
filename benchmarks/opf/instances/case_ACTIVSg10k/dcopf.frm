// DC optimal power flow benchmark (case_ACTIVSg10k): 10000 buses, 1937 generators, 12706 branches
model DCOPF

sets
  B = csv("bus.csv", "id")
  G = csv("gen.csv", "id")
  L = csv("branch.csv", "id")
  R = csv("ref.csv", "id")

params
  Pd[B] = csv("bus.csv", "Pd_dc")
  gbus[G] = csv("gen.csv", "bus")
  Pmin[G] = csv("gen.csv", "Pmin")
  Pmax[G] = csv("gen.csv", "Pmax")
  c2[G] = csv("gen.csv", "c2")
  c1[G] = csv("gen.csv", "c1")
  c0[G] = csv("gen.csv", "c0")
  fbus[L] = csv("branch.csv", "f")
  tbus[L] = csv("branch.csv", "t")
  bsus[L] = csv("branch.csv", "bsus")
  shift[L] = csv("branch.csv", "shift")
  rate[L] = csv("branch.csv", "rate")

vars
  Pg[g in G] in [Pmin[g], Pmax[g]]
  theta[B] free
  flow[L] free

minimize Cost:
  sum[g in G] (c2[g] * Pg[g]^2 + c1[g] * Pg[g] + c0[g])

subject to
  Balance[b in B]:             sum[g in G | gbus[g] == b] Pg[g] - sum[l in L | fbus[l] == b] flow[l]
                               + sum[l in L | tbus[l] == b] flow[l] == Pd[b]
  Flow[l in L]:                flow[l] == bsus[l] * (theta[fbus[l]] - theta[tbus[l]] - shift[l])
  Limit[l in L | rate[l] > 0]: -rate[l] <= flow[l] <= rate[l]
  Ref[b in R]:                 theta[b] == 0

end

solve DCOPF with Ipopt
