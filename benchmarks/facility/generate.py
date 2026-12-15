"""Instances of the capacitated facility location benchmark.

    python generate.py W:C [W:C ...]       e.g. 10:100 50:500 200:2000

Writes instances/fl_<W>_<C>/ with warehouses.csv, customers.csv (read by FIRMA and JuMP), data.gms
(the same numbers for GAMS) and a copy of fl.frm. Warehouses and customers lie at random points of
the unit square (fixed seed per size); total capacity is 1.5 times total demand.
"""
import os
import random
import shutil
import sys

HERE = os.path.dirname(os.path.abspath(__file__))


def gams_list(name, labels, values=None, per_line=8):
    items = [f"{l} {v!r}" if values is not None else str(l) for l, v in zip(labels, values or labels)]
    body = ",\n".join(", ".join(items[k:k + per_line]) for k in range(0, len(items), per_line))
    return f"{name} /\n{body}\n/;\n"


def generate(nw, nc):
    rng = random.Random(1000003 * nw + nc)
    d = os.path.join(HERE, "instances", f"fl_{nw}_{nc}")
    os.makedirs(d, exist_ok=True)
    wid = [f"W{k}" for k in range(1, nw + 1)]
    cid = list(range(1, nc + 1))
    xw = [round(rng.random(), 6) for _ in wid]
    yw = [round(rng.random(), 6) for _ in wid]
    xc = [round(rng.random(), 6) for _ in cid]
    yc = [round(rng.random(), 6) for _ in cid]
    demand = [rng.randint(5, 35) for _ in cid]
    base = 1.5 * sum(demand) / nw
    cap = [round(base * rng.uniform(0.7, 1.3), 3) for _ in wid]
    fixed = [round(rng.uniform(5, 15) * c / 10, 3) for c in cap]
    with open(os.path.join(d, "warehouses.csv"), "w", newline="") as f:
        f.write("id,x,y,fixed,cap\n")
        for r in zip(wid, xw, yw, fixed, cap):
            f.write(",".join(map(str, r)) + "\n")
    with open(os.path.join(d, "customers.csv"), "w", newline="") as f:
        f.write("id,x,y,demand\n")
        for r in zip(cid, xc, yc, demand):
            f.write(",".join(map(str, r)) + "\n")
    with open(os.path.join(d, "data.gms"), "w") as f:
        f.write(f"* fl_{nw}_{nc}: data written by generate.py (same numbers as the CSV files)\n")
        f.write(gams_list("Set w", wid) + gams_list("Set c", cid))
        for name, lab, vals in (("xw(w)", wid, xw), ("yw(w)", wid, yw), ("fixed(w)", wid, fixed),
                                ("cap(w)", wid, cap), ("xc(c)", cid, xc), ("yc(c)", cid, yc),
                                ("demand(c)", cid, demand)):
            f.write(gams_list("Parameter " + name, lab, vals))
    shutil.copy(os.path.join(HERE, "fl.frm"), os.path.join(d, "fl.frm"))
    return d


if __name__ == "__main__":
    for arg in sys.argv[1:] or ["10:100", "50:500", "100:1000", "200:2000", "500:5000"]:
        nw, nc = map(int, arg.split(":"))
        print(generate(nw, nc))
