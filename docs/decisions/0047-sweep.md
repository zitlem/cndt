# 0047: Sweep along a sketch path

- **Status:** Accepted (by agent: the owner listed it in the roadmap, decision 0039, and asked for the list to be worked through)
- **Date:** 2026-12-22

## Context

The specification's Phase 4 has sweep (TODO L6).

## Decision

- `feature.sweep` carries the one closed outline of a sketch (openings allowed) along the lines and arcs of a second sketch, joining or cutting the first body.
- The path is one open chain with tangent joints, starting on the outline's plane. Construction geometry is left out. A bend with a radius no larger than the outline's reach from the path's start is refused, since it would fold into itself; this is stricter than necessary for an outline off to the outside of the bend.
- OpenCascade `BRepOffsetAPI_MakePipe`. Sides are named after the outline's curves (one name for all the faces a curve sweeps), ends after the outline.
- File schema version 39.

## Consequences

No splines or full circles as paths, no twist or guide. No panel in the app yet: by command or API.
