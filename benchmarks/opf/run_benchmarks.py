"""Run the OPF benchmark: model generation time and solution of the same DC-OPF and AC-OPF models
in FIRMA, GAMS and JuMP, on every instance written by generate.py.

    python run_benchmarks.py [--classes dc,ac] [--max-bus 10000] [--tools firma,gams,jump]
                             [--firmac PATH] [--gams PATH] [--julia PATH] [--no-solve]

Writes ../results/opf_<tool>_<class>.csv. What is measured (REPEATS = 5, medians):

FIRMA   firmac check --csv            parse + compile in a fresh process ("cold", includes reading
                                      the CSV files), median of 5 processes; and median of 5
                                      compilations in one process ("warm", CSV files cached)
        firmac run --report           status, objective, solve time (evaluator setup + solver),
                                      peak working set; Ipopt timing statistics via FOSI_IPOPT_LOG
GAMS    gams MODEL --nosolve=1        COMPILATION TIME (includes reading data.gms) and GENERATION
                                      TIME from the listing, median of 5 generation-only runs
        gams MODEL --optfile=1        status, objective and solver time from the put file; Ipopt
                                      timing statistics from ipopt.opt's output_file
JuMP    models/run_all.jl             data loading, model construction ("build", median of 5 warm
                                      runs), copying the model into Ipopt ("attach"); the first
                                      construction (includes Julia's compilation) separately;
                                      status, objective, Ipopt timing statistics, Sys.maxrss
"""
import argparse
import csv
import os
import re
import statistics
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))


def find_firmac():
    for c in (os.path.join(REPO, "bin", "firmac.exe"), os.path.join(REPO, "target", "release", "firmac.exe"),
              os.path.join(REPO, "firma", "target", "release", "firmac.exe"),
              os.path.join(REPO, "..", "target", "release", "firmac.exe")):
        if os.path.isfile(c):
            return os.path.abspath(c)
    return "firmac"


def run(cmd, cwd=None, timeout=7200):
    t = time.perf_counter()
    r = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True, encoding="utf-8", errors="replace", timeout=timeout)
    return r, time.perf_counter() - t


REPEATS = 5


def ipopt_stats(log):
    """Ipopt's own timing statistics (wall clock): function evaluations, whole algorithm, iterations."""
    ev = tot = it = ""
    if os.path.exists(log):
        txt = open(log, encoding="utf-8", errors="replace").read()
        m = re.search(r"Function Evaluations\.+:\s*[\d.]+\s*\(sys:\s*[\d.]+\s*wall:\s*([\d.]+)\)", txt)
        ev = float(m.group(1)) if m else ""
        m = re.search(r"OverallAlgorithm\.+:\s*[\d.]+\s*\(sys:\s*[\d.]+\s*wall:\s*([\d.]+)\)", txt)
        tot = float(m.group(1)) if m else ""
        m = re.search(r"Number of Iterations\.+:\s*(\d+)", txt)
        it = int(m.group(1)) if m else ""
    return ev, tot, it


def firma(firmac, inst, kind, solve):
    f = f"{kind}opf.frm"
    parse_c, comp_c = [], []
    for _ in range(REPEATS):                      # cold: a fresh process each time, median
        r, wall = run([firmac, "check", f, "--csv"], cwd=inst)
        if r.returncode != 0:
            return dict(status="ERROR: " + r.stderr.strip()[:120])
        _, pc, cc, nv, nc, nnz, cls = r.stdout.strip().splitlines()[-1].split(",")
        parse_c.append(float(pc) / 1e3)
        comp_c.append(float(cc) / 1e3)
    r2, _ = run([firmac, "check", f, "--csv", "--repeat", str(REPEATS)], cwd=inst)   # warm: median in one process
    _, parse_warm, comp_warm, *_ = r2.stdout.strip().splitlines()[-1].split(",")
    med = statistics.median
    row = dict(parse_cold_s=med(parse_c), compile_cold_s=med(comp_c),
               parse_warm_s=float(parse_warm) / 1e3, compile_warm_s=float(comp_warm) / 1e3,
               vars=nv, cons=nc, nnz=nnz, cls=cls)
    if solve:
        rep = os.path.join(inst, "firma_report.csv")
        log = os.path.join(inst, f"firma_{kind}opf_ipopt.log")
        for x in (rep, log):
            os.path.exists(x) and os.remove(x)
        env = dict(os.environ, FOSI_IPOPT_LOG=log)
        t = time.perf_counter()
        r = subprocess.run([firmac, "run", f, "--report", rep], cwd=inst, capture_output=True, text=True,
                           encoding="utf-8", errors="replace", env=env, timeout=7200)
        wall = time.perf_counter() - t
        if os.path.exists(rep):
            q = open(rep).read().strip().split(",")
            # file,parse_ms,compile_ms,solve_ms,status,objective,iterations,vars,constraints,peak_mb
            row.update(status=q[4], objective=q[5], solve_s=float(q[3]) / 1e3, iterations=q[6], peak_mb=q[9])
        else:
            row.update(status="ERROR", objective="")
        row["ipopt_eval_s"], row["ipopt_s"], _ = ipopt_stats(log)
        row["run_wall_s"] = round(wall, 3)
        for x in (rep, log):
            os.path.exists(x) and os.remove(x)
    return row


def gams(gams_exe, inst, kind, solve):
    model = os.path.join(HERE, "models", f"{kind}opf.gms")
    lst = os.path.join(inst, f"gams_{kind}opf.lst")
    put = os.path.join(inst, f"gams_{kind}opf.txt")
    comp, gen, mb = [], [], []

    def listing():
        text = open(lst, encoding="utf-8", errors="replace").read() if os.path.exists(lst) else ""
        c = re.search(r"COMPILATION TIME\s+=\s+([\d.]+)", text)
        g = re.findall(r"GENERATION TIME\s+=\s+([\d.]+)", text)
        m = [float(x) for x in re.findall(r"TIME\s+=\s+[\d.]+ SECONDS\s+([\d.]+) MB", text)]
        if c and g:
            comp.append(float(c.group(1)))
            gen.append(float(g[-1]))
        if m:
            mb.append(max(m))

    for _ in range(REPEATS):                      # generation only, median
        run([gams_exe, model, f"--case={inst}", "--nosolve=1", "lo=0", f"o={lst}"], cwd=inst)
        listing()
    med = statistics.median
    row = dict(compile_s=med(comp) if comp else "", generation_s=med(gen) if gen else "",
               peak_mb=med(mb) if mb else "")
    if solve:
        log = os.path.join(inst, f"gams_{kind}opf_ipopt.log").replace("\\", "/")
        with open(os.path.join(inst, "ipopt.opt"), "w") as fh:
            # mu_strategy monotone: Ipopt's own default, which FIRMA and JuMP use; the IPOPT link of
            # GAMS changes the default to adaptive
            fh.write(f"mu_strategy monotone\nprint_timing_statistics yes\noutput_file {log}\nfile_print_level 3\n")
        os.path.exists(put) and os.remove(put)
        r, wall = run([gams_exe, model, f"--case={inst}", "--optfile=1", "lo=0", f"o={lst}"], cwd=inst)
        if os.path.exists(put):
            kv = dict(line.split(" ", 1) for line in open(put).read().splitlines() if " " in line)
            stat = {"1": "Optimal", "2": "LocallyOptimal", "4": "Infeasible", "5": "LocallyInfeasible", "7": "Feasible"}
            row.update(status=stat.get(kv.get("status", ""), "status " + kv.get("status", "?")),
                       objective=kv.get("objective", ""), solver_s=kv.get("soltime", ""))
        else:
            row.update(status="ERROR")
        row["ipopt_eval_s"], row["ipopt_s"], row["iterations"] = ipopt_stats(log)
        row["wall_s"] = round(wall, 3)
        for x in (log, os.path.join(inst, "ipopt.opt")):
            os.path.exists(x) and os.remove(x)
    os.path.exists(lst) and os.remove(lst)
    return row


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--classes", default="dc,ac")
    ap.add_argument("--tools", default="firma,gams,jump")
    ap.add_argument("--max-bus", type=int, default=10000)
    ap.add_argument("--cases", default="")
    ap.add_argument("--firmac", default=find_firmac())
    ap.add_argument("--gams", default="gams")
    ap.add_argument("--julia", default="julia")
    ap.add_argument("--no-solve", action="store_true")
    a = ap.parse_args()
    inst_root = os.path.join(HERE, "instances")
    insts = [r for r in csv.DictReader(open(os.path.join(inst_root, "INSTANCES.csv"))) if int(r["buses"]) <= a.max_bus]
    if a.cases:
        keep = set(a.cases.split(","))
        insts = [r for r in insts if r["case"] in keep]
    out = os.path.join(HERE, "..", "results")
    os.makedirs(out, exist_ok=True)
    tools = a.tools.split(",")
    solve = not a.no_solve
    print(f"{len(insts)} instances; firmac = {a.firmac}", flush=True)

    for kind in a.classes.split(","):
        for tool in ("firma", "gams"):
            if tool not in tools:
                continue
            rows = []
            for r in insts:
                inst = os.path.join(inst_root, r["case"])
                row = firma(a.firmac, inst, kind, solve) if tool == "firma" else gams(a.gams, inst, kind, solve)
                row = dict(case=r["case"], buses=r["buses"], **row)
                rows.append(row)
                print(tool, kind, row, flush=True)
            keys = list(dict.fromkeys(k for row in rows for k in row))
            with open(os.path.join(out, f"opf_{tool}_{kind}.csv"), "w", newline="") as f:
                w = csv.DictWriter(f, fieldnames=keys)
                w.writeheader()
                w.writerows(rows)
        if "jump" in tools:
            dirs = [os.path.join(inst_root, r["case"]) for r in insts]
            # the AC-OPF is also run with JuMP's legacy nonlinear interface (model kind "acnl")
            for jk in ([kind, "acnl"] if kind == "ac" else [kind]):
                jl = [a.julia, "--startup-file=no", f"--project={os.path.join(REPO, 'benchmarks', 'jump')}",
                      os.path.join(HERE, "models", "run_all.jl"), os.path.join(out, f"opf_jump_{jk}.csv"), jk] + dirs
                env = dict(os.environ, OPF_NOSOLVE="1" if not solve else "0")
                r = subprocess.run(jl, capture_output=True, text=True, encoding="utf-8", errors="replace", env=env)
                print(r.stdout[-3000:], r.stderr[-2000:], flush=True)


if __name__ == "__main__":
    main()
