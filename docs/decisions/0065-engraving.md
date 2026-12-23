# 0065: Engraving operation

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Names, numbers and marks are cut with the tip of a V-bit or small ball mill.

## Decision

An engrave operation follows every non-construction curve and every text of one sketch at a depth (0.2 mm unless given) below the sketch's plane, with the tool's centre on the line. The sketch must be flat to the spindle. The tool is the first chamfer mill, else ball mill, unless one is named.

Because the depth is measured from the sketch, the surface there must already be machined: unfaced stock over a top sketch is refused, and a sketch below the top needs a pocket or 3D operation before it. The tool rapids only above the stock and feeds down.

## Options considered

- **A sketch as the source (chosen).** Lines and text are drawn where they are wanted.
- **Picking edges of the part.** Would cover edge marking only.
- **Filling letter outlines (V-carving).** A different method; not offered.

## Consequences

Verification reports the engraving as cutting below the model, which it does, by the depth. Splines and ellipses are followed as short straight moves.
