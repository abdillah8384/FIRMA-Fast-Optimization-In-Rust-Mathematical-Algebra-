// FIRMA AC Optimal Power Flow — MATPOWER case14
// Source: MATPOWER 8.1 data/case14.m (exported by tools/matpower_to_ac_frm.py)
// Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina
//
//   CASE14    Power flow data for IEEE 14 bus test case.
//   Please see CASEFORMAT for details on the case file format.
//   This data was converted from IEEE Common Data Format
//   (ieee14cdf.txt) on 15-Oct-2014 by cdf2matp, rev. 2393
//   See end of file for warnings generated during conversion.
//
// Size: 14 buses, 5 generators, 20 branches (0 with MVA limits)
// Formulation: MATPOWER runopf AC-OPF in polar voltages; branch flows from the makeYbus
//              pi-model (taps, phase shifters, line charging); Pg/Qg in MW/MVAr,
//              network equations in p.u. on baseMVA
// Solver: Ipopt (native NLP)

model ACOPF_case14

sets
  B = {1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14}
  G = 1..5
  L = 1..20
  R = {1}   // reference (slack) bus

params
  baseMVA = 100

  // Bus data: demand (MW, MVAr), shunts (MW, MVAr at V = 1 p.u.), voltage limits,
  // and the stored operating point used as Ipopt's start (Vm0 p.u., Va0 rad)
  Pd[B] = [0, 21.7, 94.2, 47.8, 7.6, 11.2, 0, 0, 29.5, 9, 3.5, 6.1, 13.5, 14.9]
  Qd[B] = [0, 12.7, 19, -3.9, 1.6, 7.5, 0, 0, 16.6, 5.8, 1.8, 1.6, 5.8, 5]
  gs[B] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
  bs[B] = [0, 0, 0, 0, 0, 0, 0, 0, 19, 0, 0, 0, 0, 0]
  Vmax[B] = [1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06, 1.06]
  Vmin[B] = [0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94, 0.94]
  Vm0[B] = [
    1.06, 1.045, 1.01, 1.019, 1.02, 1.06, 1.06, 1.06, 1.056, 1.051, 1.057, 1.055, 1.05, 1.036
  ]
  Va0[B] = [
    0, -0.0869173967493, -0.222005880854, -0.180292511731, -0.153239908325, -0.248185819634,
    -0.233350520992, -0.233175988066, -0.260752190248, -0.263544717051, -0.25813419637,
    -0.263021118276, -0.264591914602, -0.27995081202
  ]

  // Generator data (MW, MVAr); cost = c2 * Pg^2 + c1 * Pg + c0 ($/h)
  gbus[G] = [1, 2, 3, 6, 8]
  Pmin[G] = [0, 0, 0, 0, 0]
  Pmax[G] = [332.4, 140, 100, 100, 100]
  Qmin[G] = [0, -40, 0, -6, -6]
  Qmax[G] = [10, 50, 40, 24, 24]
  Pg0[G] = [232.4, 40, 0, 0, 0]
  Qg0[G] = [0, 42.4, 23.4, 12.2, 17.4]
  c2[G] = [0.0430292599, 0.25, 0.01, 0.01, 0.01]
  c1[G] = [20, 20, 40, 40, 40]
  c0[G] = [0, 0, 0, 0, 0]

  // Branch pi-model admittances (p.u., MATPOWER makeYbus: Yff, Yft, Ytf, Ytt), rateA (MVA,
  // 0 = unlimited), flows at the stored operating point (p.u.)
  fbus[L] = [1, 1, 2, 2, 2, 3, 4, 4, 4, 5, 6, 6, 6, 7, 7, 9, 9, 10, 12, 13]
  tbus[L] = [2, 5, 3, 4, 5, 4, 5, 7, 9, 6, 11, 12, 13, 8, 9, 10, 14, 11, 13, 14]
  Gff[L] = [
    4.9991316008, 1.02589745497, 1.13501919231, 1.68603315061, 1.70113966709, 1.98597570993,
    6.8409806615, 0, 0, 0, 1.95502856318, 1.52596744045, 3.09892740384, 0, 0, 3.90204955245,
    1.42400548702, 1.8808847537, 2.48902458682, 1.13699415781
  ]
  Bff[L] = [
    -15.2366865232, -4.21038368233, -4.75996315176, -5.09883832587, -5.17662739797, -5.06241697759,
    -21.5785539817, -4.99950169767, -1.91486022478, -4.56807439405, -4.09407434424, -3.17596396503,
    -6.10275544819, -5.67697984672, -9.09008271975, -10.3653941271, -3.02905045693, -4.40294374946,
    -2.25197462617, -2.31496347511
  ]
  Gft[L] = [
    -4.9991316008, -1.02589745497, -1.13501919231, -1.68603315061, -1.70113966709, -1.98597570993,
    -6.8409806615, 0, 0, 0, -1.95502856318, -1.52596744045, -3.09892740384, 0, 0, -3.90204955245,
    -1.42400548702, -1.8808847537, -2.48902458682, -1.13699415781
  ]
  Bft[L] = [
    15.2630865232, 4.23498368233, 4.78186315176, 5.11583832587, 5.19392739797, 5.06881697759,
    21.5785539817, 4.88951266032, 1.85549955782, 4.25744533525, 4.09407434424, 3.17596396503,
    6.10275544819, 5.67697984672, 9.09008271975, 10.3653941271, 3.02905045693, 4.40294374946,
    2.25197462617, 2.31496347511
  ]
  Gtf[L] = [
    -4.9991316008, -1.02589745497, -1.13501919231, -1.68603315061, -1.70113966709, -1.98597570993,
    -6.8409806615, 0, 0, 0, -1.95502856318, -1.52596744045, -3.09892740384, 0, 0, -3.90204955245,
    -1.42400548702, -1.8808847537, -2.48902458682, -1.13699415781
  ]
  Btf[L] = [
    15.2630865232, 4.23498368233, 4.78186315176, 5.11583832587, 5.19392739797, 5.06881697759,
    21.5785539817, 4.88951266032, 1.85549955782, 4.25744533525, 4.09407434424, 3.17596396503,
    6.10275544819, 5.67697984672, 9.09008271975, 10.3653941271, 3.02905045693, 4.40294374946,
    2.25197462617, 2.31496347511
  ]
  Gtt[L] = [
    4.9991316008, 1.02589745497, 1.13501919231, 1.68603315061, 1.70113966709, 1.98597570993,
    6.8409806615, 0, 0, 0, 1.95502856318, 1.52596744045, 3.09892740384, 0, 0, 3.90204955245,
    1.42400548702, 1.8808847537, 2.48902458682, 1.13699415781
  ]
  Btt[L] = [
    -15.2366865232, -4.21038368233, -4.75996315176, -5.09883832587, -5.17662739797, -5.06241697759,
    -21.5785539817, -4.78194338179, -1.79797907152, -3.96793905246, -4.09407434424, -3.17596396503,
    -6.10275544819, -5.67697984672, -9.09008271975, -10.3653941271, -3.02905045693, -4.40294374946,
    -2.25197462617, -2.31496347511
  ]
  rate[L] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
  Pf0[L] = [
    1.56804605504, 0.755417808363, 0.732149568066, 0.561564568798, 0.415334795387, -0.233820729337,
    -0.611039648795, 0.280086894825, 0.160475435462, 0.436393909657, 0.0519586595806,
    0.0609637194944, 0.144744016749, -0.0011132852328, 0.278779149609, 0.0527451590237,
    0.0939791492782, -0.0382944156251, 0.0170515522808, 0.055535211886
  ]
  Qf0[L] = [
    -0.203859965042, 0.0362698439915, 0.035624256146, -0.0232360473039, 0.0088000445082,
    0.0371689288734, 0.178548748226, -0.0826384524559, -0.0018607122553, 0.170207188961,
    -0.00854494644882, -0.00809191151704, 0.00901947835805, 9.71524638516e-8, 0.0423616967665,
    0.0426805198991, 0.0346768408269, -0.0163882076305, 0.00755121923972, 0.0153314964589
  ]
  Pt0[L] = [
    -1.52511350794, -0.727780539865, -0.708931017229, -0.544782413091, -0.406298630848,
    0.237537554895, 0.616249855641, -0.280086894825, -0.160475435462, -0.436393909657,
    -0.0517242765305, -0.0605500026266, -0.143505783572, 0.0011132852328, -0.278779149609,
    -0.0526138360142, -0.0928353485192, 0.0384232944442, -0.0169825235073, -0.0550206056803
  ]
  Qt0[L] = [
    0.276446867121, 0.0245845282795, 0.0159405193843, 0.0379406640038, -0.0181017381832,
    -0.0408566044885, -0.162114155697, 0.0990655490336, 0.0148142997801, -0.124041091268,
    0.00903577387209, 0.00895297173965, -0.0065810106937, 9.71524638516e-8, -0.0345767633735,
    -0.0423316738032, -0.0322438233678, 0.0166898987308, -0.00748876463513, -0.0142837385948
  ]

// ---------------- Decisions ----------------
// `start` begins Ipopt at the operating point stored in the MATPOWER case
vars
  Pg[g in G] in [0, 332.4] start Pg0[g]                    // MW
  Qg[g in G] in [-40, 50] start Qg0[g]                     // MVAr
  Vm[b in B] in [0.94, 1.06] start Vm0[b]                  // p.u.
  Va[b in B] in [-6.283185307, 6.283185307] start Va0[b]   // rad
  Pf[l in L] free start Pf0[l]                             // p.u. active power entering branch l at its from bus
  Qf[l in L] free start Qf0[l]                             // p.u. reactive power entering branch l at its from bus
  Pt[l in L] free start Pt0[l]                             // p.u. active power entering branch l at its to bus
  Qt[l in L] free start Qt0[l]                             // p.u. reactive power entering branch l at its to bus

// ---------------- Objective: total generation cost ($/h) ----------------
minimize TotalCost:
  sum[g in G] (c2[g] * Pg[g]^2 + c1[g] * Pg[g] + c0[g])

// Branch flows (p.u.), MATPOWER makeYbus pi-model in polar voltages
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

  // Nodal power balance (p.u.): generation - demand - shunt = power flowing out into branches
  PBalance[b in B]: (sum[g in G | gbus[g] == b] Pg[g] - Pd[b] - gs[b] * Vm[b]^2) / baseMVA
                    == sum[l in L | fbus[l] == b] Pf[l] + sum[l in L | tbus[l] == b] Pt[l]
  QBalance[b in B]: (sum[g in G | gbus[g] == b] Qg[g] - Qd[b] + bs[b] * Vm[b]^2) / baseMVA
                    == sum[l in L | fbus[l] == b] Qf[l] + sum[l in L | tbus[l] == b] Qt[l]

  // Branch apparent-power limits at both ends (rateA = 0 means unlimited in MATPOWER)
  SfLimit[l in L | rate[l] > 0]: Pf[l]^2 + Qf[l]^2 <= (rate[l] / baseMVA)^2
  StLimit[l in L | rate[l] > 0]: Pt[l]^2 + Qt[l]^2 <= (rate[l] / baseMVA)^2

  // Generator and voltage limits (an OPF has no Vg set point)
  PgLimit[g in G]:  Pmin[g] <= Pg[g] <= Pmax[g]
  QgLimit[g in G]:  Qmin[g] <= Qg[g] <= Qmax[g]
  VmLimit[b in B]:  Vmin[b] <= Vm[b] <= Vmax[b]

  // Reference bus angle(s), as stored in the case
  RefAngle[b in R]: Va[b] == Va0[b]

end

solve ACOPF_case14 with Ipopt
