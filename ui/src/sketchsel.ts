// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What a selection or a click means for the sketcher's editing tools: the
// parameters of the command to send, or why there is none. Kept free of the
// page so it can be tested on its own (ui/tests/sketchsel.test.mjs). The
// engine checks everything again.

import type { Constraint, Entity, Geometry, XY } from "./api";

export type Entities = Record<string, Entity>;

export type Refusal =
  | "tangent-pick"
  | "tangent-closed"
  | "tangent-not-shared"
  | "tangent-both-ends"
  | "nothing"
  | "no-line"
  | "only-the-line"
  | "bad-count"
  | "bad-step"
  | "bad-angle"
  | "bad-centre"
  | "bad-distance"
  | "bad-width"
  | "no-length"
  | "not-a-curve"
  | "curves-only";

export type Result<T> = { ok: true; args: T } | { ok: false; reason: Refusal };

const ok = <T>(args: T): Result<T> => ({ ok: true, args });
const no = (reason: Refusal): { ok: false; reason: Refusal } => ({ ok: false, reason });

const kind = (entities: Entities, id: number): Geometry["type"] | undefined => entities[String(id)]?.geometry.type;

const isCurve = (k: Geometry["type"] | undefined): boolean => k === "line" || k === "arc" || k === "circle";

/** A number typed in a field; empty means `empty`. Null when it is not a finite number. */
function number(text: string, empty: number | null = null): number | null {
  const trimmed = text.trim();
  if (trimmed === "") return empty;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

/**
 * The spline end tangent a selection means: one open spline and one line or arc
 * that shares an end point with it. When it shares both, the end point must be
 * selected too.
 */
export function splineTangent(entities: Entities, selected: number[]): Result<{ constraint: Constraint }> {
  const of = (...kinds: Geometry["type"][]) =>
    selected.filter((id) => kinds.includes(kind(entities, id) as Geometry["type"]));
  const [splines, others, points] = [of("spline"), of("line", "arc"), of("point")];
  const [spline] = splines;
  const [to] = others;
  if (
    spline === undefined ||
    to === undefined ||
    splines.length !== 1 ||
    others.length !== 1 ||
    points.length > 1 ||
    selected.length !== 2 + points.length
  )
    return no("tangent-pick");
  const s = entities[String(spline)]?.geometry;
  const t = entities[String(to)]?.geometry;
  if (s?.type !== "spline" || (t?.type !== "line" && t?.type !== "arc")) return no("tangent-pick");
  if (s.closed === true) return no("tangent-closed");
  const ends = [
    { end: "start", point: s.through[0] },
    { end: "end", point: s.through[s.through.length - 1] },
  ];
  const shared = ends.filter(
    (e) => (e.point === t.start || e.point === t.end) && (points.length === 0 || e.point === points[0]),
  );
  const [first] = shared;
  if (!first) return no("tangent-not-shared");
  if (shared.length > 1) return no("tangent-both-ends");
  return ok({ constraint: { type: "spline_tangent", spline, end: first.end, to } });
}

/** Mirror: the line selected last is the mirror line; the rest are copied. */
export function mirrorArgs(entities: Entities, selected: number[]): Result<{ entities: number[]; axis: number }> {
  if (selected.length === 0) return no("nothing");
  const axis = [...selected].reverse().find((id) => kind(entities, id) === "line");
  if (axis === undefined) return no("no-line");
  const copied = selected.filter((id) => id !== axis);
  if (copied.length === 0) return no("only-the-line");
  return ok({ entities: copied, axis });
}

function count(text: string): number | null {
  const value = number(text);
  return value !== null && Number.isInteger(value) && value >= 2 && value <= 200 ? value : null;
}

export function linearPatternArgs(
  selected: number[],
  fields: { count: string; dx: string; dy: string },
): Result<{ entities: number[]; count: number; step: XY }> {
  if (selected.length === 0) return no("nothing");
  const n = count(fields.count);
  if (n === null) return no("bad-count");
  const x = number(fields.dx, 0);
  const y = number(fields.dy, 0);
  if (x === null || y === null || Math.hypot(x, y) <= 0) return no("bad-step");
  return ok({ entities: selected, count: n, step: { x, y } });
}

export function circularPatternArgs(
  selected: number[],
  fields: { count: string; angle: string; x: string; y: string },
): Result<{ entities: number[]; count: number; center: XY; angle: number }> {
  if (selected.length === 0) return no("nothing");
  const n = count(fields.count);
  if (n === null) return no("bad-count");
  const angle = number(fields.angle, 360);
  if (angle === null || angle <= 0 || angle > 360) return no("bad-angle");
  const x = number(fields.x, 0);
  const y = number(fields.y, 0);
  if (x === null || y === null) return no("bad-centre");
  return ok({ entities: selected, count: n, center: { x, y }, angle });
}

/** Trim: the curve clicked, and where it was clicked. */
export function trimArgs(entities: Entities, hit: number | null, at: XY): Result<{ entity: number; at: XY }> {
  if (hit === null || !isCurve(kind(entities, hit))) return no("not-a-curve");
  return ok({ entity: hit, at: { x: at.x, y: at.y } });
}

/** Offset: the selected curves, toward the clicked side. */
export function offsetArgs(
  entities: Entities,
  selected: number[],
  distance: string,
  toward: XY,
): Result<{ entities: number[]; distance: number; toward: XY }> {
  if (selected.length === 0) return no("nothing");
  if (!selected.every((id) => isCurve(kind(entities, id)))) return no("curves-only");
  const d = number(distance);
  if (d === null || d <= 0) return no("bad-distance");
  return ok({ entities: selected, distance: d, toward: { x: toward.x, y: toward.y } });
}

/** Slot: the centres of its two ends, and the width field. */
export function slotArgs(from: XY, to: XY, width: string): Result<{ from: XY; to: XY; width: number }> {
  const w = number(width);
  if (w === null || w <= 0) return no("bad-width");
  if (Math.hypot(to.x - from.x, to.y - from.y) <= 0) return no("no-length");
  return ok({ from: { x: from.x, y: from.y }, to: { x: to.x, y: to.y }, width: w });
}
