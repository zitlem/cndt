# 0049. Trochoidal slotting

Status: Accepted (by agent; the owner asked on 2026-12-22 for the post-v1.0 list to be built without waiting on decisions)

## Context

A slot wider than the cutter can be cleared with a light side cut and a deep one by circles that advance along it (decision 0031 left this for later).

## Decision

- A pocket operation may be marked `trochoidal`. Its floor must be a slot: two straight sides joined by half circles.
- The end mill is at least half the slot's width, so no core is left, and at least 0.2 mm narrower than it.
- Each level, at most one diameter deep, is entered by a 3° helix in one round end, then full anticlockwise circles (climb milling) advance to the other end.
- The advance per circle is a tenth of the diameter unless given, from 0.05 mm to a quarter of the diameter.
- Feed and speed are the tool's own; chip thinning is not applied.
- No finishing allowance or rest machining with it.

## Consequences

- The back half of each circle cuts air.
- A depth of one diameter needs a tool with that much flute; the library's flute length, when given, is what verification checks.
- File format version 41.
