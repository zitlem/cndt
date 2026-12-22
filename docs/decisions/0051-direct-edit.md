# 0051. Direct edit: press/pull and delete faces

Status: Accepted (by agent; the owner asked on 2026-12-22 for the post-v1.0 list to be built without waiting on decisions)

## Context

The roadmap lists direct edit without saying what it holds. These two are what is most needed on imported solids, which have no sketches to change.

## Decision

- Both are features in the timeline, not changes to earlier ones.
- **Press/pull** moves one flat face along its outward normal: the prism it sweeps is joined to the part or cut from it. The moved face keeps its name, so what refers to it follows it; the sides are named for the faces beside them.
- **Delete faces** removes faces and extends their neighbours to close the gap (OpenCascade defeaturing), such as to remove a hole, a boss or a fillet.
- A result that is empty, in pieces or not a valid solid fails the feature with a reason.

## Consequences

- Press/pull does not tilt neighbouring faces: a sloped neighbour leaves a step.
- Curved faces cannot be moved.
- Like shell, they act on the first body only.
- File format version 43.
