// Cam shape (COPS 3.0, Dolan, More and Munson 2004): maximize the area of a cam (valve
// opening) with n radii, subject to convexity and curvature limits.
// n variables, n nonconvex quadratic inequality constraints and 2(n+1) linear inequality constraints
model Camshape

params
  n = 1000
  pi = 3.141592653589793
  Rv = 1
  Rmax = 2
  Rmin = 1
  alpha = 1.5
  dtheta = 2 * pi / (5 * (n + 1))
  cs = cos(dtheta)

sets
  I = 1..n
  M = 2..n-1
  C = 1..n-1

vars
  r[i in I] in [Rmin, Rmax] start (Rmin + Rmax) / 2

maximize Area:
  (pi * Rv / n) * sum[i in I] r[i]

subject to
  Convex[i in M]: -r[i-1] * r[i] - r[i] * r[i+1] + 2 * r[i-1] * r[i+1] * cs <= 0
  Edge1: -Rmin * r[1] - r[1] * r[2] + 2 * Rmin * r[2] * cs <= 0
  Edge2: -Rmin^2 - Rmin * r[1] + 2 * Rmin * r[1] * cs <= 0
  Edge3: -r[n-1] * r[n] - r[n] * Rmax + 2 * r[n-1] * Rmax * cs <= 0
  Edge4: -2 * Rmax * r[n] + 2 * r[n]^2 * cs <= 0
  // each curvature range as two one-sided rows, as GAMS has no ranged rows
  CurvLo[i in C]: r[i+1] - r[i] >= -alpha * dtheta
  CurvHi[i in C]: r[i+1] - r[i] <= alpha * dtheta
  CurvL1: r[1] - Rmin >= -alpha * dtheta
  CurvL2: r[1] - Rmin <= alpha * dtheta
  CurvR1: Rmax - r[n] >= -alpha * dtheta
  CurvR2: Rmax - r[n] <= alpha * dtheta

end

solve Camshape with Ipopt { tol: 1e-8, max_iter: 3000 }
