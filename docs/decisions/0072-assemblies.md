# 0072: Components, joints and interference

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

A shop checks that the parts it makes go together.

## Decision

- A component places one or more bodies of the design: turned about X, Y and Z, then moved. Several components may place the same body. The design and CAM are unchanged by placement.
- A joint ties a child to a parent: rigid, revolute or slider. A moving joint's axis is a named face of the parent: a round face's axis, or a flat face's normal. A value and optional limits say how far it is turned or slid. A child has one joint, and joints make no loops.
- Interference is the volume two components share (their boolean common); less than 0.001 mm³ is touching.
- The app can show the assembly in place of the design.

## Options considered

- **Placements of bodies in one project (chosen).** No new file kind; what the plan asks.
- **Linked part files.** Needed for large shared assemblies; a later decision.
- **A constraint solver for mates.** Far larger; joint trees cover the usual checks.

## Consequences

No closed linkages, gears or mates between faces. Each component is placed from its designed position.
