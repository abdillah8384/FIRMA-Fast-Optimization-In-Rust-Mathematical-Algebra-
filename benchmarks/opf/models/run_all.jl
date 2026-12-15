# Runs the JuMP side of the OPF benchmark for every instance listed on the command line, in one
# Julia session (so Julia's compilation happens once, on the first instance).
#   julia --project=../../jump run_all.jl OUT.csv dc|ac DIR1 DIR2 ...
include(joinpath(@__DIR__, "opf.jl"))
out, kind, dirs = ARGS[1], ARGS[2], ARGS[3:end]
open(out, "w") do io
    println(io, "case,model,load_s,build_s,attach_s,first_build_s,status,objective,solve_s,vars,cons,iterations,ipopt_eval_s,ipopt_s,maxrss_mb")
    for d in dirs
        line = try
            run_one(d, kind; solve = get(ENV, "OPF_NOSOLVE", "0") != "1")
        catch e
            string(basename(normpath(d)), ",", kind, ",,,,,ERROR,,,,,,,,")
        end
        println(io, line); flush(io)
        println(line)
    end
end
