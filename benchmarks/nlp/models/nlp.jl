# Large-scale nonconvex NLP test functions in JuMP, solved with Ipopt (the same libipopt build
# FIRMA uses). Same functions, bounds and start points as the .frm and .gms files.
#
#   julia --project=../../jump nlp.jl PROBLEM N REPEATS [LOGDIR] [nosolve]
#
# One CSV line per repeat:
#   problem,n,run,build_s,solve_s,status,objective,iterations,ipopt_eval_s,ipopt_total_s,maxrss_mb
# build_s: Model() to the end of @objective / @constraint (variables, start values, functions)
# solve_s: optimize! (copy to Ipopt, AD setup, Ipopt)
# ipopt_eval_s / ipopt_total_s: Ipopt's own timing statistics ("Function Evaluations" and
#   "OverallAlgorithm", wall clock)
# The first line (run 0) is a warm-up at n = 10 that compiles the code paths.
using JuMP, Ipopt

function build(problem::String, n::Int)
    endswith(problem, "_nl") && return build_legacy(chop(problem, tail = 3), n)
    m = Model(Ipopt.Optimizer)
    set_string_names_on_creation(m, false)
    if problem == "rastrigin"
        @variable(m, -5.12 <= x[i = 1:n] <= 5.12, start = 1.5 + sin(i))
        @objective(m, Min, 10n + sum(x[i]^2 - 10 * cos(2pi * x[i]) for i in 1:n))
    elseif problem == "rosenbrock"
        @variable(m, x[i = 1:n], start = 0.5)
        @objective(m, Min, sum(100 * (x[i+1] - x[i]^2)^2 + (1 - x[i])^2 for i in 1:n-1))
    elseif problem == "styblinski"
        @variable(m, -5 <= x[i = 1:n] <= 5, start = sin(i))
        @objective(m, Min, 0.5 * sum(x[i]^4 - 16 * x[i]^2 + 5 * x[i] for i in 1:n))
    elseif problem == "dixonprice"
        @variable(m, x[i = 1:n], start = 1 + 0.5 * sin(i))
        @objective(m, Min, (x[1] - 1)^2 + sum(i * (2 * x[i]^2 - x[i-1])^2 for i in 2:n))
    elseif problem == "lvcr"
        @variable(m, x[i = 1:n], start = 0.4 + 1.6 * cos(pi * i))
        @objective(m, Min, sum(100 * (x[i]^2 - x[i+1])^2 + (x[i] - 1)^2 for i in 1:n-1))
        @constraint(m, [k = 1:n-2],
            3 * x[k+1]^3 + 2 * x[k+2] - 5 + sin(x[k+1] - x[k+2]) * sin(x[k+1] + x[k+2]) +
            4 * x[k+1] - x[k] * exp(x[k] - x[k+1]) - 3 == 0)
    elseif problem == "chain"
        # hanging chain (COPS 3.0), n intervals
        L, a, b, tmin = 4, 1, 3, 0.25
        h = 1 / n
        t(j) = j / n
        @variable(m, u[j = 0:n], start = 4 * (b - a) * (t(j) - tmin))
        @variable(m, x1[j = 0:n], start = 4 * (b - a) * t(j) * (0.5 * t(j) - tmin) + a)
        @variable(m, x2[j = 0:n], start = (4 * (b - a) * t(j) * (0.5 * t(j) - tmin) + a) * (4 * (b - a) * (t(j) - tmin)))
        @variable(m, x3[j = 0:n], start = 4 * (b - a) * (t(j) - tmin))
        @objective(m, Min, x2[n])
        @constraint(m, [j = 0:n-1], x1[j+1] == x1[j] + 0.5 * h * (u[j] + u[j+1]))
        @constraint(m, [j = 0:n-1], x2[j+1] == x2[j] + 0.5 * h * (x1[j] * sqrt(1 + u[j]^2) + x1[j+1] * sqrt(1 + u[j+1]^2)))
        @constraint(m, [j = 0:n-1], x3[j+1] == x3[j] + 0.5 * h * (sqrt(1 + u[j]^2) + sqrt(1 + u[j+1]^2)))
        @constraint(m, x1[0] == a)
        @constraint(m, x1[n] == b)
        @constraint(m, x2[0] == 0)
        @constraint(m, x3[0] == 0)
        @constraint(m, x3[n] == L)
    elseif problem == "camshape"
        # cam shape (COPS 3.0), n radii
        Rv, Rmax, Rmin, alpha = 1.0, 2.0, 1.0, 1.5
        dt = 2pi / (5 * (n + 1))
        cs = cos(dt)
        @variable(m, Rmin <= r[1:n] <= Rmax, start = (Rmin + Rmax) / 2)
        @objective(m, Max, (pi * Rv / n) * sum(r[i] for i in 1:n))
        @constraint(m, [i = 2:n-1], -r[i-1] * r[i] - r[i] * r[i+1] + 2 * r[i-1] * r[i+1] * cs <= 0)
        @constraint(m, -Rmin * r[1] - r[1] * r[2] + 2 * Rmin * r[2] * cs <= 0)
        @constraint(m, -Rmin^2 - Rmin * r[1] + 2 * Rmin * r[1] * cs <= 0)
        @constraint(m, -r[n-1] * r[n] - r[n] * Rmax + 2 * r[n-1] * Rmax * cs <= 0)
        @constraint(m, -2 * Rmax * r[n] + 2 * r[n]^2 * cs <= 0)
        @constraint(m, [i = 1:n-1], r[i+1] - r[i] >= -alpha * dt)
        @constraint(m, [i = 1:n-1], r[i+1] - r[i] <= alpha * dt)
        @constraint(m, r[1] - Rmin >= -alpha * dt)
        @constraint(m, r[1] - Rmin <= alpha * dt)
        @constraint(m, Rmax - r[n] >= -alpha * dt)
        @constraint(m, Rmax - r[n] <= alpha * dt)
    elseif problem == "rocket"
        # Goddard rocket (COPS 3.0), n intervals, free final time
        h0, v0, m0, g0, Tc, hc, vc, mc = 1.0, 0.0, 1.0, 1.0, 3.5, 500.0, 620.0, 0.6
        c = 0.5 * sqrt(g0 * h0); mf = mc * m0; Dc = 0.5 * vc * m0 / g0; Tmax = Tc * g0 * m0
        @variable(m, h[i = 0:n] >= h0, start = 1)
        @variable(m, v[i = 0:n] >= v0, start = (i / n) * (1 - i / n))
        @variable(m, mf <= ms[i = 0:n] <= m0, start = (mf - m0) * (i / n) + m0)
        @variable(m, 0 <= T[i = 0:n] <= Tmax, start = Tmax / 2)
        @variable(m, step >= 0, start = 1 / n)
        @objective(m, Max, h[n])
        @constraint(m, [i = 1:n], h[i] == h[i-1] + 0.5 * step * (v[i] + v[i-1]))
        @constraint(m, [i = 1:n], v[i] == v[i-1] + 0.5 * step *
            ((T[i] - Dc * v[i]^2 * exp(-hc * (h[i] - h0) / h0) - ms[i] * g0 * (h0 / h[i])^2) / ms[i] +
             (T[i-1] - Dc * v[i-1]^2 * exp(-hc * (h[i-1] - h0) / h0) - ms[i-1] * g0 * (h0 / h[i-1])^2) / ms[i-1]))
        @constraint(m, [i = 1:n], ms[i] == ms[i-1] - 0.5 * step * (T[i] + T[i-1]) / c)
        @constraint(m, h[0] == h0)
        @constraint(m, v[0] == v0)
        @constraint(m, ms[0] == m0)
        @constraint(m, ms[n] == mf)
    else
        error("unknown problem $problem")
    end
    return m
end

# The same models written with JuMP's legacy nonlinear interface (@NLobjective, @NLconstraint),
# selected by the problem name suffix "_nl" (for example lvcr_nl).
function build_legacy(problem::AbstractString, n::Int)
    m = Model(Ipopt.Optimizer)
    set_string_names_on_creation(m, false)
    if problem == "rastrigin"
        @variable(m, -5.12 <= x[i = 1:n] <= 5.12, start = 1.5 + sin(i))
        @NLobjective(m, Min, 10n + sum(x[i]^2 - 10 * cos(2pi * x[i]) for i in 1:n))
    elseif problem == "rosenbrock"
        @variable(m, x[i = 1:n], start = 0.5)
        @NLobjective(m, Min, sum(100 * (x[i+1] - x[i]^2)^2 + (1 - x[i])^2 for i in 1:n-1))
    elseif problem == "styblinski"
        @variable(m, -5 <= x[i = 1:n] <= 5, start = sin(i))
        @NLobjective(m, Min, 0.5 * sum(x[i]^4 - 16 * x[i]^2 + 5 * x[i] for i in 1:n))
    elseif problem == "dixonprice"
        @variable(m, x[i = 1:n], start = 1 + 0.5 * sin(i))
        @NLobjective(m, Min, (x[1] - 1)^2 + sum(i * (2 * x[i]^2 - x[i-1])^2 for i in 2:n))
    elseif problem == "lvcr"
        @variable(m, x[i = 1:n], start = 0.4 + 1.6 * cos(pi * i))
        @NLobjective(m, Min, sum(100 * (x[i]^2 - x[i+1])^2 + (x[i] - 1)^2 for i in 1:n-1))
        @NLconstraint(m, [k = 1:n-2],
            3 * x[k+1]^3 + 2 * x[k+2] - 5 + sin(x[k+1] - x[k+2]) * sin(x[k+1] + x[k+2]) +
            4 * x[k+1] - x[k] * exp(x[k] - x[k+1]) - 3 == 0)
    elseif problem == "chain"
        L, a, b, tmin = 4, 1, 3, 0.25
        h = 1 / n
        t(j) = j / n
        @variable(m, u[j = 0:n], start = 4 * (b - a) * (t(j) - tmin))
        @variable(m, x1[j = 0:n], start = 4 * (b - a) * t(j) * (0.5 * t(j) - tmin) + a)
        @variable(m, x2[j = 0:n], start = (4 * (b - a) * t(j) * (0.5 * t(j) - tmin) + a) * (4 * (b - a) * (t(j) - tmin)))
        @variable(m, x3[j = 0:n], start = 4 * (b - a) * (t(j) - tmin))
        @objective(m, Min, x2[n])
        @constraint(m, [j = 0:n-1], x1[j+1] == x1[j] + 0.5 * h * (u[j] + u[j+1]))
        @NLconstraint(m, [j = 0:n-1], x2[j+1] == x2[j] + 0.5 * h * (x1[j] * sqrt(1 + u[j]^2) + x1[j+1] * sqrt(1 + u[j+1]^2)))
        @NLconstraint(m, [j = 0:n-1], x3[j+1] == x3[j] + 0.5 * h * (sqrt(1 + u[j]^2) + sqrt(1 + u[j+1]^2)))
        @constraint(m, x1[0] == a)
        @constraint(m, x1[n] == b)
        @constraint(m, x2[0] == 0)
        @constraint(m, x3[0] == 0)
        @constraint(m, x3[n] == L)
    elseif problem == "camshape"
        Rv, Rmax, Rmin, alpha = 1.0, 2.0, 1.0, 1.5
        dt = 2pi / (5 * (n + 1))
        cs = cos(dt)
        @variable(m, Rmin <= r[1:n] <= Rmax, start = (Rmin + Rmax) / 2)
        @objective(m, Max, (pi * Rv / n) * sum(r[i] for i in 1:n))
        @NLconstraint(m, [i = 2:n-1], -r[i-1] * r[i] - r[i] * r[i+1] + 2 * r[i-1] * r[i+1] * cs <= 0)
        @NLconstraint(m, -Rmin * r[1] - r[1] * r[2] + 2 * Rmin * r[2] * cs <= 0)
        @NLconstraint(m, -Rmin^2 - Rmin * r[1] + 2 * Rmin * r[1] * cs <= 0)
        @NLconstraint(m, -r[n-1] * r[n] - r[n] * Rmax + 2 * r[n-1] * Rmax * cs <= 0)
        @NLconstraint(m, -2 * Rmax * r[n] + 2 * r[n]^2 * cs <= 0)
        @constraint(m, [i = 1:n-1], r[i+1] - r[i] >= -alpha * dt)
        @constraint(m, [i = 1:n-1], r[i+1] - r[i] <= alpha * dt)
        @constraint(m, r[1] - Rmin >= -alpha * dt)
        @constraint(m, r[1] - Rmin <= alpha * dt)
        @constraint(m, Rmax - r[n] >= -alpha * dt)
        @constraint(m, Rmax - r[n] <= alpha * dt)
    elseif problem == "rocket"
        h0, v0, m0, g0, Tc, hc, vc, mc = 1.0, 0.0, 1.0, 1.0, 3.5, 500.0, 620.0, 0.6
        c = 0.5 * sqrt(g0 * h0); mf = mc * m0; Dc = 0.5 * vc * m0 / g0; Tmax = Tc * g0 * m0
        @variable(m, h[i = 0:n] >= h0, start = 1)
        @variable(m, v[i = 0:n] >= v0, start = (i / n) * (1 - i / n))
        @variable(m, mf <= ms[i = 0:n] <= m0, start = (mf - m0) * (i / n) + m0)
        @variable(m, 0 <= T[i = 0:n] <= Tmax, start = Tmax / 2)
        @variable(m, step >= 0, start = 1 / n)
        @objective(m, Max, h[n])
        @NLconstraint(m, [i = 1:n], h[i] == h[i-1] + 0.5 * step * (v[i] + v[i-1]))
        @NLconstraint(m, [i = 1:n], v[i] == v[i-1] + 0.5 * step *
            ((T[i] - Dc * v[i]^2 * exp(-hc * (h[i] - h0) / h0) - ms[i] * g0 * (h0 / h[i])^2) / ms[i] +
             (T[i-1] - Dc * v[i-1]^2 * exp(-hc * (h[i-1] - h0) / h0) - ms[i-1] * g0 * (h0 / h[i-1])^2) / ms[i-1]))
        @NLconstraint(m, [i = 1:n], ms[i] == ms[i-1] - 0.5 * step * (T[i] + T[i-1]) / c)
        @constraint(m, h[0] == h0)
        @constraint(m, v[0] == v0)
        @constraint(m, ms[0] == m0)
        @constraint(m, ms[n] == mf)
    else
        error("unknown problem $problem")
    end
    return m
end

# Ipopt's own timing statistics, wall clock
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

function run(problem, n, k, logdir, solve)
    GC.gc()
    t0 = time()
    m = build(problem, n)
    build_s = time() - t0
    if !solve
        println(join([problem, n, k, round(build_s, digits = 4), "", "NOT_SOLVED", "", "", "", "",
                      round(Sys.maxrss() / 2^20, digits = 1)], ","))
        flush(stdout)
        return
    end
    log = joinpath(logdir, "jump_$(problem)_$(n)_$k.log")
    set_attribute(m, "print_level", 0)
    set_attribute(m, "sb", "yes")
    set_attribute(m, "max_iter", 3000)
    set_attribute(m, "tol", 1e-8)
    set_attribute(m, "output_file", log)
    set_attribute(m, "file_print_level", 3)
    set_attribute(m, "print_timing_statistics", "yes")
    t1 = time()
    optimize!(m)
    solve_s = time() - t1
    st = termination_status(m)
    obj = has_values(m) ? objective_value(m) : NaN
    it = MOI.get(m, MOI.BarrierIterations())
    # Ipopt keeps its output file open until the problem is freed
    inner = unsafe_backend(m).inner
    inner === nothing || finalize(inner)
    ev, tot = ipopt_times(log)
    println(join([problem, n, k, round(build_s, digits = 4), round(solve_s, digits = 4), st, obj, it, ev, tot,
                  round(Sys.maxrss() / 2^20, digits = 1)], ","))
    flush(stdout)
end

problem = ARGS[1]
n = parse(Int, ARGS[2])
reps = parse(Int, ARGS[3])
logdir = length(ARGS) >= 4 ? ARGS[4] : mktempdir()
solve = !(length(ARGS) >= 5 && ARGS[5] == "nosolve")
mkpath(logdir)
run(problem, 10, 0, logdir, solve)   # warm-up: compiles JuMP, MOI and Ipopt.jl code paths
for k in 1:reps
    run(problem, n, k, logdir, solve)
end
