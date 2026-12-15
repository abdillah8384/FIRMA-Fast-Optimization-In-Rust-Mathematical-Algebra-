// Linear-quadratic boundary control problem (lqcp), N = 1000: the same model as lqcp.gms and lqcp.jl
model LQCP

sets
  I = 0..1000
  J = 0..1000
  Is = 0..999
  Ji = 1..999
  Iu = 1..1000

params
  dx = 1 / 1000
  dt = 1.58 / 1000
  h2 = dx^2
  a = 0.001
  yt[j in J] = 0.5 * (1 - (j * dx)^2)

vars
  y[I, J] in [0, 1]
  u[I] in [0, 1]

minimize Cost:
  0.25 * dx * ((y[1000, 0] - yt[0])^2
               + 2 * sum[j in Ji] (y[1000, j] - yt[j])^2
               + (y[1000, 1000] - yt[1000])^2)
  + 0.25 * a * dt * (2 * sum[i in Ji] u[i]^2 + u[1000]^2)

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
  Right[i in Iu]:        (y[i, 998] - 4 * y[i, 999] + 3 * y[i, 1000]) / (2 * dx)
                         == u[i] - y[i, 1000]

end

solve LQCP
