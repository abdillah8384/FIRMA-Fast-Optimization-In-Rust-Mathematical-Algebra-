"""Facility location benchmark: model generation in FIRMA, GAMS and JuMP, plus a validation solve.

    python run_fl.py [--sizes 10:100,50:500,100:1000,200:2000,500:5000] [--repeats 5]
                     [--gams gams] [--julia julia]

Writes ../results/fl_<tool>.csv and ../results/fl_validation.csv.

FIRMA  firmac check --csv in a fresh process, REPEATS times (cold, median), and
       firmac check --repeat REPEATS in one process (warm: data files cached, median)
GAMS   COMPILATION, GENERATION and EXECUTION TIME from the listing, REPEATS runs, median; the model
       is generated but not solved (justScrDir). EXECUTION TIME includes computing the cost table
       and generating the model.
JuMP   fl.jl: model construction in a compiled session (median of REPEATS), first construction
       (includes compilation) separately
Validation: the smallest instance is solved to mip_gap 1e-6 by FIRMA (HiGHS) and GAMS (CBC).
"""
import argparse
import csv
import os
import re
import statistics
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "opf"))
from run_benchmarks import find_firmac  # noqa: E402

OUT = os.path.join(HERE, "..", "results")


def firma(firmac, d, reps):
    cold = []
    for _ in range(reps):
        r = subprocess.run([firmac, "check", "fl.frm", "--csv"], cwd=d, capture_output=True, text=True)
        f = r.stdout.strip().splitlines()[-1].split(",")
        cold.append((float(f[1]) + float(f[2])) / 1e3)
        nv, nc, nnz = f[3], f[4], f[5]
    r = subprocess.run([firmac, "check", "fl.frm", "--csv", "--repeat", str(reps)], cwd=d, capture_output=True,
                       text=True)
    f = r.stdout.strip().splitlines()[-1].split(",")
    warm = (float(f[1]) + float(f[2])) / 1e3
    return dict(gen_cold_s=round(statistics.median(cold), 4), gen_warm_s=round(warm, 4), vars=nv, cons=nc, nnz=nnz)


def gams(exe, d, reps):
    comp, gen, exe_t, mb = [], [], [], []
    nv = ne = ""
    lst = os.path.join(d, "fl.lst")
    for _ in range(reps):
        subprocess.run([exe, os.path.join(HERE, "fl.gms"), f"--dir={d}", "lo=0", f"o={lst}"], cwd=d,
                       capture_output=True)
        text = open(lst, errors="replace").read()
        num = lambda pat: float(re.search(pat, text).group(1).replace(",", ""))  # noqa: E731
        comp.append(num(r"COMPILATION TIME\s+=\s+([\d.]+)"))
        gen.append(num(r"GENERATION TIME\s+=\s+([\d.]+)"))
        exe_t.append(num(r"EXECUTION TIME\s+=\s+([\d.]+)"))
        mb.append(max(float(x) for x in re.findall(r"TIME\s+=\s+[\d.]+ SECONDS\s+([\d.]+) MB", text)))
        nv, ne = int(num(r"SINGLE VARIABLES\s+([\d,]+)")), int(num(r"SINGLE EQUATIONS\s+([\d,]+)"))
        os.remove(lst)
    med = statistics.median
    return dict(compile_s=med(comp), generation_s=med(gen), execution_s=med(exe_t),
                gen_total_s=round(med(comp) + med(exe_t), 4), peak_mb=med(mb), vars=nv, cons=ne)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--sizes", default="10:100,50:500,100:1000,200:2000,500:5000")
    ap.add_argument("--repeats", type=int, default=5)
    ap.add_argument("--tools", default="firma,gams,jump")
    ap.add_argument("--gams", default="gams")
    ap.add_argument("--julia", default="julia")
    a = ap.parse_args()
    os.makedirs(OUT, exist_ok=True)
    sizes = a.sizes.split(",")
    subprocess.run([sys.executable, os.path.join(HERE, "generate.py")] + sizes, check=True, capture_output=True)
    dirs = [os.path.join(HERE, "instances", "fl_" + s.replace(":", "_")) for s in sizes]
    tools = a.tools.split(",")
    firmac = find_firmac()

    for tool in ("firma", "gams"):
        if tool not in tools:
            continue
        rows = []
        for d in dirs:
            row = dict(instance=os.path.basename(d))
            row.update(firma(firmac, d, a.repeats) if tool == "firma" else gams(a.gams, d, a.repeats))
            rows.append(row)
            print(tool, row, flush=True)
        with open(os.path.join(OUT, f"fl_{tool}.csv"), "w", newline="") as fh:
            w = csv.DictWriter(fh, fieldnames=list(rows[0]))
            w.writeheader()
            w.writerows(rows)

    if "jump" in tools:
        r = subprocess.run([a.julia, "--startup-file=no", f"--project={os.path.join(HERE, '..', 'jump')}",
                            os.path.join(HERE, "fl.jl"), os.path.join(OUT, "fl_jump.csv"), str(a.repeats)] + dirs,
                           capture_output=True, text=True)
        print(r.stdout, r.stderr[-2000:], flush=True)

    # validation on the smallest instance
    d = dirs[0]
    rep = os.path.join(d, "firma_report.csv")
    os.path.exists(rep) and os.remove(rep)
    subprocess.run([firmac, "run", "fl.frm", "--report", rep], cwd=d, capture_output=True, text=True)
    f = open(rep).read().strip().split(",")
    subprocess.run([a.gams, os.path.join(HERE, "fl.gms"), f"--dir={d}", "--solve=1", "lo=0",
                    f"o={os.path.join(d, 'fl_solve.lst')}"], cwd=d, capture_output=True)
    kv = dict(line.split(" ", 1) for line in open(os.path.join(d, "gams_fl.txt")).read().splitlines() if " " in line)
    with open(os.path.join(OUT, "fl_validation.csv"), "w", newline="") as fh:
        fh.write("instance,firma_status,firma_objective,gams_modelstat,gams_objective\n")
        fh.write(f"{os.path.basename(d)},{f[4]},{f[5]},{kv.get('status')},{kv.get('objective')}\n")
    print("validation", os.path.basename(d), "firma", f[4], f[5], "gams", kv.get("status"), kv.get("objective"))


if __name__ == "__main__":
    main()
