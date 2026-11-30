// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What the work geometry form means (decision 0029): the command to send, or
// why there is none. Kept free of the page so it can be tested on its own
// (ui/tests/workform.test.mjs). The engine checks everything again.

export type WorkKind = "plane" | "axis" | "point";

/** The form's fields as typed. */
export interface WorkForm {
  kind: WorkKind;
  name: string;
  base: string;
  offset: string;
  x: string;
  y: string;
  z: string;
  dx: string;
  dy: string;
  dz: string;
}

export type WorkRefusal = "bad-offset" | "bad-position" | "bad-direction" | "no-direction";

export type WorkCommand =
  | { ok: true; command: string; args: Record<string, string | number> }
  | { ok: false; reason: WorkRefusal };

/** The numbers typed, an empty field meaning 0; null if any is not a finite number. */
function numbers(...texts: string[]): number[] | null {
  const values = texts.map((t) => Number(t.trim()));
  return values.every(Number.isFinite) ? values : null;
}

export function workCommand(form: WorkForm): WorkCommand {
  const name = form.name.trim();
  const named = name === "" ? {} : { name };
  if (form.kind === "plane") {
    // An offset must be typed: an empty one would silently repeat the origin plane.
    const offset = form.offset.trim() === "" ? null : numbers(form.offset);
    if (!offset) return { ok: false, reason: "bad-offset" };
    return {
      ok: true,
      command: "reference.add_work_plane",
      args: { plane: form.base, offset: offset[0] as number, ...named },
    };
  }
  const at = numbers(form.x, form.y, form.z);
  if (!at) return { ok: false, reason: "bad-position" };
  const [x, y, z] = at as [number, number, number];
  if (form.kind === "point") return { ok: true, command: "reference.add_work_point", args: { x, y, z, ...named } };
  const way = numbers(form.dx, form.dy, form.dz);
  if (!way) return { ok: false, reason: "bad-direction" };
  const [dx, dy, dz] = way as [number, number, number];
  if (Math.hypot(dx, dy, dz) <= 0) return { ok: false, reason: "no-direction" };
  return { ok: true, command: "reference.add_work_axis", args: { x, y, z, dx, dy, dz, ...named } };
}
