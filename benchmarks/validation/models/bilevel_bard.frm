// Linear bilevel program (Bard 1998, Example 5.1.1 form): the leader chooses x, the follower
// minimizes y over a polyhedron that depends on x. FIRMA replaces the follower by its KKT
// conditions with big-M complementarity, giving a MILP
model BardBilevel

vars
  x in [0, 10]

follower Low sees x
  vars
    y >= 0
  minimize
    y
  subject to
    C1: -x - y <= -3 dual d1
    C2: -2 * x + y <= 0 dual d2
    C3: 2 * x + y <= 12 dual d3
    C4: 3 * x - 2 * y <= 4 dual d4
end

minimize Upper:
  x - 4 * Low.y

end

solve BardBilevel with HiGHS
