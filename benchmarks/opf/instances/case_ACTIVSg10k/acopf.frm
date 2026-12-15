// AC optimal power flow benchmark (case_ACTIVSg10k): 10000 buses, 1937 generators, 12706 branches
model ACOPF

sets
  B = csv("bus.csv", "id")
  G = csv("gen.csv", "id")
  L = csv("branch.csv", "id")
  R = csv("ref.csv", "id")

params
  baseMVA = 100
  deg2rad = 0.017453292519943295
  Pd[B] = csv("bus.csv", "Pd")
  Qd[B] = csv("bus.csv", "Qd")
  gs[B] = csv("bus.csv", "gs")
  bs[B] = csv("bus.csv", "bs")
  Vmin[B] = csv("bus.csv", "Vmin")
  Vmax[B] = csv("bus.csv", "Vmax")
  Vm0[B] = csv("bus.csv", "Vm0")
  Va0[B] = csv("bus.csv", "Va0")
  gbus[G] = csv("gen.csv", "bus")
  Pmin[G] = csv("gen.csv", "Pmin")
  Pmax[G] = csv("gen.csv", "Pmax")
  Qmin[G] = csv("gen.csv", "Qmin")
  Qmax[G] = csv("gen.csv", "Qmax")
  Pg0[G] = csv("gen.csv", "Pg0")
  Qg0[G] = csv("gen.csv", "Qg0")
  c2[G] = csv("gen.csv", "c2")
  c1[G] = csv("gen.csv", "c1")
  c0[G] = csv("gen.csv", "c0")
  fbus[L] = csv("branch.csv", "f")
  tbus[L] = csv("branch.csv", "t")
  Gff[L] = csv("branch.csv", "Gff")
  Bff[L] = csv("branch.csv", "Bff")
  Gft[L] = csv("branch.csv", "Gft")
  Bft[L] = csv("branch.csv", "Bft")
  Gtf[L] = csv("branch.csv", "Gtf")
  Btf[L] = csv("branch.csv", "Btf")
  Gtt[L] = csv("branch.csv", "Gtt")
  Btt[L] = csv("branch.csv", "Btt")
  rate[L] = csv("branch.csv", "rate")
  angmin[L] = csv("branch.csv", "angmin")
  angmax[L] = csv("branch.csv", "angmax")

vars
  Pg[g in G] in [Pmin[g], Pmax[g]] start Pg0[g]
  Qg[g in G] in [Qmin[g], Qmax[g]] start Qg0[g]
  Vm[b in B] in [Vmin[b], Vmax[b]] start Vm0[b]
  Va[b in B] free start Va0[b]
  Pf[L] free
  Qf[L] free
  Pt[L] free
  Qt[L] free

minimize Cost:
  sum[g in G] (c2[g] * Pg[g]^2 + c1[g] * Pg[g] + c0[g])

subject to
  FlowPf[l in L]:   Pf[l] == Gff[l] * Vm[fbus[l]]^2
                      + Vm[fbus[l]] * Vm[tbus[l]] * (Gft[l] * cos(Va[fbus[l]] - Va[tbus[l]])
                                                     + Bft[l] * sin(Va[fbus[l]] - Va[tbus[l]]))
  FlowQf[l in L]:   Qf[l] == -Bff[l] * Vm[fbus[l]]^2
                      + Vm[fbus[l]] * Vm[tbus[l]] * (Gft[l] * sin(Va[fbus[l]] - Va[tbus[l]])
                                                     - Bft[l] * cos(Va[fbus[l]] - Va[tbus[l]]))
  FlowPt[l in L]:   Pt[l] == Gtt[l] * Vm[tbus[l]]^2
                      + Vm[tbus[l]] * Vm[fbus[l]] * (Gtf[l] * cos(Va[tbus[l]] - Va[fbus[l]])
                                                     + Btf[l] * sin(Va[tbus[l]] - Va[fbus[l]]))
  FlowQt[l in L]:   Qt[l] == -Btt[l] * Vm[tbus[l]]^2
                      + Vm[tbus[l]] * Vm[fbus[l]] * (Gtf[l] * sin(Va[tbus[l]] - Va[fbus[l]])
                                                     - Btf[l] * cos(Va[tbus[l]] - Va[fbus[l]]))
  PBalance[b in B]: (sum[g in G | gbus[g] == b] Pg[g] - Pd[b] - gs[b] * Vm[b]^2) / baseMVA
                    == sum[l in L | fbus[l] == b] Pf[l] + sum[l in L | tbus[l] == b] Pt[l]
  QBalance[b in B]: (sum[g in G | gbus[g] == b] Qg[g] - Qd[b] + bs[b] * Vm[b]^2) / baseMVA
                    == sum[l in L | fbus[l] == b] Qf[l] + sum[l in L | tbus[l] == b] Qt[l]
  SfLimit[l in L | rate[l] > 0]: Pf[l]^2 + Qf[l]^2 <= (rate[l] / baseMVA)^2
  StLimit[l in L | rate[l] > 0]: Pt[l]^2 + Qt[l]^2 <= (rate[l] / baseMVA)^2
  AngMin[l in L | angmin[l] > -360]: Va[fbus[l]] - Va[tbus[l]] >= angmin[l] * deg2rad
  AngMax[l in L | angmax[l] < 360]: Va[fbus[l]] - Va[tbus[l]] <= angmax[l] * deg2rad
  RefAngle[b in R]: Va[b] == Va0[b]

end

solve ACOPF with Ipopt
