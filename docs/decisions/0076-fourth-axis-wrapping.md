# 0076: Wrapping round a fourth axis

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Text and marks are engraved round cylinders held on an A axis.

## Decision

- A wrap setup is a cylinder of a given radius about the A axis. Its operations are engravings (0065) of sketches read flat: sketch X runs along the axis, sketch Y round the surface. X0 is the sketch's X0; Y0 on the axis; Z0 on the surface.
- The toolpath is planned flat, with `WrapOn {radius}` and `WrapOff`. Posts turn Y into degrees of A and feed in inverse time (`G93`), so the surface speed is as set. Only the 5-axis posts have the words.
- Before posting, the flat path is checked: every rapid is above the surface and no cut is deeper than asked. The G-code is read back and compared move by move.

## Options considered

- **Flat paths wrapped by the post (chosen).** Straight lines stay exact on the cylinder.
- **The control's cylindrical interpolation (G7.1).** Varies by control and option.

## Consequences

Engraving only. The part's solid is not simulated: the check knows a cylinder of the given radius, not what the part does to it.
