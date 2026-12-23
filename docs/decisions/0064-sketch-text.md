# 0064: Sketch text in a single-line font

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

Parts are engraved with names and numbers. That needs letters made of single strokes, not outlines.

## Decision

A sketch holds text entities: an anchor point, the string, a capital height and an angle. The strokes come from the Hershey Roman Simplex font, vendored as data for ASCII 32 to 126 (its underscore drawn for CNDT). Text is never part of a profile, so it changes no solid. Other characters are refused.

## Options considered

- **Hershey Roman Simplex (chosen).** Single-line, decades of use in plotting and engraving, free for any purpose with its acknowledgement (see NOTICE).
- **An outline font.** Would engrave each letter's edge twice.
- **A font crate.** A dependency for a few kilobytes of data.

## Consequences

No accented letters or symbols such as Ø yet. Text is not trimmed, offset, mirrored or patterned.
