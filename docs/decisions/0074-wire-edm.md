# 0074: Wire EDM

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Punches and dies are cut by wire. The path is an outline offset by the wire and spark gap.

## Decision

- A setup may be a wire machine's: the wire's diameter and the spark gap. X0 Y0 is the front-left corner of the part's box.
- A cut follows one outline of a flat face square to the wire: the outside or an opening, offset by the kernel. It leads in square to its longest side, stops with a 3 mm bridge left so the drop-out can be held, and leaves the way it came.
- Every point of the lower path and lead is checked to stay at least the offset from the outline and on the waste side; otherwise the cut is refused.
- A taper (to 30°) puts the upper path at the outline offset by thickness × tan(taper). Four-axis cuts run between the outlines of two faces with the same number of sides and arcs, as short lines.
- The neutral format gets `WireThread`, `WireCut` and `WireUpper`. Wire posts are their own small format; one generic post ships, with U V (and K L) for the upper path. The read-back must return every move and event.

## Options considered

- **Path offset in the program (chosen).** What is checked is what is cut.
- **G41/G42 with offset registers.** Usual on wire machines for trim passes; needs each maker's conventions.

## Consequences

One rough cut only: no trim (skim) passes, cutting conditions, start-hole drilling or automatic tab removal. There is no cutting simulation beyond the path check. The generic post is a starting point, not a machine's post. Nothing has run on a wire machine.
