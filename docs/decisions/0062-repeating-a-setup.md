# 0062: Repeating a setup at several work offsets

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Several identical parts are often held at once, each with its own work offset.

## Decision

A setup may list further work offsets (G54 to G59). Posting runs its program at each, part by part, or tool by tool to save tool changes. Before changing offset the spindle stops and the tool goes home; it comes back over the new part before coming down.

The simulation checks one part. Verification splits the read-back program by work offset and compares every part's moves with the one part's plan and simulation. A repeating setup is posted on its own, not joined with other setups. Where the parts sit is not known to CNDT, so it cannot check them against each other; the program's notes say so.

## Options considered

- **Go home between parts (chosen).** Slower, but safe whatever each offset's Z is.
- **Stay at clearance height.** Safe only if every part sits at the same height.
- **A subprogram called per offset.** Shorter programs, but differs per control and complicates the read-back.
- **G54.1 extended offsets.** Differ per control; can be added when a shop needs more than six.

## Consequences

Cutting time estimates are for one part.
