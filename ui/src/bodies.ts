// SPDX-License-Identifier: AGPL-3.0-or-later
// Several bodies (decision 0036): the choices the panels offer.

/** A body as the state lists it, named by the feature that made it. */
export type BodyInfo = { feature: number; name: string; volume: number };

/** What the extrude panel offers: the first body (""), a new one, or a later one. */
export function extrudeBodyChoices(bodies: BodyInfo[]): string[] {
  return ["", "new", ...bodies.slice(1).map((b) => String(b.feature))];
}

/** The arguments of `feature.combine`, or why the choice cannot be one. */
export function combineArgs(
  target: string,
  tools: number[],
  operation: string,
  keep: boolean,
): { target: number; tools: number[]; operation: string; keep_tools: boolean } | "target" | "tools" {
  if (target === "") return "target";
  const others = tools.filter((t) => t !== Number(target));
  if (others.length === 0) return "tools";
  return { target: Number(target), tools: others, operation, keep_tools: keep };
}
