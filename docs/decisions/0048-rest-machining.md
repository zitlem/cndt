# 0048. Rest machining

Status: Accepted (by agent; the owner asked on 2026-12-22 for the post-v1.0 list to be built without waiting on decisions)

## Context

A pocket cut with a large end mill leaves material where that cutter cannot reach: sharp or tight corners and narrow spots.

## Decision

- A pocket operation may be marked `rest`. It cuts only what the earlier pocket on the same floor, in the same setup, left. Without that earlier operation it is refused; so is a floor already milled as a slot.
- The cutter is smaller than the previous one: named, or the largest end mill that is.
- The material left is found from the previous cutter's outermost path (the floor's outline offset inward by its radius `R`). A point of the small cutter's path (radius `r`) cuts something only when it is further than `R - r` from that path. No 2D boolean library is needed.
- The small cutter follows its own offset loops nearer the wall than `R`, keeping only those stretches, innermost first. Each stretch begins where the cutter lies wholly in cleared space, so it is fed straight down there, a quarter of its diameter per level.
- Refused: a previous path that is not one loop, and a loop with no cleared stretch to start in.

## Consequences

- An offset loop that would split into several loops is skipped, so deep narrow spots are cut by the loop on the wall alone.
- It is 2.5D: it does not look at stock left by anything but that pocket.
- File format version 40.
