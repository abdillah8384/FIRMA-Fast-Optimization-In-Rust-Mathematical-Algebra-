// Goddard rocket (COPS 3.0, Dolan, More and Munson 2004): maximize the final altitude of a
// rocket with drag and gravity, trapezoidal discretization with n intervals and a free final
// time. 4(n+1)+1 variables; the step variable couples all 3n dynamics constraints
model Rocket

params
  n = 1000
  h0 = 1
  v0 = 0
  m0 = 1
  g0 = 1
  Tc = 3.5
  hc = 500
  vc = 620
  mc = 0.6
  c = 0.5 * sqrt(g0 * h0)
  mf = mc * m0
  Dc = 0.5 * vc * m0 / g0
  Tmax = Tc * g0 * m0

sets
  J = 0..n
  K = 1..n

vars
  h[i in J] >= h0 start 1
  v[i in J] >= v0 start (i / n) * (1 - i / n)
  m[i in J] in [mf, m0] start (mf - m0) * (i / n) + m0
  T[i in J] in [0, Tmax] start Tmax / 2
  step >= 0 start 1 / n

maximize Altitude:
  h[n]

subject to
  Hdot[i in K]: h[i] == h[i-1] + 0.5 * step * (v[i] + v[i-1])
  Vdot[i in K]: v[i] == v[i-1] + 0.5 * step *
      ((T[i] - Dc * v[i]^2 * exp(-hc * (h[i] - h0) / h0) - m[i] * g0 * (h0 / h[i])^2) / m[i]
     + (T[i-1] - Dc * v[i-1]^2 * exp(-hc * (h[i-1] - h0) / h0) - m[i-1] * g0 * (h0 / h[i-1])^2) / m[i-1])
  Mdot[i in K]: m[i] == m[i-1] - 0.5 * step * (T[i] + T[i-1]) / c
  H0: h[0] == h0
  V0: v[0] == v0
  M0: m[0] == m0
  MF: m[n] == mf

end

solve Rocket with Ipopt { tol: 1e-8, max_iter: 3000 }
