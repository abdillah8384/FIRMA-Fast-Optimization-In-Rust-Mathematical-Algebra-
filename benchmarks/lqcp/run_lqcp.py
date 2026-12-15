"""Model generation time for the lqcp family in FIRMA, GAMS and JuMP (no solve).

    python run_lqcp.py [N ...]         (default 250 500 1000 1500 2000)

FIRMA: firmac check (parse + compile; median of 5 fresh processes, and median of 5 runs in one process).
GAMS:  COMPILATION and GENERATION TIME from the listing (the model is generated, not solved),
       median of 5 runs.
JuMP:  model construction (median of 5 warm runs) and copy into Ipopt; see lqcp.jl.
Writes ../results/lqcp_<tool>.csv.
"""
import csv, os, re, statistics, subprocess, sys, time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, os.path.join(HERE, "..", "opf"))
from run_benchmarks import find_firmac  # noqa: E402

Ns = [int(x) for x in sys.argv[1:]] or [250, 500, 1000, 1500, 2000]
out = os.path.join(HERE, "..", "results")
os.makedirs(out, exist_ok=True)
firmac = find_firmac()
subprocess.run([sys.executable, os.path.join(HERE, "generate.py")] + [str(n) for n in Ns], check=True)

GAMS = os.environ.get("GAMS_EXE", "gams")
REPEATS = 5
med = statistics.median

rows = []
for N in Ns:
    f = f"lqcp_{N}.frm"
    pcs, ccs = [], []
    for _ in range(REPEATS):              # cold: fresh process each time
        r = subprocess.run([firmac, "check", f, "--csv"], cwd=HERE, capture_output=True, text=True)
        _, pc, cc, nv, nc, nnz, cls = r.stdout.strip().splitlines()[-1].split(",")
        pcs.append(float(pc) / 1e3); ccs.append(float(cc) / 1e3)
    r = subprocess.run([firmac, "check", f, "--csv", "--repeat", str(REPEATS)], cwd=HERE, capture_output=True, text=True)
    _, pw, cw, *_ = r.stdout.strip().splitlines()[-1].split(",")
    row = dict(N=N, parse_cold_s=med(pcs), compile_cold_s=med(ccs), parse_warm_s=float(pw) / 1e3,
               compile_warm_s=float(cw) / 1e3, vars=nv, cons=nc, nnz=nnz)
    rows.append(row); print("firma", row, flush=True)
with open(os.path.join(out, "lqcp_firma.csv"), "w", newline="") as fh:
    w = csv.DictWriter(fh, fieldnames=list(rows[0])); w.writeheader(); w.writerows(rows)

rows = []
for N in Ns:
    lst = os.path.join(HERE, f"lqcp_{N}.lst")
    comp, gen, mbs = [], [], []
    for _ in range(REPEATS):
        subprocess.run([GAMS, "lqcp.gms", f"--N={N}", "lo=0", f"o={lst}"], cwd=HERE, capture_output=True)
        text = open(lst, errors="replace").read()
        num = lambda pat: float(re.search(pat, text).group(1).replace(",", ""))  # noqa: E731
        comp.append(num(r"COMPILATION TIME\s+=\s+([\d.]+)")); gen.append(num(r"GENERATION TIME\s+=\s+([\d.]+)"))
        mbs.append(max(float(x) for x in re.findall(r"TIME\s+=\s+[\d.]+ SECONDS\s+([\d.]+) MB", text)))
        nv, ne = int(num(r"SINGLE VARIABLES\s+([\d,]+)")), int(num(r"SINGLE EQUATIONS\s+([\d,]+)"))
        os.remove(lst)
    row = dict(N=N, compile_s=med(comp), generation_s=med(gen), peak_mb=med(mbs), equations=ne, variables=nv)
    rows.append(row); print("gams", row, flush=True)
with open(os.path.join(out, "lqcp_gams.csv"), "w", newline="") as fh:
    w = csv.DictWriter(fh, fieldnames=list(rows[0])); w.writeheader(); w.writerows(rows)

r = subprocess.run(["julia", "--startup-file=no", f"--project={os.path.join(REPO, 'benchmarks', 'jump')}", "lqcp.jl",
                    os.path.join(out, "lqcp_jump.csv")] + [str(n) for n in Ns], cwd=HERE, capture_output=True, text=True)
print(r.stdout, r.stderr[-2000:], flush=True)
