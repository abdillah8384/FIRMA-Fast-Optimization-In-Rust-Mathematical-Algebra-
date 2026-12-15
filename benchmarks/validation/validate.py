"""Correctness checks of FIRMA's conic, stochastic and bilevel features.

    python validate.py [--firmac PATH]      (writes ../results/feature_validation.csv)

Each model in models/ is solved by firmac, and its optimal value is compared with a reference
computed independently of FIRMA: a closed form from the literature, or SciPy (SLSQP, linprog).
"""
import argparse
import csv
import math
import os
import re
import subprocess
import sys

import numpy as np
from scipy.optimize import linprog, minimize

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "nlp"))
from run_nlp import find_firmac  # noqa: E402


def firma(firmac, model, *flags):
    r = subprocess.run([firmac, "run", os.path.join(HERE, "models", model), *flags], capture_output=True,
                       text=True, encoding="utf-8", errors="replace")
    st = re.search(r"^Status\s*:\s*(\S+)", r.stdout, re.M)
    ob = re.search(r"^Objective\s*:\s*(\S+)", r.stdout, re.M)
    cl = re.search(r"^Class\s*:\s*(\S+)", r.stdout, re.M)
    return (st.group(1) if st else "ERROR", float(ob.group(1)) if ob else float("nan"),
            cl.group(1) if cl else "")


def ref_socp():
    ret = np.array([0.12, 0.05, 0.16, 0.1]); sig = np.array([0.18, 0.04, 0.28, 0.14]); cap = 0.11
    best = -np.inf
    for x0 in ([0.25] * 4, [0.1, 0.6, 0.1, 0.2], [0.3, 0.3, 0.1, 0.3]):
        r = minimize(lambda w: -ret @ w, x0, method="SLSQP", bounds=[(0, 0.65)] * 4,
                     constraints=[{"type": "eq", "fun": lambda w: w.sum() - 1},
                                  {"type": "ineq", "fun": lambda w: cap ** 2 - (sig * w) @ (sig * w)}],
                     options={"ftol": 1e-14, "maxiter": 1000})
        best = max(best, -r.fun)
    return best


def theta_cycle(n):
    c = math.cos(math.pi / n)
    return n * c / (1 + c)


def ref_cvar():
    p = np.array([0.25, 0.4, 0.25, 0.1]); load = np.array([180, 145, 110, 230.0]); alpha = 0.9

    def cvar(loss):
        # Rockafellar-Uryasev: min_t t + E[(L - t)+] / (1 - alpha); the minimum is at a value of L
        return min(t + p @ np.maximum(loss - t, 0) / (1 - alpha) for t in loss)

    def f(c):
        loss = 320 * np.maximum(load - c, 0)
        return 100 * c + 0.7 * p @ loss + 0.3 * cvar(loss)

    # f is convex and piecewise linear with breaks at the loads: its minimum is at a break or a bound
    return min(f(c) for c in [0, 300, *load])


def ref_bilevel():
    best = math.inf
    for x in np.round(np.arange(0, 10.0005, 0.001), 3):
        r = linprog([1], A_ub=[[-1], [1], [1], [-2]], b_ub=[x - 3, 2 * x, 12 - 2 * x, 4 - 3 * x],
                    bounds=[(0, None)], method="highs")
        if r.status == 0:
            best = min(best, x - 4 * r.x[0])
    return best


CHECKS = [
    ("SOCP, interior point", "socp_clarabel.frm", [], ref_socp, "SciPy SLSQP on the same problem"),
    ("SOCP, outer approximation", "socp_outer_approx.frm", ["--outer-approx"], ref_socp,
     "SciPy SLSQP on the same problem"),
    ("SDP, theta(C5)", "theta_c5.frm", [], lambda: theta_cycle(5), "closed form sqrt(5) (Lovasz 1979)"),
    ("SDP, theta(C7)", "theta_c7.frm", [], lambda: theta_cycle(7), "closed form n cos(pi/n)/(1+cos(pi/n))"),
    ("Two-stage stochastic, E and CVaR", "stochastic_cvar.frm", [], ref_cvar,
     "exact evaluation at the breakpoints"),
    ("Bilevel (KKT, big-M)", "bilevel_bard.frm", [], ref_bilevel,
     "enumeration of x (step 0.001), follower LP by SciPy"),
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--firmac", default=find_firmac())
    ap.add_argument("--out", default=os.path.join(HERE, "..", "results", "feature_validation.csv"))
    a = ap.parse_args()
    rows = []
    for feature, model, flags, ref, how in CHECKS:
        st, ob, cl = firma(a.firmac, model, *flags)
        rv = ref()
        rows.append(dict(feature=feature, model=model, solver_flags=" ".join(flags), firma_class=cl,
                         firma_status=st, firma_objective=f"{ob:.9g}", reference=f"{rv:.9g}",
                         reference_method=how, rel_diff=f"{abs(ob - rv) / max(1, abs(rv)):.2e}"))
        print(rows[-1], flush=True)
    with open(a.out, "w", newline="") as f:
        w = csv.DictWriter(f, fieldnames=list(rows[0]))
        w.writeheader()
        w.writerows(rows)


if __name__ == "__main__":
    main()
