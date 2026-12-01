# 0039: What stays out of v1.0: turning and cloud sync

- **Status:** Accepted (by agent: on 2026-11-30 the owner asked it to make this decision for them)
- **Date:** 2026-11-30
- **Partly superseded by:** [0041](0041-turning-mill-turn-and-backplot.md) (turning is no longer held back)

## Context

Two open decisions affect what v1.0 contains and whether the file format must change for it.

## Decision

- **Turning comes after v1.0**, as Phase 5 of the specification's roadmap. v1.0 is milling.
- **No cloud sync or collaboration.** Projects are local files that users sync or version with their own tools. Nothing in the file format is reserved for a service.
- **Order of work after v1.0**, following the roadmap: Phase 4 (thread milling, rest machining, adaptive clearing, trochoidal slotting, Siemens post, sweep, loft, direct edit), Phase 5 turning, Phase 6 3D milling, Phase 7 wire EDM, Phase 8 expansion (multi-axis, web CAD, assemblies, plugins).
- Building a later phase before the Phase 2 and 3 exit gates is allowed when the owner asks for it. It does not pass either gate, and everything built stays unverified.

## Options considered

- **Turning in v1.0.** Doubles the verification surface before any milling program has cut a part.
- **A sync service.** Needs servers and an operator, which a project that can never be sold or closed should not depend on.

## Consequences

v1.0 is reachable once milling is proven. Shops with lathes wait.
