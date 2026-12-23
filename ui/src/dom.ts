// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Finding the page's own elements.

export function element<T extends HTMLElement>(id: string): T {
  const found = document.getElementById(id);
  if (!found) throw new Error(`missing #${id}`);
  return found as T;
}
