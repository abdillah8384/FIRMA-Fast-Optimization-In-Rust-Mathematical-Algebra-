// FIRMA Example 04 — Semidefinite Programming (SDP) with Symmetric PSD Matrix Cone (X >=_psd 0)
// Solved by Clarabel (compiled into FIRMA; its PSD cone uses the shipped OpenBLAS)
model MaxCutSDP

params
  n = 3
  C[1..3, 1..3] = [[0, -1, -1],
                   [-1, 0, -1],
                   [-1, -1, 0]]

vars
  X[1..3, 1..3] symmetric

minimize TraceObj:
  trace(C * X)

subject to
  PSD_Cone: X >=_psd 0
  Diag1:    X[1, 1] == 1
  Diag2:    X[2, 2] == 1
  Diag3:    X[3, 3] == 1

end

solve MaxCutSDP with Clarabel

// Charts (Charts & Graphs tab in FIRMA Studio, or firmac run --plots charts.html)
plot heatmap X[i, j] over j by i { title: "Optimal matrix X" }
