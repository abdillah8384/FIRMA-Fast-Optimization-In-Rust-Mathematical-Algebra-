# Runs the FIRMA / GAMS / JuMP benchmarks of the paper; results go to benchmarks\results.
#   powershell -ExecutionPolicy Bypass -File reproduce.ps1 [-Gams C:\GAMS\37\gams.exe] [-Julia julia]
param([string]$Gams = "gams", [string]$Julia = "julia")
$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $MyInvocation.MyCommand.Path
$env:GAMS_EXE = $Gams

function Invoke-Step($dir, $script, $extra) {
    Push-Location (Join-Path $root "benchmarks\$dir")
    try { & python -u $script @extra } finally { Pop-Location }
    if ($LASTEXITCODE -ne 0) { throw "$dir\$script failed" }
}

Invoke-Step "opf"      "run_benchmarks.py" @("--gams", $Gams, "--julia", $Julia)
Invoke-Step "nlp"      "run_nlp.py"        @("--gams", $Gams, "--julia", $Julia)
# JuMP's legacy nonlinear interface (@NLobjective, @NLconstraint) on the same five problems
Invoke-Step "nlp"      "run_nlp.py"        @("--tools", "jump", "--julia", $Julia, "--out", "..\results\nlp_jump_legacy.csv",
                                             "--problems", "rastrigin_nl,rosenbrock_nl,styblinski_nl,dixonprice_nl,lvcr_nl")
# COPS problems (non-separable): all three systems, and JuMP's legacy interface
foreach ($pn in @(@("chain", "2500,25000,62500"), @("rocket", "2500,25000,50000"), @("camshape", "200,400,800"))) {
    Invoke-Step "nlp"  "run_nlp.py"        @("--gams", $Gams, "--julia", $Julia, "--problems", $pn[0], "--sizes", $pn[1],
                                             "--out", "..\results\nlp_cops.csv")
    Invoke-Step "nlp"  "run_nlp.py"        @("--tools", "jump", "--julia", $Julia, "--problems", "$($pn[0])_nl",
                                             "--sizes", $pn[1], "--out", "..\results\nlp_cops.csv")
}
# FIRMA with the decomposition switched off and with other block sizes
Invoke-Step "nlp"      "run_firma_settings.py" @()
# correctness checks of the conic, stochastic and bilevel features (needs SciPy)
Invoke-Step "validation" "validate.py"     @()
Invoke-Step "lqcp"     "run_lqcp.py"       @()
Invoke-Step "facility" "run_fl.py"         @("--gams", $Gams, "--julia", $Julia)

# JuMP cold start: starting Julia and loading the packages
$t = Measure-Command { & $Julia --project=(Join-Path $root "benchmarks\jump") -e "using JuMP, Ipopt" }
"jump_cold_start_s,$([math]::Round($t.TotalSeconds, 2))" | Out-File (Join-Path $root "benchmarks\results\jump_cold_start.csv") -Encoding ascii

