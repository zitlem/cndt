# 0068: Drawing sheets

- **Status:** Accepted (by agent: the parity plan asks for it and delegates the choice)
- **Date:** 2026-12-23

## Context

A shop wants a dimensioned drawing of the part it is making.

## Decision

- A new layer 3 crate, `drawing`, turns the part and the document's drawing settings into a sheet: third-angle front, top and right views, an isometric view, and a title block.
- Hidden lines come from OpenCascade's exact hidden line removal (`HLRBRep_Algo`, library TKHLR), behind the kernel trait.
- A sheet is only lines, in millimetres; text is drawn with the single-line font (0064). One sheet writes to SVG (shown in the app), PDF 1.4 and DXF R12, with no dates or identifiers, so the same part gives the same bytes.
- Only the settings are stored; views are recomputed, so a drawing cannot be out of date.

## Options considered

- **Lines only, text as strokes (chosen).** No fonts to embed, no PDF library, identical outputs.
- **A PDF library and real fonts.** Selectable text, at the cost of a dependency and a font to license.
- **Drawings stored as separate 2D entities.** Editable by hand, but go stale when the part changes.

## Consequences

Text in the PDF cannot be searched. One sheet per project for now. Only the first body is drawn.
