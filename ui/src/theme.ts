// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The light and dark theme: the system's, until one is chosen.

import { element } from "./dom";
import { ui as text } from "./strings";
import type { Viewer } from "./viewer";

// Theme: follows the system until a choice is made in the app bar, which
// this computer remembers.
type ThemeChoice = "system" | "light" | "dark";

const THEME_KEY = "cndt.theme";

const systemLight = globalThis.matchMedia?.("(prefers-color-scheme: light)");

function savedTheme(): ThemeChoice {
  try {
    const value = globalThis.localStorage?.getItem(THEME_KEY);
    return value === "light" || value === "dark" ? value : "system";
  } catch {
    return "system";
  }
}

let themeChoice: ThemeChoice = savedTheme();
let viewer: Viewer;

function applyTheme(): void {
  const root = globalThis.document.documentElement;
  if (themeChoice === "system") delete root.dataset.theme;
  else root.dataset.theme = themeChoice;
  const light = themeChoice === "light" || (themeChoice === "system" && systemLight?.matches === true);
  viewer.setTheme(light ? "light" : "dark");
  const next: Record<ThemeChoice, ThemeChoice> = { system: "light", light: "dark", dark: "system" };
  const button = element("theme");
  button.title = text.themeTitle(text.themeNames[themeChoice], text.themeNames[next[themeChoice]]);
  button.setAttribute("aria-label", button.title);
}

/** Wires this part of the page up; called once, from main.ts. */
export function initTheme(view: Viewer): void {
  viewer = view;
  element("theme").addEventListener("click", () => {
    const next: Record<ThemeChoice, ThemeChoice> = { system: "light", light: "dark", dark: "system" };
    themeChoice = next[themeChoice];
    try {
      if (themeChoice === "system") globalThis.localStorage?.removeItem(THEME_KEY);
      else globalThis.localStorage?.setItem(THEME_KEY, themeChoice);
    } catch {
      // Not remembered; the choice still applies now.
    }
    applyTheme();
  });
  systemLight?.addEventListener("change", applyTheme);
  applyTheme();
}
