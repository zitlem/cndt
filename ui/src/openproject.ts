// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Opening a project: the recent ones, and a picture before it is opened.

import { request, type ProjectThumbnail } from "./api";
import { element } from "./dom";
import { addRecent, parseRecent } from "./recent";
import { ui as text } from "./strings";

const RECENT_KEY = "cndt.recent";

export function recentProjects(): string[] {
  try {
    return parseRecent(globalThis.localStorage?.getItem(RECENT_KEY));
  } catch {
    return [];
  }
}

export function rememberProject(path: string): void {
  try {
    globalThis.localStorage?.setItem(RECENT_KEY, JSON.stringify(addRecent(recentProjects(), path)));
  } catch {
    // No storage: the list is a convenience, and the project itself is safe.
  }
}

/**
 * Offers the recent projects with their pictures. Resolves to the chosen path,
 * "browse" for the system's file picker, or null to open nothing.
 */
export async function chooseRecent(paths: string[]): Promise<{ path: string } | "browse" | null> {
  const rows = await Promise.all(
    paths.map(async (path) => {
      try {
        const { png_base64 } = await request<ProjectThumbnail>({ method: "project_thumbnail", path });
        return { path, png: png_base64, problem: null };
      } catch (error) {
        return { path, png: null, problem: error instanceof Error ? error.message : String(error) };
      }
    }),
  );
  const panel = element("recent");
  const browse = element<HTMLButtonElement>("recent-browse");
  const cancel = element<HTMLButtonElement>("recent-cancel");
  return new Promise((resolve) => {
    const finish = (answer: { path: string } | "browse" | null): void => {
      panel.hidden = true;
      browse.onclick = null;
      cancel.onclick = null;
      window.removeEventListener("keydown", onKey);
      resolve(answer);
    };
    const onKey = (event: KeyboardEvent): void => {
      if (event.key === "Escape") finish(null);
    };
    element("recent-list").replaceChildren(
      ...rows.map(({ path, png, problem }) => {
        const item = globalThis.document.createElement("li");
        const button = globalThis.document.createElement("button");
        button.type = "button";
        const picture = globalThis.document.createElement(png ? "img" : "span");
        if (picture instanceof HTMLImageElement) {
          picture.src = `data:image/png;base64,${png}`;
          picture.alt = "";
        } else picture.className = "no-picture";
        const label = globalThis.document.createElement("span");
        const name = path.split(/[\\/]/).pop() ?? path;
        label.textContent = problem === null ? name : `${name} (${text.recentMissing})`;
        button.title = problem === null ? path : `${path}\n${problem}`;
        button.disabled = problem !== null;
        button.onclick = () => finish({ path });
        button.append(picture, label);
        item.append(button);
        return item;
      }),
    );
    browse.onclick = () => finish("browse");
    cancel.onclick = () => finish(null);
    window.addEventListener("keydown", onKey);
    panel.hidden = false;
    browse.focus();
  });
}

/** Shows the picture saved in a project file and asks to go ahead. True to open it. */
export async function previewProject(path: string): Promise<boolean> {
  const { png_base64: png } = await request<ProjectThumbnail>({ method: "project_thumbnail", path });
  const panel = element("open-preview");
  const image = element<HTMLImageElement>("open-preview-image");
  image.hidden = !png;
  if (png) image.src = `data:image/png;base64,${png}`;
  element("open-preview-note").textContent = png ? text.previewShown : text.previewNone;
  element("open-preview-name").textContent = path.split(/[\\/]/).pop() ?? path;
  panel.hidden = false;
  const okButton = element("open-preview-ok");
  okButton.focus();
  return new Promise<boolean>((resolve) => {
    const finish = (answer: boolean): void => {
      panel.hidden = true;
      okButton.removeEventListener("click", onOk);
      element("open-preview-cancel").removeEventListener("click", onCancel);
      window.removeEventListener("keydown", onKey);
      resolve(answer);
    };
    const onOk = (): void => finish(true);
    const onCancel = (): void => finish(false);
    const onKey = (event: KeyboardEvent): void => {
      if (event.key === "Escape") finish(false);
    };
    okButton.addEventListener("click", onOk);
    element("open-preview-cancel").addEventListener("click", onCancel);
    window.addEventListener("keydown", onKey);
  });
}
