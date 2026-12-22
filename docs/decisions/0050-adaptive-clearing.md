# 0050. Adaptive clearing

Status: Accepted (by agent; the owner asked on 2026-12-22 for the post-v1.0 list to be built without waiting on decisions)

## Context

Offset loops take a much wider cut in a corner than along a side. Holding the width taken steady allows a deep cut without overloading the tool.

## Decision

- A pocket operation may be marked `adaptive`; `step` is the width to take, 0.15 of the diameter by default, from 0.1 mm to 0.3 of it.
- The stock is a grid with cells a 24th of the cutter's radius. The centre moves in whole-cell steps; each is the one whose newly covered material is nearest the target, no more than 1.15 of it, with the material to the right of travel (climb milling).
- A run ends when no step fits. The next starts in cleared space, at the nearest point from which a run of some length follows; only when none does, the climb rule is dropped.
- Each level, at most one diameter deep: a 3° helix where there is most room, the runs, then one lap round the wall. Runs are linked over the top, at rapid.
- Refused: a path that is not one loop, a floor with an island, no room for the helix, or a pocket the runs and the lap do not clear.
- No trigonometry or floating-point search decides the path, so it is the same on every platform.

## Consequences

- The width is held to the grid's resolution: it can reach about 1.4 times the target for a short stretch (tested on rectangles; 2.5 times before the band along the wall was counted). It is not a guarantee on tool load.
- Feed and speed are the tool's own; chip thinning is not applied.
- A large pocket with a small cutter is refused (4 million grid points).
- File format version 42.
