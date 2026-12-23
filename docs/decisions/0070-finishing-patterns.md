# 0070: Spiral, radial, scallop and morph finishing

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Parallel passes leave steep walls rough and do not suit round parts.

## Decision

A surfacing operation takes a pattern. Each is only a set of paths seen from the spindle; the ball is dropped onto the same sampled part along them, in the same depth levels, so none cuts deeper than parallel passes (0052).

- Spiral: one Archimedean spiral from the middle of the part.
- Radial: spokes from the middle, the stepover measured at their far ends.
- Scallop: rings a constant distance apart measured over the surface, from the part's box inward, found as level lines of the distance from the edge on a grid.
- Morph: passes interpolated between two curves of a sketch that lies flat to the spindle.

The tool lifts to the safe height between paths.

## Options considered

- **Paths in plan, then drop (chosen).** One safety argument for every pattern.
- **Offsetting on the B-rep surface.** Exact scallop, far harder, with its own gouge checks.

## Consequences

The scallop spacing is approximate (the grid's steps bias it by a few percent). Lifting between paths costs time; linking moves can be added later.
