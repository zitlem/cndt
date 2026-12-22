# 0036: Several bodies in one part, and combining them

- **Status:** Accepted (by agent: on 2026-11-30 the owner asked it to make this decision for them)
- **Date:** 2026-11-30

## Context

The model has one solid body, so boolean combine (TODO A4, a v1.0 item in the specification) has nothing to combine. A body is also what fixtures, inserts and later turning stock need to be told apart.

## Decision

A part holds an ordered list of **bodies**. Each body is named by the feature that created it, so the name survives edits (rule 10, decision 0012).

- A feature that adds material (extrude, revolve, import) says `new body`, or which body it joins. A feature that removes material says which bodies it cuts. A file that says nothing means what it means today: the one body.
- **Combine** is a feature with one target body, one or more tool bodies and an operation: join, cut or intersect. Tool bodies are consumed unless it says to keep them. A result that is empty or falls apart into separate solids is a readable failure.
- A CAM setup names the one body it machines; with one body it is chosen by itself. Other bodies are ignored by planning and simulation, and the verification report says so.

This is one part file with several bodies, not assemblies: no components, joints or placement.

Built in slices: (1) the body list and new-body extrude, (2) combine, (3) the setup's body, (4) the interface. Each file format change takes the next version under decision 0009.

## Options considered

- **Combine only at import time.** Small, but useless for designed parts.
- **Full assemblies.** Far more than v1.0 needs; the specification puts them in the last phase.
- **Bodies in one part (chosen).**

## Consequences

Face and edge names must stay unique across bodies. Every place that assumes one solid (kernel calls, CAM planning, projection, thumbnails) has to say which body it means. Single-body files stay byte-identical.

## Slice 1 as built (TODO A4a)

- `Feature::Extrude` has an optional `body`: `new`, or `body` naming the feature that made one (schema v33). Without it, the first body, as before.
- Holes, blends, shells, revolves, imports, patterns and mirrors still act on the first body only; repeating a feature of a later body fails with a reason.
- Until slice 3, planning refuses a part with several bodies, and STEP, STL and section export do too. The viewport shows the first body until slice 4.

## Slice 2 as built (TODO A4b)

- `feature.combine` names bodies by the features that made them. The result must be exactly one solid. A consumed first body passes its place to the next one.
- A kept tool and the result share the faces' names. Names are looked up within one body, so this does not make a reference ambiguous; it narrows "unique across bodies" above.
- There is no command to edit a combine yet: delete it and add it again.

## Slice 3 as built (TODO A4c)

- `cam.set_setup_body` chooses the body. With several bodies and no choice, planning refuses.
- Setups posted as one program, or simulated on carried stock, must machine the same body.
- The verification report says how many bodies are ignored, including that collisions with them are not checked.

## Slice 4 as built (TODO A4d)

- The browser lists the bodies, the view draws them all (only the first can be picked), Extrude offers a new or a later body, a Combine panel joins them, and each setup chooses its body.
- STEP, STL and section export still refuse a part with several bodies.
