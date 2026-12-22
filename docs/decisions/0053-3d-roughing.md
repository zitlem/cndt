# 0053. 3D roughing in parallel passes

Status: Accepted (by agent; the owner asked on 2026-12-22 for 3D roughing to be built)

## Context

0052 finishes a surface but nothing clears the stock above it first.

## Decision

- A `rough` operation: a flat end mill in passes along X over the part's box, back and forth, by levels from the stock's top down.
- Heights come from the same samples as 0052. The tip stays above everything within the cutter's radius plus the allowance (0.5 mm by default), and the allowance higher.
- Passes are 0.4 of the cutter apart (at most 0.75); a level is half the cutter (at most one).
- Each stretch is entered by ramping to and fro along it at 5 degrees, never by plunging. Stretches under 0.5 mm are left.

## Consequences

- The first pass of a level can be a full-width slot.
- Cutting alternates between climb and conventional.
- Passes go past the part's box by the cutter's radius and the allowance; stock further out is left.
- Steep walls are left in steps a level high.
- File format version 45.
