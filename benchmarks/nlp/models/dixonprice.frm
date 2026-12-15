// Dixon-Price function, n variables
model DixonPrice

params
  n = 1000

sets
  I = 1..n
  J = 2..n

vars
  x[i in I] free start 1 + 0.5 * sin(i)

minimize F:
  (x[1] - 1)^2 + sum[i in J] i * (2 * x[i]^2 - x[i-1])^2

end

solve DixonPrice with Ipopt { tol: 1e-8, max_iter: 3000 }
