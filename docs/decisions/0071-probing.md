# 0071: Probing cycles

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

A touch probe finds work offsets and checks sizes on the machine. The measuring moves are made by macros on the control, not by the program.

## Decision

- A probe is a tool kind; its diameter is the stylus ball's. A probe operation measures one named face: a flat face square to X, Y or Z, or the wall of a hole along the spindle. It either writes the setup's work offset or checks within a tolerance.
- The neutral format gets `ProbeOn`, `Probe {feature, action, touch}` and `ProbeOff`. While on, the spindle must be stopped and only protected straight moves are made.
- A post writes probing only if it has a `probe` table of templates. Fanuc and Haas get the Renishaw Inspection Plus calls (`G65 P9832/P9833` on and off, `P9810` protected positioning, `P9811` single surface, `P9814` bore). Other posts refuse.
- The read-back reads those calls, and verification compares what is measured, how and in which order with the plan.
- The simulation treats protected moves as rapids, and follows each measurement's approach to 0.75 mm short of contact: stock in the way is a collision.
- A program that probes cannot be proved out in the air.

## Options considered

- **The controller vendor's documented macros (chosen).** What machines with probes have installed.
- **Raw skip moves (G31) with arithmetic in the program.** No macros needed, but CNDT would own calibration and safety logic on the machine.

## Consequences

The macros' own motion beyond the nominal surface (their overtravel) is not simulated. They must be installed and the probe calibrated; the program's header says so. Bosses, webs and corners are not offered yet. Nothing here has run on a machine.
