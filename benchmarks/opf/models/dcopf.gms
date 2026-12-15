* DC optimal power flow benchmark (same model as dcopf.frm and dcopf.jl)
* gams dcopf.gms --case=DIR    (DIR holds data.gms written by generate.py)
$if not set case $abort "use --case=<instance folder>"
$include "%case%/data.gms"

Variables Pg(g), theta(b), flow(l), cost;
Pg.lo(g) = Pmin(g);  Pg.up(g) = Pmax(g);

Equations obj, balance(b), flowdef(l), limlo(l), limup(l), refang(b);
obj..          cost =e= sum(g, c2(g)*sqr(Pg(g)) + c1(g)*Pg(g) + c0(g));
balance(b)..   sum(gb(g,b), Pg(g)) - sum(line(l,b,j), flow(l)) + sum(line(l,i,b), flow(l)) =e= Pddc(b);
flowdef(l)..   flow(l) =e= bsus(l)*(sum(line(l,i,j), theta(i) - theta(j)) - shift(l));
limlo(l)$(rate(l) > 0)..  flow(l) =g= -rate(l);
limup(l)$(rate(l) > 0)..  flow(l) =l= rate(l);
refang(ref)..  theta(ref) =e= 0;

Model dcopf / all /;
option qcp = ipopt, limrow = 0, limcol = 0, solprint = off;
$if set nosolve dcopf.justScrDir = 1;
$if set optfile dcopf.optfile = 1;
Solve dcopf using qcp minimizing cost;
$if set nosolve $exit
file res / "%case%/gams_dcopf.txt" /;
put res; put "status ", dcopf.modelstat:0:0 / "objective ", cost.l:0:8 / "gentime ", dcopf.resgen:0:4 / "soltime ", dcopf.resusd:0:4 /;
putclose;
