// Styblinski-Tang function, n variables (2^n local minima)
model StyblinskiTang

params
  n = 1000

sets
  I = 1..n

vars
  x[i in I] in [-5, 5] start sin(i)

minimize F:
  0.5 * sum[i in I] (x[i]^4 - 16 * x[i]^2 + 5 * x[i])

end

solve StyblinskiTang with Ipopt { tol: 1e-8, max_iter: 3000 }
