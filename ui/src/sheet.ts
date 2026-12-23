// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What the sheet-metal form offers (decision 0079): every sketch as a blank,
// every outline line for a flange, every construction line for a bend, and
// each sheet's flat pattern. Kept free of the page so it can be tested.

export type SheetSketches = Record<
  string,
  { name: string; sketch: { entities?: Record<string, Entity> } }
>;

type Entity = {
  type: string;
  construction?: boolean;
  start?: number;
  end?: number;
  x?: number;
  y?: number;
};

export type SheetFeature = { id: number; feature: { type: string; name: string; sketch?: number } };

export type Words = {
  blank: (sketch: string) => string;
  flange: (sheet: string, line: string) => string;
  bend: (sheet: string, line: string) => string;
  flat: (sheet: string) => string;
};

/** The choices as `[value, label]`; a value is `what:feature-or-sketch:line`. */
export function sheetChoices(
  features: SheetFeature[],
  sketches: SheetSketches,
  words: Words,
  number: (mm: number) => string,
): [string, string][] {
  const out: [string, string][] = [];
  for (const { id, feature } of features) {
    if (feature.type !== "sheet_metal") continue;
    const entities = sketches[String(feature.sketch)]?.sketch.entities ?? {};
    const at = (point: number) => {
      const p = entities[String(point)];
      return `(${number(p?.x ?? 0)}, ${number(p?.y ?? 0)})`;
    };
    for (const [line, entity] of Object.entries(entities)) {
      if (entity.type !== "line") continue;
      const name = `${at(entity.start ?? 0)} – ${at(entity.end ?? 0)}`;
      if (entity.construction) out.push([`bend:${id}:${line}`, words.bend(feature.name, name)]);
      else out.push([`flange:${id}:${line}`, words.flange(feature.name, name)]);
    }
    out.push([`flat:${id}:0`, words.flat(feature.name)]);
  }
  for (const [id, record] of Object.entries(sketches)) out.push([`blank:${id}:0`, words.blank(record.name)]);
  return out;
}
