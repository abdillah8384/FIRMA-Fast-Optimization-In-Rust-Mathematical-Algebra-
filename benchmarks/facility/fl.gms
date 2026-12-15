* Capacitated facility location benchmark (same model as fl.frm and fl.jl)
*   gams fl.gms --dir=INSTANCE [--solve=1]   (data.gms written by generate.py)
$if not set dir $abort "use --dir=<instance folder>"
$if not set solve $set solve 0
$include "%dir%/data.gms"

Parameter cost(w,c);
cost(w,c) = sqrt(sqr(xw(w) - xc(c)) + sqr(yw(w) - yc(c)));

Binary Variable open(w);
Positive Variable serve(w,c);
Variable z;
Equations obj, meet(c), capacity(w);
obj..         z =e= sum(w, fixed(w)*open(w)) + sum((w,c), cost(w,c)*serve(w,c));
meet(c)..     sum(w, serve(w,c)) =e= demand(c);
capacity(w).. sum(c, serve(w,c)) =l= cap(w)*open(w);

Model fl / all /;
option limrow = 0, limcol = 0, solprint = off, optcr = 1e-6, mip = cbc;
$ifthen %solve% == 0
fl.justScrDir = 1;
$endif
Solve fl using mip minimizing z;
$ifthen %solve% == 1
file res / "%dir%/gams_fl.txt" /;
put res; put "status ", fl.modelstat:0:0 / "objective ", z.l:0:8 / "gentime ", fl.resgen:0:4 / "soltime ", fl.resusd:0:4 /;
putclose;
$endif
