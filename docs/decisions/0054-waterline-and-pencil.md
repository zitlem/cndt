# 0054. Waterline and pencil passes

Status: Accepted (by agent; the owner asked on 2026-12-22 for these passes to be built)

## Context

Parallel passes (0052) finish shallow surfaces well, steep walls coarsely, and leave material in inside corners narrower than their ball.

## Decision

- `waterline`: a ball end mill follows the level lines of the tool-tip height field, the part on the right (climb), at levels a tenth of the cutter apart (at most a quarter). Every straight move is checked against the field.
- `pencil`: the smallest ball by default, along the lines where that field turns upward by 30 degrees or more, over the part.
- Both are refused unless 3D roughing or surfacing comes before them in the setup, since they plunge to their starting points.
- Passes are linked at the safe height.

## Consequences

- Pencil lines follow the sample grid, so they can be jagged and in several pieces.
- Waterline also traces flat regions' edges; there is no choice of slope range or boundary.
- Each pass plunges at half feed; where roughing could not reach, the plunge meets more material.
- File format version 46.
