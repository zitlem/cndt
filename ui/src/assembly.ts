// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What the assembly panel sends (decision 0072). Pure: no DOM
// (ui/tests/assembly.test.mjs). The engine checks everything again.

/** A component's six placement numbers, as typed; empty is 0. */
export function placeArgs(component: number, typed: string[]): Record<string, number> | null {
  const names = ["x", "y", "z", "rx", "ry", "rz"];
  const args: Record<string, number> = { component };
  for (const [i, name] of names.entries()) {
    const text = (typed[i] ?? "").trim().replace(",", ".");
    const value = text === "" ? 0 : Number(text);
    if (!Number.isFinite(value)) return null;
    if (value !== 0) args[name] = value;
  }
  return args;
}
