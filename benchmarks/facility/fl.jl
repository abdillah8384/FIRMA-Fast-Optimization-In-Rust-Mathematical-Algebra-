# Capacitated facility location benchmark in JuMP (same model as fl.frm and fl.gms): model
# construction only, in one Julia session.
#   julia --project=../jump fl.jl OUT.csv REPEATS DIR1 DIR2 ...
# The first construction (smallest instance first) includes Julia's compilation and is reported
# as first_build_s; build_s is the median of REPEATS further constructions.
using JuMP
median(v) = (s = sort(v); n = length(s); isodd(n) ? s[(n + 1) ÷ 2] : (s[n ÷ 2] + s[n ÷ 2 + 1]) / 2)

function read_table(path)
    lines = readlines(path)
    head = split(lines[1], ",")
    cols = Dict(String(h) => String[] for h in head)
    for ln in lines[2:end]
        isempty(ln) && continue
        for (h, v) in zip(head, split(ln, ","))
            push!(cols[String(h)], String(v))
        end
    end
    return cols
end
num(v) = parse.(Float64, v)

function load(dir)
    wh, cu = read_table(joinpath(dir, "warehouses.csv")), read_table(joinpath(dir, "customers.csv"))
    return (xw = num(wh["x"]), yw = num(wh["y"]), fixed = num(wh["fixed"]), cap = num(wh["cap"]),
            xc = num(cu["x"]), yc = num(cu["y"]), demand = num(cu["demand"]))
end

function build(d)
    nW, nC = length(d.xw), length(d.xc)
    m = Model()
    set_string_names_on_creation(m, false)
    cost = [sqrt((d.xw[w] - d.xc[c])^2 + (d.yw[w] - d.yc[c])^2) for w in 1:nW, c in 1:nC]
    @variable(m, open[1:nW], Bin)
    @variable(m, serve[1:nW, 1:nC] >= 0)
    @objective(m, Min, sum(d.fixed[w] * open[w] for w in 1:nW) + sum(cost[w, c] * serve[w, c] for w in 1:nW, c in 1:nC))
    @constraint(m, [c in 1:nC], sum(serve[w, c] for w in 1:nW) == d.demand[c])
    @constraint(m, [w in 1:nW], sum(serve[w, c] for c in 1:nC) <= d.cap[w] * open[w])
    return m
end

out, reps, dirs = ARGS[1], parse(Int, ARGS[2]), ARGS[3:end]
open(out, "w") do io
    println(io, "instance,load_s,first_build_s,build_s,vars,cons,maxrss_mb")
    first = true
    for dir in dirs
        t = time(); d = load(dir); load_s = time() - t
        t = time(); m = build(d); fb = time() - t
        ts = Float64[]
        for _ in 1:reps
            m = nothing; GC.gc()
            t = time(); m = build(d); push!(ts, time() - t)
        end
        cons = num_constraints(m; count_variable_in_set_constraints = false)
        line = join((basename(normpath(dir)), round(load_s, digits = 4), first ? round(fb, digits = 4) : "",
                     round(median(ts), digits = 4), num_variables(m), cons, round(Sys.maxrss() / 2^20, digits = 1)), ",")
        println(io, line); flush(io); println(line)
        first = false
    end
end
