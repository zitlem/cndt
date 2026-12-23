# 0066: Draft

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Moulded and cast parts need their walls sloped.

## Decision

A draft feature slopes named faces about the plane of a flat neutral face, by 0.01° to 45°. The pull direction runs from the neutral face into the part, and a positive angle narrows the part going away from it. OpenCascade's `BRepOffsetAPI_DraftAngle` does the work; faces keep their names.

## Options considered

- **A neutral face (chosen).** Names follow the design, and it covers the usual parting face.
- **A neutral plane picked separately with its own pull direction.** More general; can be added later.
- **Draft as an option of extrude.** Only helps walls made by that extrude.

## Consequences

Faces must be flat or round about the pull direction. Drafting after a fillet that blends into the face usually fails, with a reason; draft first.
