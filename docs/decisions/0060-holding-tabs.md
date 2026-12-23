# 0060: Holding tabs on contours

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

A part cut free on its last level can move or be thrown. Tabs keep it joined to the stock.

## Decision

A contour takes `tabs`: a count, a width (5 mm) and a height (1.5 mm) above the bottom of the cut. They are spread evenly round the outline, moved to the nearest straight side with room. Below a tab's top the tool ramps up at 45°, crosses it, and ramps down, still moving along the wall. No room, or a tab as tall as the cut, is refused.

## Options considered

- **45° ramps on straight sides (chosen).** Simple, safe under cutter compensation, and easy to file off.
- **Square tabs with plunges.** Plunging is hard on the cutter and forbidden under compensation.
- **Tabs placed by hand.** Needs picking in the view; can be added later.

## Consequences

Tabs cannot sit on arcs, so a round outline gets none. The stock below the part, if any, also holds it until it is faced off.
