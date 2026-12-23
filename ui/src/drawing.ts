// SPDX-License-Identifier: AGPL-3.0-or-later
//
// A drawing sheet's lines as SVG path data (decision 0068). Pure: no DOM
// (ui/tests/drawing.test.mjs).

export type LineStyle = "visible" | "hidden" | "thin" | "center" | "border";

export interface Sheet {
  width: number;
  height: number;
  scale: number;
  items: { style: LineStyle; points: [number, number][] }[];
  notes: string[];
}

/** One path for each line style present, with Y turned down for SVG. */
export function sheetPaths(sheet: Sheet): { style: LineStyle; d: string }[] {
  const by = new Map<LineStyle, string[]>();
  const n = (value: number): string => String(Number(value.toFixed(3)));
  for (const item of sheet.items) {
    const d = item.points.map(([x, y], i) => `${i === 0 ? "M" : "L"}${n(x)} ${n(sheet.height - y)}`).join("");
    const list = by.get(item.style);
    if (list) list.push(d);
    else by.set(item.style, [d]);
  }
  return [...by].map(([style, parts]) => ({ style, d: parts.join("") }));
}
