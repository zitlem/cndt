# 0043: Where knowledge of the Mazatrol format may come from

- **Status:** Accepted (the owner, 2026-11-30: independent route, as a clean room)
- **Date:** 2026-11-30

## Context

The owner approved writing Mazatrol programs (decision 0041). The owner's MACH1 repository already reads and writes them, but its `docs/publishing.md` says the format tables (`lib/schema.json` and the editor built on them) were worked out by running SolutionWare's MazEdit in an emulator and comparing its output, and its source comments refer to addresses inside that program. CNDT's first legal rule is independent implementation: never decompile, disassemble or copy from a commercial product.

## Decision

CNDT takes **nothing** from MACH1's Mazatrol tables or the code built on them. The format is worked out in a clean room:

- **Admitted sources:** Mazak's manuals (facts only, no text or figures copied), what the owner sees on their own controls, and program files saved by those controls, above all pairs that differ in one value changed at the control.
- **Excluded:** MACH1's Mazatrol code, tables and documents; MazEdit and any other third-party Mazatrol software, and files it wrote.
- **Who may do the work:** only someone, or an agent session, that has read nothing excluded. A session starts fresh and is told what it may not open. The session that wrote this record read the start of MACH1's Mazatrol reader and tables, so it writes no format notes or Mazatrol code.
- **The owner** wrote MACH1, so passes on only files and observations from the controls and references to Mazak manuals, never anything recalled from MACH1.
- **Records:** format notes go in `docs/mazatrol/`, each fact with the file pair, screen or manual page that shows it, and a row in `docs/provenance.md`. Shop programs themselves are not committed.

## Options considered

- **Independent derivation (chosen).** Slower, and needs the owner to save sample files on the machines.
- **Written permission from SolutionWare** covering what MACH1 learned. Would need a lawyer's reading and a change to the legal rule.
- **Port MACH1's tables.** Fastest, and against the legal rule as it stands.

## Consequences

A clean room lowers the legal risk and does not remove it; a lawyer can say whether it is enough. Mazatrol output comes after backplot. A control works out its own cutter paths from units, so a converted program cannot be checked move for move against the G-code, and must be checked on the control.
