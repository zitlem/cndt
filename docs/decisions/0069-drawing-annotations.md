# 0069: Dimensions, notes, hole callouts and section views

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

A drawing without dimensions cannot be made from.

## Decision

- Annotations are stored with the drawing: an overall width or height of a view, the distance between two parallel flat faces, the diameter of a round face, a hole callout, and a free note.
- Dimensions name faces, never coordinates, so they follow the design. A name that no longer resolves is reported on the drawing's notes and left off.
- A hole callout reads the hole feature that made the face: diameter, depth or THRU, counterbore and thread.
- A section view cuts the part square to X, Y or Z at a chosen place, shows what is left and hatches the cut at 45°. It goes in a third column.
- Values are in the document's units. The diameter, depth and counterbore signs are drawn as lines, since the single-line font has no such characters.

## Options considered

- **Associative annotations by face name (chosen).**
- **Free points picked on the sheet.** Simple, but a dimension would keep its old value after a design change.

## Consequences

No tolerances, datums or surface finish symbols yet. Dimensions are placed automatically and cannot be dragged.
