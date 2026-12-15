# DC and AC optimal power flow benchmark in JuMP (same models as dcopf.frm / acopf.frm and the
# GAMS files). Reads the CSV files written by generate.py.
#
#   julia --project=../../jump opf.jl INSTANCE_DIR [dc|ac] [repeats]
#
# Prints one line: case, model, load_s, build_s, attach_s, first_build_s, status, objective, solve_s, vars, cons
using JuMP, Ipopt

function read_table(path)
    lines = readlines(path)
    head = split(lines[1], ",")
    cols = Dict(String(h) => Float64[] for h in head)
    for ln in lines[2:end]
        isempty(ln) && continue
        for (h, v) in zip(head, split(ln, ","))
            push!(cols[String(h)], parse(Float64, v))
        end
    end
    return cols
end

struct Network
    base::Float64
    bus::Dict{String,Vector{Float64}}
    gen::Dict{String,Vector{Float64}}
    br::Dict{String,Vector{Float64}}
    refs::Vector{Int}
end

function load(dir, base)
    bus, gen, br = read_table(joinpath(dir, "bus.csv")), read_table(joinpath(dir, "gen.csv")), read_table(joinpath(dir, "branch.csv"))
    refs = Int.(read_table(joinpath(dir, "ref.csv"))["id"])
    return Network(base, bus, gen, br, refs)
end

# bus id -> position, and per-bus lists of generators, outgoing and incoming branches
function topology(n::Network)
    pos = Dict(Int(b) => k for (k, b) in enumerate(n.bus["id"]))
    nb = length(pos)
    gens_at = [Int[] for _ in 1:nb]
    out_at = [Int[] for _ in 1:nb]
    in_at = [Int[] for _ in 1:nb]
    f = [pos[Int(x)] for x in n.br["f"]]
    t = [pos[Int(x)] for x in n.br["t"]]
    for (g, b) in enumerate(n.gen["bus"])
        push!(gens_at[pos[Int(b)]], g)
    end
    for l in eachindex(f)
        push!(out_at[f[l]], l)
        push!(in_at[t[l]], l)
    end
    return pos, f, t, gens_at, out_at, in_at
end

function build_dc(n::Network)
    pos, f, t, gens_at, out_at, in_at = topology(n)
    nb, ng, nl = length(pos), length(n.gen["id"]), length(f)
    G, B = n.gen, n.br
    m = Model()
    @variable(m, G["Pmin"][g] <= Pg[g in 1:ng] <= G["Pmax"][g])
    @variable(m, theta[1:nb])
    @variable(m, flow[1:nl])
    @objective(m, Min, sum(G["c2"][g] * Pg[g]^2 + G["c1"][g] * Pg[g] + G["c0"][g] for g in 1:ng))
    Pd = n.bus["Pd_dc"]
    @constraint(m, [b in 1:nb], sum(Pg[g] for g in gens_at[b]; init = 0) - sum(flow[l] for l in out_at[b]; init = 0)
                                + sum(flow[l] for l in in_at[b]; init = 0) == Pd[b])
    @constraint(m, [l in 1:nl], flow[l] == B["bsus"][l] * (theta[f[l]] - theta[t[l]] - B["shift"][l]))
    @constraint(m, [l in 1:nl; B["rate"][l] > 0], -B["rate"][l] <= flow[l] <= B["rate"][l])
    @constraint(m, [r in n.refs], theta[pos[r]] == 0)
    return m
end

function build_ac(n::Network)
    pos, f, t, gens_at, out_at, in_at = topology(n)
    nb, ng, nl = length(pos), length(n.gen["id"]), length(f)
    G, B, U, base = n.gen, n.br, n.bus, n.base
    d2r = 0.017453292519943295
    m = Model()
    @variable(m, G["Pmin"][g] <= Pg[g in 1:ng] <= G["Pmax"][g], start = G["Pg0"][g])
    @variable(m, G["Qmin"][g] <= Qg[g in 1:ng] <= G["Qmax"][g], start = G["Qg0"][g])
    @variable(m, U["Vmin"][b] <= Vm[b in 1:nb] <= U["Vmax"][b], start = U["Vm0"][b])
    @variable(m, Va[b in 1:nb], start = U["Va0"][b])
    @variable(m, Pf[1:nl])
    @variable(m, Qf[1:nl])
    @variable(m, Pt[1:nl])
    @variable(m, Qt[1:nl])
    @objective(m, Min, sum(G["c2"][g] * Pg[g]^2 + G["c1"][g] * Pg[g] + G["c0"][g] for g in 1:ng))
    @constraint(m, [l in 1:nl], Pf[l] == B["Gff"][l] * Vm[f[l]]^2 +
        Vm[f[l]] * Vm[t[l]] * (B["Gft"][l] * cos(Va[f[l]] - Va[t[l]]) + B["Bft"][l] * sin(Va[f[l]] - Va[t[l]])))
    @constraint(m, [l in 1:nl], Qf[l] == -B["Bff"][l] * Vm[f[l]]^2 +
        Vm[f[l]] * Vm[t[l]] * (B["Gft"][l] * sin(Va[f[l]] - Va[t[l]]) - B["Bft"][l] * cos(Va[f[l]] - Va[t[l]])))
    @constraint(m, [l in 1:nl], Pt[l] == B["Gtt"][l] * Vm[t[l]]^2 +
        Vm[t[l]] * Vm[f[l]] * (B["Gtf"][l] * cos(Va[t[l]] - Va[f[l]]) + B["Btf"][l] * sin(Va[t[l]] - Va[f[l]])))
    @constraint(m, [l in 1:nl], Qt[l] == -B["Btt"][l] * Vm[t[l]]^2 +
        Vm[t[l]] * Vm[f[l]] * (B["Gtf"][l] * sin(Va[t[l]] - Va[f[l]]) - B["Btf"][l] * cos(Va[t[l]] - Va[f[l]])))
    @constraint(m, [b in 1:nb], (sum(Pg[g] for g in gens_at[b]; init = 0) - U["Pd"][b] - U["gs"][b] * Vm[b]^2) / base ==
        sum(Pf[l] for l in out_at[b]; init = 0) + sum(Pt[l] for l in in_at[b]; init = 0))
    @constraint(m, [b in 1:nb], (sum(Qg[g] for g in gens_at[b]; init = 0) - U["Qd"][b] + U["bs"][b] * Vm[b]^2) / base ==
        sum(Qf[l] for l in out_at[b]; init = 0) + sum(Qt[l] for l in in_at[b]; init = 0))
    @constraint(m, [l in 1:nl; B["rate"][l] > 0], Pf[l]^2 + Qf[l]^2 <= (B["rate"][l] / base)^2)
    @constraint(m, [l in 1:nl; B["rate"][l] > 0], Pt[l]^2 + Qt[l]^2 <= (B["rate"][l] / base)^2)
    @constraint(m, [l in 1:nl; B["angmin"][l] > -360], Va[f[l]] - Va[t[l]] >= B["angmin"][l] * d2r)
    @constraint(m, [l in 1:nl; B["angmax"][l] < 360], Va[f[l]] - Va[t[l]] <= B["angmax"][l] * d2r)
    @constraint(m, [r in n.refs], Va[pos[r]] == U["Va0"][pos[r]])
    return m
end

# The AC-OPF with JuMP's legacy nonlinear interface: the trigonometric branch-flow equations as
# @NLconstraint, everything else as in build_ac (selected by the model kind "acnl")
function build_ac_nl(n::Network)
    pos, f, t, gens_at, out_at, in_at = topology(n)
    nb, ng, nl = length(pos), length(n.gen["id"]), length(f)
    G, B, U, base = n.gen, n.br, n.bus, n.base
    d2r = 0.017453292519943295
    m = Model()
    @variable(m, G["Pmin"][g] <= Pg[g in 1:ng] <= G["Pmax"][g], start = G["Pg0"][g])
    @variable(m, G["Qmin"][g] <= Qg[g in 1:ng] <= G["Qmax"][g], start = G["Qg0"][g])
    @variable(m, U["Vmin"][b] <= Vm[b in 1:nb] <= U["Vmax"][b], start = U["Vm0"][b])
    @variable(m, Va[b in 1:nb], start = U["Va0"][b])
    @variable(m, Pf[1:nl])
    @variable(m, Qf[1:nl])
    @variable(m, Pt[1:nl])
    @variable(m, Qt[1:nl])
    @objective(m, Min, sum(G["c2"][g] * Pg[g]^2 + G["c1"][g] * Pg[g] + G["c0"][g] for g in 1:ng))
    @NLconstraint(m, [l in 1:nl], Pf[l] == B["Gff"][l] * Vm[f[l]]^2 +
        Vm[f[l]] * Vm[t[l]] * (B["Gft"][l] * cos(Va[f[l]] - Va[t[l]]) + B["Bft"][l] * sin(Va[f[l]] - Va[t[l]])))
    @NLconstraint(m, [l in 1:nl], Qf[l] == -B["Bff"][l] * Vm[f[l]]^2 +
        Vm[f[l]] * Vm[t[l]] * (B["Gft"][l] * sin(Va[f[l]] - Va[t[l]]) - B["Bft"][l] * cos(Va[f[l]] - Va[t[l]])))
    @NLconstraint(m, [l in 1:nl], Pt[l] == B["Gtt"][l] * Vm[t[l]]^2 +
        Vm[t[l]] * Vm[f[l]] * (B["Gtf"][l] * cos(Va[t[l]] - Va[f[l]]) + B["Btf"][l] * sin(Va[t[l]] - Va[f[l]])))
    @NLconstraint(m, [l in 1:nl], Qt[l] == -B["Btt"][l] * Vm[t[l]]^2 +
        Vm[t[l]] * Vm[f[l]] * (B["Gtf"][l] * sin(Va[t[l]] - Va[f[l]]) - B["Btf"][l] * cos(Va[t[l]] - Va[f[l]])))
    @constraint(m, [b in 1:nb], (sum(Pg[g] for g in gens_at[b]; init = 0) - U["Pd"][b] - U["gs"][b] * Vm[b]^2) / base ==
        sum(Pf[l] for l in out_at[b]; init = 0) + sum(Pt[l] for l in in_at[b]; init = 0))
    @constraint(m, [b in 1:nb], (sum(Qg[g] for g in gens_at[b]; init = 0) - U["Qd"][b] + U["bs"][b] * Vm[b]^2) / base ==
        sum(Qf[l] for l in out_at[b]; init = 0) + sum(Qt[l] for l in in_at[b]; init = 0))
    @constraint(m, [l in 1:nl; B["rate"][l] > 0], Pf[l]^2 + Qf[l]^2 <= (B["rate"][l] / base)^2)
    @constraint(m, [l in 1:nl; B["rate"][l] > 0], Pt[l]^2 + Qt[l]^2 <= (B["rate"][l] / base)^2)
    @constraint(m, [l in 1:nl; B["angmin"][l] > -360], Va[f[l]] - Va[t[l]] >= B["angmin"][l] * d2r)
    @constraint(m, [l in 1:nl; B["angmax"][l] < 360], Va[f[l]] - Va[t[l]] <= B["angmax"][l] * d2r)
    @constraint(m, [r in n.refs], Va[pos[r]] == U["Va0"][pos[r]])
    return m
end

median(v) = (s = sort(v); n = length(s); isodd(n) ? s[(n + 1) ÷ 2] : (s[n ÷ 2] + s[n ÷ 2 + 1]) / 2)

# Ipopt's own timing statistics, wall clock: (function evaluations, whole algorithm)
function ipopt_times(log)
    ev, tot = NaN, NaN
    isfile(log) || return ev, tot
    for ln in eachline(log)
        mm = match(r"^\s*Function Evaluations\.+:\s*[0-9.]+\s*\(sys:\s*[0-9.]+\s*wall:\s*([0-9.]+)\)", ln)
        mm !== nothing && (ev = parse(Float64, mm[1]))
        mm = match(r"^\s*OverallAlgorithm\.+:\s*[0-9.]+\s*\(sys:\s*[0-9.]+\s*wall:\s*([0-9.]+)\)", ln)
        mm !== nothing && (tot = parse(Float64, mm[1]))
    end
    return ev, tot
end

function run_one(dir, kind; repeats = 5, solve = true)
    base = 100.0
    for ln in eachline(joinpath(dir, "acopf.frm"))
        mm = match(r"baseMVA = ([0-9.eE+-]+)", ln)
        mm === nothing || (base = parse(Float64, mm[1]); break)
    end
    build = kind == "dc" ? build_dc : kind == "acnl" ? build_ac_nl : build_ac
    t_load = @elapsed net = load(dir, base)
    t_first = @elapsed build(net)                    # includes Julia's compilation of this code
    tbs, tas = Float64[], Float64[]
    m = nothing
    for _ in 1:repeats                               # warm runs: the median is reported
        m = nothing
        GC.gc()
        tb = @elapsed (m = build(net))
        set_optimizer(m, Ipopt.Optimizer)
        set_silent(m)
        ta = @elapsed MOIU.attach_optimizer(m)      # copy the model into Ipopt
        push!(tbs, tb); push!(tas, ta)
    end
    t_build, t_attach = median(tbs), median(tas)
    status, obj, t_solve, it, ev, tot = "skipped", NaN, NaN, -1, NaN, NaN
    if solve
        m = build(net)
        set_optimizer(m, Ipopt.Optimizer)
        log = joinpath(dir, "jump_$(kind)opf_ipopt.log")
        set_attribute(m, "print_level", 0)
        set_attribute(m, "sb", "yes")
        set_attribute(m, "output_file", log)
        set_attribute(m, "file_print_level", 3)
        set_attribute(m, "print_timing_statistics", "yes")
        t_solve = @elapsed optimize!(m)
        status, obj = string(termination_status(m)), objective_value(m)
        it = MOI.get(m, MOI.BarrierIterations())
        inner = unsafe_backend(m).inner             # Ipopt keeps its output file open until freed
        inner === nothing || finalize(inner)
        ev, tot = ipopt_times(log)
        rm(log; force = true)
    end
    nv, nc = num_variables(m), num_constraints(m; count_variable_in_set_constraints = false)
    return join([basename(normpath(dir)), kind, round(t_load; digits = 4), round(t_build; digits = 4),
                 round(t_attach; digits = 4), round(t_first; digits = 4), status, obj, round(t_solve; digits = 3), nv, nc,
                 it, ev, tot, round(Sys.maxrss() / 2^20; digits = 1)], ",")
end

const MOIU = JuMP.MOI.Utilities

# julia --project=../../jump opf.jl INSTANCE_DIR [dc|ac] [repeats] [nosolve]
if abspath(PROGRAM_FILE) == @__FILE__
    a = ARGS
    println(run_one(a[1], length(a) >= 2 ? a[2] : "dc"; repeats = length(a) >= 3 ? parse(Int, a[3]) : 5,
                    solve = !(length(a) >= 4 && a[4] == "nosolve")))
end
