// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The recently opened projects (decision 0025): per-user state, never part of a
// document. Kept free of the page so it can be tested on its own
// (ui/tests/recent.test.mjs).

export const MAX_RECENT = 10;

/** The list with `path` first: distinct, at most ten, newest first. */
export function addRecent(list: string[], path: string): string[] {
  return [path, ...list.filter((other) => other !== path)].slice(0, MAX_RECENT);
}

/** Reads the stored list; anything that is not a list of paths is dropped. */
export function parseRecent(stored: string | null | undefined): string[] {
  try {
    const value: unknown = JSON.parse(stored ?? "[]");
    if (!Array.isArray(value)) return [];
    const paths = value.filter((v): v is string => typeof v === "string" && v !== "");
    return [...new Set(paths)].slice(0, MAX_RECENT);
  } catch {
    return [];
  }
}
