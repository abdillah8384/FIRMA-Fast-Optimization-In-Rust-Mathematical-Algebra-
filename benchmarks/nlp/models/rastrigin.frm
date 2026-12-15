// Rastrigin function, n variables (nonconvex, about 10^n local minima)
model Rastrigin

params
  n = 1000
  pi = 3.141592653589793

sets
  I = 1..n

vars
  x[i in I] in [-5.12, 5.12] start 1.5 + sin(i)

minimize F:
  10 * n + sum[i in I] (x[i]^2 - 10 * cos(2 * pi * x[i]))

end

solve Rastrigin with Ipopt { tol: 1e-8, max_iter: 3000 }
