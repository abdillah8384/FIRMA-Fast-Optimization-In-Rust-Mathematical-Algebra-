#!/usr/bin/env python3
"""
MATPOWER (.m) -> FIRMA (.frm) DC Optimal Power Flow exporter
Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

Usage:
    python matpower_to_frm.py <matpower_data_dir> <output_dir> [--inline-max-bus 500] [--max-bus 10000]

For every `case*.m` file it writes a FIRMA DC-OPF model:
  * small systems  (nb <= inline-max-bus): self-contained .frm with inline data
  * large systems  : compact .frm + CSV tables (<case>_bus.csv, _gen.csv, _branch.csv, _pwl.csv)

DC-OPF formulation (identical to MATPOWER `rundcopf`, MW units):
    min  sum_g c2 Pg^2 + c1 Pg + c0   (+ piecewise-linear epigraph costs)
    s.t. sum_{g@b} Pg - sum_{l: f=b} F_l + sum_{l: t=b} F_l = Pd_b + Gs_b + Pshift_b   (all buses)
         F_l = (baseMVA / (x_l * tap_l)) * (theta_f - theta_t - shift_l)
         -rateA_l <= F_l <= rateA_l   (rateA > 0),  Pmin <= Pg <= Pmax,  theta_ref = 0
"""
import argparse
import csv
import math
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from matpower_to_ac_frm import apply_matpower_postprocessing  # noqa: E402

from frm2_decls import split_decls, tidy

COLS_BUS = ["bus_i", "type", "Pd", "Qd", "Gs", "Bs", "area", "Vm", "Va", "baseKV", "zone", "Vmax", "Vmin"]
COLS_GEN = ["bus", "Pg", "Qg", "Qmax", "Qmin", "Vg", "mBase", "status", "Pmax", "Pmin"]
COLS_BR = ["fbus", "tbus", "r", "x", "b", "rateA", "rateB", "rateC", "ratio", "angle", "status"]


def strip_comments(text):
    out = []
    for line in text.splitlines():
        in_str = False
        res = []
        for ch in line:
            if ch == "'":
                in_str = not in_str
            if ch == "%" and not in_str:
                break
            res.append(ch)
        out.append("".join(res))
    return "\n".join(out)


def num(tok):
    t = tok.strip()
    low = t.lower()
    if low in ("inf", "+inf"):
        return math.inf
    if low == "-inf":
        return -math.inf
    if low == "nan":
        return 0.0
    try:
        return float(t)
    except ValueError:
        # MATLAB arithmetic literals such as 135/sqrt(3)
        if not re.fullmatch(r"[0-9eE+\-*/().\s a-z]+", low):
            raise
        safe = {"sqrt": math.sqrt, "pi": math.pi, "exp": math.exp, "__builtins__": {}}
        return float(eval(t, safe, {}))


def parse_matrix(text, field):
    m = re.search(r"mpc\." + field + r"\s*=\s*\[(.*?)\]\s*;", text, re.S)
    if not m:
        return None
    body = m.group(1)
    rows = []
    for chunk in re.split(r"[;\n]", body):
        toks = [t for t in re.split(r"[\s,]+", chunk.strip()) if t]
        if toks:
            rows.append([num(t) for t in toks])
    return rows


def parse_scalar(text, field, default):
    m = re.search(r"mpc\." + field + r"\s*=\s*([-+0-9.eE]+)\s*;", text)
    return float(m.group(1)) if m else default


def fmt(v):
    if math.isinf(v):
        v = 1e6 if v > 0 else -1e6
    if abs(v - round(v)) < 1e-12 and abs(v) < 1e12:
        return str(int(round(v)))
    return "%.10g" % v


def wrap_vec(vals, per_line=12, indent=8):
    parts = [fmt(v) for v in vals]
    lines = []
    for i in range(0, len(parts), per_line):
        lines.append(" " * indent + ", ".join(parts[i:i + per_line]))
    return "[\n" + ",\n".join(lines) + "\n    ]"


def wrap_set(vals, per_line=16, indent=8):
    parts = [fmt(v) for v in vals]
    lines = []
    for i in range(0, len(parts), per_line):
        lines.append(" " * indent + ", ".join(parts[i:i + per_line]))
    return "{\n" + ",\n".join(lines) + "\n    }"


def sanitize(name):
    s = re.sub(r"[^A-Za-z0-9_]", "_", name)
    if not s or s[0].isdigit():
        s = "M_" + s
    return s


def build_case(path):
    raw = open(path, "r", encoding="utf-8", errors="ignore").read()
    header_doc = []
    for line in raw.splitlines()[1:12]:
        if line.strip().startswith("%"):
            header_doc.append(line.strip().lstrip("%").strip())
    text = strip_comments(raw)
    base_mva = parse_scalar(text, "baseMVA", 100.0)
    bus = parse_matrix(text, "bus")
    gen = parse_matrix(text, "gen")
    branch = parse_matrix(text, "branch")
    gencost = parse_matrix(text, "gencost")
    if not bus or not gen or not branch:
        raise ValueError("missing bus/gen/branch matrix")
    # Ohm -> p.u. and kW -> MW conversions that MATPOWER distribution cases do in MATLAB code
    apply_matpower_postprocessing(text, base_mva, bus, branch)

    # Active buses (type 4 = isolated)
    buses = [r for r in bus if int(r[1]) != 4]
    bus_ids = [int(r[0]) for r in buses]
    bus_set = set(bus_ids)
    ref = [int(r[0]) for r in buses if int(r[1]) == 3]
    ref_bus = ref[0] if ref else bus_ids[0]

    # Generators in service
    gen_rows = []
    for k, r in enumerate(gen):
        if len(r) >= 10 and r[7] > 0 and int(r[0]) in bus_set:
            cost = gencost[k] if gencost and k < len(gencost) else None
            gen_rows.append((k + 1, r, cost))

    # Branches in service
    br_rows = []
    pshift = {b: 0.0 for b in bus_ids}
    for r in branch:
        if len(r) < 11 or r[10] <= 0:
            continue
        f, t = int(r[0]), int(r[1])
        if f not in bus_set or t not in bus_set or abs(r[3]) < 1e-12:
            continue
        tap = r[8] if abs(r[8]) > 1e-12 else 1.0
        bsus = base_mva / (r[3] * tap)
        shift = math.radians(r[9]) if len(r) > 9 else 0.0
        if abs(shift) > 1e-12:
            # MATPOWER: Pbusinj contribution of phase shifters
            pshift[f] += -bsus * shift * -1.0  # flow offset leaves f
            pshift[t] -= -bsus * shift * -1.0
        br_rows.append((f, t, bsus, shift, r[5]))

    # Demand incl. shunt conductance (MW at V = 1 pu)
    pd = {int(r[0]): r[2] + r[4] for r in buses}

    # Costs
    c2, c1, c0, pwl = [], [], [], []
    for gid, r, cost in gen_rows:
        a2 = a1 = a0 = 0.0
        if cost is not None and int(cost[0]) == 2:
            n = int(cost[3])
            coeffs = list(cost[4:4 + n])
            coeffs = [0.0] * max(0, 3 - len(coeffs)) + coeffs[-3:]
            a2, a1, a0 = coeffs
        elif cost is not None and int(cost[0]) == 1:
            n = int(cost[3])
            pts = cost[4:4 + 2 * n]
            xs, ys = pts[0::2], pts[1::2]
            for i in range(len(xs) - 1):
                dx = xs[i + 1] - xs[i]
                if abs(dx) < 1e-12:
                    continue
                m = (ys[i + 1] - ys[i]) / dx
                pwl.append((gid, m, ys[i] - m * xs[i]))
        c2.append(a2); c1.append(a1); c0.append(a0)

    return {
        "doc": header_doc,
        "baseMVA": base_mva,
        "bus_ids": bus_ids,
        "ref": ref_bus,
        "pd": [pd[b] for b in bus_ids],
        "pshift": [pshift[b] for b in bus_ids],
        "gens": gen_rows,
        "c2": c2, "c1": c1, "c0": c0,
        "pwl": pwl,
        "branches": br_rows,
    }


def model_body(name, d, decls):
    has_pwl = len(d["pwl"]) > 0
    has_shift = any(abs(s) > 1e-12 for s in d["pshift"])
    obj_pwl = "\n        + sum[k in GP] gcost[k]" if has_pwl else ""
    shift_term = " - bsus[l] * shift[l]" if has_shift else ""
    pwl_var = "        gcost[GP] free             // piecewise-linear cost of each generator ($/h)\n" if has_pwl else ""
    pwl_con = (
        "\n        // Piecewise-linear cost epigraph (MATPOWER gencost model 1)\n"
        "        PWLCost: gcost[seg_gen[s]] >= seg_slope[s] * Pg[seg_gen[s]] + seg_icpt[s]   for s in S\n"
        if has_pwl else ""
    )
    index, given = split_decls(decls)
    return f"""problem {name} {{
    index
{index}
    given
{given}

    // ---------------- Decisions ----------------
    decide
        Pg[G] free                 // generator active power (MW)
        theta[B] free              // bus voltage angle (rad)
        flow[L] free               // branch active power flow (MW)
{pwl_var}
    // ---------------- Objective: total generation cost ($/h) ----------------
    min TotalCost = sum[g in G] (c2[g] * Pg[g]^2 + c1[g] * Pg[g] + c0[g]){obj_pwl}

    such that
        // Nodal active power balance (Kirchhoff current law, DC approximation)
        PowerBalance: sum[g in G | gbus[g] == b] Pg[g]
                      - sum[l in L | fbus[l] == b] flow[l]
                      + sum[l in L | tbus[l] == b] flow[l] = Pd[b]      for b in B

        // DC branch flow: F = (baseMVA / x) * (theta_f - theta_t - shift)
        FlowDef: flow[l] = bsus[l] * (theta[fbus[l]] - theta[tbus[l]]){shift_term}      for l in L

        // Thermal limits (rateA = 0 means unlimited in MATPOWER)
        LineLimit: -rate[l] <= flow[l] <= rate[l]      for l in L | rate[l] > 0

        // Generator capability
        GenLimit: Pmin[g] <= Pg[g] <= Pmax[g]      for g in G

        // Reference (slack) bus angle
        RefAngle: theta[ref_bus] = 0
{pwl_con}}}

solve {name} with HiGHS
"""


def header(case, d):
    doc = "\n".join("//   " + l for l in d["doc"][:6] if l)
    return (
        f"// FIRMA DC Optimal Power Flow — MATPOWER {case}\n"
        f"// Source: MATPOWER 8.1 data/{case}.m (exported by tools/matpower_to_frm.py)\n"
        f"// Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina\n"
        f"//\n{doc}\n//\n"
        f"// Size: {len(d['bus_ids'])} buses, {len(d['gens'])} generators, {len(d['branches'])} branches"
        f"{', ' + str(len(d['pwl'])) + ' PWL cost segments' if d['pwl'] else ''}\n"
        f"// Solvers: HiGHS (QP/LP), Clarabel, OSQP, PIQP, SCS, Gurobi/CPLEX via DLL plugin\n\n"
    )


def write_inline(case, d, out_dir):
    name = sanitize("DCOPF_" + case)
    g = d["gens"]; L = d["branches"]
    has_pwl = len(d["pwl"]) > 0
    has_shift = any(abs(s) > 1e-12 for s in d["pshift"])
    decls = [
        f"    param baseMVA = {fmt(d['baseMVA'])};",
        f"    param ref_bus = {d['ref']};",
        "",
        f"    set B = {wrap_set(d['bus_ids'])};",
        f"    set G = 1..{len(g)};",
        f"    set L = 1..{len(L)};",
        "",
        "    // Bus demand incl. shunt conductance (MW)",
        f"    param Pd[B] = {wrap_vec(d['pd'])};",
    ]
    if has_shift:
        decls.append(f"    param pshift[B] = {wrap_vec(d['pshift'])};")
    decls += [
        "",
        "    // Generator data",
        f"    param gbus[G] = {wrap_vec([r[0] for _, r, _ in g])};",
        f"    param Pmin[G] = {wrap_vec([r[9] for _, r, _ in g])};",
        f"    param Pmax[G] = {wrap_vec([r[8] for _, r, _ in g])};",
        f"    param c2[G]   = {wrap_vec(d['c2'])};",
        f"    param c1[G]   = {wrap_vec(d['c1'])};",
        f"    param c0[G]   = {wrap_vec(d['c0'])};",
        "",
        "    // Branch data (bsus = baseMVA / (x * tap))",
        f"    param fbus[L] = {wrap_vec([b[0] for b in L])};",
        f"    param tbus[L] = {wrap_vec([b[1] for b in L])};",
        f"    param bsus[L] = {wrap_vec([b[2] for b in L], per_line=8)};",
        f"    param rate[L] = {wrap_vec([b[4] for b in L])};",
    ]
    if has_shift:
        decls.append(f"    param shift[L] = {wrap_vec([b[3] for b in L], per_line=8)};")
    if has_pwl:
        gp = sorted(set(x[0] for x in d["pwl"]))
        idx = {gid: i + 1 for i, (gid, _, _) in enumerate(g)}
        decls += [
            "",
            "    // Piecewise-linear cost segments",
            f"    set GP = {wrap_set([idx[x] for x in gp])};",
            f"    set S = 1..{len(d['pwl'])};",
            f"    param seg_gen[S]   = {wrap_vec([idx[x[0]] for x in d['pwl']])};",
            f"    param seg_slope[S] = {wrap_vec([x[1] for x in d['pwl']], per_line=8)};",
            f"    param seg_icpt[S]  = {wrap_vec([x[2] for x in d['pwl']], per_line=8)};",
        ]
    decls.append("")
    text = header(case, d) + model_body(name, d, decls)
    with open(os.path.join(out_dir, case + ".frm"), "w", encoding="utf-8") as f:
        f.write(text)
    tidy(os.path.join(out_dir, case + ".frm"))


def write_csv_linked(case, d, out_dir):
    name = sanitize("DCOPF_" + case)
    data_dir = os.path.join(out_dir, "data")
    os.makedirs(data_dir, exist_ok=True)
    g = d["gens"]; L = d["branches"]
    has_pwl = len(d["pwl"]) > 0
    has_shift = any(abs(s) > 1e-12 for s in d["pshift"])
    idx = {gid: i + 1 for i, (gid, _, _) in enumerate(g)}

    with open(os.path.join(data_dir, f"{case}_bus.csv"), "w", newline="") as f:
        w = csv.writer(f); w.writerow(["bus_i", "Pd_eff", "pshift"])
        for b, p, s in zip(d["bus_ids"], d["pd"], d["pshift"]):
            w.writerow([b, fmt(p), fmt(s)])
    with open(os.path.join(data_dir, f"{case}_gen.csv"), "w", newline="") as f:
        w = csv.writer(f); w.writerow(["gen_id", "bus", "Pmin", "Pmax", "c2", "c1", "c0"])
        for i, (_, r, _) in enumerate(g):
            w.writerow([i + 1, int(r[0]), fmt(r[9]), fmt(r[8]), fmt(d["c2"][i]), fmt(d["c1"][i]), fmt(d["c0"][i])])
    with open(os.path.join(data_dir, f"{case}_branch.csv"), "w", newline="") as f:
        w = csv.writer(f); w.writerow(["br_id", "fbus", "tbus", "bsus", "rateA", "shift"])
        for i, (fb, tb, bs, sh, ra) in enumerate(L):
            w.writerow([i + 1, fb, tb, fmt(bs), fmt(ra), fmt(sh)])
    if has_pwl:
        gp = sorted(set(x[0] for x in d["pwl"]))
        with open(os.path.join(data_dir, f"{case}_pwl.csv"), "w", newline="") as f:
            w = csv.writer(f); w.writerow(["seg_id", "gen_id", "slope", "intercept"])
            for i, (gid, m, c) in enumerate(d["pwl"]):
                w.writerow([i + 1, idx[gid], fmt(m), fmt(c)])
        with open(os.path.join(data_dir, f"{case}_pwlgen.csv"), "w", newline="") as f:
            w = csv.writer(f); w.writerow(["gen_id"])
            for x in gp:
                w.writerow([idx[x]])

    bf, gf, lf = f"data/{case}_bus.csv", f"data/{case}_gen.csv", f"data/{case}_branch.csv"
    decls = [
        f"    param baseMVA = {fmt(d['baseMVA'])};",
        f"    param ref_bus = {d['ref']};",
        "",
        "    // Large system: data streamed from companion CSV tables",
        f'    set B from "{bf}" column "bus_i";',
        f'    set G from "{gf}" column "gen_id";',
        f'    set L from "{lf}" column "br_id";',
        "",
        f'    param Pd[B]   from "{bf}" column "Pd_eff";',
    ]
    if has_shift:
        decls.append(f'    param pshift[B] from "{bf}" column "pshift";')
    decls += [
        f'    param gbus[G] from "{gf}" column "bus";',
        f'    param Pmin[G] from "{gf}" column "Pmin";',
        f'    param Pmax[G] from "{gf}" column "Pmax";',
        f'    param c2[G]   from "{gf}" column "c2";',
        f'    param c1[G]   from "{gf}" column "c1";',
        f'    param c0[G]   from "{gf}" column "c0";',
        f'    param fbus[L] from "{lf}" column "fbus";',
        f'    param tbus[L] from "{lf}" column "tbus";',
        f'    param bsus[L] from "{lf}" column "bsus";',
        f'    param rate[L] from "{lf}" column "rateA";',
    ]
    if has_shift:
        decls.append(f'    param shift[L] from "{lf}" column "shift";')
    if has_pwl:
        pf, pg = f"data/{case}_pwl.csv", f"data/{case}_pwlgen.csv"
        decls += [
            f'    set GP from "{pg}" column "gen_id";',
            f'    set S  from "{pf}" column "seg_id";',
            f'    param seg_gen[S]   from "{pf}" column "gen_id";',
            f'    param seg_slope[S] from "{pf}" column "slope";',
            f'    param seg_icpt[S]  from "{pf}" column "intercept";',
        ]
    decls.append("")
    text = header(case, d) + model_body(name, d, decls)
    with open(os.path.join(out_dir, case + ".frm"), "w", encoding="utf-8") as f:
        f.write(text)
    tidy(os.path.join(out_dir, case + ".frm"))


def remove_case_files(case, out_dir):
    """Deletes the .frm and data tables of a case that is no longer exported."""
    for path in [os.path.join(out_dir, case + ".frm")] + [
        os.path.join(out_dir, "data", f"{case}_{t}.csv") for t in ("bus", "gen", "branch", "pwl", "pwlgen")
    ]:
        if os.path.exists(path):
            os.remove(path)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst")
    ap.add_argument("--inline-max-bus", type=int, default=500)
    ap.add_argument("--max-bus", type=int, default=10000,
                    help="skip cases with more buses (and delete their old files); default 10000")
    a = ap.parse_args()
    os.makedirs(a.dst, exist_ok=True)
    files = sorted(f for f in os.listdir(a.src) if f.startswith("case") and f.endswith(".m"))
    ok, skipped, index = 0, [], []
    for fn in files:
        case = fn[:-2]
        try:
            d = build_case(os.path.join(a.src, fn))
            if len(d["bus_ids"]) > a.max_bus:
                remove_case_files(case, a.dst)
                skipped.append((fn, f"{len(d['bus_ids'])} buses > --max-bus {a.max_bus}"))
                continue
            mode = "inline" if len(d["bus_ids"]) <= a.inline_max_bus else "csv"
            (write_inline if mode == "inline" else write_csv_linked)(case, d, a.dst)
            index.append((case, len(d["bus_ids"]), len(d["gens"]), len(d["branches"]), mode))
            ok += 1
        except Exception as e:
            skipped.append((fn, str(e)))
    with open(os.path.join(a.dst, "INDEX.csv"), "w", newline="") as f:
        w = csv.writer(f); w.writerow(["case", "buses", "generators", "branches", "storage"])
        w.writerows(index)
    print(f"Exported {ok} MATPOWER cases to .frm  |  skipped {len(skipped)}")
    for fn, err in skipped:
        print(f"  SKIP {fn}: {err}")


if __name__ == "__main__":
    main()
