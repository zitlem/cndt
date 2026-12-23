# 0055: Inches for display, entry and posting

## Context

Rule 10 of the architecture keeps every length in millimetres and makes inch
a display and post-output setting. Neither existed.

## Decision

- The document holds `length_units` (schema 47), changed with the undoable
  command `document.set_units`. Nothing stored changes when it does.
- The UI converts at its edges. An expression typed for a length in an inch
  project is stored as `in(…)`, so it keeps its meaning if the units change.
- A post declares its unit words in `[units]` and writes them with `{units}`.
  An inch project posts with every coordinate and feed converted (one more
  decimal for coordinates, two more for feeds). Siemens uses G700, which
  converts feeds too; G70 does not.
- A post is refused for inches if it lacks either, or has a unit word or a
  non-zero length written into a line. `{mm:0.01}` writes a post's own length
  in the units in use. Refusing is safer than inch numbers under G21.
- Inch programs say in their header that the control, work offsets and tool
  offsets must be in inches.

- Any length may name its unit, whatever the project shows: `10mm`, `1in`,
  `1"`, `1/4in`, `1 1/4"`. A fraction without a unit stays a division.

## Consequences

- Metric output is unchanged.
- Verification reads inch programs back and compares them as before.
- Messages, reports and setup sheets produced by the core stay metric.
- Not run on any machine.
