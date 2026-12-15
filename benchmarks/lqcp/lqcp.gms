* Linear-quadratic boundary control problem (lqcp), the same model as lqcp_N.frm and lqcp.jl
*   gams lqcp.gms --N=500
* The model is generated but not solved (justScrDir): the benchmark measures generation time.
$if not set N $set N 100
$eval Nm1 %N%-1
$eval Nm2 %N%-2
Set i 'time steps' / 0*%N% /, j 'space points' / 0*%N% /;
Scalar n / %N% /, dx, T / 1.58 /, dt, h2, a / 0.001 /;
dx = 1/n;  dt = T/n;  h2 = sqr(dx);
Parameter yt(j);  yt(j) = 0.5*(1 - sqr((ord(j) - 1)*dx));

Positive Variables y(i,j), u(i);
Variable cost;
y.up(i,j) = 1;  u.up(i) = 1;

Equations obj, pde(i,j), init(j), left(i), right(i);
obj..  cost =e= 0.25*dx*(sqr(y('%N%','0') - yt('0')) + 2*sum(j$(ord(j) > 1 and ord(j) < card(j)), sqr(y('%N%',j) - yt(j)))
                         + sqr(y('%N%','%N%') - yt('%N%')))
              + 0.25*a*dt*(2*sum(i$(ord(i) > 1 and ord(i) < card(i)), sqr(u(i))) + sqr(u('%N%')));
pde(i,j)$(ord(i) < card(i) and ord(j) > 1 and ord(j) < card(j))..
       (y(i+1,j) - y(i,j))/dt =e= 0.5*(y(i,j-1) - 2*y(i,j) + y(i,j+1) + y(i+1,j-1) - 2*y(i+1,j) + y(i+1,j+1))/h2;
init(j)..  y('0',j) =e= 0;
left(i)..  y(i,'2') - 4*y(i,'1') + 3*y(i,'0') =e= 0;
right(i)$(ord(i) > 1)..  (y(i,'%Nm2%') - 4*y(i,'%Nm1%') + 3*y(i,'%N%'))/(2*dx) =e= u(i) - y(i,'%N%');

Model lqcp / all /;
lqcp.justScrDir = 1;
option qcp = ipopt, limrow = 0, limcol = 0, solprint = off;
Solve lqcp using qcp minimizing cost;
