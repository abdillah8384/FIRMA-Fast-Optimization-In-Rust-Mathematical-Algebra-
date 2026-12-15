// Linear-quadratic boundary control problem (lqcp), N = 500: the same model as lqcp.gms and lqcp.jl
model LQCP

sets
  I = 0..500
  J = 0..500
  Is = 0..499
  Ji = 1..499
  Iu = 1..500

params
  dx = 1 / 500
  dt = 1.58 / 500
  h2 = dx^2
  a = 0.001
  yt[j in J] = 0.5 * (1 - (j * dx)^2)

vars
  y[I, J] in [0, 1]
  u[I] in [0, 1]

minimize Cost:
  0.25 * dx * ((y[500, 0] - yt[0])^2
               + 2 * sum[j in Ji] (y[500, j] - yt[j])^2
               + (y[500, 500] - yt[500])^2)
  + 0.25 * a * dt * (2 * sum[i in Ji] u[i]^2 + u[500]^2)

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
  Right[i in Iu]:        (y[i, 498] - 4 * y[i, 499] + 3 * y[i, 500]) / (2 * dx)
                         == u[i] - y[i, 500]

end

solve LQCP
