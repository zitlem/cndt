// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Which fields of the Surface form each kind of surface takes.

const fields: Record<string, string[]> = {
  extrude: ["sketch", "distance"],
  revolve: ["sketch", "angle"],
  loft: ["sketches"],
  patch: ["sketch"],
  trim: ["sketch", "surface", "keep_inside"],
  stitch: ["surfaces"],
  thicken: ["surface", "thickness"],
};

export const surfaceTypes = Object.keys(fields);

/** Whether a surface of this `type` takes the argument `key`. */
export function surfaceTakes(type: string, key: string): boolean {
  return fields[type]?.includes(key) ?? false;
}
