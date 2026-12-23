# 0079: Sheet metal

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Brackets and boxes are cut flat and folded.

## Decision

- One feature holds the blank (a sketch: a straight-line outline with round holes), thickness, inside radius, K-factor and a list of folds.
- **Flange:** a wall added on an outline edge. **Bend:** what lies beyond a construction line folds; the smaller side moves and the line is the middle of the bend.
- Bend allowance is `angle × (radius + k × thickness)`, K 0.44 unless given.
- The flat pattern and the solid come from one layout; the flat pattern is written as DXF with the outline on layer `OUTLINE`, holes as true circles, and bend middles on layer `BEND`.

## Options considered

- **Folds as a list on the blank (chosen).** Faces need no lasting names.
- **Flanges on picked faces of the solid.** Needs sheet-aware face naming.

## Consequences

No flange on a flange, no corner reliefs or mitres, no holes in folded walls, no arcs in the outline, no unfolding of imported solids. The K-factor depends on material and tooling: check it with a test bend.
