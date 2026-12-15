"""Write lqcp_N.frm, the FIRMA version of the linear-quadratic boundary control problem (lqcp)
for each N given (default 500 1000 1500 2000). The GAMS (lqcp.gms) and JuMP (lqcp.jl) versions
take N as an argument.

    python generate.py [N ...]
"""
import os
import sys

MODEL = """// Linear-quadratic boundary control problem (lqcp), N = {N}: the same model as lqcp.gms and lqcp.jl
model LQCP

sets
  I = 0..{N}
  J = 0..{N}
  Is = 0..{Nm1}
  Ji = 1..{Nm1}
  Iu = 1..{N}

params
  dx = 1 / {N}
  dt = 1.58 / {N}
  h2 = dx^2
  a = 0.001
  yt[j in J] = 0.5 * (1 - (j * dx)^2)

vars
  y[I, J] in [0, 1]
  u[I] in [0, 1]

minimize Cost:
  0.25 * dx * ((y[{N}, 0] - yt[0])^2
               + 2 * sum[j in Ji] (y[{N}, j] - yt[j])^2
               + (y[{N}, {N}] - yt[{N}])^2)
  + 0.25 * a * dt * (2 * sum[i in Ji] u[i]^2 + u[{N}]^2)

subject to
  PDE[i in Is, j in Ji]: (y[i + 1, j] - y[i, j]) / dt
                         == 0.5 * (y[i, j - 1]
                                   - 2 * y[i, j]
                                   + y[i, j + 1]
                                   + y[i + 1, j - 1]
                                   - 2 * y[i + 1, j]
                                   + y[i + 1, j + 1]) / h2
  Init[j in J]:          y[0, j] == 0
  Left[i in I]:          y[i, 2] - 4 * y[i, 1] + 3 * y[i, 0] == 0
  Right[i in Iu]:        (y[i, {Nm2}] - 4 * y[i, {Nm1}] + 3 * y[i, {N}]) / (2 * dx)
                         == u[i] - y[i, {N}]

end

solve LQCP
"""

here = os.path.dirname(os.path.abspath(__file__))
for N in [int(x) for x in sys.argv[1:]] or [500, 1000, 1500, 2000]:
    with open(os.path.join(here, f"lqcp_{N}.frm"), "w") as f:
        f.write(MODEL.format(N=N, Nm1=N - 1, Nm2=N - 2))
    print(f"lqcp_{N}.frm")
