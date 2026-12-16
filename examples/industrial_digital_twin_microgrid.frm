// FIRMA v0.3.0 Industrial Digital Twin Example — Microgrid Real-Time Economic Dispatch
//
// Try with:
//   firmac twin-sim examples/industrial_digital_twin_microgrid.frm --param demand_mw --nominal 85 --noise 4.0 --steps 12
//   firmac robust   examples/industrial_digital_twin_microgrid.frm --set budgeted --delta 0.05 --gamma 2.0
//   firmac robust   examples/industrial_digital_twin_microgrid.frm --set ellipsoidal --delta 0.08 --radius 1.5
//   firmac hpc-manifest examples/industrial_digital_twin_microgrid.frm --backend slurm --nodes 4 --cpus 16

model IndustrialMicrogridTwin

params
  demand_mw = 85.0    // Live SCADA / Digital Twin load telemetry (MW)
  solar_mw  = 18.0    // Live PV inverter telemetry (MW)
  reserve   = 10.0    // Spinning reserve requirement (MW)

vars
  p_gas   >= 10, <= 90
  p_chp   >= 0,  <= 60
  p_batt  >= -20, <= 20
  p_grid  >= 0,  <= 50

minimize OperatingCost: 42 * p_gas + 35 * p_chp + 5 * p_batt + 68 * p_grid

subject to
  PowerBalance: p_gas + p_chp + p_batt + p_grid + solar_mw >= demand_mw
  ReserveCap:   p_gas + p_chp <= 150 - reserve
  GridImport:   p_grid <= 45

end

solve IndustrialMicrogridTwin
