// SPDX-License-Identifier: AGPL-3.0-or-later
//
// A button that shows only an icon. The label is required: it is the
// accessible name. Colours, sizes and states come from the stylesheet.

import { type IconName, iconSvg } from "./icons";

export interface IconButtonOptions {
  icon: IconName;
  /** The accessible name, also shown as the tooltip by the caller if wanted. */
  label: string;
  /** Extra class for context-specific placement, e.g. "suppress". */
  className?: string;
  onClick: (event: MouseEvent) => void;
}

export function iconButton({ icon, label, className, onClick }: IconButtonOptions): HTMLButtonElement {
  const button = globalThis.document.createElement("button");
  button.type = "button";
  if (className) button.className = className;
  button.setAttribute("aria-label", label);
  button.innerHTML = iconSvg(icon);
  button.addEventListener("click", onClick);
  return button;
}
