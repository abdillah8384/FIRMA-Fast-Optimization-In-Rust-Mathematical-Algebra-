# Linear-quadratic boundary control problem (lqcp), the same model as lqcp_N.frm and lqcp.gms.
#   julia --project=../jump lqcp.jl OUT.csv N1 N2 ...
# Prints: N, build_s (fastest of 3 warm runs), attach_s (copy into Ipopt), first_build_s, vars, cons
using JuMP, Ipopt

function build_lqcp(N)
    n = N
    dx, T, a = 1.0 / n, 1.58, 0.001
    dt, h2 = T / n, dx^2
    yt(j) = 0.5 * (1 - (j * dx)^2)
    m = Model()
    @variable(m, 0 <= y[0:n, 0:n] <= 1)
    @variable(m, 0 <= u[0:n] <= 1)
    @objective(m, Min,
        0.25 * dx * ((y[n, 0] - yt(0))^2 + 2 * sum((y[n, j] - yt(j))^2 for j in 1:n-1) + (y[n, n] - yt(n))^2) +
        0.25 * a * dt * (2 * sum(u[i]^2 for i in 1:n-1) + u[n]^2))
    @constraint(m, [i in 0:n-1, j in 1:n-1], (y[i+1, j] - y[i, j]) / dt ==
        0.5 * (y[i, j-1] - 2 * y[i, j] + y[i, j+1] + y[i+1, j-1] - 2 * y[i+1, j] + y[i+1, j+1]) / h2)
    @constraint(m, [j in 0:n], y[0, j] == 0)
    @constraint(m, [i in 0:n], y[i, 2] - 4 * y[i, 1] + 3 * y[i, 0] == 0)
    @constraint(m, [i in 1:n], (y[i, n-2] - 4 * y[i, n-1] + 3 * y[i, n]) / (2 * dx) == u[i] - y[i, n])
    return m
end

median(v) = (s = sort(v); n = length(s); isodd(n) ? s[(n + 1) ÷ 2] : (s[n ÷ 2] + s[n ÷ 2 + 1]) / 2)

out, Ns = ARGS[1], parse.(Int, ARGS[2:end])
open(out, "w") do io
    println(io, "N,build_s,attach_s,first_build_s,vars,cons,maxrss_mb")
    t_first = @elapsed build_lqcp(10)              # Julia compiles the code here
    for N in Ns
        tbs, tas = Float64[], Float64[]
        m = nothing
        for _ in 1:5                                # warm runs: median
            m = nothing; GC.gc()
            b = @elapsed (m = build_lqcp(N))
            set_optimizer(m, Ipopt.Optimizer)
            a = @elapsed JuMP.MOI.Utilities.attach_optimizer(m)
            push!(tbs, b); push!(tas, a)
        end
        tb, ta = median(tbs), median(tas)
        line = join([N, round(tb; digits = 3), round(ta; digits = 3), round(t_first; digits = 3),
                     num_variables(m), num_constraints(m; count_variable_in_set_constraints = false),
                     round(Sys.maxrss() / 2^20; digits = 1)], ",")
        println(io, line); flush(io); println(line)
    end
end
