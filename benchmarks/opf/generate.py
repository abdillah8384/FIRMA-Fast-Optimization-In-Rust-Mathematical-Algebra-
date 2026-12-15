"""Generate the OPF benchmark instances: the same DC-OPF and AC-OPF models in FIRMA, GAMS and JuMP.

For every MATPOWER case the script writes one folder

    instances/<case>/bus.csv, gen.csv, branch.csv, ref.csv   shared data (FIRMA and JuMP read these)
    instances/<case>/data.gms                                 the same data as GAMS sets/parameters
    instances/<case>/dcopf.frm, acopf.frm                     FIRMA 2 models (read the CSV files)

The GAMS and JuMP models are case-independent (models/dcopf.gms, acopf.gms, models/*.jl).

The data are computed by the FIRMA MATPOWER exporters (tools/matpower_to_frm.py for DC,
tools/matpower_to_ac_frm.py for AC), so every tool sees exactly the same numbers. Cases with
piecewise-linear costs or HVDC lines are skipped, so that one model per class covers all cases.

    python generate.py MATPOWER_DATA_DIR [--max-bus 10000] [--cases case9,case118,...]
"""
import argparse
import csv
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
for cand in (os.path.join(HERE, "..", "..", "tools"), os.path.join(HERE, "..", "..", "firma", "tools"),
             os.path.join(HERE, "..", "..", "..", "tools")):
    if os.path.isfile(os.path.join(cand, "matpower_to_ac_frm.py")):
        sys.path.insert(0, os.path.abspath(cand))
        break
import matpower_to_ac_frm as ac  # noqa: E402
import matpower_to_frm as dc  # noqa: E402


def g(v):
    """Number as text, full precision."""
    if v == int(v) and abs(v) < 1e15:
        return str(int(v))
    return repr(float(v))


def write_csv(path, header, rows):
    with open(path, "w", newline="") as f:
        w = csv.writer(f)
        w.writerow(header)
        w.writerows(rows)


def gams_list(name, dom, keys, vals, per_line=8):
    items = [f"{k} {g(v)}" for k, v in zip(keys, vals)]
    lines = [", ".join(items[i:i + per_line]) for i in range(0, len(items), per_line)]
    return f"Parameter {name}({dom}) /\n" + ",\n".join(lines) + "\n/;\n"


def gams_set(name, dom, elems, per_line=16):
    elems = [str(e) for e in elems]
    lines = [", ".join(elems[i:i + per_line]) for i in range(0, len(elems), per_line)]
    return f"Set {name}({dom}) /\n" + ",\n".join(lines) + "\n/;\n"


DC_MODEL = """// DC optimal power flow benchmark ({case}): {nb} buses, {ng} generators, {nl} branches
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
"""

AC_MODEL = """// AC optimal power flow benchmark ({case}): {nb} buses, {ng} generators, {nl} branches
model ACOPF

sets
  B = csv("bus.csv", "id")
  G = csv("gen.csv", "id")
  L = csv("branch.csv", "id")
  R = csv("ref.csv", "id")

params
  baseMVA = {base}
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
"""


def export(case, path, out):
    da = ac.build_case(path)
    if da["dclines"]:
        return "HVDC lines"
    kind, _, bus, gen, br = ac.tables(da)
    if kind != "poly":
        return f"{kind} costs"
    ddc = dc.build_case(path)
    if ddc["pwl"] or ddc["bus_ids"] != da["bus_ids"] or len(ddc["branches"]) != len(da["branches"]):
        return "DC/AC data differ"
    ids = da["bus_ids"]
    bus = dict(bus)
    gen = dict(gen)
    br = dict(br)
    nb, ng, nl = len(ids), len(da["gens"]), len(da["branches"])
    os.makedirs(out, exist_ok=True)

    pd_dc = ddc["pd"]  # Pd + gs (MW at V = 1 p.u.)
    write_csv(os.path.join(out, "bus.csv"), ["id", "Pd", "Qd", "gs", "bs", "Vmin", "Vmax", "Vm0", "Va0", "Pd_dc"],
              [[ids[i], g(bus["Pd"][i]), g(bus["Qd"][i]), g(bus["gs"][i]), g(bus["bs"][i]), g(bus["Vmin"][i]),
                g(bus["Vmax"][i]), g(bus["Vm0"][i]), g(bus["Va0"][i]), g(pd_dc[i])] for i in range(nb)])
    write_csv(os.path.join(out, "gen.csv"), ["id", "bus", "Pmin", "Pmax", "Qmin", "Qmax", "Pg0", "Qg0", "c2", "c1", "c0"],
              [[k + 1, gen["gbus"][k]] + [g(gen[c][k]) for c in ("Pmin", "Pmax", "Qmin", "Qmax", "Pg0", "Qg0", "c2", "c1", "c0")]
               for k in range(ng)])
    ang = {"angmin": [b["angmin_deg"] for b in da["branches"]], "angmax": [b["angmax_deg"] for b in da["branches"]]}
    write_csv(os.path.join(out, "branch.csv"),
              ["id", "f", "t", "bsus", "shift", "rate", "Gff", "Bff", "Gft", "Bft", "Gtf", "Btf", "Gtt", "Btt", "angmin", "angmax"],
              [[k + 1, br["fbus"][k], br["tbus"][k], g(ddc["branches"][k][2]), g(ddc["branches"][k][3]), g(br["rate"][k])]
               + [g(br[c][k]) for c in ac.BR_KEYS] + [g(ang["angmin"][k]), g(ang["angmax"][k])] for k in range(nl)])
    refs = [b for b, _ in da["refs"]]
    write_csv(os.path.join(out, "ref.csv"), ["id"], [[r] for r in refs])

    # the same data for GAMS
    G = list(range(1, ng + 1))
    L = list(range(1, nl + 1))
    gms = [f"* {case}: data generated by generate.py from MATPOWER (same numbers as the CSV files)\n",
           f"Scalar baseMVA / {g(da['baseMVA'])} /;\n",
           gams_set("b", "*", ids), gams_set("g", "*", G), gams_set("l", "*", L), "Alias (b, i, j);\n",
           gams_set("ref", "b", refs),
           gams_set("gb", "g,b", [f"{k}.{gen['gbus'][k - 1]}" for k in G]),
           gams_set("line", "l,i,j", [f"{k}.{br['fbus'][k - 1]}.{br['tbus'][k - 1]}" for k in L])]
    for c, key in (("Pd", "Pd"), ("Qd", "Qd"), ("gs", "gs"), ("bs", "bs"), ("Vmin", "Vmin"), ("Vmax", "Vmax"),
                   ("Vm0", "Vm0"), ("Va0", "Va0")):
        gms.append(gams_list(c, "b", ids, bus[key]))
    gms.append(gams_list("Pddc", "b", ids, pd_dc))
    for c in ("Pmin", "Pmax", "Qmin", "Qmax", "Pg0", "Qg0", "c2", "c1", "c0"):
        gms.append(gams_list(c, "g", G, gen[c]))
    gms.append(gams_list("bsus", "l", L, [x[2] for x in ddc["branches"]]))
    gms.append(gams_list("shift", "l", L, [x[3] for x in ddc["branches"]]))
    for c in ["rate"] + ac.BR_KEYS:
        gms.append(gams_list(c, "l", L, br[c]))
    gms.append(gams_list("angmin", "l", L, ang["angmin"]))
    gms.append(gams_list("angmax", "l", L, ang["angmax"]))
    open(os.path.join(out, "data.gms"), "w").write("".join(gms))

    info = dict(case=case, nb=nb, ng=ng, nl=nl, base=g(da["baseMVA"]))
    open(os.path.join(out, "dcopf.frm"), "w").write(DC_MODEL.format(**info))
    open(os.path.join(out, "acopf.frm"), "w").write(AC_MODEL.format(**info))
    return info


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("matpower_data")
    ap.add_argument("--out", default=os.path.join(HERE, "instances"))
    ap.add_argument("--max-bus", type=int, default=10000)
    ap.add_argument("--cases", default="")
    a = ap.parse_args()
    files = sorted(f[:-2] for f in os.listdir(a.matpower_data) if f.startswith("case") and f.endswith(".m"))
    if a.cases:
        files = [c for c in a.cases.split(",") if c]
    rows = []
    for case in files:
        path = os.path.join(a.matpower_data, case + ".m")
        try:
            nb = len(ac.build_case(path)["bus_ids"])
            if nb > a.max_bus:
                continue
            r = export(case, path, os.path.join(a.out, case))
        except Exception as e:  # cases the exporters cannot read
            r = f"error: {e}"
        if isinstance(r, dict):
            rows.append(r)
            print(f"{case:22s} {r['nb']:6d} buses {r['ng']:5d} gens {r['nl']:6d} branches")
        else:
            print(f"{case:22s} skipped ({r})")
    rows.sort(key=lambda r: r["nb"])
    write_csv(os.path.join(a.out, "INSTANCES.csv"), ["case", "buses", "generators", "branches"],
              [[r["case"], r["nb"], r["ng"], r["nl"]] for r in rows])
    print(f"{len(rows)} instances written to {a.out}")


if __name__ == "__main__":
    main()
