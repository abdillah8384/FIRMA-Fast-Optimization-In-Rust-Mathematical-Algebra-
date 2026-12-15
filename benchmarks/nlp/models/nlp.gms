* Large-scale nonconvex NLP test functions in GAMS (same functions, bounds and start points as
* the .frm and JuMP files), solved with the IPOPT link of the GAMS distribution.
*
*   gams nlp.gms --problem=rastrigin --n=100000 --out=DIR
*
* Writes DIR/gams_<problem>_<n>.txt with model status, objective, generation and solver time.
$if not set problem $set problem rastrigin
$if not set n       $set n 1000
$if not set out     $set out .
$set sense minimizing
$eval nm1 %n%-1

* labels 0..n first, so that the order of the sets t (0..n) and i (1..n) agree
Set tall / 0*%n% /;
Set i(tall) / 1*%n% /;
Variable x(i), f;
Equation obj;

$ifthen.p %problem% == rastrigin
x.lo(i) = -5.12;  x.up(i) = 5.12;  x.l(i) = 1.5 + sin(ord(i));
obj..  f =e= 10*card(i) + sum(i, sqr(x(i)) - 10*cos(2*pi*x(i)));
Model m / obj /;
$elseif.p %problem% == rosenbrock
x.l(i) = 0.5;
obj..  f =e= sum(i$(ord(i) < card(i)), 100*sqr(x(i+1) - sqr(x(i))) + sqr(1 - x(i)));
Model m / obj /;
$elseif.p %problem% == styblinski
x.lo(i) = -5;  x.up(i) = 5;  x.l(i) = sin(ord(i));
obj..  f =e= 0.5*sum(i, power(x(i), 4) - 16*sqr(x(i)) + 5*x(i));
Model m / obj /;
$elseif.p %problem% == dixonprice
x.l(i) = 1 + 0.5*sin(ord(i));
obj..  f =e= sqr(x('1') - 1) + sum(i$(ord(i) > 1), ord(i)*sqr(2*sqr(x(i)) - x(i-1)));
Model m / obj /;
$elseif.p %problem% == lvcr
x.l(i) = 0.4 + 1.6*cos(pi*ord(i));
Equation trigexp(i);
obj..  f =e= sum(i$(ord(i) < card(i)), 100*sqr(sqr(x(i)) - x(i+1)) + sqr(x(i) - 1));
trigexp(i)$(ord(i) <= card(i) - 2)..
   3*power(x(i+1), 3) + 2*x(i+2) - 5 + sin(x(i+1) - x(i+2))*sin(x(i+1) + x(i+2))
   + 4*x(i+1) - x(i)*exp(x(i) - x(i+1)) - 3 =e= 0;
Model m / obj, trigexp /;
$elseif.p %problem% == chain
* hanging chain (COPS 3.0), n intervals
Alias (tall, t);
Scalar L / 4 /, a / 1 /, b / 3 /, hh, tmin / 0.25 /;
hh = 1/%n%;
Parameter tau(t);  tau(t) = (ord(t) - 1)/%n%;
Variable u(t), x1(t), x2(t), x3(t);
u.l(t)  = 4*(b - a)*(tau(t) - tmin);
x1.l(t) = 4*(b - a)*tau(t)*(0.5*tau(t) - tmin) + a;
x2.l(t) = x1.l(t)*u.l(t);
x3.l(t) = 4*(b - a)*(tau(t) - tmin);
Equation e1(t), e2(t), e3(t), bc1, bc2, bc3, bc4, bc5;
obj..  f =e= x2('%n%');
e1(t)$(ord(t) < card(t))..  x1(t+1) =e= x1(t) + 0.5*hh*(u(t) + u(t+1));
e2(t)$(ord(t) < card(t))..  x2(t+1) =e= x2(t) + 0.5*hh*(x1(t)*sqrt(1 + sqr(u(t))) + x1(t+1)*sqrt(1 + sqr(u(t+1))));
e3(t)$(ord(t) < card(t))..  x3(t+1) =e= x3(t) + 0.5*hh*(sqrt(1 + sqr(u(t))) + sqrt(1 + sqr(u(t+1))));
bc1..  x1('0') =e= a;
bc2..  x1('%n%') =e= b;
bc3..  x2('0') =e= 0;
bc4..  x3('0') =e= 0;
bc5..  x3('%n%') =e= L;
Model m / obj, e1, e2, e3, bc1, bc2, bc3, bc4, bc5 /;
$elseif.p %problem% == camshape
* cam shape (COPS 3.0), n radii; GAMS has no ranged rows, so each range is two rows
$set sense maximizing
Scalar Rv / 1 /, Rmax / 2 /, Rmin / 1 /, alpha / 1.5 /, dth, cs;
dth = 2*pi/(5*(%n% + 1));  cs = cos(dth);
x.lo(i) = Rmin;  x.up(i) = Rmax;  x.l(i) = (Rmin + Rmax)/2;
Equation convex(i), ed1, ed2, ed3, ed4, curvlo(i), curvhi(i), cl1, cl2, cr1, cr2;
obj..  f =e= (pi*Rv/card(i))*sum(i, x(i));
convex(i)$(ord(i) > 1 and ord(i) < card(i))..  -x(i-1)*x(i) - x(i)*x(i+1) + 2*x(i-1)*x(i+1)*cs =l= 0;
ed1..  -Rmin*x('1') - x('1')*x('2') + 2*Rmin*x('2')*cs =l= 0;
ed2..  -sqr(Rmin) - Rmin*x('1') + 2*Rmin*x('1')*cs =l= 0;
ed3..  -x('%nm1%')*x('%n%') - x('%n%')*Rmax + 2*x('%nm1%')*Rmax*cs =l= 0;
ed4..  -2*Rmax*x('%n%') + 2*sqr(x('%n%'))*cs =l= 0;
curvlo(i)$(ord(i) < card(i))..  x(i+1) - x(i) =g= -alpha*dth;
curvhi(i)$(ord(i) < card(i))..  x(i+1) - x(i) =l= alpha*dth;
cl1..  x('1') - Rmin =g= -alpha*dth;
cl2..  x('1') - Rmin =l= alpha*dth;
cr1..  Rmax - x('%n%') =g= -alpha*dth;
cr2..  Rmax - x('%n%') =l= alpha*dth;
Model m / obj, convex, ed1, ed2, ed3, ed4, curvlo, curvhi, cl1, cl2, cr1, cr2 /;
$elseif.p %problem% == rocket
* Goddard rocket (COPS 3.0), n intervals, free final time
$set sense maximizing
Alias (tall, t);
Scalar h0 / 1 /, v0 / 0 /, m0 / 1 /, g0 / 1 /, Tc / 3.5 /, hc / 500 /, vc / 620 /, mc / 0.6 /, c, mf, Dc, Tmax;
c = 0.5*sqrt(g0*h0);  mf = mc*m0;  Dc = 0.5*vc*m0/g0;  Tmax = Tc*g0*m0;
Parameter tau(t);  tau(t) = (ord(t) - 1)/%n%;
Variable hh(t), v(t), ms(t), thr(t), step;
hh.lo(t) = h0;  hh.l(t) = 1;
v.lo(t) = v0;   v.l(t) = tau(t)*(1 - tau(t));
ms.lo(t) = mf;  ms.up(t) = m0;  ms.l(t) = (mf - m0)*tau(t) + m0;
thr.lo(t) = 0;  thr.up(t) = Tmax; thr.l(t) = Tmax/2;
step.lo = 0;    step.l = 1/%n%;
Equation hdot(t), vdot(t), mdot(t), ic1, ic2, ic3, fc;
obj..  f =e= hh('%n%');
hdot(t)$(ord(t) > 1)..  hh(t) =e= hh(t-1) + 0.5*step*(v(t) + v(t-1));
vdot(t)$(ord(t) > 1)..  v(t) =e= v(t-1) + 0.5*step*(
     (thr(t) - Dc*sqr(v(t))*exp(-hc*(hh(t) - h0)/h0) - ms(t)*g0*sqr(h0/hh(t)))/ms(t)
   + (thr(t-1) - Dc*sqr(v(t-1))*exp(-hc*(hh(t-1) - h0)/h0) - ms(t-1)*g0*sqr(h0/hh(t-1)))/ms(t-1));
mdot(t)$(ord(t) > 1)..  ms(t) =e= ms(t-1) - 0.5*step*(thr(t) + thr(t-1))/c;
ic1..  hh('0') =e= h0;
ic2..  v('0') =e= v0;
ic3..  ms('0') =e= m0;
fc..   ms('%n%') =e= mf;
Model m / obj, hdot, vdot, mdot, ic1, ic2, ic3, fc /;
$else.p
$abort unknown problem %problem%
$endif.p

option nlp = ipopt, limrow = 0, limcol = 0, solprint = off;
m.optfile = 1;
m.holdfixed = 0;
Solve m using nlp %sense% f;
file res / "%out%/gams_%problem%_%n%.txt" /;
put res; put "status ", m.modelstat:0:0 / "objective ", f.l:0:12 / "gentime ", m.resgen:0:4 / "soltime ", m.resusd:0:4 / "iterations ", m.iterusd:0:0 /;
putclose;
