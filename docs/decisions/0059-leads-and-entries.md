# 0059: Lead-in, lead-out and entry styles

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Contours always led in square to the wall and plunged; pockets always ramped. A finish often wants to meet the wall along an arc, and material and cutter decide how to get down.

## Decision

Contour and pocket operations take `lead` (line or arc), `lead_size` and `entry` (auto, plunge, ramp, helix). Left out, the toolpath is unchanged.

- An arc lead is a quarter circle of the given radius (by default half the cutter) meeting the wall on its tangent, after a straight line that compensation can start on.
- Every lead is checked against the cutter path and refused if it would cut into the part or past the wall.
- A contour's ramp descends along the wall at 3° or less, then goes once round at depth. Its helix is in the air at the entry point.
- A pocket may helix (only where the whole circle stays clear of the walls), ramp, or plunge; plunging notes that the end mill must cut on its end.
- Trochoidal, adaptive and rest pockets, and slots milled along their centreline, keep their own entries and refuse these settings.

## Options considered

- **Settings on the two wall-finishing operations (chosen).** Surfacing, roughing and drilling have entries that follow from their method.
- **Free lead angle and overlap.** More to get wrong; can be added later.

## Consequences

Overlap past the start point is not offered. A helix in a pocket narrower than about four cutter radii is refused.
