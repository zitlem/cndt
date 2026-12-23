# 0078: Surface bodies

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Some shapes are built from surfaces and only then made solid.

## Decision

- One feature type, `surface`, with what it does: extrude, revolve, loft (from a sketch's one open chain or closed outline), patch (a closed outline's flat face), trim (by an outline seen along its sketch's normal), stitch, thicken.
- A surface is shown and measured like a reference mesh (0018). It is not part of the solid and nothing machines it. Thickening it, or stitching a closed set, joins a solid to the part.
- Trim, stitch and thicken use up the surfaces they take. Surfaces are named by the feature that made them.
- One command, `feature.surface`, rather than seven.

## Options considered

- **Surfaces beside the part (chosen).** Nothing that expects a solid has to change.
- **Surface bodies as ordinary bodies.** Volume, export, CAM and drawings would all need to handle them.

## Consequences

No editing of a surface feature yet (delete and add again), no STEP export of surfaces, no picking a surface's faces or edges. Patches are flat only. Thickened solids' faces are named by number, which an earlier change can renumber.
