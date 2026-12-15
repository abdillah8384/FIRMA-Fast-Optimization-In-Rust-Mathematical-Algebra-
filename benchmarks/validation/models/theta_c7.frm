// Lovasz theta function of the cycle C7 (SDP): max <J, X> s.t. trace X = 1, X[i,j] = 0 on edges, X psd.
// Closed form for odd n: n cos(pi/n) / (1 + cos(pi/n))  (Lovasz 1979)
model ThetaC7

params
  n = 7

vars
  X[1..7, 1..7] symmetric

maximize Theta:
  sum[i in 1..n] sum[j in 1..n] X[i, j]

subject to
  PSD: X >=_psd 0
  Trace: sum[i in 1..n] X[i, i] == 1
  Edge[i in 1..n-1]: X[i, i+1] == 0
  Close: X[1, n] == 0

end

solve ThetaC7 with Clarabel
