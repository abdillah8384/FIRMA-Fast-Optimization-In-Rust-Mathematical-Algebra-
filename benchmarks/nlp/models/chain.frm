// Hanging chain (COPS 3.0, Dolan, More and Munson 2004): shape of a chain of length L
// suspended between two points, trapezoidal discretization with n intervals.
// 4(n+1) variables, 3n nonlinear equality constraints plus 5 boundary conditions
model Chain

params
  n = 1000
  L = 4
  a = 1
  b = 3
  h = 1 / n
  tmin = 0.25

sets
  J = 0..n
  K = 0..n-1

vars
  u[j in J] free start 4 * (b - a) * (j / n - tmin)
  x1[j in J] free start 4 * (b - a) * (j / n) * (0.5 * (j / n) - tmin) + a
  x2[j in J] free start (4 * (b - a) * (j / n) * (0.5 * (j / n) - tmin) + a) * (4 * (b - a) * (j / n - tmin))
  x3[j in J] free start 4 * (b - a) * (j / n - tmin)

minimize Energy:
  x2[n]

subject to
  X1[j in K]: x1[j+1] == x1[j] + 0.5 * h * (u[j] + u[j+1])
  X2[j in K]: x2[j+1] == x2[j] + 0.5 * h * (x1[j] * sqrt(1 + u[j]^2) + x1[j+1] * sqrt(1 + u[j+1]^2))
  X3[j in K]: x3[j+1] == x3[j] + 0.5 * h * (sqrt(1 + u[j]^2) + sqrt(1 + u[j+1]^2))
  Left1: x1[0] == a
  Right1: x1[n] == b
  Left2: x2[0] == 0
  Left3: x3[0] == 0
  Length: x3[n] == L

end

solve Chain with Ipopt { tol: 1e-8, max_iter: 3000 }
