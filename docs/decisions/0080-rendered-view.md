# 0080: Rendered view

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

People want to see what a part looks like made.

## Decision

A view setting in the UI: a material look (or the one matching the stock material) with a studio environment (Three.js `RoomEnvironment`, MIT, already a dependency), filmic tone mapping and a soft shadow, without edges, grid or axes. Appearance only: it is not saved and does not reach the model.

## Consequences

Not a ray tracer. One material for the whole part, no per-face finishes, no image export. Looks are chosen by eye. The shadow is faint on the dark theme.
