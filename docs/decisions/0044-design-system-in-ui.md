# 0044: Design system lives in the frontend

- **Status:** Accepted (by the agent; it changes no architecture rule and adds no dependency)
- **Date:** 2026-12-03

## Context

The interface is TypeScript and CSS (decision 0004), and architecture rules 4 and 5 keep all UI above L6. Colours were spread over `style.css` in three token blocks, with no spacing, type, elevation, size or motion scales. Nothing stopped a colour literal from landing in a feature file.

## Decision

Design tokens live in `ui/src/theme/tokens.css`, dark and light, and nowhere else. Reusable controls will go in `ui/src/widgets/` and read tokens only. `cargo xtask design`, part of `cargo xtask ci`, fails on a colour literal outside the token file. Canvas code reads tokens with `getComputedStyle`.

## Options considered

- **Rust `theme`, `widgets` and `icons` crates.** Rejected: they would put UI below L6 and break rules 4 and 5.
- **Tokens in `style.css` as before.** Rejected: no single place, and no way to enforce it.

## Consequences

Restyling is one file. Size, raw-element and accessible-name guards follow as widgets are carved out of `main.ts`, because enforcing them today would fail on existing code. Snapshot tests, coverage gates and other new CI checks need the owner's choice and are not part of this record.
