// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Icon shapes on a 20 by 20 grid, drawn with the stroke the stylesheet sets
// on every svg. Add a shape here rather than writing svg in a feature file.

export const icons = {
  close: '<path d="M5 5l10 10M15 5L5 15" />',
  eye: '<path d="M2 10s3-5 8-5 8 5 8 5-3 5-8 5-8-5-8-5z" /><circle cx="10" cy="10" r="2" />',
} as const;

export type IconName = keyof typeof icons;

/** The svg markup for a named icon. Decorative: the button carries the name. */
export function iconSvg(name: IconName): string {
  return `<svg aria-hidden="true" viewBox="0 0 20 20">${icons[name]}</svg>`;
}
