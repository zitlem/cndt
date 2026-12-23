# 0063: Sketch polygon and ellipse

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

The sketcher had no regular polygon and no ellipse.

## Decision

- A polygon is not a new entity. `sketch.add_polygon` draws lines round a construction circle, with every corner on the circle and every side equal, so it stays regular while it moves, turns or is resized by the circle's radius.
- An ellipse is a new entity: a centre point, a point at the end of one semi-axis, and the length of the other. It is exact in the solid (OpenCascade's ellipse), can be a profile, and takes a radius dimension for the second semi-axis; the first is dimensioned as a distance between its two points.
- Mirroring and patterning copy it. Trimming and offsetting an ellipse, and constraining a curve to touch it, are not offered. DXF export writes it as 256 short lines.

## Options considered

- **A true entity (chosen).** Exact geometry, editable as an ellipse.
- **A closed spline through sampled points.** No new entity, but approximate, and moving any point stops it being an ellipse.

## Consequences

Walls made from an ellipse are elliptical edges; toolpaths follow them as short straight moves (within 0.001 mm).
