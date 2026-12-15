// Chained Rosenbrock function with trigonometric-exponential constraints
// (Luksan and Vlcek 1999, problem 5.1): n variables, n-2 nonlinear equality constraints
model LuksanVlcek

params
  n = 1000
  pi = 3.141592653589793

sets
  I = 1..n
  J = 1..n-1
  K = 1..n-2

vars
  x[i in I] free start 0.4 + 1.6 * cos(pi * i)

minimize F:
  sum[i in J] (100 * (x[i]^2 - x[i+1])^2 + (x[i] - 1)^2)

subject to
  TrigExp[k in K]:
    3 * x[k+1]^3 + 2 * x[k+2] - 5 + sin(x[k+1] - x[k+2]) * sin(x[k+1] + x[k+2])
      + 4 * x[k+1] - x[k] * exp(x[k] - x[k+1]) - 3 == 0

end

solve LuksanVlcek with Ipopt { tol: 1e-8, max_iter: 3000 }
