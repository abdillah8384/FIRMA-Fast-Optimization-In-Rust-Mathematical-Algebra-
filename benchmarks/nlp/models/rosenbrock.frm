// Chained (extended) Rosenbrock function, n variables
model Rosenbrock

params
  n = 1000

sets
  I = 1..n
  J = 1..n-1

vars
  x[i in I] free start 0.5

minimize F:
  sum[i in J] (100 * (x[i+1] - x[i]^2)^2 + (1 - x[i])^2)

end

solve Rosenbrock with Ipopt { tol: 1e-8, max_iter: 3000 }
