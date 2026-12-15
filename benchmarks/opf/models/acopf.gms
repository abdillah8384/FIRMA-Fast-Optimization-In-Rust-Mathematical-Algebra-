* AC optimal power flow benchmark (same model as acopf.frm and acopf.jl)
* gams acopf.gms --case=DIR    (DIR holds data.gms written by generate.py)
$if not set case $abort "use --case=<instance folder>"
$include "%case%/data.gms"
Scalar deg2rad / 0.017453292519943295 /;

Variables Pg(g), Qg(g), Vm(b), Va(b), Pf(l), Qf(l), Pt(l), Qt(l), cost;
Pg.lo(g) = Pmin(g);  Pg.up(g) = Pmax(g);  Pg.l(g) = Pg0(g);
Qg.lo(g) = Qmin(g);  Qg.up(g) = Qmax(g);  Qg.l(g) = Qg0(g);
Vm.lo(b) = Vmin(b);  Vm.up(b) = Vmax(b);  Vm.l(b) = Vm0(b);
Va.l(b) = Va0(b);

Equations obj, flowpf(l,i,j), flowqf(l,i,j), flowpt(l,i,j), flowqt(l,i,j),
          pbal(b), qbal(b), sflim(l), stlim(l), anglo(l,i,j), anghi(l,i,j), refang(b);
obj..  cost =e= sum(g, c2(g)*sqr(Pg(g)) + c1(g)*Pg(g) + c0(g));
flowpf(line(l,i,j))..  Pf(l) =e= Gff(l)*sqr(Vm(i)) + Vm(i)*Vm(j)*(Gft(l)*cos(Va(i) - Va(j)) + Bft(l)*sin(Va(i) - Va(j)));
flowqf(line(l,i,j))..  Qf(l) =e= -Bff(l)*sqr(Vm(i)) + Vm(i)*Vm(j)*(Gft(l)*sin(Va(i) - Va(j)) - Bft(l)*cos(Va(i) - Va(j)));
flowpt(line(l,i,j))..  Pt(l) =e= Gtt(l)*sqr(Vm(j)) + Vm(j)*Vm(i)*(Gtf(l)*cos(Va(j) - Va(i)) + Btf(l)*sin(Va(j) - Va(i)));
flowqt(line(l,i,j))..  Qt(l) =e= -Btt(l)*sqr(Vm(j)) + Vm(j)*Vm(i)*(Gtf(l)*sin(Va(j) - Va(i)) - Btf(l)*cos(Va(j) - Va(i)));
pbal(b)..  (sum(gb(g,b), Pg(g)) - Pd(b) - gs(b)*sqr(Vm(b)))/baseMVA =e= sum(line(l,b,j), Pf(l)) + sum(line(l,i,b), Pt(l));
qbal(b)..  (sum(gb(g,b), Qg(g)) - Qd(b) + bs(b)*sqr(Vm(b)))/baseMVA =e= sum(line(l,b,j), Qf(l)) + sum(line(l,i,b), Qt(l));
sflim(l)$(rate(l) > 0)..  sqr(Pf(l)) + sqr(Qf(l)) =l= sqr(rate(l)/baseMVA);
stlim(l)$(rate(l) > 0)..  sqr(Pt(l)) + sqr(Qt(l)) =l= sqr(rate(l)/baseMVA);
anglo(line(l,i,j))$(angmin(l) > -360)..  Va(i) - Va(j) =g= angmin(l)*deg2rad;
anghi(line(l,i,j))$(angmax(l) < 360)..   Va(i) - Va(j) =l= angmax(l)*deg2rad;
refang(ref)..  Va(ref) =e= Va0(ref);

Model acopf / all /;
option nlp = ipopt, limrow = 0, limcol = 0, solprint = off;
$if set nosolve acopf.justScrDir = 1;
$if set optfile acopf.optfile = 1;
Solve acopf using nlp minimizing cost;
$if set nosolve $exit
file res / "%case%/gams_acopf.txt" /;
put res; put "status ", acopf.modelstat:0:0 / "objective ", cost.l:0:8 / "gentime ", acopf.resgen:0:4 / "soltime ", acopf.resusd:0:4 /;
putclose;
