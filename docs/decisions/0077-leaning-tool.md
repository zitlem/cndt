# 0077: Leaning tool: simulation, swarf and tilted surfacing

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Five-axis work leans the tool. The height-map simulation cannot follow that, and nothing tilted may be posted without a check.

## Decision

- **Simulation.** The stock box as cubes (0.75 mm, coarser on large parts), the part marked in them from its mesh. The tool is cylinders along its own axis: flutes (flat or ball), shank, holder. A rapid into stock, a shank or holder touching stock, or cutting a cube whose neighbours are all part, is a problem. The height-map simulation refuses a leaning program.
- **Format.** `ToolAxis {direction}` and `ToolAxisOff`; moves are of the tool's tip.
- **Operations.** Swarf: one full-depth pass along a flat wall leaning back from vertical, the side of a flat end mill on it. Tilted surfacing: parallel or patterned ball-end passes (0052, 0070) with the tool leaned a fixed angle towards +Y, the ball's centre unmoved, so the cut surface is the same.
- **Posting.** Only posts with tool-centre-point words (`G43.4` Fanuc, `G234` Haas, in the 5-axis posts): X Y Z are the tip in part coordinates with A and C. The tool returns upright (A0 C0) before those words are cancelled. The G-code is read back and every tip position, axis and feed compared.

## Options considered

- **Cubes (chosen).** Any tool angle, simple to trust, coarse.
- **Tri-dexels with swept volumes.** Finer and much more work.

## Consequences

Checks are only as fine as the cubes: a gouge shallower than a cube or two is not seen, and the report says the size used. Machine parts (table, head) are not checked. No drilling cycles in a leaning setup. Nothing has run on a five-axis machine.
