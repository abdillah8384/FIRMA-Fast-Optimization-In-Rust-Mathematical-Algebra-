"""FIRMA with different decomposition settings on the separable NLP test problems.

    python run_firma_settings.py [--out ../results/nlp_firma_settings.csv]

Runs FIRMA (same model files and measurements as run_nlp.py) with
  decompose=off   FIRMA_DECOMPOSE=0: one Ipopt solve of the whole model
  block=B         FIRMA_BLOCK_SIZE=B: about B variables per block (default 20000)
and appends one row per run, with a column "setting". Rows already present are skipped.
"""
import argparse
import csv
import os
import tempfile

import run_nlp

SETTINGS = [("decompose=off", {"FIRMA_DECOMPOSE": "0"})] + \
           [(f"block={b}", {"FIRMA_BLOCK_SIZE": str(b)}) for b in (5000, 10000, 20000, 50000, 100000)]
PLAN = [  # (problem, n, settings, repeats)
    ("rastrigin", 100000, ["decompose=off"], 5),
    ("styblinski", 100000, ["decompose=off"], 5),
    ("rastrigin", 1000000, [s for s, _ in SETTINGS], 3),
    ("styblinski", 1000000, ["decompose=off"], 3),
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", default=os.path.join(run_nlp.HERE, "..", "results", "nlp_firma_settings.csv"))
    ap.add_argument("--firmac", default=run_nlp.find_firmac())
    a = ap.parse_args()
    fields = ["setting"] + run_nlp.FIELDS
    done = set()
    if os.path.exists(a.out):
        done = {(r["setting"], r["problem"], r["n"], r["run"]) for r in csv.DictReader(open(a.out))}
    new = not os.path.exists(a.out)
    out = open(a.out, "a", newline="")
    w = csv.DictWriter(out, fieldnames=fields)
    if new:
        w.writeheader()
    work = tempfile.mkdtemp(prefix="firma_settings_")
    env0 = dict(os.environ)
    for problem, n, settings, reps in PLAN:
        for k in range(1, reps + 1):
            for name in settings:
                if (name, problem, str(n), str(k)) in done:
                    continue
                os.environ.clear()
                os.environ.update(env0)
                os.environ.update(dict(SETTINGS)[name])
                row = run_nlp.run_firma(a.firmac, problem, n, k, work)[0]
                row["setting"] = name
                w.writerow(row)
                out.flush()
                print(name, problem, n, k, row.get("wall_s"), row.get("iterations"), row.get("objective"), flush=True)
    os.environ.clear()
    os.environ.update(env0)


if __name__ == "__main__":
    main()
