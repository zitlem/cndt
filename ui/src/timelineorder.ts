// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The order of the timeline: each sketch stands just before the first feature
// that uses it, and sketches nothing uses yet follow the last feature. The
// order is worked out from the model, not stored in it. Kept free of the page
// so it can be tested on its own (ui/tests/timelineorder.test.mjs).

/** One place in the timeline: a sketch (by id) or a feature (by its index). */
export type TimelineItem = { kind: "sketch"; id: number } | { kind: "feature"; index: number };

/**
 * `sketchIds` are the document's sketches; `featureSketches[i]` is the sketch
 * feature `i` is built from, or null when it uses none.
 */
export function timelineOrder(sketchIds: number[], featureSketches: (number | null)[]): TimelineItem[] {
  const sorted = [...sketchIds].sort((a, b) => a - b);
  const placed = new Set<number>();
  const items: TimelineItem[] = [];
  featureSketches.forEach((sketch, index) => {
    if (sketch !== null && sorted.includes(sketch) && !placed.has(sketch)) {
      placed.add(sketch);
      items.push({ kind: "sketch", id: sketch });
    }
    items.push({ kind: "feature", index });
  });
  for (const id of sorted) if (!placed.has(id)) items.push({ kind: "sketch", id });
  return items;
}
