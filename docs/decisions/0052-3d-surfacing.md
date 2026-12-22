# 0052. 3D milling, first slice: parallel surfacing with a ball end mill

Status: Accepted (by agent; the owner asked on 2026-12-22 for the post-v1.0 list to be built without waiting on decisions)

## Context

3D milling is a whole process. The smallest useful part of it is finishing a curved or sloped surface from one side.

## Decision

- A `surface` operation: a ball end mill (a new tool kind) in passes along X, back and forth, over the part's box and past it by the cutter's reach, seen from the setup's side.
- The tip's height at each point is found by dropping the ball onto the part's heights sampled 0.1 mm apart. A sample counts as 1.25 spacings nearer than it is, so nothing between samples is cut into; this leaves up to about that much extra on steep faces.
- The passes step down a quarter of the diameter at a time from the stock's top, so no pass takes more than that in depth, whether or not anything roughed the part.
- Passes are linked at the safe height. The stepover is a tenth of the diameter by default, at most a quarter.
- The simulator has the ball's shape.

## Consequences

- No separate roughing, no waterline or pencil passes, no choice of angle or boundary, no scallop-height stepover.
- Cutting alternates between climb and conventional.
- Passes cover the part's box and go past it by the cutter's radius, so its sides are finished down to the lowest surface seen; stock further out is left.
- Features narrower than the sampling can be missed.
- File format version 44.
