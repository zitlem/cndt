// SPDX-License-Identifier: AGPL-3.0-or-later
//
// How materials look in the rendered view (decision 0080). Appearance only:
// nothing here reaches the model, the toolpaths or the file. The colours are
// chosen by eye, not measured.

export type Look = { color: number; metalness: number; roughness: number };

export const LOOKS = {
  aluminium: { color: 0xd8dade, metalness: 1, roughness: 0.38 },
  brass: { color: 0xd9b35c, metalness: 1, roughness: 0.28 },
  steel: { color: 0x9a9ea3, metalness: 1, roughness: 0.42 },
  stainless: { color: 0xbfc2c4, metalness: 1, roughness: 0.22 },
  titanium: { color: 0x9c9690, metalness: 1, roughness: 0.45 },
  copper: { color: 0xd08a62, metalness: 1, roughness: 0.3 },
  plastic: { color: 0x3a78c2, metalness: 0, roughness: 0.45 },
  black: { color: 0x202224, metalness: 0, roughness: 0.55 },
  wood: { color: 0xb88a57, metalness: 0, roughness: 0.75 },
} satisfies Record<string, Look>;

export type LookName = keyof typeof LOOKS;

/** The look that goes with a stock material (decision 0061), if the project
 * has one; aluminium otherwise. */
export function lookFor(material: string | undefined): LookName {
  if (!material) return "aluminium";
  if (material.startsWith("stainless")) return "stainless";
  if (material.includes("steel")) return "steel";
  if (material.startsWith("brass") || material.startsWith("bronze")) return "brass";
  if (material.startsWith("titanium")) return "titanium";
  if (material.startsWith("copper")) return "copper";
  if (material.startsWith("wood")) return "wood";
  const plastics = ["acetal", "plastic", "nylon", "acrylic", "polycarbonate"];
  if (plastics.some((p) => material.startsWith(p))) return "plastic";
  return "aluminium";
}
