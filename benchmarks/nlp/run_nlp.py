"""Large-scale nonconvex NLP benchmark: FIRMA, JuMP and GAMS, all with Ipopt.

    python run_nlp.py [--problems rastrigin,rosenbrock,styblinski,dixonprice,lvcr]
                      [--sizes 10000,100000,1000000] [--tools firma,jump,gams]
                      [--repeats 5] [--repeats-large 3] [--out ../../results/nlp.csv]

Every run appends one row to the CSV (runs already in the file are skipped, so the script can be
stopped and resumed). The tools take turns on each instance. Columns:

  tool, problem, n, run       instance and repeat (1..R)
  gen_s                       model generation: FIRMA parse + compile; JuMP Model() .. last
                              @objective/@constraint (warm process); GAMS COMPILATION + GENERATION
  solve_s                     solver call: FIRMA evaluator setup + Ipopt; JuMP optimize! (copy,
                              AD setup, Ipopt); GAMS solver time (resusd: link + Ipopt)
  wall_s                      wall time of the whole process (FIRMA, GAMS); JuMP: gen_s + solve_s
  ipopt_s, ipopt_eval_s       Ipopt's timing statistics: OverallAlgorithm and Function Evaluations
                              (time spent in the modelling system's callbacks), wall clock
  iterations, status, objective, peak_mb
  setup_s                     FIRMA only: AD evaluator setup (templates, sparsity), part of solve_s

FIRMA and JuMP call the same libipopt (Julia Ipopt_jll 3.14.19, MUMPS, OpenBLAS); GAMS 37 uses
the Ipopt of its own distribution (Ipopt 3.14.3, MUMPS 5.4.1). All runs use tol = 1e-8,
max_iter = 3000 and mu_strategy = monotone (Ipopt's default; GAMS/IPOPT would otherwise use adaptive).

Problems: rastrigin, rosenbrock, styblinski, dixonprice, lvcr (n variables) and the COPS 3.0
problems chain, camshape, rocket (n = number of intervals or radii). JuMP problem names ending
in _nl (for example lvcr_nl) use JuMP's legacy nonlinear interface (@NLobjective, @NLconstraint).
"""
import argparse
import csv
import os
import re
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
MODELS = os.path.join(HERE, "models")
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
FIELDS = ["tool", "problem", "n", "run", "gen_s", "solve_s", "wall_s", "ipopt_s", "ipopt_eval_s",
          "iterations", "status", "objective", "peak_mb", "setup_s"]


def find_firmac():
    for p in (os.path.join(REPO, "bin", "firmac.exe"), os.path.join(REPO, "target", "release", "firmac.exe"),
              os.path.join(REPO, "..", "target", "release", "firmac.exe")):
        if os.path.exists(p):
            return os.path.abspath(p)
    return "firmac"


def ipopt_stats(log):
    ev = tot = ""
    if os.path.exists(log):
        txt = open(log, encoding="utf-8", errors="replace").read()
        # a decomposed FIRMA solve writes one Ipopt report per block: the times add up
        m = re.findall(r"Function Evaluations\.+:\s*[\d.]+\s*\(sys:\s*[\d.]+\s*wall:\s*([\d.]+)\)", txt)
        ev = round(sum(map(float, m)), 3) if m else ""
        m = re.findall(r"OverallAlgorithm\.+:\s*[\d.]+\s*\(sys:\s*[\d.]+\s*wall:\s*([\d.]+)\)", txt)
        tot = round(sum(map(float, m)), 3) if m else ""
    return ev, tot


def model_file(problem, n, work, ext):
    src = open(os.path.join(MODELS, f"{problem}.{ext}"), encoding="utf-8").read()
    path = os.path.join(work, f"{problem}_{n}.{ext}")
    if ext == "frm":
        src = re.sub(r"^  n = 1000$", f"  n = {n}", src, count=1, flags=re.M)
    with open(path, "w", encoding="utf-8") as f:
        f.write(src)
    return path


def run_firma(firmac, problem, n, k, work):
    frm = model_file(problem, n, work, "frm")
    rep = os.path.join(work, "firma_report.csv")
    log = os.path.join(work, f"firma_{problem}_{n}_{k}.log")
    for p in (rep, log):
        os.path.exists(p) and os.remove(p)
    env = dict(os.environ, FOSI_IPOPT_LOG=log)
    t = time.perf_counter()
    r = subprocess.run([firmac, "run", frm, "--report", rep], capture_output=True, text=True, env=env,
                       encoding="utf-8", errors="replace")
    wall = time.perf_counter() - t
    row = dict(tool="firma", problem=problem, n=n, run=k, wall_s=round(wall, 4))
    if os.path.exists(rep):
        f = open(rep).read().strip().split(",")
        # file,parse_ms,compile_ms,solve_ms,status,objective,iterations,vars,constraints,peak_mb
        row.update(gen_s=round((float(f[1]) + float(f[2])) / 1e3, 4), solve_s=round(float(f[3]) / 1e3, 4),
                   status=f[4], objective=f[5], iterations=f[6], peak_mb=f[9])
    else:
        row.update(status="ERROR")
        print(r.stdout[-2000:], r.stderr[-2000:], file=sys.stderr)
    m = re.search(r"setup ([\d.]+) ms", r.stdout)
    row["setup_s"] = round(float(m.group(1)) / 1e3, 4) if m else ""
    row["ipopt_eval_s"], row["ipopt_s"] = ipopt_stats(log)
    os.path.exists(log) and os.remove(log)
    return [row]


TIME_LIMIT_S = 1800


def run_jump(julia, problem, n, reps, work):
    jl = os.path.join(MODELS, "nlp.jl")
    proj = os.path.join(HERE, "..", "jump")
    # time limit of TIME_LIMIT_S per run; the whole process tree is stopped when it is exceeded
    # (julia may be a launcher that starts the real julia process as its child)
    pr = subprocess.Popen([julia, f"--project={proj}", jl, problem, str(n), str(reps), work], stdout=subprocess.PIPE,
                          stderr=subprocess.PIPE, text=True, encoding="utf-8", errors="replace")
    timed_out = False
    try:
        stdout, stderr = pr.communicate(timeout=TIME_LIMIT_S * reps + 120)
    except subprocess.TimeoutExpired:
        timed_out = True
        subprocess.run(["taskkill", "/T", "/F", "/PID", str(pr.pid)], capture_output=True)
        stdout, stderr = pr.communicate()
    r = subprocess.CompletedProcess(pr.args, pr.returncode, stdout, stderr)
    rows = []
    for line in r.stdout.splitlines():
        f = line.split(",")
        if len(f) < 11 or f[0] != problem or f[2] == "0":
            continue
        build, solve = float(f[3]), float(f[4])
        st = {"LOCALLY_SOLVED": "Optimal", "OPTIMAL": "Optimal"}.get(f[5], f[5])
        rows.append(dict(tool="jump", problem=problem, n=n, run=int(f[2]), gen_s=build, solve_s=solve,
                         wall_s=round(build + solve, 4), status=st, objective=f[6], iterations=f[7],
                         ipopt_eval_s=f[8], ipopt_s=f[9], peak_mb=f[10], setup_s=""))
    if timed_out:
        got = {row["run"] for row in rows}
        rows += [dict(tool="jump", problem=problem, n=n, run=k, status="TimeLimit") for k in range(1, reps + 1)
                 if k not in got]
    if not rows:
        print(r.stdout[-2000:], r.stderr[-3000:], file=sys.stderr)
    for fn in os.listdir(work):
        if fn.startswith("jump_") and fn.endswith(".log"):
            os.remove(os.path.join(work, fn))
    return rows


def run_gams(gams, problem, n, k, work):
    gms = os.path.join(MODELS, "nlp.gms")
    log = os.path.join(work, f"gams_ipopt_{problem}_{n}_{k}.log").replace("\\", "/")
    lst = os.path.join(work, f"gams_{problem}_{n}.lst")
    put = os.path.join(work, f"gams_{problem}_{n}.txt")
    for p in (log, lst, put):
        os.path.exists(p) and os.remove(p)
    with open(os.path.join(work, "ipopt.opt"), "w") as f:
        # mu_strategy monotone: Ipopt's own default (FIRMA, JuMP); GAMS/IPOPT defaults to adaptive
        f.write(f"tol 1e-8\nmax_iter 3000\nmu_strategy monotone\nprint_timing_statistics yes\noutput_file {log}\nfile_print_level 3\n")
    t = time.perf_counter()
    subprocess.run([gams, gms, f"--problem={problem}", f"--n={n}", f"--out={work}", "lo=0", f"o={lst}",
                    f"curdir={work}"], capture_output=True, text=True, cwd=work)
    wall = time.perf_counter() - t
    row = dict(tool="gams", problem=problem, n=n, run=k, wall_s=round(wall, 4), setup_s="")
    text = open(lst, encoding="utf-8", errors="replace").read() if os.path.exists(lst) else ""
    comp = re.search(r"COMPILATION TIME\s+=\s+([\d.]+)", text)
    gen = re.findall(r"GENERATION TIME\s+=\s+([\d.]+)", text)
    mbs = [float(x) for x in re.findall(r"TIME\s+=\s+[\d.]+ SECONDS\s+([\d.]+) MB", text)]
    row["gen_s"] = round((float(comp.group(1)) if comp else 0.0) + (float(gen[-1]) if gen else 0.0), 4)
    row["peak_mb"] = max(mbs) if mbs else ""
    if os.path.exists(put):
        kv = dict(line.split(" ", 1) for line in open(put).read().splitlines() if " " in line)
        stat = {"1": "Optimal", "2": "Optimal", "7": "Feasible"}
        row.update(status=stat.get(kv.get("status", ""), "status " + kv.get("status", "?")),
                   objective=kv.get("objective", ""), solve_s=kv.get("soltime", ""),
                   iterations=kv.get("iterations", ""))
    else:
        row.update(status="ERROR")
    row["ipopt_eval_s"], row["ipopt_s"] = ipopt_stats(log)
    for p in (log, lst):
        os.path.exists(p) and os.remove(p)
    return [row]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--problems", default="rastrigin,rosenbrock,styblinski,dixonprice,lvcr")
    ap.add_argument("--sizes", default="10000,100000,1000000")
    ap.add_argument("--tools", default="firma,jump,gams")
    ap.add_argument("--repeats", type=int, default=5)
    ap.add_argument("--repeats-large", type=int, default=3, help="repeats for n >= 10^6")
    ap.add_argument("--out", default=os.path.join(HERE, "..", "results", "nlp.csv"))
    ap.add_argument("--firmac", default=find_firmac())
    ap.add_argument("--julia", default="julia")
    ap.add_argument("--gams", default="gams")
    a = ap.parse_args()

    os.makedirs(os.path.dirname(a.out), exist_ok=True)
    done = set()
    if os.path.exists(a.out):
        for r in csv.DictReader(open(a.out)):
            done.add((r["tool"], r["problem"], r["n"], r["run"]))
    new = not os.path.exists(a.out)
    out = open(a.out, "a", newline="")
    w = csv.DictWriter(out, fieldnames=FIELDS)
    if new:
        w.writeheader()
    work = tempfile.mkdtemp(prefix="firma_nlp_")
    print(f"firmac: {a.firmac}\nwork:   {work}\nout:    {a.out}", flush=True)

    for n in [int(s) for s in a.sizes.split(",")]:
        reps = a.repeats_large if n >= 1_000_000 else a.repeats
        for problem in a.problems.split(","):
            for tool in a.tools.split(","):
                todo = [k for k in range(1, reps + 1) if (tool, problem, str(n), str(k)) not in done]
                if not todo:
                    continue
                t0 = time.time()
                if tool == "jump":
                    rows = run_jump(a.julia, problem, n, reps, work)
                    rows = [r for r in rows if r["run"] in todo]
                else:
                    rows = []
                    for k in todo:
                        rows += (run_firma(a.firmac, problem, n, k, work) if tool == "firma"
                                 else run_gams(a.gams, problem, n, k, work))
                for r in rows:
                    w.writerow({k: r.get(k, "") for k in FIELDS})
                out.flush()
                obj = rows[0].get("objective", "") if rows else ""
                print(f"{tool:6s} {problem:11s} n={n:<8d} {len(rows)} runs  obj={obj}  ({time.time() - t0:.0f} s)",
                      flush=True)


if __name__ == "__main__":
    main()
