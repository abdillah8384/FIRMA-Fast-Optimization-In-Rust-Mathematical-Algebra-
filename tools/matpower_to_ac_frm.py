#!/usr/bin/env python3
"""
MATPOWER (.m) -> FIRMA (.frm) AC Optimal Power Flow exporter
Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina

Usage:
    python matpower_to_ac_frm.py <matpower_data_dir> <output_dir> [--inline-max-bus 500] [--max-bus 10000]
                                 [--case case14 ...]

The generated model reproduces MATPOWER's runopf() AC-OPF (polar form, per unit):

    min  sum_g  f_g(Pg)                                 (MW-based polynomial / piecewise-linear cost)
    s.t. (Pg_bus - Pd)/baseMVA - Gs/baseMVA*Vm^2 = sum_l P_l(V)      (every bus)
         (Qg_bus - Qd)/baseMVA + Bs/baseMVA*Vm^2 = sum_l Q_l(V)      (every bus)
         P_f^2 + Q_f^2 <= (rateA/baseMVA)^2, same at the to-end       (only rateA > 0)
         angmin <= Va_f - Va_t <= angmax                              (only if a real limit)
         Pmin <= Pg <= Pmax, Qmin <= Qg <= Qmax, Vmin <= Vm <= Vmax
         Va_ref = Va0_ref

Branch model = MATPOWER makeYbus pi-model (series r+jx, total charging b,
off-nominal tap ratio, phase shift):
    ys  = 1/(r + j x),  tap = ratio * exp(j*shift)   (ratio = 1 if 0)
    Ytt = ys + j b/2,   Yff = Ytt/ratio^2,  Yft = -ys/conj(tap),  Ytf = -ys/tap
    P_f = Vf^2 Gff + Vf Vt (Gft cos(Va_f-Va_t) + Bft sin(Va_f-Va_t))
    Q_f = -Vf^2 Bff + Vf Vt (Gft sin(Va_f-Va_t) - Bft cos(Va_f-Va_t))
    (to-end identical with f<->t using Gtt/Btt/Gtf/Btf). The phase shift is
    folded into the complex Yft/Ytf, so no explicit shift term is needed.

Unlike a power flow, an OPF does NOT fix |V| at the generator set points
(MATPOWER's Vg column is only a PF target); voltages are free within
[Vmin, Vmax]. A rateA of 0 means "unlimited" in MATPOWER.
"""
import argparse
import csv
import math
import os
import re

from frm2_decls import split_decls, tidy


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
        if not re.fullmatch(r"[0-9eE+\-*/().\s a-z]+", low):
            raise
        safe = {"sqrt": math.sqrt, "pi": math.pi, "exp": math.exp, "__builtins__": {}}
        return float(eval(t, safe, {}))


def parse_matrix(text, field):
    m = re.search(r"mpc\." + field + r"\s*=\s*\[(.*?)\]\s*;", text, re.S)
    if not m:
        return None
    rows = []
    for chunk in re.split(r"[;\n]", m.group(1)):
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
    return "%.12g" % v


def wrap_vec(vals, per_line=8, indent=8):
    parts = [fmt(v) for v in vals]
    lines = [" " * indent + ", ".join(parts[i:i + per_line]) for i in range(0, len(parts), per_line)]
    return "[\n" + ",\n".join(lines) + "\n    ]"


def wrap_set(vals, per_line=16, indent=8):
    parts = [fmt(v) for v in vals]
    lines = [" " * indent + ", ".join(parts[i:i + per_line]) for i in range(0, len(parts), per_line)]
    return "{\n" + ",\n".join(lines) + "\n    }"


def sanitize(name):
    s = re.sub(r"[^A-Za-z0-9_]", "_", name)
    if not s or s[0].isdigit():
        s = "M_" + s
    return s


# --------------------------------------------------------------------------
# MATPOWER data -> model data
# --------------------------------------------------------------------------
# Several MATPOWER distribution cases (case33bw, case69, case141, ...) store
# impedances in Ohm and loads in kW and convert them with MATLAB statements
# placed after the matrices. These are reproduced here, in file order.
_PP_OHM = re.compile(r"mpc\.branch\(\s*:\s*,\s*\[\s*BR_R\s+BR_X\s*\]\s*\)\s*=\s*mpc\.branch\(\s*:\s*,\s*"
                     r"\[\s*BR_R\s+BR_X\s*\]\s*\)\s*/\s*\(\s*Vbase\s*\^\s*2\s*/\s*Sbase\s*\)\s*;")
_PP_KW = re.compile(r"mpc\.bus\(\s*:\s*,\s*\[\s*PD\s*,\s*QD\s*\]\s*\)\s*=\s*mpc\.bus\(\s*:\s*,\s*"
                    r"\[\s*PD\s*,\s*QD\s*\]\s*\)\s*/\s*1e3\s*;")
_PP_PF = re.compile(r"(?m)^\s*pf\s*=\s*([0-9.eE+-]+)\s*;")
_PP_QD = re.compile(r"mpc\.bus\(\s*:\s*,\s*QD\s*\)\s*=\s*mpc\.bus\(\s*:\s*,\s*PD\s*\)\s*\*\s*sin\(\s*acos\(\s*pf\s*\)\s*\)\s*;")
_PP_PD = re.compile(r"mpc\.bus\(\s*:\s*,\s*PD\s*\)\s*=\s*mpc\.bus\(\s*:\s*,\s*PD\s*\)\s*\*\s*pf\s*;")
_PP_VBASE = re.compile(r"Vbase\s*=\s*mpc\.bus\(\s*1\s*,\s*BASE_KV\s*\)\s*\*\s*1e3\s*;")
_PP_SBASE = re.compile(r"Sbase\s*=\s*mpc\.baseMVA\s*\*\s*1e6\s*;")


def apply_matpower_postprocessing(text, base, bus, branch):
    ops = []
    for rx, kind in ((_PP_OHM, "ohm"), (_PP_KW, "kw"), (_PP_PF, "pf"), (_PP_QD, "qd"), (_PP_PD, "pd")):
        ops += [(m.start(), kind, m) for m in rx.finditer(text)]
    pf = None
    for _, kind, m in sorted(ops, key=lambda o: o[0]):
        if kind == "ohm":
            if not (_PP_VBASE.search(text) and _PP_SBASE.search(text)):
                raise ValueError("unrecognised Vbase/Sbase definition for Ohm -> p.u. conversion")
            zbase = (bus[0][9] * 1e3) ** 2 / (base * 1e6)
            for r in branch:
                r[2] /= zbase
                r[3] /= zbase
        elif kind == "kw":
            for r in bus:
                r[2] /= 1e3
                r[3] /= 1e3
        elif kind == "pf":
            pf = float(m.group(1))
        elif kind == "qd":
            for r in bus:
                r[3] = r[2] * math.sin(math.acos(pf))
        elif kind == "pd":
            for r in bus:
                r[2] = r[2] * pf
    # Any other top-level assignment to mpc fields would change the data: refuse silently-wrong exports.
    for m in re.finditer(r"(?m)^[ \t]*(mpc\.(?:bus|gen|branch|gencost)[ \t]*\(.*)$", text):
        line = m.group(1)
        if not any(rx.search(line) for rx in (_PP_OHM, _PP_KW, _PP_QD, _PP_PD)):
            if not re.search(r"\bif\s+fixed\b", text):  # case8387pegase: guarded by 'fixed = 0'
                raise ValueError(f"unsupported MATPOWER post-processing statement: {line.strip()[:80]}")


def parse_dclines(text, bus_set):
    """In-service MATPOWER DC lines (idx_dcline), modelled as in toggle_dcline: the line takes
    Pf (MW) out of the from bus and injects Pt = (1 - loss1) * Pf - loss0 into the to bus; each
    end has its own reactive injection. Positive-direction limits bind Pf, negative ones Pt."""
    if re.search(r"mpc\.dclinecost\s*=", text):
        raise ValueError("mpc.dclinecost is not supported")
    rows = parse_matrix(text, "dcline") or []
    out = []
    for r in rows:
        if len(r) < 17 or r[2] <= 0 or int(r[0]) not in bus_set or int(r[1]) not in bus_set:
            continue
        clip = lambda v, lo, hi: min(max(v, lo), hi)
        out.append({
            "f": int(r[0]), "t": int(r[1]), "Pmin": r[9], "Pmax": r[10],
            "QminF": r[11], "QmaxF": r[12], "QminT": r[13], "QmaxT": r[14],
            "L0": r[15], "L1": r[16],
            "Pf0": r[3], "Qf0": clip(r[5], r[11], r[12]), "Qt0": clip(r[6], r[13], r[14]),
        })
    return out


def build_case(path):
    raw = open(path, "r", encoding="utf-8", errors="ignore").read()
    header_doc = []
    for line in raw.splitlines()[1:12]:
        if line.strip().startswith("%"):
            header_doc.append(line.strip().lstrip("%").strip())
    text = strip_comments(raw)
    base = parse_scalar(text, "baseMVA", 100.0)
    bus = parse_matrix(text, "bus")
    gen = parse_matrix(text, "gen")
    branch = parse_matrix(text, "branch")
    gencost = parse_matrix(text, "gencost")
    if not bus or not gen or not branch:
        raise ValueError("missing bus/gen/branch matrix")
    apply_matpower_postprocessing(text, base, bus, branch)

    buses = [r for r in bus if int(r[1]) != 4]          # drop isolated buses
    bus_ids = [int(r[0]) for r in buses]
    bus_set = set(bus_ids)
    # MATPOWER fixes Va at every reference bus (one per island, e.g. the three US interconnects
    # in case_SyntheticUSA); with no type-3 bus the first bus is the reference.
    ref = [r for r in buses if int(r[1]) == 3] or [buses[0]]
    ref_row = ref[0]

    # in-service generators, renumbered 1..ng
    gens = []
    for k, r in enumerate(gen):
        if len(r) >= 10 and r[7] > 0 and int(r[0]) in bus_set:
            cost = gencost[k] if gencost and k < len(gencost) else None
            gens.append({"row": k + 1, "bus": int(r[0]), "Pmax": r[8], "Pmin": r[9],
                         "Qmax": r[3], "Qmin": r[4], "Vg": r[5], "cost": cost,
                         # starting point = the case's stored operating point, clipped to limits
                         "Pg0": min(max(r[1], r[9]), r[8]), "Qg0": min(max(r[2], r[4]), r[3])})
    if not gens:
        raise ValueError("no in-service generators")

    # in-service branches with full pi-model admittances (MATPOWER makeYbus)
    brs = []
    for r in branch:
        if len(r) < 11 or r[10] <= 0:
            continue
        f, t = int(r[0]), int(r[1])
        if f not in bus_set or t not in bus_set:
            continue
        z = complex(r[2], r[3])
        if abs(z) < 1e-12:
            raise ValueError(f"zero-impedance branch {f}-{t}")
        ys = 1.0 / z
        ratio = r[8] if abs(r[8]) > 1e-12 else 1.0
        sh = math.radians(r[9])
        tap = ratio * complex(math.cos(sh), math.sin(sh))
        ytt = ys + complex(0, r[4] / 2.0)
        yff = ytt / (ratio * ratio)
        yft = -ys / tap.conjugate()
        ytf = -ys / tap
        brs.append({
            "f": f, "t": t,
            "Gff": yff.real, "Bff": yff.imag, "Gft": yft.real, "Bft": yft.imag,
            "Gtf": ytf.real, "Btf": ytf.imag, "Gtt": ytt.real, "Btt": ytt.imag,
            "rate": r[5] if r[5] > 0 else 0.0,
            "angmin": r[11] if len(r) > 11 else -360.0,
            "angmax": r[12] if len(r) > 12 else 360.0,
        })

    return {
        "doc": header_doc, "baseMVA": base, "bus_ids": bus_ids,
        "ref": int(ref_row[0]), "ref_va": math.radians(ref_row[8]),
        "refs": [(int(r[0]), math.radians(r[8])) for r in ref],
        "pd": {int(r[0]): r[2] for r in buses}, "qd": {int(r[0]): r[3] for r in buses},
        "gs": {int(r[0]): r[4] for r in buses}, "bs": {int(r[0]): r[5] for r in buses},
        "vmax": {int(r[0]): r[11] for r in buses}, "vmin": {int(r[0]): r[12] for r in buses},
        "vm0": {int(r[0]): min(max(r[7], r[12]), r[11]) for r in buses},
        "va0": {int(r[0]): math.radians(r[8]) for r in buses},
        "gens": gens, "branches": brs,
        "dclines": parse_dclines(text, bus_set),
    }


# --------------------------------------------------------------------------
# Cost model
# --------------------------------------------------------------------------
def cost_model(gens):
    """'poly' (c2*P^2 + c1*P + c0), 'pwl' (piecewise linear) or 'none' for the whole case."""
    kinds = {"none" if g["cost"] is None else ("poly" if int(g["cost"][0]) == 2 else "pwl") for g in gens}
    if len(kinds) > 1:
        raise ValueError(f"mixed generator cost models {sorted(kinds)} are not supported")
    kind = kinds.pop()
    if kind == "poly":
        for g in gens:
            n = int(g["cost"][3])
            if n > 3 and any(abs(c) > 1e-15 for c in g["cost"][4:4 + n - 3]):
                raise ValueError("polynomial costs above quadratic are not supported")
    return kind


def poly_coeffs(g):
    """(c2, c1, c0) of a MATPOWER polynomial cost, P in MW."""
    n = int(g["cost"][3])
    cs = list(g["cost"][4:4 + n])
    cs = [0.0] * max(0, 3 - len(cs)) + cs[-3:]
    return cs


def pwl_segments(gens):
    """Epigraph segments (generator, slope $/MWh, intercept $/h), MATPOWER's CCV method."""
    segs = []
    for i, g in enumerate(gens, 1):
        n = int(g["cost"][3])
        pts = g["cost"][4:4 + 2 * n]
        xs, ys = pts[0::2], pts[1::2]
        for k in range(len(xs) - 1):
            dx = xs[k + 1] - xs[k]
            if abs(dx) < 1e-12:
                continue
            m = (ys[k + 1] - ys[k]) / dx
            segs.append((i, m, ys[k] - m * xs[k]))
    return segs


# --------------------------------------------------------------------------
# Data tables (shared by the inline and CSV writers)
# --------------------------------------------------------------------------
BR_KEYS = ["Gff", "Bff", "Gft", "Bft", "Gtf", "Btf", "Gtt", "Btt"]
BIG = 1e5          # stands in for an infinite MW / MVAr limit


def finite(v):
    return max(min(v, BIG), -BIG)


def start_flows(d):
    """Branch flows (p.u.) at the stored operating point, so Ipopt starts flow-consistent."""
    vm, va = d["vm0"], d["va0"]
    out = {"Pf0": [], "Qf0": [], "Pt0": [], "Qt0": []}
    for br in d["branches"]:
        for a, b, e, o, kp, kq in ((br["f"], br["t"], "f", "t", "Pf0", "Qf0"), (br["t"], br["f"], "t", "f", "Pt0", "Qt0")):
            th = va[a] - va[b]
            gaa, baa, gab, bab = br[f"G{e}{e}"], br[f"B{e}{e}"], br[f"G{e}{o}"], br[f"B{e}{o}"]
            vv = vm[a] * vm[b]
            out[kp].append(gaa * vm[a] ** 2 + vv * (gab * math.cos(th) + bab * math.sin(th)))
            out[kq].append(-baa * vm[a] ** 2 + vv * (gab * math.sin(th) - bab * math.cos(th)))
    return out


def tables(d):
    """Column data of the bus, generator and branch tables, plus case-level options."""
    gens, brs, ids = d["gens"], d["branches"], d["bus_ids"]
    kind = cost_model(gens)
    for br in brs:  # MATPOWER: an angle limit is active only for -360 < angmin < 0 / 0 < angmax < 360
        br["angmin_deg"] = br["angmin"] if -360 < br["angmin"] < 0 else -360.0
        br["angmax_deg"] = br["angmax"] if 0 < br["angmax"] < 360 else 360.0
    has_ang = any(br["angmin_deg"] > -360 or br["angmax_deg"] < 360 for br in brs)

    bus = [("Pd", [d["pd"][b] for b in ids]), ("Qd", [d["qd"][b] for b in ids]),
           ("gs", [d["gs"][b] for b in ids]), ("bs", [d["bs"][b] for b in ids]),
           ("Vmax", [d["vmax"][b] for b in ids]), ("Vmin", [d["vmin"][b] for b in ids]),
           ("Vm0", [d["vm0"][b] for b in ids]), ("Va0", [d["va0"][b] for b in ids])]
    gen = [("gbus", [g["bus"] for g in gens])]
    gen += [(k, [finite(g[k]) for g in gens]) for k in ("Pmin", "Pmax", "Qmin", "Qmax", "Pg0", "Qg0")]
    if kind == "poly":
        cs = [poly_coeffs(g) for g in gens]
        gen += [("c2", [c[0] for c in cs]), ("c1", [c[1] for c in cs]), ("c0", [c[2] for c in cs])]
    br = [("fbus", [b["f"] for b in brs]), ("tbus", [b["t"] for b in brs])]
    br += [(k, [b[k] for b in brs]) for k in BR_KEYS]
    br += [("rate", [b["rate"] for b in brs])]
    br += list(start_flows(d).items())
    if has_ang:
        br += [("angmin", [b["angmin_deg"] for b in brs]), ("angmax", [b["angmax_deg"] for b in brs])]
    return kind, has_ang, bus, gen, br


def extra_decls(d, kind):
    """Inline declarations that are always small: reference buses, PWL segments, HVDC lines."""
    lines = [f"    set R = {wrap_set([b for b, _ in d['refs']])};"
             f"{'   // reference buses, one per island' if len(d['refs']) > 1 else '   // reference (slack) bus'}"]
    if kind == "pwl":
        segs = pwl_segments(d["gens"])
        lines += ["",
                  "    // Piecewise-linear cost segments: Cg[g] >= slope * Pg[g] + intercept",
                  f"    set S = 1..{len(segs)};",
                  f"    param sgen[S] = {wrap_vec([s[0] for s in segs], 12)};",
                  f"    param slope[S] = {wrap_vec([s[1] for s in segs])};   // $/MWh",
                  f"    param icept[S] = {wrap_vec([s[2] for s in segs])};   // $/h"]
    dcl = d["dclines"]
    if dcl:
        col = lambda k: [finite(x[k]) for x in dcl]
        lines += ["",
                  "    // HVDC lines (MATPOWER toggle_dcline): Pdc leaves the from bus,",
                  "    // the to bus receives (1 - loss1) * Pdc - loss0  (MW; +-1e5 = unlimited)",
                  f"    set K = 1..{len(dcl)};",
                  f"    param dcf[K] = {wrap_vec([x['f'] for x in dcl], 12)};",
                  f"    param dct[K] = {wrap_vec([x['t'] for x in dcl], 12)};"]
        for p, k in (("loss0", "L0"), ("loss1", "L1"), ("dcPmin", "Pmin"), ("dcPmax", "Pmax"),
                     ("dcQminF", "QminF"), ("dcQmaxF", "QmaxF"), ("dcQminT", "QminT"), ("dcQmaxT", "QmaxT"),
                     ("Pdc0", "Pf0"), ("Qdf0", "Qf0"), ("Qdt0", "Qt0")):
            lines.append(f"    param {p}[K] = {wrap_vec(col(k), 12)};")
    return lines


def data_decls_inline(case, d, out_dir):
    kind, has_ang, bus, gen, br = tables(d)
    lines = [f"    param baseMVA = {fmt(d['baseMVA'])};"]
    if has_ang:
        lines.append("    param deg2rad = 0.0174532925199433;")
    lines += ["",
              f"    set B = {wrap_set(d['bus_ids'])};",
              f"    set G = 1..{len(d['gens'])};",
              f"    set L = 1..{len(d['branches'])};"]
    lines += extra_decls(d, kind)
    vec = lambda name, idx, vals: f"    param {name + '[' + idx + ']':<9}= {wrap_vec(vals, 12)};"
    lines += ["", "    // Bus data: demand (MW, MVAr), shunts (MW, MVAr at V = 1 p.u.), voltage limits,",
              "    // and the stored operating point used as Ipopt's start (Vm0 p.u., Va0 rad)"]
    lines += [vec(n, "B", v) for n, v in bus]
    lines += ["", "    // Generator data (MW, MVAr)" + ("; cost = c2 * Pg^2 + c1 * Pg + c0 ($/h)" if kind == "poly" else "")]
    lines += [vec(n, "G", v) for n, v in gen]
    lines += ["", "    // Branch pi-model admittances (p.u., MATPOWER makeYbus: Yff, Yft, Ytf, Ytt), rateA (MVA,",
              "    // 0 = unlimited), flows at the stored operating point (p.u.)"
              + (" and angle-difference limits (deg, -360/360 = none)" if has_ang else "")]
    lines += [vec(n, "L", v) for n, v in br]
    return kind, has_ang, lines


def data_decls_csv(case, d, out_dir):
    kind, has_ang, bus, gen, br = tables(d)
    data_dir = os.path.join(out_dir, "data")
    os.makedirs(data_dir, exist_ok=True)
    files = {}
    for tag, key, ids, cols in (("bus", "bus_i", d["bus_ids"], bus),
                                ("gen", "gen_id", range(1, len(d["gens"]) + 1), gen),
                                ("branch", "br_id", range(1, len(d["branches"]) + 1), br)):
        rel = f"data/{case}_{tag}.csv"
        files[tag] = rel
        with open(os.path.join(out_dir, rel), "w", newline="") as f:
            w = csv.writer(f)
            w.writerow([key] + [n for n, _ in cols])
            for r, i in enumerate(ids):
                w.writerow([i] + [fmt(v[r]) for _, v in cols])
    bf, gf, lf = files["bus"], files["gen"], files["branch"]
    lines = [f"    param baseMVA = {fmt(d['baseMVA'])};"]
    if has_ang:
        lines.append("    param deg2rad = 0.0174532925199433;")
    lines += ["",
              "    // Large system: tables are read from the companion CSV files",
              f'    set B from "{bf}" column "bus_i";',
              f'    set G from "{gf}" column "gen_id";',
              f'    set L from "{lf}" column "br_id";']
    lines += extra_decls(d, kind)
    lines.append("")
    for (f, idx, cols) in ((bf, "B", bus), (gf, "G", gen), (lf, "L", br)):
        lines += [f'    param {n}[{idx}] from "{f}" column "{n}";' for n, _ in cols]
    return kind, has_ang, lines


# --------------------------------------------------------------------------
# .frm writer
# --------------------------------------------------------------------------
def model_body(name, d, kind, has_ang, decls):
    gens, dcl = d["gens"], d["dclines"]
    vlo, vhi = min(d["vmin"].values()), max(d["vmax"].values())
    plo, phi = min(min(g["Pmin"] for g in gens), 0.0), max(g["Pmax"] for g in gens)
    qlo, qhi = max(min(g["Qmin"] for g in gens), -BIG), min(max(g["Qmax"] for g in gens), BIG)

    vars_ = [
        f"        Pg[g in G] in [{fmt(plo)}, {fmt(phi)}] start Pg0[g]   // MW",
        f"        Qg[g in G] in [{fmt(qlo)}, {fmt(qhi)}] start Qg0[g]   // MVAr",
        f"        Vm[b in B] in [{fmt(vlo)}, {fmt(vhi)}] start Vm0[b]   // p.u.",
        "        Va[b in B] in [-6.283185307, 6.283185307] start Va0[b]   // rad",
        "        Pf[l in L] free start Pf0[l]   // p.u. active power entering branch l at its from bus",
        "        Qf[l in L] free start Qf0[l]   // p.u. reactive power entering branch l at its from bus",
        "        Pt[l in L] free start Pt0[l]   // p.u. active power entering branch l at its to bus",
        "        Qt[l in L] free start Qt0[l]   // p.u. reactive power entering branch l at its to bus",
    ]
    if kind == "pwl":
        vars_.append("        Cg[G] free   // $/h, piecewise-linear cost of generator g")
    if dcl:
        vars_ += ["        Pdc[k in K] free start Pdc0[k]   // MW   HVDC flow out of the from bus",
                  "        Qdf[k in K] free start Qdf0[k]   // MVAr HVDC converter injection at the from bus",
                  "        Qdt[k in K] free start Qdt0[k]   // MVAr HVDC converter injection at the to bus"]

    obj = {"poly": "sum[g in G] (c2[g] * Pg[g]^2 + c1[g] * Pg[g] + c0[g])",
           "pwl": "sum[g in G] Cg[g]",
           "none": "0   // this case has no generator cost data"}[kind]

    p_dc = q_dc = ""
    if dcl:
        p_dc = ("\n                     - sum[k in K | dcf[k] == b] Pdc[k]"
                "\n                     + sum[k in K | dct[k] == b] ((1 - loss1[k]) * Pdc[k] - loss0[k])")
        q_dc = ("\n                     + sum[k in K | dcf[k] == b] Qdf[k]"
                "\n                     + sum[k in K | dct[k] == b] Qdt[k]")

    f, t = "fbus[l]", "tbus[l]"
    th_ft, th_tf = f"Va[{f}] - Va[{t}]", f"Va[{t}] - Va[{f}]"
    blocks = [f"""        // Branch flows (p.u.), MATPOWER makeYbus pi-model in polar voltages
        FlowPf: Pf[l] = Gff[l] * Vm[{f}]^2
                + Vm[{f}] * Vm[{t}] * (Gft[l] * cos({th_ft}) + Bft[l] * sin({th_ft}))      for l in L
        FlowQf: Qf[l] = -Bff[l] * Vm[{f}]^2
                + Vm[{f}] * Vm[{t}] * (Gft[l] * sin({th_ft}) - Bft[l] * cos({th_ft}))      for l in L
        FlowPt: Pt[l] = Gtt[l] * Vm[{t}]^2
                + Vm[{t}] * Vm[{f}] * (Gtf[l] * cos({th_tf}) + Btf[l] * sin({th_tf}))      for l in L
        FlowQt: Qt[l] = -Btt[l] * Vm[{t}]^2
                + Vm[{t}] * Vm[{f}] * (Gtf[l] * sin({th_tf}) - Btf[l] * cos({th_tf}))      for l in L""",
              f"""        // Nodal power balance (p.u.): generation - demand - shunt = power flowing out into branches
        PBalance: (sum[g in G | gbus[g] == b] Pg[g] - Pd[b] - gs[b] * Vm[b]^2{p_dc}) / baseMVA
                  = sum[l in L | fbus[l] == b] Pf[l] + sum[l in L | tbus[l] == b] Pt[l]      for b in B
        QBalance: (sum[g in G | gbus[g] == b] Qg[g] - Qd[b] + bs[b] * Vm[b]^2{q_dc}) / baseMVA
                  = sum[l in L | fbus[l] == b] Qf[l] + sum[l in L | tbus[l] == b] Qt[l]      for b in B""",
              """        // Branch apparent-power limits at both ends (rateA = 0 means unlimited in MATPOWER)
        SfLimit: Pf[l]^2 + Qf[l]^2 <= (rate[l] / baseMVA)^2      for l in L | rate[l] > 0
        StLimit: Pt[l]^2 + Qt[l]^2 <= (rate[l] / baseMVA)^2      for l in L | rate[l] > 0"""]
    if has_ang:
        blocks.append(f"""        // Branch angle-difference limits
        AngMin: {th_ft} >= angmin[l] * deg2rad      for l in L | angmin[l] > -360
        AngMax: {th_ft} <= angmax[l] * deg2rad      for l in L | angmax[l] < 360""")
    if kind == "pwl":
        blocks.append("""        // Piecewise-linear cost epigraph
        PwlCost: Cg[sgen[s]] >= slope[s] * Pg[sgen[s]] + icept[s]      for s in S""")
    if dcl:
        pt = "(1 - loss1[k]) * Pdc[k] - loss0[k]"
        blocks.append(f"""        // HVDC limits (MATPOWER: positive-direction limits bind Pdc, negative ones the received power)
        DcPminF: Pdc[k] >= dcPmin[k]      for k in K | dcPmin[k] >= 0
        DcPminT: {pt} >= dcPmin[k]      for k in K | dcPmin[k] < 0
        DcPmaxF: Pdc[k] <= dcPmax[k]      for k in K | dcPmax[k] >= 0
        DcPmaxT: {pt} <= dcPmax[k]      for k in K | dcPmax[k] < 0
        DcQf: dcQminF[k] <= Qdf[k] <= dcQmaxF[k]      for k in K
        DcQt: dcQminT[k] <= Qdt[k] <= dcQmaxT[k]      for k in K""")
    blocks.append("""        // Generator and voltage limits (an OPF has no Vg set point)
        PgLimit: Pmin[g] <= Pg[g] <= Pmax[g]      for g in G
        QgLimit: Qmin[g] <= Qg[g] <= Qmax[g]      for g in G
        VmLimit: Vmin[b] <= Vm[b] <= Vmax[b]      for b in B

        // Reference bus angle(s), as stored in the case
        RefAngle: Va[b] = Va0[b]      for b in R""")

    j = "\n"
    index, given = split_decls(decls)
    return f"""problem {name} {{
    index
{index}
    given
{given}

    // ---------------- Decisions ----------------
    // `start` begins Ipopt at the operating point stored in the MATPOWER case
    decide
{j.join(vars_)}

    // ---------------- Objective: total generation cost ($/h) ----------------
    min TotalCost = {obj}

    such that
{(j + j).join(blocks)}
}}

solve {name} with Ipopt
"""


def header(case, d):
    doc = "\n".join("//   " + l for l in d["doc"][:6] if l)
    nlim = sum(1 for b in d["branches"] if b["rate"] > 0)
    return (
        f"// FIRMA AC Optimal Power Flow — MATPOWER {case}\n"
        f"// Source: MATPOWER 8.1 data/{case}.m (exported by tools/matpower_to_ac_frm.py)\n"
        f"// Developer: Muhammad Abdillah - Electrical Engineering Study Program - Universitas Pertamina\n"
        f"//\n{doc}\n//\n"
        f"// Size: {len(d['bus_ids'])} buses, {len(d['gens'])} generators, {len(d['branches'])} branches "
        f"({nlim} with MVA limits)"
        + (f", {len(d['dclines'])} HVDC line(s)" if d["dclines"] else "") + "\n"
        f"// Formulation: MATPOWER runopf AC-OPF in polar voltages; branch flows from the makeYbus\n"
        f"//              pi-model (taps, phase shifters, line charging); Pg/Qg in MW/MVAr,\n"
        f"//              network equations in p.u. on baseMVA\n"
        f"// Solver: Ipopt (native NLP)\n\n"
    )


class TooLarge(Exception):
    """Case has more buses than --max-bus; it is left out of the AC example set."""


def remove_case_outputs(case, out_dir):
    for p in [os.path.join(out_dir, case + ".frm")] + [
            os.path.join(out_dir, "data", f"{case}_{t}.csv") for t in ("bus", "gen", "branch")]:
        if os.path.exists(p):
            os.remove(p)


def export_case(case, path, out_dir, inline_max_bus, max_bus=None):
    d = build_case(path)
    if max_bus is not None and len(d["bus_ids"]) > max_bus:
        remove_case_outputs(case, out_dir)
        raise TooLarge(f"{len(d['bus_ids'])} buses > --max-bus {max_bus}")
    name = sanitize("ACOPF_" + case)
    mode = "inline" if len(d["bus_ids"]) <= inline_max_bus else "csv"
    kind, has_ang, decls = (data_decls_inline if mode == "inline" else data_decls_csv)(case, d, out_dir)
    if mode == "inline":   # drop CSV tables left over from an earlier export
        for t in ("bus", "gen", "branch"):
            stale = os.path.join(out_dir, "data", f"{case}_{t}.csv")
            if os.path.exists(stale):
                os.remove(stale)
    with open(os.path.join(out_dir, case + ".frm"), "w", encoding="utf-8") as f:
        f.write(header(case, d) + model_body(name, d, kind, has_ang, decls))
    tidy(os.path.join(out_dir, case + ".frm"))
    return len(d["bus_ids"]), len(d["gens"]), len(d["branches"]), mode


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("src")
    ap.add_argument("dst")
    ap.add_argument("--inline-max-bus", type=int, default=500)
    ap.add_argument("--max-bus", type=int, default=10000,
                    help="leave out cases larger than this (default 10000: larger systems are written by hand)")
    ap.add_argument("--case", nargs="*", help="only export these case names (e.g. case14)")
    a = ap.parse_args()
    os.makedirs(a.dst, exist_ok=True)
    files = sorted(f for f in os.listdir(a.src) if f.startswith("case") and f.endswith(".m"))
    if a.case:
        files = [f for f in files if f[:-2] in set(a.case)]
    ok, skipped, excluded, index = 0, [], [], []
    for fn in files:
        case = fn[:-2]
        try:
            nb, ng, nl, mode = export_case(case, os.path.join(a.src, fn), a.dst, a.inline_max_bus, a.max_bus)
            index.append((case, nb, ng, nl, mode))
            ok += 1
        except TooLarge as e:
            excluded.append((fn, str(e)))
        except Exception as e:
            skipped.append((fn, str(e)))
    if not a.case:
        with open(os.path.join(a.dst, "INDEX.csv"), "w", newline="") as f:
            w = csv.writer(f)
            w.writerow(["case", "buses", "generators", "branches", "storage"])
            w.writerows(index)
    print(f"Exported {ok} MATPOWER cases to AC-OPF .frm  |  excluded (too large) {len(excluded)}"
          f"  |  skipped {len(skipped)}")
    for fn, why in excluded:
        print(f"  EXCLUDE {fn}: {why}")
    for fn, err in skipped:
        print(f"  SKIP {fn}: {err}")


if __name__ == "__main__":
    main()
