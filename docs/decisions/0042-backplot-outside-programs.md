# 0042: Backplot of outside G-code programs

- **Status:** Accepted (the owner, 2026-11-30)
- **Date:** 2026-11-30

## Context

Today a backplot draws only G-code CNDT has just posted, through the read-back reader in `post`. That reader is part of a safety check (docs/safety.md): it is strict on purpose and refuses what it does not know. Decision 0041 asks for outside programs from mills, lathes and mill-turn machines, with loops, macros and subprograms.

## Decision

- **A new crate `gcode` (L3)** interprets a program as a control would and yields the neutral toolpath, with the source line of every move. It depends only on `geom` and `cam-core`.
- **The read-back reader stays as it is.** The new interpreter is not used by any safety check.
- **A macro call that cannot be decided** (a condition on a value only the machine holds, as in probing macros) is skipped and noted; the caller goes on with the position and common variables forgotten, taken to return as usual. Outside a macro call, and at an alarm, the drawing ends there.
- **Dialects are data and explicit.** The user picks the control and machine kind; the interpreter does not guess a diameter or radius X, or a G-code system.
- **Nothing is invented.** What only the machine knows (reference positions, probe results, system variables, unset offsets) is not drawn and is listed with its line. An unknown code is listed too, and the drawing is marked incomplete.
- **Order of slices:** Mazak milling EIA; lathe EIA (Z-X view, canned turning and threading cycles); Integrex (turning and milling modes, C, Y and B, tilted planes, two spindles and turrets).
- **The toolpath format grows** what lathes need (spindle selection, constant surface speed, feed per revolution, channels with waits), none of it specific to one process.
- Playback shows the tool position and highlights the line.

## Options considered

- **Loosen the read-back reader.** One reader less, but it would weaken a safety check.
- **Run the MACH1 JavaScript interpreter in the interface.** Quicker, but breaks the one-API and deterministic-core rules.

## Consequences

Conversion between machines (a later record) builds on this reader. Two G-code readers exist and are tested separately.
