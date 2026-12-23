# 0061: Stock materials and cutting data

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Speeds and feeds were typed per tool. Changing the stock from aluminium to steel meant editing every one.

## Decision

A built-in table gives each material a surface speed for carbide and for high speed steel and a chip load as a fraction of the diameter. `cam.apply_material` writes rpm and feed into one tool or all of them, capped at the spindle's top speed (10000 rpm unless given), and records the material. Tools gain an optional flute count.

The values are ordinary numbers in the tools afterwards: they show in the library, can be edited, and undo restores the old ones.

## Options considered

- **Write the values into the tools (chosen).** Planning and posting stay as they are.
- **Work them out at planning time.** A tool's figures would not be what the program uses, which hides what will run.
- **A user-editable material file.** Worth adding later; a shop can already edit each tool.

## Consequences

A tool added after applying a material keeps its typed values until applied again. The table is a starting point, not cutter data.
