# 0058: Cutter compensation with a wear offset

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

A shop holds a wall's size by adjusting a wear value at the control. That needs `G41`/`G42` in the finish passes. Toolpaths so far are the tool's centre path.

## Decision

The toolpath stays the centre path. A contour, or a pocket's finishing lap, may turn compensation on over a straight lead-in and off over a straight lead-out, writing `G41 D<tool number>` (`G41` alone for Siemens). The control's register holds only the wear: 0 cuts exactly what was simulated, a negative value leaves less material, a positive one more.

- The side is always left (climb milling with a clockwise spindle).
- The neutral format gets `CompensationOn {side, register}` and `CompensationOff`. Validation refuses anything a control could not follow: a rapid, a plunge, a cycle or a tool change while on, or a lead-in that does not move in X and Y.
- A post without `comp_left`, `comp_right` and `comp_off` (GRBL) refuses the program.
- The read-back reads `G40`/`G41`/`G42`, and verification compares which cutting moves are compensated, with which side and register.
- A pocket needs a finishing allowance of at least 0.1 mm, whose length is the lead-in.

## Options considered

- **Centre path with wear values (chosen).** The program is safe with an empty register and the simulation shows what is cut.
- **Programmed edge with the full radius in the register.** An empty or wrong register gouges the wall by the cutter's radius, and the simulation would depend on a number held on the machine.

## Consequences

The simulation shows the nominal size; it does not model a wear value. LinuxCNC takes the value from the tool table's diameter, which must then hold the wear only. The program header says so.
