# 0041: Mill, turn and mill-turn together, with backplot and conversion

- **Status:** Accepted (the owner, 2026-11-30)
- **Date:** 2026-11-30

## Context

Decision 0003 put turning second and mill-turn last, and decision 0039 kept turning out of v1.0. The owner has a Mazak HCN-5000, a Mazak lathe and a Mazak Integrex, and asked for all three kinds of machine, for backplotting any G-code, for converting programs between machines, and for converting G-code to Mazatrol.

## Decision

- **Mill, turning and mill-turn are developed together.** None waits behind 3D milling or wire EDM. This replaces the process order in decision 0003 and the turning part of decision 0039; cloud sync stays out.
- **Backplot** opens outside G-code programs, for all three kinds of machine.
- **Conversion** of programs from one machine or post to another is in scope.
- **G-code to Mazatrol** is in scope, producing every kind of unit, not only manual program units. This is the owner's decision to use a proprietary file format (legal rule 2). Where knowledge of the format may come from is a separate question (decision 0043).

## Options considered

- **Keep the order of 0039.** Milling proven first, shops with lathes wait. The owner chose otherwise.
- **Manual program units only.** Faithful to the moves and much simpler, but not editable at the control as units.

## Consequences

- The toolpath format, machine definitions and any program reader must not assume milling.
- Much more to verify while no program has yet cut a part. The Phase 2 and 3 exit gates are unchanged and everything new is unverified.
- Not every G-code program has an equivalent in units or on another machine. A conversion says what it could not convert, with the line, and never guesses.
