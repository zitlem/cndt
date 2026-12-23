// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Sketch mode: draws one sketch flat and exact, and turns clicks into sketch
// commands. Every change goes through the API (architecture rule 2); this
// file only decides which command a click means.

import { parseLength, shown, toMm, typedExpression, typedLength } from "./units";
import type {
  Constraint,
  DocumentState,
  Entity,
  Freedom,
  FreedomStatus,
  Geometry,
  Sketch,
  SketchRecord,
  XY,
} from "./api";
import {
  circularPatternArgs,
  linearPatternArgs,
  mirrorArgs,
  offsetArgs,
  slotArgs,
  splineTangent,
  trimArgs,
  type Result,
} from "./sketchsel";
import { ellipseSamples, offAxis, pathDistance, splineSamples } from "./splinepath";
import { ui as text } from "./strings";

export type Tool =
  | "select"
  | "line"
  | "rectangle"
  | "circle"
  | "arc"
  | "spline"
  | "point"
  | "slot"
  | "polygon"
  | "ellipse"
  | "text"
  | "trim"
  | "offset"
  | "dimension";

/** The number fields beside the sketch tools. */
export type SketchField =
  | "polygon-sides"
  | "text-content"
  | "text-height"
  | "slot-width"
  | "offset-distance"
  | "pattern-count"
  | "pattern-dx"
  | "pattern-dy"
  | "pattern-angle"
  | "pattern-x"
  | "pattern-y";

/** What the editor needs from the app. */
export interface SketchHost {
  /** Runs a command; resolves once the new state has been rendered. */
  execute(command: string, args: Record<string, unknown>): Promise<DocumentState>;
  /** Shows a failure; returns the constraint ids it names, if any. */
  fail(error: unknown): number[];
  /** Tells the app the tool or selection changed, to update buttons. */
  changed(): void;
  /** What a tool's number field holds. */
  field(name: SketchField): string;
}

/** A position to draw from: an existing point, or a new position. */
type Ref = { point: number; at: XY } | { point: null; at: XY };

type Key = `e${number}` | `c${number}`;

const SVG = "http://www.w3.org/2000/svg";
const SNAP_PX = 9;
const PICK_PX = 7;
const SPLINE_SAMPLES = 12;

function svg<K extends keyof SVGElementTagNameMap>(
  tag: K,
  attributes: Record<string, string | number> = {},
): SVGElementTagNameMap[K] {
  const node = document.createElementNS(SVG, tag);
  for (const [name, value] of Object.entries(attributes)) node.setAttribute(name, String(value));
  return node;
}

function dist(a: XY, b: XY): number {
  return Math.hypot(a.x - b.x, a.y - b.y);
}

/** A length from the model, as shown. */
function formatLength(mm: number): string {
  return format(shown(mm));
}

function format(value: number): string {
  return String(Number(value.toFixed(3)));
}

/** Distance from p to segment ab. */
function segmentDistance(p: XY, a: XY, b: XY): number {
  const dx = b.x - a.x;
  const dy = b.y - a.y;
  const length2 = dx * dx + dy * dy;
  const t = length2 > 0 ? Math.max(0, Math.min(1, ((p.x - a.x) * dx + (p.y - a.y) * dy) / length2)) : 0;
  return dist(p, { x: a.x + t * dx, y: a.y + t * dy });
}

/** Is angle `a` within the counter-clockwise sweep from `from` to `to`? */
function inSweep(a: number, from: number, to: number): boolean {
  const tau = Math.PI * 2;
  const sweep = (((to - from) % tau) + tau) % tau;
  const offset = (((a - from) % tau) + tau) % tau;
  return offset <= sweep;
}

/** The angle a dimension between two lines measures, as the core does. */
function lineAngle(a: [XY, XY], b: [XY, XY]): number {
  const d1 = { x: a[1].x - a[0].x, y: a[1].y - a[0].y };
  const d2 = { x: b[1].x - b[0].x, y: b[1].y - b[0].y };
  const denom = d1.x * d2.y - d1.y * d2.x;
  let rev = [false, false];
  if (Math.abs(denom) > 1e-12 * Math.hypot(d1.x, d1.y) * Math.hypot(d2.x, d2.y)) {
    const w = { x: b[0].x - a[0].x, y: b[0].y - a[0].y };
    rev = [(w.x * d2.y - w.y * d2.x) / denom > 0.5, (w.x * d1.y - w.y * d1.x) / denom > 0.5];
  }
  const r1 = rev[0] ? { x: -d1.x, y: -d1.y } : d1;
  const r2 = rev[1] ? { x: -d2.x, y: -d2.y } : d2;
  return Math.abs((Math.atan2(r1.x * r2.y - r1.y * r2.x, r1.x * r2.x + r1.y * r2.y) * 180) / Math.PI);
}

const GLYPH: Record<string, string> = {
  horizontal: "H",
  horizontal_points: "H",
  vertical: "V",
  vertical_points: "V",
  parallel: "∥",
  perpendicular: "⊥",
  collinear: "≡",
  equal: "=",
  tangent: "T",
  concentric: "◎",
  midpoint: "M",
  symmetric: "S",
  fix: "F",
  coincident: "•",
  point_on_line: "•",
  point_on_curve: "•",
  spline_tangent: "T",
};

export class SketchEditor {
  readonly element: SVGSVGElement;
  private readonly grid = svg("g");
  private readonly reference = svg("path", { class: "reference" });
  /** Triangles of the face the sketch is on, in sketch coordinates. */
  private referenceTriangles: XY[] = [];
  private readonly shapes = svg("g");
  private readonly marks = svg("g");
  private readonly preview = svg("g");
  private readonly input: HTMLInputElement;

  private id: number | null = null;
  private record: SketchRecord | null = null;
  private freedom: Freedom | null = null;
  private strokes: Record<string, [number, number][][]> = {};
  private scale = 4; // pixels per millimetre
  private origin = { x: 0, y: 0 }; // screen position of sketch (0, 0)
  tool: Tool = "select";
  selection: Key[] = [];
  private clicks: Ref[] = [];
  private cursor: XY = { x: 0, y: 0 };
  private flashed = new Set<number>();
  private flashTimer: number | undefined;
  private drag: { point: number; from: XY; moved: boolean } | null = null;
  private pan: { x: number; y: number } | null = null;
  private busy = false;
  /** Option is held: place without snapping to the grid. */
  private free = false;
  /** Sizes typed for the shape being drawn, in millimetres. */
  private typed: number[] = [];
  /** The last dimension label pressed, to spot a double click by hand: the
   * labels are redrawn on every press, so the browser's own dblclick never
   * sees the same element twice. */
  private lastMark: { key: Key; time: number } | null = null;

  constructor(
    private readonly host: HTMLElement,
    private readonly app: SketchHost,
  ) {
    this.element = svg("svg", { class: "sketch-surface", tabindex: 0 });
    this.element.append(this.grid, this.reference, this.shapes, this.marks, this.preview);
    this.element.toggleAttribute("hidden", true);
    host.append(this.element);

    this.input = document.createElement("input");
    this.input.type = "text";
    this.input.spellcheck = false;
    this.input.className = "dimension-input";
    this.input.hidden = true;
    host.append(this.input);

    this.element.addEventListener("pointerdown", (e) => this.down(e));
    this.element.addEventListener("pointermove", (e) => this.move(e));
    this.element.addEventListener("pointerup", (e) => this.up(e));
    this.element.addEventListener("contextmenu", (e) => e.preventDefault());
    this.element.addEventListener("wheel", (e) => this.wheel(e), { passive: false });
    new ResizeObserver(() => this.draw()).observe(host);
  }

  /** The sketch being edited, if any. */
  get editing(): number | null {
    return this.id;
  }

  open(id: number, state: DocumentState): void {
    this.id = id;
    this.selection = [];
    this.clicks = [];
    this.tool = "select";
    this.element.toggleAttribute("hidden", false);
    this.update(state);
    this.fit();
    this.element.focus();
  }

  close(): void {
    this.id = null;
    this.referenceTriangles = [];
    this.record = null;
    this.element.toggleAttribute("hidden", true);
    this.hideInput();
  }

  /** Re-reads the sketch after any change, including undo. */
  update(state: DocumentState): void {
    if (this.id === null) return;
    const record = state.document.sketches?.[String(this.id)];
    if (!record) {
      this.close();
      this.app.changed();
      return;
    }
    this.record = record;
    this.freedom = state.freedom[String(this.id)] ?? null;
    this.strokes = state.text_strokes?.[String(this.id)] ?? {};
    this.selection = this.selection.filter((key) => this.exists(key));
    this.draw();
  }

  /** Shows the face the sketch is on, as triangles in sketch coordinates
   * (three points each), or nothing. */
  setReference(triangles: XY[]): void {
    this.referenceTriangles = triangles;
    this.draw();
  }

  get sketchFreedom(): Freedom | null {
    return this.freedom;
  }

  setTool(tool: Tool): void {
    this.tool = tool;
    this.clicks = [];
    // Offset works on what is already selected.
    if (tool !== "select" && tool !== "dimension" && tool !== "offset") this.selection = [];
    this.hideInput();
    this.draw();
    this.app.changed();
  }

  /** Highlights the constraints a conflict named. */
  flash(ids: number[]): void {
    this.flashed = new Set(ids);
    window.clearTimeout(this.flashTimer);
    this.flashTimer = window.setTimeout(() => {
      this.flashed.clear();
      this.draw();
    }, 4000);
    this.draw();
  }

  /** Hides or shows the drawing surface without closing the sketch, so the 3D view under it can be clicked. */
  setSurfaceHidden(hidden: boolean): void {
    if (this.id === null) return;
    this.element.toggleAttribute("hidden", hidden);
    if (!hidden) this.draw();
  }

  fit(): void {
    const { clientWidth: width, clientHeight: height } = this.host;
    const points = this.points();
    let box = { minX: -50, minY: -50, maxX: 50, maxY: 50 };
    if (points.length > 0 || this.referenceTriangles.length > 0) {
      box = { minX: Infinity, minY: Infinity, maxX: -Infinity, maxY: -Infinity };
      for (const p of this.referenceTriangles) {
        box.minX = Math.min(box.minX, p.x);
        box.maxX = Math.max(box.maxX, p.x);
        box.minY = Math.min(box.minY, p.y);
        box.maxY = Math.max(box.maxY, p.y);
      }
      for (const p of points) {
        const r = this.extent(p.id);
        box.minX = Math.min(box.minX, p.at.x - r);
        box.maxX = Math.max(box.maxX, p.at.x + r);
        box.minY = Math.min(box.minY, p.at.y - r);
        box.maxY = Math.max(box.maxY, p.at.y + r);
      }
    }
    const w = Math.max(box.maxX - box.minX, 10);
    const h = Math.max(box.maxY - box.minY, 10);
    this.scale = Math.min((width * 0.8) / w, (height * 0.8) / h);
    this.origin = {
      x: width / 2 - ((box.minX + box.maxX) / 2) * this.scale,
      y: height / 2 + ((box.minY + box.maxY) / 2) * this.scale,
    };
    this.draw();
  }

  // ---- commands from the ribbon ----

  /** Adds the constraint the selection implies for `kind`. */
  async constrain(kind: string): Promise<void> {
    const built = this.constraintsFor(kind);
    if (typeof built === "string") {
      this.app.fail(new Error(built));
      return;
    }
    for (const constraint of built) {
      if (!(await this.run("sketch.constrain", { constraint }))) return;
    }
    this.selection = [];
    this.draw();
    this.app.changed();
  }

  /** Copies the selection to the other side of the line selected last. */
  async mirror(): Promise<void> {
    await this.apply("sketch.mirror", mirrorArgs(this.sketch?.entities ?? {}, this.selectedEntities()));
  }

  /** Repeats the selection along the step in the pattern fields. */
  async patternLinear(): Promise<void> {
    const field = (name: SketchField) => this.app.field(name);
    await this.apply(
      "sketch.pattern_linear",
      linearPatternArgs(this.selectedEntities(), {
        count: field("pattern-count"),
        dx: field("pattern-dx"),
        dy: field("pattern-dy"),
      }),
    );
  }

  /** Repeats the selection round the centre in the pattern fields. */
  async patternCircular(): Promise<void> {
    const field = (name: SketchField) => this.app.field(name);
    await this.apply(
      "sketch.pattern_circular",
      circularPatternArgs(this.selectedEntities(), {
        count: field("pattern-count"),
        angle: field("pattern-angle"),
        x: field("pattern-x"),
        y: field("pattern-y"),
      }),
    );
  }

  /** Sends the command, or says why there is none. True when it ran; the selection is then dropped. */
  private async apply(command: string, result: Result<object>): Promise<boolean> {
    if (!result.ok) {
      this.app.fail(new Error(text.sketchRefusal[result.reason]));
      return false;
    }
    if (!(await this.run(command, { ...result.args }))) return false;
    this.selection = [];
    this.draw();
    this.app.changed();
    return true;
  }

  /** Toggles construction on the selected entities. */
  async toggleConstruction(): Promise<void> {
    const entities = this.selectedEntities();
    if (entities.length === 0) {
      this.app.fail(new Error(text.selectForConstruction));
      return;
    }
    const make = !entities.every((id) => this.entity(id)?.construction === true);
    for (const entity of entities) {
      await this.run("sketch.set_construction", { entity, construction: make });
    }
  }

  /** Deletes the selection. */
  async deleteSelection(): Promise<void> {
    const keys = [...this.selection];
    this.selection = [];
    // Constraints first: deleting entities may take constraints with them.
    for (const key of keys.filter((k) => k.startsWith("c"))) {
      if (this.exists(key)) await this.run("sketch.remove_constraint", { constraint: Number(key.slice(1)) });
    }
    for (const key of keys.filter((k) => k.startsWith("e"))) {
      if (this.exists(key)) await this.run("sketch.remove_entity", { entity: Number(key.slice(1)) });
    }
    this.app.changed();
  }

  /** Escape: cancel what is in progress, then drop the selection, then the tool. */
  escape(): void {
    if (!this.input.hidden) this.hideInput();
    else if (this.clicks.length > 0) this.clicks = [];
    else if (this.selection.length > 0) this.selection = [];
    else this.tool = "select";
    this.draw();
    this.app.changed();
  }

  // ---- geometry lookups ----

  private get sketch(): Sketch | null {
    return this.record?.sketch ?? null;
  }

  private entity(id: number): Entity | undefined {
    return this.sketch?.entities[String(id)];
  }

  private geometry(id: number): Geometry | undefined {
    return this.entity(id)?.geometry;
  }

  private exists(key: Key): boolean {
    const id = key.slice(1);
    return key.startsWith("e")
      ? this.sketch?.entities[id] !== undefined
      : this.sketch?.constraints[id] !== undefined;
  }

  private at(id: number): XY | null {
    if (this.drag?.moved && this.drag.point === id) return this.cursor;
    const g = this.geometry(id);
    return g?.type === "point" ? g.at : null;
  }

  private points(): { id: number; at: XY }[] {
    const out: { id: number; at: XY }[] = [];
    for (const [key, entity] of Object.entries(this.sketch?.entities ?? {})) {
      if (entity.geometry.type === "point") {
        const at = this.at(Number(key));
        if (at) out.push({ id: Number(key), at });
      }
    }
    return out;
  }

  /** How far a point's drawing reaches: the radius of a circle centred on it. */
  private extent(point: number): number {
    let r = 0;
    for (const entity of Object.values(this.sketch?.entities ?? {})) {
      const g = entity.geometry;
      if (g.type === "circle" && g.center === point) r = Math.max(r, g.radius);
    }
    return r;
  }

  private line(id: number): [XY, XY] | null {
    const g = this.geometry(id);
    if (g?.type !== "line") return null;
    const a = this.at(g.start);
    const b = this.at(g.end);
    return a && b ? [a, b] : null;
  }

  private circle(id: number): { c: XY; r: number; from?: number; to?: number } | null {
    const g = this.geometry(id);
    if (g?.type === "circle") {
      const c = this.at(g.center);
      return c ? { c, r: g.radius } : null;
    }
    if (g?.type === "arc") {
      const c = this.at(g.center);
      const s = this.at(g.start);
      const e = this.at(g.end);
      if (!c || !s || !e) return null;
      return {
        c,
        r: dist(c, s),
        from: Math.atan2(s.y - c.y, s.x - c.x),
        to: Math.atan2(e.y - c.y, e.x - c.x),
      };
    }
    return null;
  }

  /** The sampled curve of a spline, in sketch coordinates, with whether it is closed. */
  private spline(id: number): { path: XY[]; closed: boolean } | null {
    const g = this.geometry(id);
    // An ellipse is drawn and picked as a closed curve too.
    if (g?.type === "ellipse") {
      const center = this.at(g.center);
      const major = this.at(g.major);
      return center && major ? { path: ellipseSamples(center, major, g.minor), closed: true } : null;
    }
    if (g?.type !== "spline") return null;
    const through: XY[] = [];
    for (const p of g.through) {
      const at = this.at(p);
      if (!at) return null;
      through.push(at);
    }
    const closed = g.closed === true;
    return { path: splineSamples(through, closed, SPLINE_SAMPLES), closed };
  }

  private kind(id: number): Geometry["type"] | undefined {
    return this.geometry(id)?.type;
  }

  private entityStatus(id: number): FreedomStatus {
    return this.freedom?.entities.find((e) => e.id === id)?.status ?? "under";
  }

  // ---- screen mapping ----

  private toScreen(p: XY): XY {
    return { x: this.origin.x + p.x * this.scale, y: this.origin.y - p.y * this.scale };
  }

  private toSketch(event: { clientX: number; clientY: number }): XY {
    const rect = this.element.getBoundingClientRect();
    return {
      x: (event.clientX - rect.left - this.origin.x) / this.scale,
      y: (this.origin.y - (event.clientY - rect.top)) / this.scale,
    };
  }

  // ---- picking ----

  /** The point under the cursor, for snapping. */
  private pointNear(at: XY, except?: number): number | null {
    let best: number | null = null;
    let bestDistance = SNAP_PX / this.scale;
    for (const p of this.points()) {
      if (p.id === except) continue;
      const d = dist(p.at, at);
      if (d < bestDistance) {
        best = p.id;
        bestDistance = d;
      }
    }
    return best;
  }

  /** The entity under the cursor: points first, then curves and lines. */
  private pick(at: XY): number | null {
    return this.pointNear(at) ?? this.pickCurve(at);
  }

  /** The line or curve under the cursor, ignoring points. */
  private pickCurve(at: XY): number | null {
    const limit = PICK_PX / this.scale;
    let best: number | null = null;
    let bestDistance = limit;
    for (const key of Object.keys(this.sketch?.entities ?? {})) {
      const id = Number(key);
      let d = Infinity;
      const l = this.line(id);
      if (l) d = segmentDistance(at, l[0], l[1]);
      const c = this.circle(id);
      if (c) {
        const angle = Math.atan2(at.y - c.c.y, at.x - c.c.x);
        const onArc = c.from === undefined || c.to === undefined || inSweep(angle, c.from, c.to);
        if (onArc) d = Math.abs(dist(at, c.c) - c.r);
      }
      const sp = this.spline(id);
      if (sp) d = pathDistance(at, sp.path, sp.closed);
      for (const stroke of this.strokes[String(id)] ?? []) {
        d = Math.min(d, pathDistance(at, stroke.map(([x, y]) => ({ x, y })), false));
      }
      if (d < bestDistance) {
        best = id;
        bestDistance = d;
      }
    }
    return best;
  }

  private ref(at: XY): Ref {
    const point = this.pointNear(at);
    if (point !== null) {
      const p = this.at(point);
      if (p) return { point, at: p };
    }
    // Snap to the sketch origin, so outlines can start exactly there.
    if (dist(at, { x: 0, y: 0 }) < SNAP_PX / this.scale) return { point: null, at: { x: 0, y: 0 } };
    return { point: null, at: this.onGrid(at) };
  }

  private static arg(ref: Ref): number | XY {
    return ref.point ?? ref.at;
  }

  // ---- events ----

  private down(event: PointerEvent): void {
    this.element.focus();
    if (event.button === 1 || event.button === 2) {
      this.pan = { x: event.clientX, y: event.clientY };
      this.element.setPointerCapture(event.pointerId);
      return;
    }
    if (event.button !== 0 || this.busy || this.id === null) return;
    const at = this.toSketch(event);
    this.cursor = at;
    this.free = event.altKey;
    // A click drops a size half typed.
    this.hideInput();
    this.typed = [];
    const mark = this.pickMark(event);
    if (mark && this.lastMark?.key === mark && event.timeStamp - this.lastMark.time < 450) {
      this.lastMark = null;
      this.editDimension(mark, event);
      return;
    }
    this.lastMark = mark ? { key: mark, time: event.timeStamp } : null;
    if (this.tool === "select") {
      const hit = this.pickMark(event) ?? this.pick(at);
      const key = hit === null ? null : typeof hit === "string" ? hit : (`e${hit}` as Key);
      if (key === null) {
        if (!event.shiftKey) this.selection = [];
      } else if (event.shiftKey || event.metaKey || event.ctrlKey) {
        this.selection = this.selection.includes(key)
          ? this.selection.filter((k) => k !== key)
          : [...this.selection, key];
      } else if (!this.selection.includes(key)) {
        this.selection = [key];
      }
      if (typeof hit === "number" && this.kind(hit) === "point") {
        this.drag = { point: hit, from: at, moved: false };
        this.element.setPointerCapture(event.pointerId);
      }
      this.draw();
      this.app.changed();
      return;
    }
    if (this.tool === "dimension") {
      const hit = this.pick(at);
      if (hit === null) return;
      const key = `e${hit}` as Key;
      if (!this.selection.includes(key)) this.selection = [...this.selection, key];
      this.offerDimension();
      this.draw();
      return;
    }
    if (this.tool === "trim") {
      void this.apply("sketch.trim", trimArgs(this.sketch?.entities ?? {}, this.pickCurve(at), at));
      return;
    }
    if (this.tool === "offset") {
      const args = offsetArgs(
        this.sketch?.entities ?? {},
        this.selectedEntities(),
        this.app.field("offset-distance"),
        at,
      );
      void this.apply("sketch.offset", args).then((done) => {
        if (done) this.setTool("select");
      });
      return;
    }
    const ref = this.ref(at);
    if (this.tool === "spline" && this.clicks.length >= 3) {
      // A click on the first point closes the spline; on the last, ends it.
      const first = this.clicks[0] as Ref;
      const last = this.clicks[this.clicks.length - 1] as Ref;
      if (ref.point !== null && ref.point === first.point) {
        this.finishSpline(true);
        return;
      }
      if (ref.point !== null && ref.point === last.point) {
        this.finishSpline(false);
        return;
      }
    }
    this.clicks.push(ref);
    void this.complete();
    if (this.tool === "spline") this.draw();
  }

  private move(event: PointerEvent): void {
    if (this.pan) {
      this.origin.x += event.clientX - this.pan.x;
      this.origin.y += event.clientY - this.pan.y;
      this.pan = { x: event.clientX, y: event.clientY };
      this.draw();
      return;
    }
    this.cursor = this.toSketch(event);
    this.free = event.altKey;
    if (this.drag && dist(this.cursor, this.drag.from) * this.scale > 3) this.drag.moved = true;
    this.draw();
  }

  private up(event: PointerEvent): void {
    if (this.pan) {
      this.pan = null;
      return;
    }
    const drag = this.drag;
    this.drag = null;
    if (drag?.moved) {
      this.free = event.altKey;
      const to = this.onGrid(this.toSketch(event));
      void this.run("sketch.move_point", { point: drag.point, to });
    }
  }

  /** Opens the value of a dimension for editing. */
  private editDimension(mark: Key, where: { clientX: number; clientY: number }): void {
    const id = Number(mark.slice(1));
    const constraint = this.sketch?.constraints[String(id)];
    if (constraint?.value === undefined) return;
    const expression = this.record?.expressions?.[String(id)];
    const angle = constraint.type === "angle";
    const initial = expression
      ? angle
        ? expression
        : typedExpression(expression)
      : (angle ? format : formatLength)(constraint.value);
    this.askValue(where, initial, async (typed) => {
      const value = angle ? typed : typedLength(String(typed));
      await this.run("sketch.set_dimension", { constraint: id, value });
    });
  }

  private wheel(event: WheelEvent): void {
    event.preventDefault();
    const rect = this.element.getBoundingClientRect();
    const sx = event.clientX - rect.left;
    const sy = event.clientY - rect.top;
    const factor = Math.exp(-event.deltaY * 0.0015);
    const scale = Math.min(Math.max(this.scale * factor, 0.01), 10_000);
    this.origin.x = sx - ((sx - this.origin.x) * scale) / this.scale;
    this.origin.y = sy - ((sy - this.origin.y) * scale) / this.scale;
    this.scale = scale;
    this.draw();
  }

  /** A dimension label or constraint glyph under the pointer. */
  private pickMark(event: { target: EventTarget | null }): Key | null {
    const target = event.target as Element | null;
    const key = target?.closest("[data-key]")?.getAttribute("data-key");
    return key && /^c\d+$/.test(key) ? (key as Key) : null;
  }

  // ---- drawing tools ----

  private async complete(): Promise<void> {
    const [a, b, c] = this.clicks;
    if (!a) return;
    switch (this.tool) {
      case "point":
        this.clicks = [];
        await this.run("sketch.add_point", { at: a.at });
        break;
      case "line": {
        if (!b) return;
        if (dist(a.at, b.at) * this.scale < 2 || (a.point !== null && a.point === b.point)) {
          // A click on the last point ends the chain.
          this.clicks = [];
          break;
        }
        const before = this.nextEntity();
        const state = await this.run("sketch.add_line", {
          start: SketchEditor.arg(a),
          end: SketchEditor.arg(b),
        });
        // Keep drawing from the end, like a polyline.
        const end = b.point ?? before + (a.point === null ? 1 : 0);
        this.clicks = state && this.at(end) ? [{ point: end, at: b.at }] : [];
        break;
      }
      case "rectangle":
        if (!b) return;
        this.clicks = [];
        await this.run("sketch.add_rectangle", { from: a.at, to: b.at });
        break;
      case "circle":
        if (!b) return;
        this.clicks = [];
        await this.run("sketch.add_circle", { center: SketchEditor.arg(a), radius: dist(a.at, b.at) });
        break;
      case "arc":
        if (!b || !c) return;
        this.clicks = [];
        await this.run("sketch.add_arc", {
          center: SketchEditor.arg(a),
          start: SketchEditor.arg(b),
          end: SketchEditor.arg(c),
        });
        break;
      case "slot":
        if (!b) return;
        this.clicks = [];
        await this.apply("sketch.add_slot", slotArgs(a.at, b.at, this.app.field("slot-width")));
        break;
      case "text":
        this.clicks = [];
        await this.run("sketch.add_text", {
          at: SketchEditor.arg(a),
          text: this.app.field("text-content"),
          height: Number(this.app.field("text-height")),
        });
        break;
      case "polygon":
        if (!b) return;
        this.clicks = [];
        await this.run("sketch.add_polygon", {
          center: SketchEditor.arg(a),
          corner: b.at,
          sides: Math.round(Number(this.app.field("polygon-sides"))),
        });
        break;
      case "ellipse": {
        if (!b || !c) return;
        this.clicks = [];
        await this.run("sketch.add_ellipse", {
          center: SketchEditor.arg(a),
          major: SketchEditor.arg(b),
          minor: offAxis(c.at, a.at, b.at),
        });
        break;
      }
      case "spline":
        // Points gather until Enter or a click on the first or last point (finishSpline).
        return;
      default:
        this.clicks = [];
    }
    this.draw();
  }

  /**
   * Ends the spline being drawn through the clicked points: closed if `closed`, open
   * otherwise. Returns false when no spline is in progress, so the key can mean
   * something else. Fewer than three points is dropped with nothing sent, since the
   * core would refuse it.
   */
  finishSpline(closed = false): boolean {
    if (this.tool !== "spline" || this.clicks.length === 0) return false;
    const through = this.clicks.map((c) => SketchEditor.arg(c));
    this.clicks = [];
    this.draw();
    if (through.length < 3) return true;
    void this.run("sketch.add_spline", { through, closed });
    return true;
  }

  private nextEntity(): number {
    return this.sketch?.next_entity ?? 0;
  }

  /** Runs a sketch command; on failure flashes what it names. */
  private async run(command: string, args: Record<string, unknown>): Promise<DocumentState | null> {
    if (this.id === null) return null;
    this.busy = true;
    try {
      return await this.app.execute(command, { sketch: this.id, ...args });
    } catch (error) {
      const ids = this.app.fail(error);
      if (ids.length > 0) this.flash(ids);
      return null;
    } finally {
      this.busy = false;
    }
  }

  // ---- constraints and dimensions ----

  private selectedEntities(): number[] {
    return this.selection.filter((k) => k.startsWith("e")).map((k) => Number(k.slice(1)));
  }

  /** Builds the constraints `kind` means for the current selection, or explains what to pick. */
  constraintsFor(kind: string): Constraint[] | string {
    const ids = this.selectedEntities();
    const points = ids.filter((id) => this.kind(id) === "point");
    const lines = ids.filter((id) => this.kind(id) === "line");
    const curves = ids.filter((id) => this.kind(id) === "circle" || this.kind(id) === "arc");
    const [p0, p1] = points;
    const [l0, l1] = lines;
    const [c0, c1] = curves;
    const only = (n: number) => ids.length === n;
    switch (kind) {
      case "coincident":
        if (only(2) && p0 !== undefined && p1 !== undefined) return [{ type: "coincident", a: p0, b: p1 }];
        if (only(2) && p0 !== undefined && l0 !== undefined) return [{ type: "point_on_line", point: p0, line: l0 }];
        if (only(2) && p0 !== undefined && c0 !== undefined) return [{ type: "point_on_curve", point: p0, curve: c0 }];
        return text.constraintHelp.coincident;
      case "horizontal":
      case "vertical":
        if (lines.length > 0 && lines.length === ids.length) return lines.map((line) => ({ type: kind, line }));
        if (only(2) && p0 !== undefined && p1 !== undefined) return [{ type: `${kind}_points`, a: p0, b: p1 }];
        return text.constraintHelp[kind];
      case "parallel":
      case "perpendicular":
      case "collinear":
        if (only(2) && l0 !== undefined && l1 !== undefined) return [{ type: kind, a: l0, b: l1 }];
        return text.twoLinesHelp[kind];
      case "equal":
        if (only(2) && l0 !== undefined && l1 !== undefined) return [{ type: "equal", a: l0, b: l1 }];
        if (only(2) && c0 !== undefined && c1 !== undefined) return [{ type: "equal", a: c0, b: c1 }];
        return text.constraintHelp.equal;
      case "tangent":
        if (ids.some((id) => this.kind(id) === "spline")) {
          const made = splineTangent(this.sketch?.entities ?? {}, ids);
          return made.ok ? [made.args.constraint] : text.sketchRefusal[made.reason];
        }
        if (only(2) && l0 !== undefined && c0 !== undefined) return [{ type: "tangent", a: l0, b: c0 }];
        if (only(2) && c0 !== undefined && c1 !== undefined) return [{ type: "tangent", a: c0, b: c1 }];
        return text.constraintHelp.tangent;
      case "concentric":
        if (only(2) && c0 !== undefined && c1 !== undefined) return [{ type: "concentric", a: c0, b: c1 }];
        return text.constraintHelp.concentric;
      case "midpoint":
        if (only(2) && p0 !== undefined && l0 !== undefined) return [{ type: "midpoint", point: p0, line: l0 }];
        return text.constraintHelp.midpoint;
      case "symmetric":
        if (only(3) && p0 !== undefined && p1 !== undefined && l0 !== undefined)
          return [{ type: "symmetric", a: p0, b: p1, axis: l0 }];
        return text.constraintHelp.symmetric;
      case "fix":
        if (points.length > 0 && points.length === ids.length) return points.map((point) => ({ type: "fix", point }));
        return text.constraintHelp.fix;
      default:
        return text.unknownConstraint(kind);
    }
  }

  /** The dimension the selection makes, with its current value. */
  private dimension(): { constraint: Constraint; value: number } | null {
    const ids = this.selectedEntities();
    const [a, b] = ids;
    if (a === undefined) return null;
    const ka = this.kind(a);
    if (ids.length === 1) {
      const l = this.line(a);
      if (l) return { constraint: { type: "length", line: a }, value: dist(l[0], l[1]) };
      const c = this.circle(a);
      if (c && ka === "circle") return { constraint: { type: "diameter", curve: a }, value: 2 * c.r };
      if (c) return { constraint: { type: "radius", curve: a }, value: c.r };
      return null;
    }
    if (ids.length !== 2 || b === undefined) return null;
    const kb = this.kind(b);
    if (ka === "point" && kb === "point") {
      const pa = this.at(a);
      const pb = this.at(b);
      if (!pa || !pb) return null;
      return { constraint: { type: "distance", a, b, axis: "aligned" }, value: dist(pa, pb) };
    }
    if ((ka === "point" && kb === "line") || (ka === "line" && kb === "point")) {
      const point = ka === "point" ? a : b;
      const line = ka === "line" ? a : b;
      const p = this.at(point);
      const l = this.line(line);
      if (!p || !l) return null;
      const length = dist(l[0], l[1]);
      const cross = ((l[1].x - l[0].x) * (p.y - l[0].y) - (l[1].y - l[0].y) * (p.x - l[0].x)) / length;
      return { constraint: { type: "point_line_distance", point, line }, value: Math.abs(cross) };
    }
    if (ka === "line" && kb === "line") {
      const la = this.line(a);
      const lb = this.line(b);
      if (!la || !lb) return null;
      return { constraint: { type: "angle", a, b }, value: lineAngle(la, lb) };
    }
    return null;
  }

  private offerDimension(): void {
    const found = this.dimension();
    if (!found) {
      this.hideInput();
      if (this.selection.length >= 2) {
        this.app.fail(new Error(text.dimensionPick));
        this.selection = [];
      }
      return;
    }
    const at = this.toScreen(this.cursor);
    const rect = this.element.getBoundingClientRect();
    this.askValue(
      { clientX: rect.left + at.x, clientY: rect.top + at.y },
      (found.constraint.type === "angle" ? format : formatLength)(found.value),
      async (typed) => {
        const value = found.constraint.type === "angle" ? typed : typedLength(String(typed));
        if (typeof value === "number") {
          await this.run("sketch.constrain", { constraint: { ...found.constraint, value } });
        } else {
          // Add it at its current size, then drive it by the expression.
          const id = this.sketch?.next_constraint ?? 0;
          const added = await this.run("sketch.constrain", { constraint: { ...found.constraint, value: found.value } });
          if (added) await this.run("sketch.set_dimension", { constraint: id, value });
        }
        this.selection = [];
        this.draw();
      },
    );
  }

  private askValue(
    where: { clientX: number; clientY: number },
    initial: string,
    commit: (value: number | string) => Promise<void>,
  ): void {
    const rect = this.host.getBoundingClientRect();
    this.input.style.left = `${where.clientX - rect.left + 12}px`;
    this.input.style.top = `${where.clientY - rect.top - 14}px`;
    this.input.value = initial;
    this.input.hidden = false;
    this.input.focus();
    this.input.select();
    this.input.onkeydown = (event) => {
      event.stopPropagation();
      if (event.key === "Escape") {
        this.hideInput();
        this.selection = [];
        this.draw();
        this.element.focus();
      } else if (event.key === "Enter" || (event.key === "Tab" && this.input.placeholder !== "")) {
        event.preventDefault();
        // A number, or an expression of the parameters such as "width / 2".
        const text = this.input.value.trim();
        const number = Number(text);
        this.hideInput();
        this.element.focus();
        if (text !== "") void commit(Number.isFinite(number) ? number : text);
      }
    };
  }

  private hideInput(): void {
    this.input.hidden = true;
    this.input.onkeydown = null;
    this.input.placeholder = "";
  }

  // ---- typed sizes ----

  /**
   * A digit typed after the first click of a line, rectangle or circle starts
   * a size box: length; width then height; or diameter. The shape is drawn
   * that size towards the pointer and dimensioned. False when there is
   * nothing to size.
   */
  typeSize(key: string): boolean {
    if (!/^[0-9.]$/.test(key) || this.id === null || this.busy || this.clicks.length !== 1) return false;
    if (this.tool !== "line" && this.tool !== "rectangle" && this.tool !== "circle") return false;
    this.typed = [];
    this.askSize(key);
    return true;
  }

  private askSize(initial: string): void {
    const names: Partial<Record<Tool, string[]>> = {
      line: [text.sizeLength],
      rectangle: [text.sizeWidth, text.sizeHeight],
      circle: [text.sizeDiameter],
    };
    const wanted = names[this.tool] ?? [];
    const at = this.toScreen(this.cursor);
    const rect = this.element.getBoundingClientRect();
    this.input.placeholder = wanted[this.typed.length] ?? "";
    this.askValue({ clientX: rect.left + at.x, clientY: rect.top + at.y }, initial, async (value) => {
      const mm = typeof value === "number" ? toMm(value) : parseLength(value);
      if (mm === null || mm <= 0) {
        this.app.fail(new Error(text.sizeRefused));
        return;
      }
      this.typed.push(mm);
      if (this.typed.length < wanted.length) this.askSize("");
      else await this.drawTyped();
    });
    // Typed over, not selected: the first key is already in the box.
    this.input.setSelectionRange(initial.length, initial.length);
  }

  /** Draws the shape at the typed size, towards where the pointer is. */
  private async drawTyped(): Promise<void> {
    const [a] = this.clicks;
    const [first = 0, second = 0] = this.typed;
    const tool = this.tool;
    this.typed = [];
    this.clicks = [];
    if (!a) return;
    const dx = this.cursor.x - a.at.x;
    const dy = this.cursor.y - a.at.y;
    const before = this.nextEntity();
    const made = (type: Geometry["type"]) =>
      Object.entries(this.sketch?.entities ?? {})
        .map(([id, e]) => ({ id: Number(id), geometry: e.geometry }))
        .filter((e) => e.id >= before && e.geometry.type === type);
    const dimension = (constraint: Record<string, unknown>) => this.run("sketch.constrain", { constraint });
    if (tool === "circle") {
      if (!(await this.run("sketch.add_circle", { center: SketchEditor.arg(a), radius: first / 2 }))) return;
      const [circle] = made("circle");
      if (circle) await dimension({ type: "diameter", curve: circle.id, value: first });
    } else if (tool === "rectangle") {
      const to = { x: a.at.x + (dx < 0 ? -first : first), y: a.at.y + (dy < 0 ? -second : second) };
      if (!(await this.run("sketch.add_rectangle", { from: a.at, to }))) return;
      const sides = made("line").map((e) => ({ id: e.id, ends: this.line(e.id) }));
      const level = sides.find((s) => s.ends && Math.abs(s.ends[0].y - s.ends[1].y) < 1e-9);
      const upright = sides.find((s) => s.ends && Math.abs(s.ends[0].x - s.ends[1].x) < 1e-9);
      if (level) await dimension({ type: "length", line: level.id, value: first });
      if (upright) await dimension({ type: "length", line: upright.id, value: second });
    } else {
      // Within 5 degrees of an axis means along it.
      let angle = Math.atan2(dy, dx);
      const quarter = Math.round(angle / (Math.PI / 2)) * (Math.PI / 2);
      if (Math.abs(angle - quarter) < Math.PI / 36) angle = quarter;
      const end = {
        x: Number((a.at.x + first * Math.cos(angle)).toFixed(9)),
        y: Number((a.at.y + first * Math.sin(angle)).toFixed(9)),
      };
      if (!(await this.run("sketch.add_line", { start: SketchEditor.arg(a), end }))) return;
      const [line] = made("line");
      if (!line) return;
      await dimension({ type: "length", line: line.id, value: first });
      // Carry on from the end, like a line drawn by clicking.
      const g = line.geometry;
      const point = g.type === "line" ? g.end : null;
      const at = point === null ? null : this.at(point);
      if (point !== null && at) this.clicks = [{ point, at }];
    }
    this.draw();
  }

  // ---- rendering ----

  draw(): void {
    if (this.id === null || this.element.hasAttribute("hidden")) return;
    const { clientWidth: width, clientHeight: height } = this.host;
    this.element.setAttribute("viewBox", `0 0 ${width} ${height}`);
    this.drawGrid(width, height);
    let d = "";
    for (let i = 0; i + 2 < this.referenceTriangles.length; i += 3) {
      const [a, b, c] = [0, 1, 2].map((k) => this.toScreen(this.referenceTriangles[i + k] ?? { x: 0, y: 0 }));
      if (a && b && c) d += `M${a.x} ${a.y}L${b.x} ${b.y}L${c.x} ${c.y}Z`;
    }
    this.reference.setAttribute("d", d);
    this.drawShapes();
    this.drawMarks();
    this.drawPreview();
  }

  /** The grid's spacing in millimetres: 1, 2 or 5 times a power of ten in the
   * unit shown, at least 14 px apart. */
  private gridStep(): number {
    const per = toMm(1); // millimetres in the unit shown
    const raw = 14 / this.scale / per;
    const power = 10 ** Math.floor(Math.log10(raw));
    return ([1, 2, 5, 10].map((m) => m * power).find((s) => s >= raw) ?? power * 10) * per;
  }

  /** The grid crossing nearest `at`, or `at` itself while Option is held. */
  private onGrid(at: XY): XY {
    if (this.free) return at;
    const step = this.gridStep();
    const near = (v: number) => Number((Math.round(v / step) * step).toFixed(9));
    return { x: near(at.x), y: near(at.y) };
  }

  private drawGrid(width: number, height: number): void {
    this.grid.replaceChildren();
    // A step that is 1, 2 or 5 times a power of ten, at least 14 px apart.
    const step = this.gridStep();
    const left = -this.origin.x / this.scale;
    const right = (width - this.origin.x) / this.scale;
    const top = this.origin.y / this.scale;
    const bottom = (this.origin.y - height) / this.scale;
    let path = "";
    let major = "";
    for (let x = Math.ceil(left / step) * step; x <= right; x += step) {
      const sx = this.origin.x + x * this.scale;
      const line = `M${sx} 0V${height}`;
      if (Math.round(x / step) % 5 === 0) major += line;
      else path += line;
    }
    for (let y = Math.ceil(bottom / step) * step; y <= top; y += step) {
      const sy = this.origin.y - y * this.scale;
      const line = `M0 ${sy}H${width}`;
      if (Math.round(y / step) % 5 === 0) major += line;
      else path += line;
    }
    this.grid.append(
      svg("path", { d: path, class: "grid-minor" }),
      svg("path", { d: major, class: "grid-major" }),
      svg("path", { d: `M0 ${this.origin.y}H${width}`, class: "axis-x" }),
      svg("path", { d: `M${this.origin.x} 0V${height}`, class: "axis-y" }),
    );
  }

  private classes(id: number, base: string): string {
    const parts = [base, `status-${this.entityStatus(id)}`];
    if (this.entity(id)?.construction) parts.push("construction");
    if (this.selection.includes(`e${id}`)) parts.push("selected");
    return parts.join(" ");
  }

  /** An SVG path through sketch-space points. */
  private pathData(path: XY[], closed: boolean): string {
    const d = path
      .map((p, i) => {
        const s = this.toScreen(p);
        return `${i === 0 ? "M" : "L"}${s.x} ${s.y}`;
      })
      .join("");
    return closed ? `${d}Z` : d;
  }

  private drawShapes(): void {
    this.shapes.replaceChildren();
    const pointNodes: SVGElement[] = [];
    for (const [key, entity] of Object.entries(this.sketch?.entities ?? {})) {
      const id = Number(key);
      const g = entity.geometry;
      if (g.type === "line") {
        const l = this.line(id);
        if (!l) continue;
        const [a, b] = [this.toScreen(l[0]), this.toScreen(l[1])];
        this.shapes.append(
          svg("line", { x1: a.x, y1: a.y, x2: b.x, y2: b.y, class: this.classes(id, "curve"), "data-key": `e${id}` }),
        );
      } else if (g.type === "circle" || g.type === "arc") {
        const c = this.circle(id);
        if (!c) continue;
        const center = this.toScreen(c.c);
        const r = c.r * this.scale;
        if (c.from === undefined || c.to === undefined) {
          this.shapes.append(
            svg("circle", { cx: center.x, cy: center.y, r, class: this.classes(id, "curve"), "data-key": `e${id}` }),
          );
        } else {
          const tau = Math.PI * 2;
          const sweep = (((c.to - c.from) % tau) + tau) % tau;
          const s = { x: center.x + r * Math.cos(c.from), y: center.y - r * Math.sin(c.from) };
          const e = { x: center.x + r * Math.cos(c.to), y: center.y - r * Math.sin(c.to) };
          // Screen Y points down, so a counter-clockwise sketch arc is clockwise on screen.
          const d = `M${s.x} ${s.y}A${r} ${r} 0 ${sweep > Math.PI ? 1 : 0} 0 ${e.x} ${e.y}`;
          this.shapes.append(svg("path", { d, class: this.classes(id, "curve"), "data-key": `e${id}` }));
        }
      } else if (g.type === "text") {
        const d = (this.strokes[String(id)] ?? [])
          .map((stroke) => this.pathData(stroke.map(([x, y]) => ({ x, y })), false))
          .join("");
        this.shapes.append(svg("path", { d, class: this.classes(id, "curve"), fill: "none", "data-key": `e${id}` }));
      } else if (g.type === "spline" || g.type === "ellipse") {
        const sp = this.spline(id);
        if (!sp || sp.path.length < 2) continue;
        const d = this.pathData(sp.path, sp.closed);
        this.shapes.append(svg("path", { d, class: this.classes(id, "curve"), fill: "none", "data-key": `e${id}` }));
      } else {
        const at = this.at(id);
        if (!at) continue;
        const s = this.toScreen(at);
        pointNodes.push(svg("circle", { cx: s.x, cy: s.y, r: 3.2, class: this.classes(id, "point"), "data-key": `e${id}` }));
      }
    }
    // Points on top, so they stay easy to pick.
    this.shapes.append(...pointNodes);
  }

  /** Where a constraint's glyph or label goes, in screen pixels. */
  private anchor(constraint: Constraint): XY | null {
    const refs = ["line", "curve", "point", "a", "to"].map((k) => constraint[k]).filter((v): v is number => typeof v === "number");
    const first = refs[0];
    if (first === undefined) return null;
    const l = this.line(first);
    if (l) {
      const mid = this.toScreen({ x: (l[0].x + l[1].x) / 2, y: (l[0].y + l[1].y) / 2 });
      const dx = l[1].x - l[0].x;
      const dy = l[1].y - l[0].y;
      const n = Math.hypot(dx, dy) || 1;
      return { x: mid.x - (dy / n) * 14, y: mid.y - (dx / n) * 14 };
    }
    const c = this.circle(first);
    if (c) {
      const angle = c.from !== undefined && c.to !== undefined ? c.from + 0.4 : Math.PI / 4;
      return this.toScreen({ x: c.c.x + c.r * Math.cos(angle), y: c.c.y + c.r * Math.sin(angle) });
    }
    const p = this.at(first);
    return p ? this.toScreen(p) : null;
  }

  private drawMarks(): void {
    this.marks.replaceChildren();
    const stacked = new Map<string, number>();
    for (const [key, constraint] of Object.entries(this.sketch?.constraints ?? {})) {
      const id = Number(key);
      const at = this.anchor(constraint);
      if (!at) continue;
      const slot = `${Math.round(at.x)},${Math.round(at.y)}`;
      const n = stacked.get(slot) ?? 0;
      stacked.set(slot, n + 1);
      const classes = ["mark"];
      if (this.selection.includes(`c${id}`)) classes.push("selected");
      if (this.flashed.has(id)) classes.push("flashed");
      const group = svg("g", { class: classes.join(" "), "data-key": `c${id}` });
      const expression = this.record?.expressions?.[key];
      const label =
        constraint.value !== undefined
          ? `${expression ? text.expressionMark : ""}${this.label(constraint)}`
          : (GLYPH[constraint.type] ?? "?");
      const width = Math.max(16, label.length * 7 + 8);
      const x = at.x + n * (width + 3) + 6;
      const y = at.y + 6;
      group.append(
        svg("rect", { x, y: y - 10, width, height: 16, rx: 5, class: constraint.value !== undefined ? "dim-box" : "glyph-box" }),
      );
      const mark = svg("text", { x: x + width / 2, y: y + 2, "text-anchor": "middle" });
      mark.textContent = label;
      group.append(mark);
      const title = svg("title");
      title.textContent = text.constraintTitle(constraint.type, expression, constraint.value !== undefined);
      group.append(title);
      this.marks.append(group);
    }
  }

  private label(constraint: Constraint): string {
    const value = (constraint.type === "angle" ? format : formatLength)(constraint.value ?? 0);
    switch (constraint.type) {
      case "angle":
        return text.angleLabel(value);
      case "radius":
        return text.radiusLabel(value);
      case "diameter":
        return text.diameterLabel(value);
      default:
        return value;
    }
  }

  private drawPreview(): void {
    this.preview.replaceChildren();
    if (["select", "dimension", "trim", "offset"].includes(this.tool)) return;
    const snap = this.ref(this.cursor);
    const cursor = this.toScreen(snap.at);
    if (snap.point !== null || (snap.at.x === 0 && snap.at.y === 0)) {
      this.preview.append(svg("circle", { cx: cursor.x, cy: cursor.y, r: 7, class: "snap" }));
    }
    const [a, b] = this.clicks;
    if (!a) return;
    const pa = this.toScreen(a.at);
    switch (this.tool) {
      case "line":
      case "slot":
        this.preview.append(svg("line", { x1: pa.x, y1: pa.y, x2: cursor.x, y2: cursor.y, class: "ghost" }));
        break;
      case "rectangle":
        this.preview.append(
          svg("rect", {
            x: Math.min(pa.x, cursor.x),
            y: Math.min(pa.y, cursor.y),
            width: Math.abs(cursor.x - pa.x),
            height: Math.abs(cursor.y - pa.y),
            class: "ghost",
          }),
        );
        break;
      case "circle":
        this.preview.append(svg("circle", { cx: pa.x, cy: pa.y, r: dist(pa, cursor), class: "ghost" }));
        break;
      case "polygon": {
        const sides = Math.min(64, Math.max(3, Math.round(Number(this.app.field("polygon-sides"))) || 6));
        const r = Math.hypot(snap.at.x - a.at.x, snap.at.y - a.at.y);
        const from = Math.atan2(snap.at.y - a.at.y, snap.at.x - a.at.x);
        const corners = Array.from({ length: sides }, (_, k) => {
          const angle = from + (k / sides) * Math.PI * 2;
          return { x: a.at.x + r * Math.cos(angle), y: a.at.y + r * Math.sin(angle) };
        });
        this.preview.append(svg("path", { d: this.pathData(corners, true), class: "ghost", fill: "none" }));
        break;
      }
      case "ellipse": {
        if (!b) {
          this.preview.append(svg("line", { x1: pa.x, y1: pa.y, x2: cursor.x, y2: cursor.y, class: "ghost" }));
          break;
        }
        const path = ellipseSamples(a.at, b.at, offAxis(snap.at, a.at, b.at));
        if (path.length) this.preview.append(svg("path", { d: this.pathData(path, true), class: "ghost", fill: "none" }));
        break;
      }
      case "arc": {
        if (!b) {
          this.preview.append(svg("line", { x1: pa.x, y1: pa.y, x2: cursor.x, y2: cursor.y, class: "ghost" }));
          break;
        }
        const pb = this.toScreen(b.at);
        const r = dist(pa, pb);
        const angle = Math.atan2(cursor.y - pa.y, cursor.x - pa.x);
        const end = { x: pa.x + r * Math.cos(angle), y: pa.y + r * Math.sin(angle) };
        const from = Math.atan2(-(pb.y - pa.y), pb.x - pa.x);
        const to = Math.atan2(-(end.y - pa.y), end.x - pa.x);
        const tau = Math.PI * 2;
        const sweep = (((to - from) % tau) + tau) % tau;
        this.preview.append(
          svg("path", { d: `M${pb.x} ${pb.y}A${r} ${r} 0 ${sweep > Math.PI ? 1 : 0} 0 ${end.x} ${end.y}`, class: "ghost" }),
        );
        break;
      }
      case "spline": {
        const shown = [...this.clicks.map((c) => c.at), snap.at];
        if (shown.length < 2) break;
        const d = this.pathData(splineSamples(shown, false, SPLINE_SAMPLES), false);
        this.preview.append(svg("path", { d, class: "ghost", fill: "none" }));
        break;
      }
      default:
        break;
    }
  }
}
