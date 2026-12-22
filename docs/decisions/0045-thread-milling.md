# 0045: Thread milling with a single-point cutter

- **Status:** Accepted (by agent: the owner listed it in the roadmap, decision 0039, and asked for the list to be worked through)
- **Date:** 2026-12-22

## Context

Tapped holes are only rigid-tapped. Thread milling (Phase 4, TODO L1) covers sizes without a tap and does not break a tool in the hole.

## Decision

- A new tool kind, a **single-point thread mill** with its pitch. One tooth fits any diameter of that pitch.
- The hole operation still taps when the library has the tap. **Only without the tap** does it mill the thread, with the largest thread mill of the pitch at least 0.4 mm under the drilled hole. So no existing project changes its program.
- Right-hand internal threads only. Down the middle of the hole, onto the wall on a half circle rising a quarter pitch, one pitch a turn anticlockwise going up (climb milling with a clockwise spindle), off on a half circle. One pass at full depth of thread.
- The programmed feed is the tool centre's: the library feed scaled by (major - tool) / major, so the tooth runs at the library feed.
- A hole drilled less than a quarter pitch past the thread depth is refused.
- The simulation treats the orbit as reaching the tap drill's diameter, as it does a tap: the model has no thread form. **The thread tooth itself is therefore not checked against the part or stock.**
- File schema version 37.

## Options considered

- **Multi-tooth (full-form) cutters.** One turn instead of many, but the planner needs tooth count and form; later.
- **A choice on the hole operation.** Explicit, but changes the file format of every hole operation; "no tap, so mill" is enough to start.

## Consequences

No radial passes, left-hand or external threads yet. Unverified until a thread made this way has been gauged on a real machine; fit is set by the control's radius wear, which CNDT does not output.
