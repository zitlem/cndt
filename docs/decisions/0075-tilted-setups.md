# 0075: Indexed setups at any angle (3+2)

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Sides were reachable only as quarter turns, or any angle about one axis. A trunnion or a 5-axis head reaches any direction.

## Decision

A setup may be tilted: the part turns C about Z, then tilts A about X, the order of a table-on-table trunnion (C on A). It is planned on the turned part as a side setup is, with its own work offset at the turned part's front-left top corner. With `table`, the program sends the tool home and turns A and C itself. A face can be turned to the spindle: the app asks for its angles and stores the numbers.

`generic-trunnion` describes such a machine. The `fanuc-5axis` and `haas-5axis` posts write `G0 A..` and `G0 C..`; the three-axis posts still refuse.

## Options considered

- **Angles with a work offset per orientation (chosen).** No controller kinematics needed; what every indexer can do.
- **Tilted work plane (G68.2) or tool centre point control.** Carries one offset to every angle, but needs the machine's pivot data and differs per control.

## Consequences

The operator sets a work offset for each tilted setup. Other table arrangements (B on C, tilting heads) need their own angle solutions.
