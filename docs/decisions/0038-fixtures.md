# 0038: Fixtures are solids placed in a setup

- **Status:** Accepted (by agent: on 2026-11-30 the owner asked it to make this decision for them)
- **Date:** 2026-11-30

## Context

Only a vise is checked (decision 0020). Clamps and fixture plates are not, and decision 0020 left them to the owner.

## Decision

A setup may hold a list of **fixtures** beside the vise. Each is a named box or upright cylinder (clamp, step block, plate), or later an imported STEP solid, placed in the setup's program coordinates.

- The simulation treats a fixture like a vise jaw: any part of the tool, shank or holder entering it is a **fixture** problem that blocks posting without the override.
- The first slice is boxes and cylinders entered by numbers. STEP fixtures and a shared fixture library in a plain-text file come after.
- Fixtures that turn with the B table (tombstones) wait for the machine's measured table position.

## Options considered

- **STEP solids and a library first.** Exact, but needs placement tools before it protects anyone.
- **Boxes and cylinders first (chosen).** Covers strap clamps and plates with a few numbers, on the existing height map.

## Consequences

Real clamps are approximated; the user must enter shapes at least as large as the real ones, and the setup sheet lists them. Checks are only added, never relaxed. Setups without fixtures stay byte-identical.

## As built (TODO D9)

- `cam.add_fixture` and `cam.remove_fixture`. A fixture is given by the middle of its outline and the program Z of its top, and is solid from there down, which covers an overhanging clamp arm conservatively.
- Each tool position is checked against the true outline, not the height map, so a fixture beyond the simulated grid is still checked.
- Not checked, as for the vise: tool changes and returns home, which are not moves of the program.
- The interface has no fields for fixtures yet.
