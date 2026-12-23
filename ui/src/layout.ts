// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The window's layout: workspaces, ribbon tabs and menus, the File menu,
// the view buttons, layers and the browser.

import { element } from "./dom";
import type { Layer, ViewName, Viewer } from "./viewer";

/** Which workspace is showing: modelling, or programming the machine. */
export let workspace: "design" | "manufacture" = "design";

/** Which ribbon tab is showing. */
export let activeTab = "solid";

export function showTab(tab: string): void {
  activeTab = tab;
  for (const button of globalThis.document.querySelectorAll<HTMLButtonElement>(".ribbon-tab")) {
    button.classList.toggle("active", button.dataset["tab"] === tab);
    button.setAttribute("aria-selected", String(button.dataset["tab"] === tab));
  }
  for (const pane of globalThis.document.querySelectorAll<HTMLElement>(".ribbon-pane")) {
    pane.hidden = pane.dataset["pane"] !== tab;
  }
}

function showWorkspace(next: "design" | "manufacture"): void {
  workspace = next;
  element<HTMLSelectElement>("workspace").value = next;
  globalThis.document.body.dataset["workspace"] = next;
  for (const tab of globalThis.document.querySelectorAll<HTMLButtonElement>(".ribbon-tab[data-workspace]")) {
    tab.hidden = tab.dataset["workspace"] !== next;
  }
  for (const node of globalThis.document.querySelectorAll<HTMLElement>(".tree [data-workspace]")) {
    node.hidden = node.dataset["workspace"] !== next;
  }
  if (activeTab !== "sketch") showTab(next === "design" ? "solid" : "milling");
  // Programming wants the setups in view; modelling, the sketches.
  const sketches = element("sketch-list").closest("details");
  const setups = element("setup-list").closest("details");
  if (sketches) sketches.open = next === "design";
  if (setups) setups.open = next === "manufacture";
}

/** Opens a small menu under `anchor`; any click elsewhere closes it. */
export function popup(anchor: HTMLElement, items: { label: string; title: string; run: () => void; disabled: boolean }[]): void {
  globalThis.document.querySelector(".popup-menu")?.remove();
  const menu = globalThis.document.createElement("div");
  menu.className = "menu popup-menu";
  menu.setAttribute("role", "menu");
  for (const item of items) {
    const button = globalThis.document.createElement("button");
    button.type = "button";
    button.setAttribute("role", "menuitem");
    button.textContent = item.label;
    button.title = item.title;
    button.disabled = item.disabled;
    button.addEventListener("click", () => {
      menu.remove();
      item.run();
    });
    menu.append(button);
  }
  const rect = anchor.getBoundingClientRect();
  menu.style.left = `${rect.left}px`;
  menu.style.top = `${rect.bottom + 4}px`;
  globalThis.document.body.append(menu);
  const close = (event: PointerEvent) => {
    if (!menu.contains(event.target as Node) && event.target !== anchor) {
      menu.remove();
      globalThis.document.removeEventListener("pointerdown", close);
    }
  };
  globalThis.document.addEventListener("pointerdown", close);
}

// The File menu.
const fileButton = element<HTMLButtonElement>("file-menu-button");

const fileMenu = element<HTMLDivElement>("file-menu");

const wire = element<HTMLButtonElement>("nav-wire");

// The browser: docked beside the view, floating over it, or hidden.
const stage = element("stage");

const dock = element<HTMLButtonElement>("browser-dock");

/** Wires this part of the page up; called once, from main.ts. */
export function initLayout(viewer: Viewer): void {
  element<HTMLSelectElement>("workspace").addEventListener("change", (event) => {
    const value = (event.target as HTMLSelectElement).value;
    showWorkspace(value === "manufacture" ? "manufacture" : "design");
  });
  for (const tab of globalThis.document.querySelectorAll<HTMLButtonElement>(".ribbon-tab")) {
    tab.addEventListener("click", () => showTab(tab.dataset["tab"] ?? "solid"));
  }
  showWorkspace("design");
  // A group's label opens a menu of everything in the group, by name.
  for (const group of globalThis.document.querySelectorAll<HTMLElement>(".ribbon-group")) {
    const label = group.querySelector<HTMLButtonElement>(".ribbon-label");
    if (!label) continue;
    label.addEventListener("click", () => {
      const tools = [...group.querySelectorAll<HTMLButtonElement>(".ribbon-buttons > button, .ribbon-buttons .tool, .ribbon-buttons .chip")];
      const unique = [...new Set(tools)];
      popup(
        label,
        unique.map((tool) => ({
          label: tool.querySelector("span")?.textContent?.trim() || tool.textContent?.trim() || "",
          title: tool.title,
          disabled: tool.disabled,
          run: () => tool.click(),
        })),
      );
    });
  }
  fileButton.addEventListener("click", () => {
    fileMenu.hidden = !fileMenu.hidden;
    fileButton.setAttribute("aria-expanded", String(!fileMenu.hidden));
  });
  fileMenu.addEventListener("click", () => {
    fileMenu.hidden = true;
    fileButton.setAttribute("aria-expanded", "false");
  });
  globalThis.document.addEventListener("pointerdown", (event) => {
    const target = event.target as Node;
    if (!fileMenu.hidden && !fileMenu.contains(target) && !fileButton.contains(target)) {
      fileMenu.hidden = true;
      fileButton.setAttribute("aria-expanded", "false");
    }
  });
  element("quick-save").addEventListener("click", () => element("save").click());
  element("insert-step").addEventListener("click", () => element("import-step").click());
  // Views and display.
  for (const button of globalThis.document.querySelectorAll<HTMLButtonElement>("[data-view]")) {
    button.addEventListener("click", () => viewer.look(button.dataset["view"] as ViewName));
  }
  element("nav-fit").addEventListener("click", () => element("fit").click());
  wire.addEventListener("click", () => {
    const on = wire.getAttribute("aria-pressed") !== "true";
    wire.setAttribute("aria-pressed", String(on));
    viewer.setWireframe(on);
  });
  // Layers: the eyes in the browser and the grid button.
  for (const eye of globalThis.document.querySelectorAll<HTMLButtonElement>("[data-layer]")) {
    eye.addEventListener("click", (event) => {
      // An eye inside a tree heading must not fold the heading.
      event.preventDefault();
      event.stopPropagation();
      const layer = eye.dataset["layer"] as Layer;
      const on = !viewer.isShown(layer);
      viewer.setLayer(layer, on);
      eye.setAttribute("aria-pressed", String(on));
    });
  }
  dock.addEventListener("click", () => {
    const floating = stage.classList.toggle("browser-floating");
    dock.setAttribute("aria-pressed", String(!floating));
  });
  element("browser-hide").addEventListener("click", () => {
    stage.classList.add("browser-hidden");
    element("browser-show").hidden = false;
  });
  element("browser-show").addEventListener("click", () => {
    stage.classList.remove("browser-hidden");
    element("browser-show").hidden = true;
  });
}
