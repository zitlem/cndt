// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The app shell: wires the page to the API. Every change to the document is
// an API request, so undo, redo and unsaved-change tracking come from the
// core, not from here.

import { LOOKS, lookFor, type LookName } from "./looks";
import "./boot"; // first: fills the page's [[id]] markers before anything else runs
import { sheetChoices, type SheetSketches } from "./sheet";
import { iconButton } from "./widgets/iconButton";
import { timelineOrder } from "./timelineorder";
import { combineArgs, extrudeBodyChoices } from "./bodies";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import {
  ApiFailure,
  bodyEdges,
  bodyMesh,
  referenceMesh,
  type DocumentState,
  planeLabel,
  toolpathPreview,
  backplotToolpath,
  postedPreview,
  type CamOperation,
  execute,
  type Parameter,
  otherBodyMesh,
  assemblyMesh,
  request,
  state,
  type ProjectThumbnail,
  type StepInfo,
  stepPreview,
  simulationMesh,
  jobCancel,
  jobProgress,
} from "./api";
import { progressFraction, progressPercent } from "./job";
import { mirrorPlanes } from "./mirrorplanes";
import { addRecent, parseRecent } from "./recent";
import { type WorkKind, workCommand } from "./workform";
import { type Sheet, sheetPaths } from "./drawing";
import { placeArgs } from "./assembly";
import { type OpDefinition, type OpField, opDefinition, opFields, repeatArgs, repeatFields } from "./opform";
import { parseBody } from "./vise";
import { Preview } from "./preview";
import { convertField, fieldMm, inInches, inShownUnits, parseLength, relabel, shown, textToMm, toMm, typedExpression, typedLength, unit, useInches } from "./units";
import { firstSentence, matchEntries, type PaletteEntry } from "./palette";
import { operationRange, type Toolpath, visibleMoves } from "./scrub";
import { edgePairName } from "./edgepick";
import { sideFromNormal } from "./sidepick";
import { surfaceTakes, surfaceTypes } from "./surfacefields";
import { SketchEditor, type Tool } from "./sketch";
import { page, ui as text } from "./strings";
import { type Layer, type ViewName, Viewer } from "./viewer";

function element<T extends HTMLElement>(id: string): T {
  const found = document.getElementById(id);
  if (!found) throw new Error(`missing #${id}`);
  return found as T;
}

const ui = {
  docName: element<HTMLInputElement>("doc-name"),
  savedState: element<HTMLSpanElement>("saved-state"),
  undo: element<HTMLButtonElement>("undo"),
  redo: element<HTMLButtonElement>("redo"),
  parameterList: element<HTMLUListElement>("parameter-list"),
  noParameters: element<HTMLParagraphElement>("no-parameters"),
  parameterForm: element<HTMLFormElement>("parameter-form"),
  paramName: element<HTMLInputElement>("param-name"),
  paramValue: element<HTMLInputElement>("param-value"),
  paramUnit: element<HTMLSelectElement>("param-unit"),
  viewportHint: element<HTMLDivElement>("viewport-hint"),
  modelEmpty: element<HTMLDivElement>("model-empty"),
  modelInfo: element<HTMLDListElement>("model-info"),
  modelNote: element<HTMLParagraphElement>("model-note"),
  statusPath: element<HTMLSpanElement>("status-path"),
  statusUndo: element<HTMLSpanElement>("status-undo"),
  statusSketch: element<HTMLSpanElement>("status-sketch"),
  sketchList: element<HTMLUListElement>("sketch-list"),
  noSketches: element<HTMLParagraphElement>("no-sketches"),
  newSketch: element<HTMLButtonElement>("new-sketch"),
  planeMenu: element<HTMLDivElement>("plane-menu"),
  sketchTools: element<HTMLDivElement>("sketch-tools"),
  featureList: element<HTMLOListElement>("feature-list"),
  noFeatures: element<HTMLParagraphElement>("no-features"),
  setupList: element<HTMLOListElement>("setup-list"),
  noSetups: element<HTMLParagraphElement>("no-setups"),
  extrudeButton: element<HTMLButtonElement>("extrude"),
  extrudeDialog: element<HTMLFormElement>("extrude-dialog"),
  extrudeTitle: element<HTMLHeadingElement>("extrude-title"),
  extrudeSketch: element<HTMLSelectElement>("extrude-sketch"),
  extrudeDistance: element<HTMLInputElement>("extrude-distance"),
  extrudeOperation: element<HTMLSelectElement>("extrude-operation"),
  extrudeBody: element<HTMLSelectElement>("extrude-body"),
  extrudeBodyRow: element<HTMLElement>("extrude-body-row"),
  combineButton: element<HTMLButtonElement>("combine"),
  combineDialog: element<HTMLFormElement>("combine-dialog"),
  combineTarget: element<HTMLSelectElement>("combine-target"),
  combineTools: element<HTMLFieldSetElement>("combine-tools"),
  combineOperation: element<HTMLSelectElement>("combine-operation"),
  combineKeep: element<HTMLInputElement>("combine-keep"),
  combineCancel: element<HTMLButtonElement>("combine-cancel"),
  bodyList: element<HTMLUListElement>("body-list"),
  revolveButton: element<HTMLButtonElement>("revolve"),
  revolveDialog: element<HTMLFormElement>("revolve-dialog"),
  revolveTitle: element<HTMLHeadingElement>("revolve-title"),
  revolveSketch: element<HTMLSelectElement>("revolve-sketch"),
  revolveAxis: element<HTMLSelectElement>("revolve-axis"),
  revolveAngle: element<HTMLInputElement>("revolve-angle"),
  revolveOperation: element<HTMLSelectElement>("revolve-operation"),
  holeButton: element<HTMLButtonElement>("hole"),
  holeDialog: element<HTMLFormElement>("hole-dialog"),
  holeTitle: element<HTMLHeadingElement>("hole-title"),
  holeSketch: element<HTMLSelectElement>("hole-sketch"),
  holeType: element<HTMLSelectElement>("hole-type"),
  holeDiameter: element<HTMLInputElement>("hole-diameter"),
  holeThread: element<HTMLSelectElement>("hole-thread"),
  holeCbDiameter: element<HTMLInputElement>("hole-cb-diameter"),
  holeCbDepth: element<HTMLInputElement>("hole-cb-depth"),
  holeDepth: element<HTMLInputElement>("hole-depth"),
  holeThrough: element<HTMLInputElement>("hole-through"),
  holeThreadDepth: element<HTMLInputElement>("hole-thread-depth"),
  holeTip: element<HTMLInputElement>("hole-tip"),
  holeFit: element<HTMLInputElement>("hole-fit"),
  holePoints: element<HTMLParagraphElement>("hole-points"),
  chamferButton: element<HTMLButtonElement>("chamfer"),
  patternButton: element<HTMLButtonElement>("pattern"),
  mirrorButton: element<HTMLButtonElement>("mirror"),
  mirrorDialog: element<HTMLFormElement>("mirror-dialog"),
  mirrorSource: element<HTMLSelectElement>("mirror-source"),
  mirrorPlane: element<HTMLSelectElement>("mirror-plane"),
  patternDialog: element<HTMLFormElement>("pattern-dialog"),
  patternTitle: element<HTMLHeadingElement>("pattern-title"),
  patternSource: element<HTMLSelectElement>("pattern-source"),
  patternCountX: element<HTMLInputElement>("pattern-count-x"),
  patternSpacingX: element<HTMLInputElement>("pattern-spacing-x"),
  patternCountY: element<HTMLInputElement>("pattern-count-y"),
  patternSpacingY: element<HTMLInputElement>("pattern-spacing-y"),
  circularButton: element<HTMLButtonElement>("circular-pattern"),
  circularDialog: element<HTMLFormElement>("circular-dialog"),
  circularTitle: element<HTMLHeadingElement>("circular-title"),
  circularSource: element<HTMLSelectElement>("circular-source"),
  circularCount: element<HTMLInputElement>("circular-count"),
  circularAngle: element<HTMLInputElement>("circular-angle"),
  circularCenter: element<HTMLSelectElement>("circular-center"),
  filletButton: element<HTMLButtonElement>("fillet"),
  shellButton: element<HTMLButtonElement>("shell"),
  pressButton: element<HTMLButtonElement>("press-pull"),
  deleteFacesButton: element<HTMLButtonElement>("delete-faces"),
  blendDialog: element<HTMLFormElement>("blend-dialog"),
  blendTitle: element<HTMLHeadingElement>("blend-title"),
  blendSizeLabel: element<HTMLSpanElement>("blend-size-label"),
  blendSize: element<HTMLInputElement>("blend-size"),
  blendPicked: element<HTMLParagraphElement>("blend-picked"),
  toast: element<HTMLDivElement>("toast"),
};

const viewer = new Viewer(element("viewport"));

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
const editor = new SketchEditor(element("viewport"), {
  async execute(command, args) {
    const next = await execute(command, args);
    render(next);
    return next;
  },
  fail(error) {
    showError(error);
    return error instanceof ApiFailure ? (error.details?.constraints ?? []) : [];
  },
  changed: () => updateSketchUi(),
  field: (name) => {
    const value = element<HTMLInputElement>(`sketch-${name}`).value;
    return ["text-height", "slot-width", "offset-distance", "pattern-dx", "pattern-dy", "pattern-x", "pattern-y"].includes(name)
      ? textToMm(value)
      : value;
  },
});
const appWindow = getCurrentWindow();
let current: DocumentState | null = null;
let toastTimer: number | undefined;

/** Messages for failures the interface explains better than the raw text. */
function explain(error: unknown): string {
  if (error instanceof ApiFailure) {
    const named = (error.details?.constraints?.length ?? 0) > 0;
    if (error.kind === "conflict") {
      return named
        ? text.conflictNamed
        : text.conflict;
    }
    if (error.kind === "redundant") {
      return named
        ? text.redundantNamed
        : text.redundant;
    }
  }
  return error instanceof Error ? error.message : String(error);
}

function showError(error: unknown): void {
  const message = explain(error);
  ui.toast.textContent = message;
  ui.toast.hidden = false;
  window.clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => {
    ui.toast.hidden = true;
  }, 6000);
}

/**
 * Runs a simulation or verification with a progress bar and a cancel button
 * in the status bar (decision 0035). Resolves to `null` when the person
 * cancelled, so callers leave everything as it was.
 */
async function withJob<T>(what: string, run: () => Promise<T>): Promise<T | null> {
  const box = element<HTMLElement>("status-job");
  const label = element<HTMLElement>("job-label");
  const bar = element<HTMLProgressElement>("job-progress");
  label.textContent = text.jobRunning(what);
  bar.removeAttribute("value");
  box.hidden = false;
  const poll = window.setInterval(() => {
    jobProgress()
      .then((progress) => {
        const fraction = progressFraction(progress);
        const percent = progressPercent(progress);
        if (fraction === null || percent === null) return;
        bar.value = Math.round(fraction * 100);
        label.textContent = text.jobRunningPercent(what, percent);
      })
      .catch(() => {});
  }, 250);
  try {
    return await run();
  } catch (error) {
    if (error instanceof ApiFailure && error.kind === "cancelled") {
      showError(new Error(text.jobCancelled));
      return null;
    }
    throw error;
  } finally {
    window.clearInterval(poll);
    box.hidden = true;
  }
}
element("job-cancel").addEventListener("click", () => {
  jobCancel().catch(showError);
});

/** Runs an action and reports any failure, so no click fails silently. */
function guarded(action: () => Promise<void>): () => void {
  return () => {
    action().catch(showError);
  };
}

const unitSymbol: Record<Parameter["unit"], string> = text.unitSuffix;

/** A length from the model, as shown. */
function len(mm: number): string {
  return formatNumber(shown(mm));
}

/** A volume in mm³ as cm³, or in³ in an inch project. */
function volumeText(mm3: number): string {
  return formatNumber(Number((mm3 / (inInches() ? 25.4 ** 3 : 1000)).toFixed(3)));
}

function formatNumber(value: number): string {
  return Number.isInteger(value) ? String(value) : String(Number(value.toFixed(6)));
}

/** Fields holding a length or feed, converted when the units change. */
const ASSEMBLY_IDS = ["tool-flute", "tool-stickout", "tool-shank", "tool-holder-diameter", "tool-holder-length"];
const LENGTH_FIELDS = [
  "sketch-slot-width",
  "sketch-text-height",
  "sketch-offset-distance",
  "sketch-pattern-dx",
  "sketch-pattern-dy",
  "sketch-pattern-x",
  "sketch-pattern-y",
  "work-offset",
  "work-x",
  "work-y",
  "work-z",
  "extrude-distance",
  "blend-size",
  "pattern-spacing-x",
  "pattern-spacing-y",
  "hole-diameter",
  "hole-cb-diameter",
  "hole-cb-depth",
  "hole-depth",
  "hole-thread-depth",
];

/** Adds a ball end mill under the first free tool number from 15. */
function addBallMill(): Promise<DocumentState> {
  const tools = current?.document.cam?.tools ?? {};
  let number = 15;
  while (tools[String(number)] !== undefined) number += 1;
  const diameter = inInches() ? toMm(0.25) : 6;
  return execute("cam.set_tool", {
    number,
    kind: "ball_mill",
    diameter,
    rpm: 10000,
    feed: 900,
    description: inInches() ? "1/4 in ball end mill" : "6 mm ball end mill",
  });
}

/** The stock a first setup gets: round figures in the project's units. */
function usualStock(): { side: number; top: number; bottom: number } {
  return inInches() ? { side: toMm(0.1), top: toMm(0.1), bottom: toMm(0.125) } : { side: 2, top: 2, bottom: 3 };
}

/** The starting values of fields in an inch project, in place of the
 * millimetre ones converted to odd figures. */
const INCH_DEFAULTS: Record<string, string> = {
  "sketch-slot-width": "0.375",
  "sketch-text-height": "0.25",
  "sketch-offset-distance": "0.1",
  "sketch-pattern-dx": "0.5",
  "work-offset": "0.5",
  "extrude-distance": "0.5",
  "pattern-spacing-x": "0.75",
  "pattern-spacing-y": "0.75",
  "hole-diameter": "0.265625",
  "hole-cb-diameter": "0.4375",
  "hole-cb-depth": "0.25",
  "hole-depth": "0.625",
  "hole-thread-depth": "0.5",
};

/** Field labels as written, so switching back to millimetres restores them. */
const writtenLabels = new Map<Text, string>();
/** Each field's millimetre starting value, as the page wrote it. */
const writtenDefaults = new Map<string, string>();

function relabelFields(root: Node): void {
  const walker = globalThis.document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  let node: Node | null = root instanceof Text ? root : walker.nextNode();
  for (; node; node = walker.nextNode()) {
    const label = node as Text;
    if (!label.parentElement?.closest("label") || !label.data.includes("(mm")) continue;
    writtenLabels.set(label, label.data);
    const next = relabel(label.data);
    if (next !== label.data) label.data = next;
  }
}

// Labels a dialog writes later are relabelled as they appear.
new MutationObserver((changes) => {
  if (!inInches()) return;
  for (const change of changes) {
    if (change.type === "characterData") relabelFields(change.target);
    else change.addedNodes.forEach(relabelFields);
  }
}).observe(globalThis.document.body, { subtree: true, childList: true, characterData: true });

/** Shows everything in millimetres or inches. */
function applyUnits(inches: boolean): void {
  if (inches === inInches()) return;
  useInches(inches);
  for (const id of LENGTH_FIELDS) {
    const field = element<HTMLInputElement>(id);
    // A field still at its starting value gets the round one for the units.
    const untouched = field.value === field.defaultValue;
    const written = (writtenDefaults.get(id) ?? writtenDefaults.set(id, field.defaultValue).get(id))!;
    const start = inches ? (INCH_DEFAULTS[id] ?? convertField(written, true)) : written;
    field.value = untouched ? start : convertField(field.value, inches);
    field.defaultValue = start;
  }
  if (inches) relabelFields(globalThis.document.body);
  else {
    for (const [label, written] of writtenLabels) if (label.data !== written) label.data = written;
    writtenLabels.clear();
  }
  const millimetres = ui.paramUnit.querySelector<HTMLOptionElement>('option[value="mm"]');
  if (millimetres) millimetres.textContent = unit();
  element("status-units").textContent = inches ? text.inches : text.millimetres;
  element("settings-units").textContent = text.unitsSetting(inches ? text.inches : text.millimetres);
  for (const id of ["hole-thread", "tool-thread"]) {
    element<HTMLSelectElement>(id).value = inches ? "1/4-20" : "M6x1.0";
  }
  // A tool or extrude being edited holds values in the old units.
  closeTool();
  editor.draw();
}

for (const id of [...LENGTH_FIELDS, "tool-diameter", "tool-feed", ...ASSEMBLY_IDS]) {
  const field = element<HTMLInputElement>(id);
  field.addEventListener("change", () => {
    field.value = inShownUnits(field.value);
  });
}

element("status-units").addEventListener(
  "click",
  guarded(async () => {
    render(await execute("document.set_units", { units: inInches() ? "mm" : "inch" }));
  }),
);

function render(next: DocumentState): void {
  stopPicking();
  current = next;
  applyUnits(next.document.length_units === "inch");
  const { document: doc, path, dirty, undo, redo } = next;

  if (globalThis.document.activeElement !== ui.docName) {
    ui.docName.value = doc.name;
  }
  element("tree-doc").textContent = doc.name;
  ui.savedState.textContent = dirty ? text.unsaved : text.saved;
  ui.savedState.classList.toggle("dirty", dirty);
  ui.undo.disabled = undo === null;
  ui.undo.title = undo ? text.undoTitle(undo) : text.nothingToUndo;
  ui.redo.disabled = redo === null;
  ui.redo.title = redo ? text.redoTitle(redo) : text.nothingToRedo;
  ui.statusPath.textContent = path ?? text.notSavedYet;
  ui.statusUndo.textContent = undo ? text.lastChange(undo) : "";

  ui.parameterList.replaceChildren();
  const entries = Object.entries(doc.parameters);
  ui.noParameters.hidden = entries.length > 0;
  for (const [name, parameter] of entries) {
    const item = globalThis.document.createElement("li");
    const label = globalThis.document.createElement("span");
    label.className = "name";
    label.textContent = name;
    label.title = parameter.comment ?? name;
    const value = globalThis.document.createElement("span");
    value.className = "value";
    value.textContent = `${parameter.unit === "millimetre" ? len(parameter.value) : formatNumber(parameter.value)}${unitSymbol[parameter.unit]}`;
    const remove = iconButton({ icon: "close", label: text.remove(name), onClick: guarded(async () => render(await execute("parameter.remove", { name }))) });
    item.addEventListener("dblclick", () => {
      ui.paramName.value = name;
      ui.paramValue.value = String(parameter.unit === "millimetre" ? shown(parameter.value) : parameter.value);
      ui.paramUnit.value = text.unitOption[parameter.unit];
      ui.paramValue.focus();
    });
    item.append(label, value, remove);
    ui.parameterList.append(item);
  }

  renderSketches(next);
  renderWork(next);
  renderFeatures(next);
  renderSetups(next);
  renderTools(next);
  bodyLoaded = showBody(next);
  editor.update(next);
  updateSketchUi();

  const title = text.windowTitle(doc.name, dirty);
  appWindow.setTitle(title).catch(() => {
    // The title is cosmetic; never interrupt work over it.
  });
}

const statusText: Record<string, string> = {
  fully: text.fullyConstrained,
  over: text.overConstrained,
  unknown: text.tooLarge,
};

function freedomText(id: string, state: DocumentState): string {
  const freedom = state.freedom[id];
  if (!freedom) return "";
  const entities = state.document.sketches?.[id]?.sketch.entities ?? {};
  if (Object.keys(entities).length === 0) return text.empty;
  if (freedom.status === "under") {
    const n = freedom.dof ?? 0;
    return text.degreesOfFreedom(n);
  }
  return statusText[freedom.status] ?? "";
}

function renderSketches(state: DocumentState): void {
  const sketches = Object.entries(state.document.sketches ?? {});
  ui.sketchList.replaceChildren();
  ui.noSketches.hidden = sketches.length > 0;
  for (const [id, record] of sketches) {
    const item = globalThis.document.createElement("li");
    item.classList.toggle("editing", editor.editing === Number(id));
    item.title = text.clickToEdit;
    const name = globalThis.document.createElement("span");
    name.className = "name";
    name.textContent = record.name;
    const badge = globalThis.document.createElement("span");
    const empty = Object.keys(record.sketch.entities).length === 0;
    const status = empty ? "under" : (state.freedom[id]?.status ?? "under");
    badge.className = `badge ${status}`;
    const frame = state.sketch_frames[id];
    badge.textContent = frame?.state === "failed" ? "⚠" : status === "fully" ? "✓" : planeLabel(record.plane);
    badge.title = frame?.state === "failed" ? frame.reason : freedomText(id, state);
    const remove = iconButton({ icon: "close", label: text.delete(record.name), onClick: (event) => {
      event.stopPropagation();
      guarded(async () => {
        if (editor.editing === Number(id)) editor.close();
        render(await execute("sketch.delete", { sketch: Number(id) }));
      })();
    } });
    item.addEventListener("click", () => {
      if (current) editSketch(Number(id), current);
      updateSketchUi();
    });
    item.append(name, badge, remove);
    ui.sketchList.append(item);
  }
  // As in Fusion 360, a sketch a feature has used is hidden in 3D.
  const used = new Set(
    (state.document.features ?? []).flatMap((f) => ("sketch" in f.feature ? [String(f.feature.sketch)] : [])),
  );
  const placed = sketches.flatMap(([id, record]) => {
    const status = state.sketch_frames[id];
    return !used.has(id) && status?.state === "ok" ? [{ record, frame: status.frame }] : [];
  });
  viewer.setSketches(placed);
}

/** Shows only the fields the chosen kind of work geometry uses. */
function showWorkFields(): void {
  const kind = element<HTMLSelectElement>("work-kind").value;
  for (const group of globalThis.document.querySelectorAll<HTMLElement>("#work-form [data-work]")) {
    group.hidden = !group.dataset["work"]?.split(" ").includes(kind);
  }
}

/** The work planes, axes and points in the browser (decision 0029). */
function renderWork(state: DocumentState): void {
  const items = Object.entries(state.document.references ?? {});
  const list = element<HTMLUListElement>("work-list");
  list.replaceChildren();
  element("no-work").hidden = items.length > 0;
  const triple = (values: number[]): string => `(${values.map(len).join(", ")})`;
  for (const [id, work] of items) {
    const item = globalThis.document.createElement("li");
    const name = globalThis.document.createElement("span");
    name.className = "name";
    name.textContent = work.name;
    const badge = globalThis.document.createElement("span");
    badge.className = "badge";
    badge.textContent =
      work.type === "work_plane"
        ? text.workPlaneDetail(work.base.toUpperCase(), `${work.offset < 0 ? "" : "+"}${len(work.offset)}`)
        : work.type === "work_axis"
          ? text.workAlong(triple(work.through), `(${work.direction.map(formatNumber).join(", ")})`)
          : text.workAt(triple(work.position));
    item.append(name, badge);
    if (work.type === "work_plane") {
      const sketch = globalThis.document.createElement("button");
      sketch.type = "button";
      sketch.title = text.sketchHere(work.name);
      sketch.setAttribute("aria-label", sketch.title);
      sketch.innerHTML = '<svg aria-hidden="true" viewBox="0 0 20 20"><path d="M3 17l3.5-1L16 6.5 13.5 4 4 13.5z" /></svg>';
      sketch.addEventListener(
        "click",
        guarded(async () => {
          const next = await execute("sketch.create", { work_plane: Number(id) });
          render(next);
          const created = Math.max(...Object.keys(next.document.sketches ?? {}).map(Number));
          editSketch(created, next);
          editor.setTool("line");
          updateSketchUi();
        }),
      );
      item.append(sketch);
    }
    const remove = iconButton({ icon: "close", label: text.delete(work.name), onClick: guarded(async () => render(await execute("reference.delete", { reference: Number(id) }))) });
    item.append(remove);
    list.append(item);
  }
}

let shownRevision = -1;
/** Resolves when the part on screen matches the last rendered state. */
let bodyLoaded: Promise<void> = Promise.resolve();
let bodyShown = false;
let bodyTriangles: { mesh: import("./api").Mesh } | null = null;

/** The triangles of the face a sketch is on, in that sketch's coordinates. */
function faceReference(id: number, state: DocumentState): import("./api").XY[] {
  const plane = state.document.sketches?.[String(id)]?.plane;
  const frame = state.sketch_frames[String(id)];
  if (!plane || typeof plane === "string" || !("face" in plane) || frame?.state !== "ok" || !bodyTriangles || !state.body) return [];
  const face = state.body.faces.findIndex((names) => names.includes(plane.face));
  if (face < 0) return [];
  const { positions, indices, triangleFaces } = bodyTriangles.mesh;
  const { origin: o, x, y } = frame.frame;
  const out: import("./api").XY[] = [];
  triangleFaces.forEach((f, t) => {
    if (f !== face) return;
    for (let k = 0; k < 3; k++) {
      const v = indices[t * 3 + k] ?? 0;
      const px = (positions[v * 3] ?? 0) - o.x;
      const py = (positions[v * 3 + 1] ?? 0) - o.y;
      const pz = (positions[v * 3 + 2] ?? 0) - o.z;
      out.push({ x: px * x[0] + py * x[1] + pz * x[2], y: px * y[0] + py * y[1] + pz * y[2] });
    }
  });
  return out;
}

/** Opens a sketch for editing, with the face it is on shown under it. */
function editSketch(id: number, state: DocumentState): void {
  editor.open(id, state);
  editor.setReference(faceReference(id, state));
  // The sketch ribbon is taller: fit what is left once it shows.
  updateSketchUi();
  editor.fit();
}

function inUnits<T extends { x: number; y: number; z: number }>(p: T): T {
  return { ...p, x: shown(p.x), y: shown(p.y), z: shown(p.z) };
}

/** The reference meshes being fetched, so a caller can fit the view after. */
let referencesShown: Promise<void> = Promise.resolve();

/** Fetches and shows the reference meshes, and lists them with their sizes. */
async function showReferences(state: DocumentState): Promise<void> {
  const references = state.references ?? {};
  const ids = Object.keys(references).map(Number);
  const list = element("reference-list");
  list.replaceChildren();
  element("references-node").hidden = ids.length === 0;
  for (const id of ids) {
    const reference = references[String(id)]!;
    const feature = state.document.features?.find((f) => f.id === id)?.feature;
    const item = globalThis.document.createElement("li");
    const [x, y, z] = reference.size.map(len);
    item.textContent = text.meshSize(feature?.name ?? text.mesh, x, y, z);
    item.title = text.meshDetail(feature && "source" in feature ? feature.source : "", reference.triangles, inUnits(reference.bounds.min), inUnits(reference.bounds.max));
    list.append(item);
  }
  try {
    viewer.setReferences(await Promise.all(ids.map((id) => referenceMesh(id))));
  } catch (error) {
    showError(error);
  }
}

/** Fetches and shows the rebuilt part when it changed. */
async function showBody(state: DocumentState): Promise<void> {
  if (state.body_revision === shownRevision) return;
  shownRevision = state.body_revision;
  referencesShown = showReferences(state);
  if (!state.body) {
    bodyTriangles = null;
    if (bodyShown) viewer.clear();
    bodyShown = false;
    renderBodyInfo(state);
    return;
  }
  try {
    // The assembly, where it is shown, takes the design's place.
    const assembled = assemblyShown && (state.document.assembly?.components?.length ?? 0) > 0;
    const [mesh, edges] = await Promise.all(
      assembled ? [assemblyMesh(), Promise.resolve([] as Float32Array[])] : [bodyMesh(), bodyEdges()],
    );
    bodyTriangles = { mesh };
    viewer.setEdges(edges);
    // Keep the camera where it is once a part is on screen.
    viewer.show(mesh, bodyShown);
    viewer.setOtherBodies(
      assembled ? [] : await Promise.all((state.bodies ?? []).slice(1).map((b) => otherBodyMesh(b.feature))),
    );
    simulatedSetup = null;
    bodyShown = true;
    // A drawn toolpath follows the part.
    if (shownSetup !== null) await showToolpath(shownSetup).catch(() => showToolpath(null));
    renderBodyInfo(state);
  } catch (error) {
    showError(error);
  }
}

/** The names and sizes of several bodies, under the first one's figures. */
function renderBodyList(state: DocumentState): void {
  const bodies = state.bodies ?? [];
  ui.bodyList.hidden = bodies.length === 0;
  ui.bodyList.replaceChildren(
    ...bodies.map((b) => {
      const item = globalThis.document.createElement("li");
      item.textContent = text.bodyRow(text.bodyName(b.name), volumeText(b.volume));
      return item;
    }),
  );
}

function renderBodyInfo(state: DocumentState): void {
  renderBodyList(state);
  const body = state.body;
  if (!body) {
    if (!ui.modelNote.hidden) return; // a STEP preview is showing
    ui.modelInfo.hidden = true;
    ui.modelEmpty.hidden = false;
    return;
  }
  const { min, max } = body.bounds;
  const size = [max.x - min.x, max.y - min.y, max.z - min.z].map((v) => formatNumber(Number(shown(v).toFixed(3))));
  const rows: [string, string][] = [
    [text.size, text.mmSize(size)],
    [text.volume, text.cm3(volumeText(body.volume))],
    [text.faces, String(body.faces.length)],
  ];
  ui.modelInfo.replaceChildren(
    ...rows.flatMap(([term, detail]) => {
      const dt = globalThis.document.createElement("dt");
      dt.textContent = term;
      const dd = globalThis.document.createElement("dd");
      dd.textContent = detail;
      return [dt, dd];
    }),
  );
  ui.modelInfo.hidden = false;
  ui.modelNote.hidden = true;
  ui.modelEmpty.hidden = true;
  ui.viewportHint.hidden = true;
}

function renderFeatures(state: DocumentState): void {
  const features = state.document.features ?? [];
  ui.featureList.replaceChildren();
  ui.noFeatures.hidden = features.length > 0 || Object.keys(state.document.sketches ?? {}).length > 0;
  ui.extrudeButton.disabled = Object.keys(state.document.sketches ?? {}).length === 0 && !state.body;
  ui.revolveButton.disabled = Object.keys(state.document.sketches ?? {}).length === 0;
  ui.holeButton.disabled = !state.body;
  ui.chamferButton.disabled = !state.body;
  ui.patternButton.disabled = !(state.document.features ?? []).some(
    (f) => f.feature.type === "extrude" || f.feature.type === "hole",
  );
  ui.mirrorButton.disabled = !features.some((f) => mirrorPlanes(f.feature.type).length > 0);
  ui.circularButton.disabled = !(state.document.features ?? []).some(
    (f) => f.feature.type === "extrude" || f.feature.type === "hole" || f.feature.type === "revolve",
  );
  ui.filletButton.disabled = !state.body;
  ui.shellButton.disabled = !state.body;
  ui.pressButton.disabled = !state.body;
  ui.deleteFacesButton.disabled = !state.body;
  element<HTMLButtonElement>("draft").disabled = !state.body;
  element<HTMLButtonElement>("rib").disabled = !state.body;
  ui.combineButton.disabled = (state.bodies?.length ?? 0) < 2;
  const built = state.rollback ?? features.length;
  const order = timelineOrder(
    Object.keys(state.document.sketches ?? {}).map(Number),
    features.map((f) => ("sketch" in f.feature && typeof f.feature.sketch === "number" ? f.feature.sketch : null)),
  );
  let markerPlaced = false;
  for (const [place, entry] of order.entries()) {
    // The feature a sketch leads into; sketches after the last feature have none.
    const next = order.slice(place).find((e) => e.kind === "feature");
    const position = entry.kind === "feature" ? entry.index : (next?.index ?? null);
    if (!markerPlaced && position !== null && position >= built) {
      ui.featureList.append(rollbackMarker());
      markerPlaced = true;
    }
    if (entry.kind === "sketch") {
      const record = state.document.sketches?.[String(entry.id)];
      if (!record) continue;
      const item = globalThis.document.createElement("li");
      item.classList.add("sketch-item");
      item.classList.toggle("rolled", position !== null && position >= built);
      item.title = text.sketchTimelineTitle(record.name);
      item.setAttribute("aria-label", item.title);
      item.tabIndex = 0;
      const icon = globalThis.document.createElement("span");
      icon.className = "icon";
      const sketchIcon = ui.newSketch.querySelector("svg");
      if (sketchIcon) icon.append(sketchIcon.cloneNode(true));
      const label = globalThis.document.createElement("span");
      label.className = "name";
      label.textContent = record.name;
      item.addEventListener("click", () => {
        if (current) editSketch(entry.id, current);
        updateSketchUi();
      });
      item.addEventListener("keydown", (event) => {
        if (event.key === "Enter") item.click();
      });
      item.append(icon, label);
      ui.featureList.append(item);
      continue;
    }
    const index = entry.index;
    const entryFeature = features[index];
    if (!entryFeature) continue;
    const { id, feature, suppressed } = entryFeature;
    const status = state.feature_status[String(id)];
    const item = globalThis.document.createElement("li");
    const failed = status?.state === "failed";
    item.classList.toggle("failed", failed);
    item.classList.toggle("suppressed", suppressed === true);
    item.title = suppressed
      ? text.suppressedTitle(feature.name)
      : failed
      ? text.needsRepair(feature.name, status.reason)
      : text.featureTitle(feature.name, featureDetail(feature, id), feature.type === "import" || feature.type === "reference");
    item.tabIndex = 0;
    // The same icon as the tool that made it.
    const icon = globalThis.document.createElement("span");
    icon.className = "icon";
    const tool =
      feature.type === "extrude"
        ? ui.extrudeButton
        : feature.type === "revolve"
          ? ui.revolveButton
          : globalThis.document.getElementById(
            feature.type === "import" ? "insert-step" : feature.type === "reference" ? "import-mesh" : feature.type,
          );
    const svg = tool?.querySelector("svg");
    if (svg) icon.append(svg.cloneNode(true));
    const name = globalThis.document.createElement("span");
    name.className = "name";
    name.textContent = failed ? `⚠ ${feature.name}` : feature.name;
    item.setAttribute("aria-label", item.title);
    const remove = iconButton({ icon: "close", label: text.delete(feature.name), onClick: (event) => {
      event.stopPropagation();
      guarded(async () => render(await execute("feature.delete", { feature: id })))();
    } });
    const hide = iconButton({ icon: "eye", label: suppressed ? text.unsuppress(feature.name) : text.suppress(feature.name), className: "suppress", onClick: (event) => {
      event.stopPropagation();
      guarded(async () => render(await execute("feature.suppress", { feature: id, suppressed: !suppressed })))();
    } });
    item.addEventListener("click", () => {
      if (feature.type === "import" || feature.type === "reference" || feature.type === "combine" || feature.type === "loft" || feature.type === "sweep" || feature.type === "surface" || feature.type === "sheet_metal" || feature.type === "delete_faces") return; // nothing to edit: re-import to change it
      // While a mirror is being added, a click picks what it mirrors.
      const picking = !ui.mirrorDialog.hidden && editingMirror === null;
      if (picking && mirrorPlanes(feature.type).length > 0) {
        ui.mirrorSource.value = String(id);
        fillMirrorPlanes();
      } else if (feature.type === "mirror") openMirror(id);
      else if (feature.type === "pattern") openPattern(id);
      else if (feature.type === "circular_pattern") openCircular(id);
      else if (feature.type === "hole") openHole(id);
      else if (feature.type === "extrude") openExtrude(id);
      else if (feature.type === "revolve") openRevolve(id);
      else if (feature.type === "rib") openRib(id);
      else openBlend(feature.type === "press_pull" ? "press" : feature.type, id);
    });
    item.addEventListener("keydown", (event) => {
      if (event.key === "Enter") item.click();
      // Alt+Left and Alt+Right move the feature earlier or later in the timeline.
      if (event.altKey && (event.key === "ArrowLeft" || event.key === "ArrowRight")) {
        event.preventDefault();
        const position = index + (event.key === "ArrowLeft" ? -1 : 1);
        if (position >= 0 && position < features.length) {
          guarded(async () => render(await execute("feature.move", { feature: id, position })))();
        }
      }
    });
    item.append(icon, name, hide, remove);
    // Past the marker: not built, as if not there yet.
    item.classList.toggle("rolled", index >= built);
    ui.featureList.append(item);
  }
  if (!markerPlaced && features.length > 0 && built === features.length) ui.featureList.append(rollbackMarker());
  for (const id of ["tl-start", "tl-back"]) element<HTMLButtonElement>(id).disabled = built === 0;
  for (const id of ["tl-forward", "tl-end"]) element<HTMLButtonElement>(id).disabled = built === features.length;
}

/** Moves the history marker: the part as it was after `count` features. */
async function rollTo(count: number): Promise<void> {
  const total = current?.document.features?.length ?? 0;
  const to = Math.max(0, Math.min(count, total));
  render(await request<DocumentState>(to >= total ? { method: "rollback" } : { method: "rollback", to }));
}

/** The draggable marker in the timeline: features after it are not built. */
function rollbackMarker(): HTMLLIElement {
  const marker = globalThis.document.createElement("li");
  marker.className = "rollback-marker";
  marker.title = text.historyMarkerTitle;
  marker.setAttribute("aria-label", text.historyMarker);
  marker.addEventListener("pointerdown", (event) => {
    event.preventDefault();
    marker.setPointerCapture(event.pointerId);
    marker.classList.add("dragging");
    const chips = () => [...ui.featureList.querySelectorAll<HTMLLIElement>("li:not(.rollback-marker)")];
    // The gap nearest the pointer: how many chips lie left of it.
    const gapAt = (x: number) => chips().filter((chip) => {
      const r = chip.getBoundingClientRect();
      return r.left + r.width / 2 < x;
    }).length;
    const move = (e: PointerEvent) => {
      marker.style.transform = `translateX(${e.clientX - event.clientX}px)`;
    };
    const up = (e: PointerEvent) => {
      marker.removeEventListener("pointermove", move);
      marker.removeEventListener("pointerup", up);
      marker.classList.remove("dragging");
      marker.style.transform = "";
      guarded(() => rollTo(gapAt(e.clientX)))();
    };
    marker.addEventListener("pointermove", move);
    marker.addEventListener("pointerup", up);
  });
  return marker;
}

/** The setup whose toolpath is drawn, if any. */
let shownSetup: number | null = null;
/** The setup whose simulated stock is drawn, if any. */
let simulatedSetup: number | null = null;

interface Finding {
  operation: string;
  step: number;
  depth: number;
}
interface SimReport {
  collisions: Finding[];
  gouges: Finding[];
  left: number;
  cut_minutes: number;
  lathe?: boolean;
}

/** What a stock simulation found, in a sentence or two. */
function simulationText(report: SimReport): string {
  const mm = (v: number) => text.mm(formatNumber(Number(shown(v).toFixed(inInches() ? 4 : 2))));
  const list = (items: Finding[]) => items.map((f) => text.findingDepth(f.operation, mm(f.depth))).join(", ");
  const parts = [
    report.collisions.length === 0 ? text.noRapidTouches : text.rapidsIntoStock(list(report.collisions)),
    report.gouges.length === 0 ? text.nothingCutsBelow : text.cutsBelowModel(list(report.gouges)),
    report.left > 0.05 ? (report.lathe ? text.materialLeftLathe : text.materialLeft)(mm(report.left)) : text.machinedToSize,
    text.cuttingTime(formatNumber(Math.round(report.cut_minutes * 10) / 10)),
  ];
  return text.simulated(parts.join(" "));
}

async function simulateSetup(setup: number | null): Promise<void> {
  simulatedSetup = null;
  viewer.setStock(null);
  if (setup !== null) {
    const report = await withJob(text.jobSimulating, () =>
      request<SimReport>({ method: "simulate", setup, cell: 0.5 }),
    );
    if (report === null) {
      if (current) renderSetups(current);
      return;
    }
    // A lathe's simulation is its report: there is no stock to draw.
    if (!report.lathe) {
      viewer.setStock(await simulationMesh(setup));
      simulatedSetup = setup;
    }
    showError(new Error(simulationText(report)));
  }
  if (current) renderSetups(current);
}

function operationText(op: CamOperation): string {
  switch (op.type) {
    case "face":
      return text.opFace;
    case "contour":
      return text.opContour;
    case "pocket":
      if (op.trochoidal) return text.opTrochoidal;
      if (op.adaptive) return text.opAdaptive;
      return op.rest ? text.opRestPocket : text.opPocket;
    case "holes":
      return text.opHoles;
    case "turn":
      return text.turns[op.kind] ?? op.kind;
    case "wire":
      return text.wireOutline;
    case "probe":
      return op.set_offset ? text.opProbeSet : text.opProbeCheck;
    case "engrave":
      return text.opEngrave(current?.document.sketches?.[String(op.sketch)]?.name ?? String(op.sketch));
    case "surface":
      return text.opSurface;
    case "swarf":
      return text.opSwarf;
    case "rough":
      return text.opRough;
    case "waterline":
      return text.opWaterline;
    case "pencil":
      return text.opPencil;
    case "chamfer":
      return text.opChamfer(len(op.width));
  }
}

/** What the settings form does on OK. */
let applyForm: (() => Promise<void>) | null = null;

function openOperation(setup: number, operation: number, definition: OpDefinition): void {
  const fields = opFields(definition);
  openForm(text.operationSettings, fields, async () => {
    const result = opDefinition(definition, fields);
    if (!result.ok) throw new Error(text.opBadNumber(text.opField[result.key] ?? result.key));
    render(await execute("cam.set_operation", { setup, operation, definition: result.definition }));
    if (shownSetup === setup) await showToolpath(setup);
  });
}

// A wire EDM setup with a 0.25 mm wire.
element("cam-add-wire").addEventListener(
  "click",
  guarded(async () => {
    render(await execute("cam.add_wire_setup", { diameter: 0.25 }));
    const post = TARGETS.find((t) => t.key === "generic-wire");
    if (post) chosenTarget = post;
    if (current) renderSetups(current);
  }),
);

// Stress (decision 0081): click the face held, then the face pushed.
element("stress").addEventListener("click", () => {
  closePanels();
  stressPick = {};
  viewer.canvas.style.cursor = "pointer";
  ui.viewportHint.textContent = text.pickFixed;
  ui.viewportHint.hidden = false;
});

/** The force and material, then the answer. */
function askForce(fixed: string, loaded: string): void {
  const number = (key: string, value: string): OpField & { kind: "number" } => ({ key, kind: "number", value, length: false });
  const forces = [number("fx", "0"), number("fy", "0"), number("fz", "-100")];
  const material: OpField = {
    key: "st_material",
    kind: "choice",
    value: "aluminium",
    choices: Object.keys(text.strengths),
    labels: Object.values(text.strengths),
  };
  openForm(text.stressSettings, [...forces, material], async () => {
    const result = await request<{ von_mises: number; displacement: number; factor: number | null; elements: number }>({
      method: "stress",
      fixed: [fixed],
      loads: [{ face: loaded, force: forces.map((f) => Number(f.value)) }],
      material: material.value,
    });
    showError(new Error(text.stressResult(result.von_mises.toFixed(1), text.mm(len(result.displacement)), result.factor?.toFixed(1) ?? null, result.elements)));
  });
}

// Sheet metal (decision 0079): one form for the blank, folds and flat pattern.
element("sheet").addEventListener("click", () => {
  const choices = sheetChoices(
    current?.document.features ?? [],
    (current?.document.sketches ?? {}) as unknown as SheetSketches,
    text.sheetChoice,
    len,
  );
  const first = choices[0]?.[0];
  if (first === undefined) return showError(new Error(text.sheetNoSketch));
  const target: OpField = {
    key: "sm_target",
    kind: "choice",
    value: first,
    choices: choices.map(([value]) => value),
    labels: choices.map(([, label]) => label),
  };
  const number = (key: string, length: boolean, value = ""): OpField & { kind: "number" } => ({ key, kind: "number", value, length });
  const thickness = number("sm_thickness", true, "1");
  const radius = number("sm_radius", true);
  const factor = number("sm_k_factor", false);
  const length = number("sm_length", true, "20");
  const angle = number("sm_angle", false);
  openForm(text.sheetSettings, [target, thickness, radius, factor, length, angle], async () => {
    const [what, id, line] = target.value.split(":");
    const given = (field: { value: string }, key: string) =>
      field.value === "" ? {} : { [key]: Number(field.value) };
    if (what === "flat") {
      const path = await save({
        title: text.sheetSettings,
        defaultPath: `${current?.document.name ?? text.untitled} flat.dxf`,
        filters: [{ name: text.drawingFiles, extensions: ["dxf"] }],
      });
      if (!path) return;
      await request({ method: "flat_pattern", feature: Number(id), path });
      showError(new Error(text.wroteDrawing(path)));
    } else if (what === "blank") {
      render(await execute("sheet.base", { sketch: Number(id), ...given(thickness, "thickness"), ...given(radius, "radius"), ...given(factor, "k_factor") }));
    } else if (what === "flange") {
      render(await execute("sheet.flange", { sheet: Number(id), edge: Number(line), ...given(length, "length"), ...given(angle, "angle") }));
    } else {
      render(await execute("sheet.bend", { sheet: Number(id), line: Number(line), ...given(angle, "angle") }));
    }
  });
});

// Surface bodies (decision 0078): one form, taking what the choice needs.
element("surface").addEventListener("click", () => {
  const type: OpField = { key: "surf_type", kind: "choice", value: "extrude", choices: surfaceTypes };
  const number = (key: string, length = false): OpField & { kind: "number" } => ({ key, kind: "number", value: "", length });
  const keep: OpField = { key: "surf_keep_inside", kind: "flag", value: false };
  const fields = [
    number("surf_sketch"),
    number("surf_sketches"),
    number("surf_surface"),
    number("surf_surfaces"),
    number("surf_distance", true),
    number("surf_angle"),
    number("surf_thickness", true),
  ];
  openForm(text.surfaceSettings, [type, ...fields, keep], async () => {
    const args: Record<string, unknown> = { type: type.value };
    for (const field of fields) {
      const key = field.key.replace("surf_", "");
      if (field.value === "" || !surfaceTakes(String(type.value), key)) continue;
      const list = key === "sketches" || key === "surfaces";
      args[key] = list ? String(field.value).split(",").map(Number) : Number(field.value);
    }
    if (keep.value && surfaceTakes(String(type.value), "keep_inside")) args["keep_inside"] = true;
    render(await execute("feature.surface", args));
  });
  // Only the chosen kind's fields; the rows are in the order of the fields.
  const rows = [...element("op-fields").children] as HTMLElement[];
  const showOwn = (): void => {
    [...fields, keep].forEach((field, i) => {
      const row = rows[i + 1];
      if (row) row.hidden = !surfaceTakes(String(type.value), field.key.replace("surf_", ""));
    });
  };
  rows[0]?.querySelector("select")?.addEventListener("change", showOwn);
  showOwn();
});

// A fourth-axis setup round a cylinder, asking its radius.
element("cam-add-wrap").addEventListener("click", () => {
  const radius: OpField = { key: "radius", kind: "number", length: true, value: "25" };
  openForm(text.wrapSettings, [radius], async () => {
    render(await execute("cam.add_wrap_setup", { radius: Number(radius.value) }));
    const post = TARGETS.find((t) => t.key === "haas-5axis");
    if (post) chosenTarget = post;
    if (current) renderSetups(current);
  });
});

/** Adds a lathe operation, asking for what it cannot do without. */
async function addTurn(setup: number, turn: string): Promise<void> {
  const add = async (more: Record<string, unknown>): Promise<void> => {
    render(await execute("cam.add_operation", { setup, type: "turn", turn, ...more }));
    if (shownSetup === setup) await showToolpath(setup);
  };
  if (turn === "drill") {
    const depth: OpField = { key: "cut_depth", kind: "number", length: true, value: "10" };
    openForm(text.turns["drill"] ?? turn, [depth], () => add({ cut_depth: Number(depth.value) }));
    return;
  }
  if (turn === "thread" || turn === "live_drill") {
    const faces = (current?.body?.faces ?? [])
      .map((names) => names[0])
      .filter((name): name is string => name !== undefined);
    const face: OpField = { key: "face", kind: "choice", choices: faces, value: faces[0] ?? "" };
    const fields: OpField[] = [face];
    const pitch: OpField = { key: "pitch", kind: "number", length: true, value: "1.5" };
    if (turn === "thread") fields.push(pitch);
    openForm(text.turns[turn] ?? turn, fields, () =>
      add(turn === "thread" ? { face: face.value, pitch: Number(pitch.value) } : { face: face.value }),
    );
    return;
  }
  await add({});
}

// A lathe setup about the model's Z axis, on a bar just over the part.
element("cam-add-lathe").addEventListener(
  "click",
  guarded(async () => {
    const bounds = current?.body?.bounds;
    if (!bounds) throw new Error(text.noPartToTurn);
    const across = Math.max(...[bounds.min.x, bounds.max.x, bounds.min.y, bounds.max.y].map(Math.abs));
    render(await execute("cam.add_lathe_setup", { stock_diameter: Math.ceil(2 * across + 2) }));
    const lathePost = TARGETS.find((t) => t.key === "fanuc-lathe");
    if (lathePost) chosenTarget = lathePost;
    if (current) renderSetups(current);
  }),
);

/** Asks which sketch to engrave. */
function openEngrave(setup: number): void {
  const sketches = Object.entries(current?.document.sketches ?? {});
  const last = sketches[sketches.length - 1];
  if (!last) {
    showError(new Error(text.noSketchToEngrave));
    return;
  }
  const field: OpField = {
    key: "sketch",
    kind: "choice",
    choices: sketches.map(([key]) => key),
    labels: sketches.map(([, record]) => record.name),
    value: last[0],
  };
  openForm(text.addEngrave, [field], async () => {
    render(await execute("cam.add_operation", { setup, type: "engrave", sketch: Number(field.value) }));
    if (shownSetup === setup) await showToolpath(setup);
  });
}

/** The rib form: which sketch, how thick, and which side. */
function openRib(editing: number | null): void {
  const feature = current?.document.features?.find((f) => f.id === editing)?.feature;
  const rib = feature?.type === "rib" ? feature : null;
  const sketches = Object.entries(current?.document.sketches ?? {});
  const last = sketches[sketches.length - 1];
  if (!last) {
    showError(new Error(text.noSketchForRib));
    return;
  }
  const fields: OpField[] = [
    { key: "thickness", kind: "number", length: true, value: String(rib?.thickness ?? (inInches() ? toMm(0.125) : 3)) },
    { key: "flip", kind: "flag", value: rib?.flip ?? false },
  ];
  if (!rib) {
    fields.unshift({
      key: "rib_sketch",
      kind: "choice",
      choices: sketches.map(([key]) => key),
      labels: sketches.map(([, record]) => record.name),
      value: last[0],
    });
  }
  openForm(text.rib, fields, async () => {
    const value = (key: string) => fields.find((f) => f.key === key)?.value;
    const args = { thickness: Number(value("thickness")), flip: value("flip") === true };
    render(
      rib
        ? await execute("feature.edit_rib", { feature: editing, ...args })
        : await execute("feature.rib", { sketch: Number(value("rib_sketch")), ...args }),
    );
  });
}

/** A setup's table orientation: typed angles, or a face to turn to the spindle. */
function openTilt(setup: number, tilt: { a: number; c: number; table?: boolean } | undefined): void {
  const faces = (current?.body?.faces ?? [])
    .map((names) => names[0])
    .filter((name): name is string => name !== undefined);
  const face: OpField = {
    key: "tilt_face",
    kind: "choice",
    choices: ["", ...faces],
    labels: [text.useAngles, ...faces],
    value: "",
  };
  const a: OpField = { key: "a", kind: "number", length: false, value: tilt ? String(tilt.a) : "" };
  const c: OpField = { key: "c", kind: "number", length: false, value: tilt ? String(tilt.c) : "" };
  const table: OpField = { key: "table", kind: "flag", value: tilt?.table ?? false };
  openForm(text.tiltSettings, [face, a, c, table], async () => {
    const args: Record<string, unknown> = { setup, table: table.value === true };
    if (face.value !== "") {
      const angles = await request<{ a: number; c: number }>({ method: "face_angles", face: face.value });
      args["a"] = angles.a;
      args["c"] = angles.c;
    } else {
      // Both empty takes the tilt away.
      if (a.value.trim() !== "") args["a"] = Number(a.value);
      if (c.value.trim() !== "") args["c"] = Number(c.value);
    }
    render(await execute("cam.set_tilt", args));
    if (shownSetup === setup) await showToolpath(setup);
  });
}

function openRepeat(setup: number, own: number, repeat: number[], byTool: boolean): void {
  const fields = repeatFields(own, repeat, byTool);
  openForm(text.repeatSettings, fields, async () => {
    render(await execute("cam.set_repeat", { setup, ...repeatArgs(fields) }));
  });
}

function openForm(title: string, fields: OpField[], apply: () => Promise<void>): void {
  applyForm = apply;
  element("op-title").textContent = title;
  const rows = fields.map((field) => {
    const label = globalThis.document.createElement("label");
    const name = text.opField[field.key] ?? field.key;
    if (field.kind === "flag") {
      const box = globalThis.document.createElement("input");
      box.type = "checkbox";
      box.checked = field.value;
      box.addEventListener("change", () => (field.value = box.checked));
      label.className = "check";
      label.append(box, " ", name);
    } else if (field.kind === "choice") {
      const select = globalThis.document.createElement("select");
      for (const [i, choice] of field.choices.entries())
        select.add(new Option(field.labels?.[i] ?? text.opChoice[choice] ?? choice, choice));
      select.value = field.value;
      select.addEventListener("change", () => (field.value = select.value));
      label.append(name, select);
    } else {
      // Lengths are typed in the project's units and kept in millimetres.
      const input = globalThis.document.createElement("input");
      input.type = "text";
      input.inputMode = "decimal";
      input.value = field.length && field.value !== "" ? len(Number(field.value)) : field.value;
      input.addEventListener("input", () => {
        const typed = input.value.trim();
        // What cannot be read stays as typed, and is refused on OK.
        const mm = field.length && typed !== "" ? parseLength(typed) : null;
        field.value = mm === null ? typed : String(mm);
      });
      label.append(name, input);
    }
    return label;
  });
  element("op-fields").replaceChildren(...rows);
  element("op-dialog").hidden = false;
}

function closeOperation(): void {
  applyForm = null;
  element("op-dialog").hidden = true;
}

/** Faces for CAM operations are picked on the part: what to say while picking. */
const pickPrompts: Record<string, string> = {
  contour: text.pickContour,
  pocket: text.pickPocket,
  rest: text.pickRestPocket,
  trochoidal: text.pickTrochoidal,
  adaptive: text.pickAdaptive,
  chamfer: text.pickChamfer,
  probe: text.pickProbe,
  wire: text.pickWire,
  swarf: text.pickSwarf,
};

/** A stress case waiting for its faces to be picked. */
let stressPick: { fixed?: string } | null = null;

/** A CAM operation waiting for its face to be picked. */
let camPick: { setup: number; type: string } | null = null;

/** The drawn toolpath and what of it is shown: one operation or all, and how many moves. */
let shownPath: Toolpath | null = null;
let scrubOperation: number | null = null;
let scrubMoves: number | null = null;

function drawScrubbed(): void {
  viewer.setToolpath(shownPath ? visibleMoves(shownPath, scrubOperation, scrubMoves) : null);
}

async function showToolpath(setup: number | null): Promise<void> {
  if (setup !== null) {
    element("backplot-panel").hidden = true;
    viewer.setBackplot(false);
  }
  const same = setup !== null && setup === shownSetup;
  shownSetup = setup;
  if (setup === null) {
    shownPath = null;
    viewer.setToolpath(null);
  } else {
    try {
      // The plan, or the posted G-code read back and drawn (a backplot).
      const posted = element<HTMLSelectElement>("draw-what").value === "posted";
      shownPath = posted
        ? await postedPreview(setup, chosenTarget.post, chosenTarget.definition)
        : await toolpathPreview(setup);
      // Keep the scrub position across a refresh of the same setup, if it still fits.
      if (!same || (scrubOperation !== null && scrubOperation >= shownPath.operations.length)) scrubOperation = null;
      if (!same) scrubMoves = null;
      drawScrubbed();
    } catch (error) {
      shownPath = null;
      viewer.setToolpath(null);
      shownSetup = null;
      throw error;
    }
  }
  const shown = current;
  if (shown) {
    // Drawing a toolpath plans it afresh: its operations are no longer stale.
    current = { ...shown, stale_operations: (await state()).stale_operations };
    renderSetups(current);
  }
}

/**
 * What the Post… button writes for: a shipped machine (its post, with the
 * program checked against its limits first, decision 0015) or a bare post.
 */
interface Target {
  key: string;
  label: string;
  post: string;
  machine?: string;
  /** A post definition from the post editor, used instead of `post`. */
  definition?: string;
}
const MAZAK_HCN_5000: Target = {
  key: "mazak-hcn-5000",
  label: text.targetNames["mazak-hcn-5000"],
  post: "mazak-smoothg",
  machine: "mazak-hcn-5000",
};
const TARGETS: Target[] = [
  MAZAK_HCN_5000,
  { key: "fanuc-mill", label: text.targetNames["fanuc-mill"], post: "fanuc-mill" },
  { key: "haas-mill", label: text.targetNames["haas-mill"], post: "haas-mill" },
  { key: "fanuc-5axis", label: text.targetNames["fanuc-5axis"], post: "fanuc-5axis" },
  { key: "haas-5axis", label: text.targetNames["haas-5axis"], post: "haas-5axis" },
  { key: "mach3-mill", label: text.targetNames["mach3-mill"], post: "mach3-mill" },
  { key: "mach4-mill", label: text.targetNames["mach4-mill"], post: "mach4-mill" },
  { key: "linuxcnc-mill", label: text.targetNames["linuxcnc-mill"], post: "linuxcnc-mill" },
  { key: "siemens-mill", label: text.targetNames["siemens-mill"], post: "siemens-mill" },
  { key: "mazak-smoothg", label: text.targetNames["mazak-smoothg"], post: "mazak-smoothg" },
  { key: "grbl", label: text.targetNames.grbl, post: "grbl" },
  { key: "fanuc-lathe", label: text.targetNames["fanuc-lathe"], post: "fanuc-lathe" },
  { key: "haas-lathe", label: text.targetNames["haas-lathe"], post: "haas-lathe" },
  { key: "generic-wire", label: text.targetNames["generic-wire"], post: "generic-wire" },
];
let chosenTarget = MAZAK_HCN_5000;

/** Posts one setup, or all of them as one program when `setup` is a list. */
async function postSetup(setup: number | number[], name: string): Promise<void> {
  const { post, machine, definition } = chosenTarget;
  const which = Array.isArray(setup) ? { setups: setup } : { setup };
  const lift = Number(element<HTMLSelectElement>("prove-out").value) || null;
  const path = await save({
    title: text.saveGcode,
    defaultPath: lift === null ? `${name}.nc` : `${name}-air-cut-${lift}.nc`,
    filters: [{ name: text.gcodeFiles, extensions: ["nc", "tap", "ngc"] }],
  });
  if (!path) return;
  // Every check first; the report goes next to the program.
  const reportPath = path.replace(/\.[^./\\]*$/, "") + ".report.txt";
  const report = await withJob(text.jobVerifying, () =>
    request<Verification>({
      method: "verify",
      post,
      definition,
      machine,
      setups: Array.isArray(setup) ? setup : [setup],
      path: reportPath,
    }),
  );
  if (report === null) return;
  if (report.verdict === "problems") {
    const list = report.problems.map((p) => `• ${p}`).join("\n");
    const go = await ask(
      text.checksFound(report.problems.length, list, reportPath),
      { title: text.verificationProblems, kind: "warning", okLabel: text.saveAnyway, cancelLabel: text.dontSave },
    );
    if (!go) {
      showReport(report);
      return;
    }
  }
  // An override is recorded in the program's header (docs/safety.md, gate 4).
  const result = await request<{ gcode: string; notes: string[] }>({
    method: "post",
    post,
    definition,
    machine,
    ...which,
    path,
    override: report.verdict === "problems",
    ...(lift === null ? {} : { prove_out: lift }),
  });
  const lines = result.gcode.split("\n").length;
  if (lift !== null) {
    showError(new Error(text.savedProveOut(lines, lift)));
    return;
  }
  const verdict =
    report.verdict === "problems"
      ? text.verdictProblems
      : report.verdict === "review"
        ? text.verdictReview(report.review.length)
        : text.verdictClear;
  showError(new Error(text.savedGcode(lines, verdict)));
}

interface Verification {
  verdict: "problems" | "review" | "clear";
  problems: string[];
  review: string[];
  text: string;
}

/** Shows a verification report in its panel. */
function showReport(report: Verification): void {
  const panel = element("report-dialog");
  element("report-text").textContent = report.text;
  panel.dataset["verdict"] = report.verdict;
  panel.hidden = false;
}

/** The scrub controls under a setup whose toolpath is drawn: an operation and a move slider. */
function scrubRow(path: Toolpath, onMove?: (segment: number) => void): HTMLElement {
  const row = globalThis.document.createElement("div");
  row.className = "scrub-row";
  row.title = text.scrubTitle;
  const which = globalThis.document.createElement("select");
  const all = globalThis.document.createElement("option");
  all.value = "";
  all.textContent = text.scrubAll;
  which.append(all);
  path.operations.forEach((operation, index) => {
    const option = globalThis.document.createElement("option");
    option.value = String(index);
    option.textContent = text.operationOption(index + 1, operation.name);
    which.append(option);
  });
  which.value = scrubOperation === null ? "" : String(scrubOperation);
  const slider = globalThis.document.createElement("input");
  slider.type = "range";
  slider.min = "0";
  slider.setAttribute("aria-label", text.scrubSliderLabel);
  const label = globalThis.document.createElement("span");
  label.className = "scrub-count";
  const sync = (): void => {
    const [first, end] = operationRange(path, scrubOperation);
    const total = end - first;
    slider.max = String(total);
    const at = Math.min(scrubMoves ?? total, total);
    slider.value = String(at);
    label.textContent = text.scrubMoves(at, total);
  };
  sync();
  which.addEventListener("change", () => {
    scrubOperation = which.value === "" ? null : Number(which.value);
    scrubMoves = null;
    sync();
    drawScrubbed();
  });
  // Dragging only redraws the toolpath: rebuilding the list would drop the slider mid-drag.
  slider.addEventListener("input", () => {
    const total = Number(slider.max);
    scrubMoves = Number(slider.value) >= total ? null : Number(slider.value);
    label.textContent = text.scrubMoves(Number(slider.value), total);
    drawScrubbed();
    if (onMove && Number(slider.value) > 0) {
      onMove(operationRange(path, scrubOperation)[0] + Number(slider.value) - 1);
    }
  });
  row.append(which, slider, label);
  return row;
}

function renderSetups(state: DocumentState): void {
  const setups = state.document.cam?.setups ?? [];
  ui.setupList.replaceChildren();
  ui.noSetups.hidden = setups.length > 0;
  element<HTMLButtonElement>("cam-post-all").disabled = setups.length < 2;
  element<HTMLButtonElement>("cam-setup-sheet").disabled = setups.length < 1;
  for (const { id, setup } of setups) {
    const item = globalThis.document.createElement("li");
    item.classList.toggle("showing", shownSetup === id);
    const head = globalThis.document.createElement("div");
    head.className = "head";
    const name = globalThis.document.createElement("span");
    name.className = "name";
    const table = setup.index === undefined ? "" : text.tableAngle(setup.index);
    name.textContent = text.setupName(setup.name, 53 + setup.work_offset, table);
    const show = globalThis.document.createElement("button");
    show.type = "button";
    show.className = "secondary";
    show.textContent = shownSetup === id ? text.hide : text.show;
    show.addEventListener("click", guarded(() => showToolpath(shownSetup === id ? null : id)));
    const post = globalThis.document.createElement("button");
    post.type = "button";
    post.className = "secondary";
    post.textContent = text.post;
    post.addEventListener("click", guarded(() => postSetup(id, `${state.document.name} ${setup.name}`)));
    const controller = globalThis.document.createElement("select");
    controller.title = text.controllerTitle;
    for (const target of TARGETS) {
      const option = globalThis.document.createElement("option");
      option.value = target.key;
      option.textContent = target.label;
      option.selected = target === chosenTarget;
      controller.append(option);
    }
    controller.addEventListener("change", () => {
      chosenTarget = TARGETS.find((t) => t.key === controller.value) ?? MAZAK_HCN_5000;
      if (current) renderSetups(current);
    });
    const remove = globalThis.document.createElement("button");
    remove.type = "button";
    remove.className = "secondary";
    remove.textContent = text.removeMark;
    remove.title = text.deleteSetup;
    remove.addEventListener(
      "click",
      guarded(async () => {
        if (shownSetup === id) await showToolpath(null);
        render(await execute("cam.remove_setup", { setup: id }));
      }),
    );
    const repeat = globalThis.document.createElement("button");
    repeat.type = "button";
    repeat.className = "secondary";
    repeat.textContent = text.repeatMark;
    repeat.title = text.repeatSettings;
    repeat.addEventListener("click", () =>
      openRepeat(id, setup.work_offset, setup.repeat ?? [], setup.repeat_by_tool ?? false),
    );
    head.append(name, show, controller, post, repeat);
    if (setup.lathe === undefined && setup.wire === undefined) {
      const tilt = globalThis.document.createElement("button");
      tilt.type = "button";
      tilt.className = "secondary";
      tilt.textContent = text.tiltMark;
      tilt.title = text.tiltSettings;
      tilt.addEventListener("click", () => openTilt(id, setup.tilt));
      head.append(tilt);
    }
    head.append(remove);
    const ops = globalThis.document.createElement("ol");
    ops.className = "ops";
    for (const op of setup.operations) {
      const li = globalThis.document.createElement("li");
      li.textContent = operationText(op.operation);
      li.title = text.doubleClickToDelete;
      if (state.stale_operations.includes(op.id)) {
        const mark = globalThis.document.createElement("span");
        mark.className = "stale";
        mark.textContent = text.staleMarker;
        mark.title = text.staleTitle;
        li.append(" ", mark);
      }
      li.addEventListener(
        "dblclick",
        guarded(async () => render(await execute("cam.remove_operation", { setup: id, operation: op.id }))),
      );
      if (opFields(op.operation as OpDefinition).length > 0) {
        const edit = globalThis.document.createElement("button");
        edit.type = "button";
        edit.className = "secondary op-edit";
        edit.textContent = text.editOperation;
        edit.addEventListener("click", () => openOperation(id, op.id, op.operation as OpDefinition));
        // Two quick clicks on the button must not delete the operation.
        edit.addEventListener("dblclick", (event) => event.stopPropagation());
        li.append(" ", edit);
      }
      ops.append(li);
    }
    const row = globalThis.document.createElement("div");
    row.className = "row";
    const kind = globalThis.document.createElement("select");
    const lathe = setup.lathe !== undefined;
    const wire = setup.wire !== undefined;
    const milling: [string, string][] = [
      ["face", text.addFace],
      ["rough", text.addRough],
      ["surface", text.addSurface],
      ["waterline", text.addWaterline],
      ["pencil", text.addPencil],
      ["contour", text.addContour],
      ["pocket", text.addPocket],
      ["rest", text.addRestPocket],
      ["trochoidal", text.addTrochoidal],
      ["adaptive", text.addAdaptive],
      ["holes", text.addHoles],
      ["chamfer", text.addChamfer],
      ["engrave", text.addEngrave],
      ["probe", text.addProbe],
      ["swarf", text.addSwarf],
    ];
    const turning: [string, string][] = Object.entries(text.turns).map(([turn, label]) => [`turn:${turn}`, label]);
    const cuts: [string, string][] = [["wire", text.wireOutline]];
    const round: [string, string][] = [["engrave", text.addEngrave]];
    const offered = setup.wrap !== undefined ? round : wire ? cuts : lathe ? turning : milling;
    for (const [value, label] of offered) {
      const option = globalThis.document.createElement("option");
      option.value = value ?? "";
      option.textContent = label ?? "";
      kind.append(option);
    }
    const add = globalThis.document.createElement("button");
    add.type = "button";
    add.className = "secondary";
    add.textContent = text.add;
    add.addEventListener(
      "click",
      guarded(async () => {
        const type = kind.value;
        if (type.startsWith("turn:")) {
          await addTurn(id, type.slice(5));
          return;
        }
        if (type === "engrave") {
          openEngrave(id);
          return;
        }
        const prompt = pickPrompts[type];
        if (prompt) {
          closePanels();
          camPick = { setup: id, type };
          viewer.canvas.style.cursor = "pointer";
          ui.viewportHint.textContent = prompt;
          ui.viewportHint.hidden = false;
          return;
        }
        // These cut with a ball end mill, which the starting library has not.
        const balls = Object.values(current?.document.cam?.tools ?? {}).some(
          (tool) => (tool as { kind?: { type?: string } }).kind?.type === "ball_mill",
        );
        if (!balls && ["surface", "waterline", "pencil"].includes(type)) render(await addBallMill());
        render(await execute("cam.add_operation", { setup: id, type }));
        if (shownSetup === id) await showToolpath(id);
      }),
    );
    const detect = globalThis.document.createElement("button");
    detect.type = "button";
    detect.className = "secondary";
    detect.textContent = text.detect;
    detect.title = text.detectTitle;
    detect.addEventListener(
      "click",
      guarded(async () => {
        const found = await request<{ operations: unknown[]; notes: string[] }>({ method: "detect", setup: id });
        if (found.operations.length > 0) {
          render(await execute("cam.add_operations", { setup: id, operations: found.operations }));
          if (shownSetup === id) await showToolpath(id);
        }
        const added =
          found.operations.length === 0
            ? text.nothingNew
            : text.addedOperations(found.operations.length);
        if (found.notes.length > 0 || found.operations.length === 0) {
          showError(new Error(`${added} ${found.notes.join(" ")}`.trim()));
        }
      }),
    );
    const simulate = globalThis.document.createElement("button");
    simulate.type = "button";
    simulate.className = "secondary";
    simulate.textContent = simulatedSetup === id ? text.hideStock : text.simulate;
    simulate.title = text.simulateTitle;
    simulate.addEventListener(
      "click",
      guarded(() => simulateSetup(simulatedSetup === id ? null : id)),
    );
    row.append(kind, add, detect, simulate);
    // The vise holding the stock (decision 0020): how much it grips, from
    // the stock's bottom up; empty for none. Its jaws are checked against
    // every tool in the simulation.
    const viseRow = globalThis.document.createElement("label");
    viseRow.className = "vise-row";
    viseRow.title = text.viseTitle;
    const vise = globalThis.document.createElement("input");
    vise.type = "text";
    vise.inputMode = "decimal";
    vise.placeholder = text.noVise;
    vise.value = setup.vise ? String(shown(setup.vise.grip)) : "";
    const along = globalThis.document.createElement("select");
    for (const [value, label] of [
      ["x", text.jawsFrontBack],
      ["y", text.jawsLeftRight],
    ] as const) {
      const option = globalThis.document.createElement("option");
      option.value = value;
      option.textContent = label;
      along.append(option);
    }
    along.value = setup.vise?.along ?? "x";
    // The fixed body under the parallels: how far below the stock's bottom
    // its floor stands; empty for none.
    const body = globalThis.document.createElement("input");
    body.type = "text";
    body.inputMode = "decimal";
    body.placeholder = text.noViseBody;
    body.title = text.viseBodyTitle;
    body.value = setup.vise?.body === undefined ? "" : String(shown(setup.vise.body));
    body.disabled = !setup.vise;
    const applyVise = guarded(async () => {
      const grip = vise.value.trim() === "" ? null : fieldMm(vise.value);
      const floor = parseBody(textToMm(body.value));
      if (floor.kind === "refused") {
        body.value = setup.vise?.body === undefined ? "" : String(shown(setup.vise.body));
        throw new Error(text.viseBodyRefused[floor.reason]);
      }
      render(
        await execute(
          "cam.set_vise",
          grip === null
            ? { setup: id }
            : {
                setup: id,
                grip,
                along: along.value,
                jaw: setup.vise?.jaw ?? 25,
                ...(floor.kind === "depth" ? { body: floor.value } : {}),
              },
        ),
      );
    });
    vise.addEventListener("change", applyVise);
    along.addEventListener("change", applyVise);
    body.addEventListener("change", applyVise);
    viseRow.append(text.viseLabel, vise, along, body);
    // Which body this setup machines, once there are several (decision 0036).
    const bodies = state.bodies ?? [];
    if (bodies.length > 1) {
      const choice = globalThis.document.createElement("select");
      choice.append(new Option(text.chooseBody, ""), ...bodies.map((b) => new Option(text.bodyName(b.name), String(b.feature))));
      choice.value = setup.body === undefined ? "" : String(setup.body);
      choice.addEventListener("change", () => {
        const picked = choice.value === "" ? {} : { body: Number(choice.value) };
        guarded(async () => render(await execute("cam.set_setup_body", { setup: id, ...picked })))();
      });
      const bodyRow = globalThis.document.createElement("label");
      bodyRow.append(text.setupBody, choice);
      item.append(bodyRow);
    }
    item.append(head, ops);
    if (shownSetup === id && shownPath) item.append(scrubRow(shownPath));
    item.append(row, viseRow);
    ui.setupList.append(item);
  }
}

/** One line about a feature for the timeline. */
function featureDetail(feature: import("./api").Feature, id?: number): string {
  if (feature.type === "extrude") {
    const fx = feature.distance_expression ? "ƒ " : "";
    return text.extrudeDetail(fx, feature.operation === "cut", len(feature.distance));
  }
  if (feature.type === "revolve") {
    const fx = feature.angle_expression ? "ƒ " : "";
    return text.revolveDetail(fx, feature.operation === "cut", formatNumber(feature.angle));
  }
  if (feature.type === "sweep") return text.sweepDetail(feature.operation === "cut");
  if (feature.type === "sheet_metal")
    return text.sheetDetail(len(feature.sheet.thickness), feature.sheet.folds?.length ?? 0);
  if (feature.type === "surface") return text.surfaceDetail(feature.surface.type);
  if (feature.type === "loft") return text.loftDetail(feature.operation === "cut", feature.sketches.length);
  if (feature.type === "combine") return text.combineDetail(feature.operation, feature.tools.length);
  if (feature.type === "chamfer") return text.chamferDetail(len(feature.distance));
  if (feature.type === "pattern") {
    const source = current?.document.features?.find((f) => f.id === feature.feature)?.feature.name ?? "?";
    return text.patternDetail(feature.count_x, feature.count_y, source);
  }
  if (feature.type === "mirror") {
    const source = current?.document.features?.find((f) => f.id === feature.feature)?.feature.name ?? "?";
    return text.mirrorDetail(text.mirrorPlane[feature.plane], source);
  }
  if (feature.type === "circular_pattern") {
    const source = current?.document.features?.find((f) => f.id === feature.feature)?.feature.name ?? "?";
    return text.circularDetail(feature.count, formatNumber(feature.angle), source);
  }
  if (feature.type === "fillet") return text.filletDetail(len(feature.radius));
  if (feature.type === "press_pull") return text.pressDetail(len(feature.distance));
  if (feature.type === "rib") return text.ribDetail(len(feature.thickness));
  if (feature.type === "draft") return text.draftDetail(feature.angle, feature.faces.length);
  if (feature.type === "delete_faces") return text.deleteFacesDetail(feature.faces.length);
  if (feature.type === "shell") return text.shellDetail(len(feature.thickness), feature.faces.length);
  if (feature.type === "reference") {
    const triangles = id === undefined ? undefined : current?.references?.[String(id)]?.triangles;
    return text.referenceDetail(feature.source, triangles);
  }
  if (feature.type === "import") {
    const size =
      feature.bytes >= 1048576
        ? text.megabytes(formatNumber(feature.bytes / 1048576))
        : text.kilobytes(Math.ceil(feature.bytes / 1024));
    return text.importDetail(feature.operation === "cut", feature.source, size);
  }
  const { spec, points } = feature;
  const size = spec.thread ? spec.thread.size.replace(/x.*/, "") : `Ø${len(spec.diameter)}`;
  const depth = spec.depth === "through" ? text.thru : text.deep(len(spec.depth.blind));
  return text.holeDetail(points.length, size, Boolean(spec.counterbore), depth);
}

/** Points no curve is drawn from: where holes go. */
function freePoints(id: string, state: DocumentState): number[] {
  const entities = state.document.sketches?.[id]?.sketch.entities ?? {};
  const used = new Set<number>();
  for (const e of Object.values(entities)) {
    const g = e.geometry;
    if (g.type === "line") [g.start, g.end].forEach((p) => used.add(p));
    if (g.type === "circle") used.add(g.center);
    if (g.type === "arc") [g.center, g.start, g.end].forEach((p) => used.add(p));
    if (g.type === "spline") g.through.forEach((p) => used.add(p));
    if (g.type === "ellipse") [g.center, g.major].forEach((p) => used.add(p));
    if (g.type === "text") used.add(g.at);
  }
  return Object.entries(entities)
    .filter(([key, e]) => e.geometry.type === "point" && !e.construction && !used.has(Number(key)))
    .map(([key]) => Number(key));
}

let editingHole: number | null = null;
let editingPattern: number | null = null;

function openPattern(feature: number | null): void {
  if (!current) return;
  closeExtrude();
  closeRevolve();
  closeHole();
  closeBlend();
  closePattern();
  editingPattern = feature;
  const features = current.document.features ?? [];
  ui.patternSource.replaceChildren(
    ...features
      .filter((f) => f.feature.type === "extrude" || f.feature.type === "hole")
      .map((f) => {
        const option = globalThis.document.createElement("option");
        option.value = String(f.id);
        option.textContent = f.feature.name;
        return option;
      }),
  );
  const existing = features.find((f) => f.id === feature)?.feature;
  if (existing?.type === "pattern") {
    ui.patternTitle.textContent = text.edit(existing.name);
    ui.patternSource.value = String(existing.feature);
    ui.patternSource.disabled = true;
    ui.patternCountX.value = String(existing.count_x);
    ui.patternSpacingX.value = String(shown(existing.spacing_x));
    ui.patternCountY.value = String(existing.count_y);
    ui.patternSpacingY.value = String(shown(existing.spacing_y));
  } else {
    ui.patternTitle.textContent = text.pattern;
    ui.patternSource.disabled = false;
    const last = ui.patternSource.options[ui.patternSource.options.length - 1];
    if (last) ui.patternSource.value = last.value;
  }
  ui.patternDialog.hidden = false;
  ui.patternSource.focus();
}

function closePattern(): void {
  ui.patternDialog.hidden = true;
  editingPattern = null;
  ui.circularDialog.hidden = true;
  editingCircular = null;
  ui.mirrorDialog.hidden = true;
  editingMirror = null;
}

let editingMirror: number | null = null;

function fillMirrorPlanes(): void {
  const source = current?.document.features?.find((f) => f.id === Number(ui.mirrorSource.value));
  const chosen = ui.mirrorPlane.value;
  const planes = mirrorPlanes(source?.feature.type ?? "");
  ui.mirrorPlane.replaceChildren(...planes.map((plane) => new Option(text.mirrorPlane[plane], plane)));
  if (planes.some((plane) => plane === chosen)) ui.mirrorPlane.value = chosen;
}

function openMirror(feature: number | null): void {
  if (!current) return;
  closeExtrude();
  closeRevolve();
  closeHole();
  closeBlend();
  closePattern();
  editingMirror = feature;
  const features = current.document.features ?? [];
  const sources = features.filter((f) => mirrorPlanes(f.feature.type).length > 0);
  ui.mirrorSource.replaceChildren(...sources.map((f) => new Option(f.feature.name, String(f.id))));
  const existing = features.find((f) => f.id === feature)?.feature;
  const editing = existing?.type === "mirror" ? existing : null;
  element("mirror-title").textContent = editing ? text.edit(editing.name) : page["mirror-title"];
  ui.mirrorSource.disabled = editing !== null;
  ui.mirrorSource.value = String(editing ? editing.feature : sources[sources.length - 1]?.id);
  fillMirrorPlanes();
  if (editing) ui.mirrorPlane.value = editing.plane;
  ui.mirrorDialog.hidden = false;
  ui.mirrorPlane.focus();
}

let editingCircular: number | null = null;

/** The centre choices for a source feature: the sketch origin and the points of its sketch. */
function fillCircularCenters(source: number, chosen: number | undefined): void {
  if (!current) return;
  const features = current.document.features ?? [];
  const feature = features.find((f) => f.id === source)?.feature;
  const sketchId =
    feature && (feature.type === "extrude" || feature.type === "hole" || feature.type === "revolve")
      ? feature.sketch
      : undefined;
  const entities = sketchId === undefined ? {} : (current.document.sketches?.[String(sketchId)]?.sketch.entities ?? {});
  const origin = globalThis.document.createElement("option");
  origin.value = "";
  origin.textContent = text.sketchOrigin;
  const options = Object.entries(entities)
    .filter(([, e]) => e.geometry.type === "point")
    .map(([key, e]) => {
      const option = globalThis.document.createElement("option");
      option.value = key;
      const g = e.geometry;
      option.textContent =
        g.type === "point" ? text.pointLabel(Number(key), len(g.at.x), len(g.at.y)) : key;
      return option;
    });
  ui.circularCenter.replaceChildren(origin, ...options);
  ui.circularCenter.value = chosen === undefined ? "" : String(chosen);
}

function openCircular(feature: number | null): void {
  if (!current) return;
  closeExtrude();
  closeRevolve();
  closeHole();
  closeBlend();
  closePattern();
  editingCircular = feature;
  const features = current.document.features ?? [];
  ui.circularSource.replaceChildren(
    ...features
      .filter((f) => f.feature.type === "extrude" || f.feature.type === "hole" || f.feature.type === "revolve")
      .map((f) => {
        const option = globalThis.document.createElement("option");
        option.value = String(f.id);
        option.textContent = f.feature.name;
        return option;
      }),
  );
  const existing = features.find((f) => f.id === feature)?.feature;
  if (existing?.type === "circular_pattern") {
    ui.circularTitle.textContent = text.edit(existing.name);
    ui.circularSource.value = String(existing.feature);
    ui.circularSource.disabled = true;
    ui.circularCount.value = String(existing.count);
    ui.circularAngle.value = String(existing.angle);
    fillCircularCenters(existing.feature, existing.center);
  } else {
    ui.circularTitle.textContent = text.circularPattern;
    ui.circularSource.disabled = false;
    const last = ui.circularSource.options[ui.circularSource.options.length - 1];
    if (last) ui.circularSource.value = last.value;
    fillCircularCenters(Number(ui.circularSource.value), undefined);
  }
  ui.circularDialog.hidden = false;
  ui.circularSource.focus();
}

/** The chamfer or fillet being set up: which kind, the picked faces, and
 * the feature being edited (then no picking). */
type BlendKindUi = "chamfer" | "fillet" | "shell" | "press" | "delete" | "draft";
let blending: { kind: BlendKindUi; faces: number[]; edges: number[]; editing: number | null } | null =
  null;

/** Takes one change back, for a preview's Cancel. */
async function undoOne(): Promise<void> {
  render(await request<DocumentState>({ method: "undo" }));
}

/** Runs a command for a preview and returns the feature it made or changed. */
async function previewed(command: string, args: Record<string, unknown>, feature: number | null): Promise<number> {
  const next = await execute(command, feature === null ? args : { ...args, feature });
  render(next);
  return feature ?? (next.document.features ?? []).at(-1)!.id;
}

/** The chamfer, fillet or shell being shaped. */
let blendPreview: Preview | null = null;

/** Names of the picked faces, each its face's own. */
function pickedFaces(): string[] {
  return (blending?.faces ?? []).map((f) => {
    const name = uniqueFaceName(f);
    if (!name) throw new Error(text.pickedFaceNoName);
    return name;
  });
}

/** The arguments of a new chamfer or fillet from the picks. */
function blendArgs(size: number): Record<string, unknown> {
  const faces = pickedFaces();
  // An edge is named by its two faces; that pair must meet only there.
  const joins = current?.body?.edges ?? [];
  const edges = (blending?.edges ?? []).map((e) => {
    const [a, b] = joins[e] ?? [-1, -1];
    const na = uniqueFaceName(a);
    const nb = uniqueFaceName(b);
    const same = joins.filter(([x, y]) => (x === a && y === b) || (x === b && y === a)).length;
    if (!na || !nb || a === b || same !== 1) throw new Error(text.pickedEdgeNoName);
    return [na, nb];
  });
  const args: Record<string, unknown> = { [blending?.kind === "chamfer" ? "distance" : "radius"]: size };
  if (faces.length > 0) args["faces"] = faces;
  if (edges.length > 0) args["edges"] = edges;
  return args;
}

/** Sends what the chamfer, fillet or shell panel says, if it says enough. */
async function sendBlend(made: number | null): Promise<number | null> {
  const size = fieldMm(ui.blendSize.value);
  if (!blending || !Number.isFinite(size) || size <= 0) return null;
  const existing = blending.editing ?? made;
  const shell = blending.kind === "shell";
  if (existing !== null) {
    return previewed(shell ? "feature.edit_shell" : "feature.edit_blend", shell ? { thickness: size } : { size }, existing);
  }
  if (blending.faces.length === 0 && blending.edges.length === 0) return null;
  const made_ = shell
    ? await previewed("feature.shell", { faces: pickedFaces(), thickness: size }, null)
    : await previewed(`feature.${blending.kind}`, blendArgs(size), null);
  // The picks are of the part as it was: their marks would be in the wrong place.
  viewer.highlightFaces([]);
  viewer.highlightEdges([]);
  return made_;
}

function updateBlendPreview(): void {
  const preview = blendPreview;
  if (preview) guarded(() => preview.update())();
}

/** A click that adds or removes a chamfer, fillet or shell pick. The preview
 * comes off first, so the click lands on the part being picked from. */
async function pickForBlend(x: number, y: number): Promise<void> {
  await blendPreview?.drop();
  await bodyLoaded;
  if (!blending) return;
  // An edge near the pointer wins over the face under it.
  const edge = blending.kind !== "chamfer" && blending.kind !== "fillet" ? null : viewer.edgeAt(x, y);
  if (edge !== null) {
    blending.edges = blending.edges.includes(edge) ? blending.edges.filter((e) => e !== edge) : [...blending.edges, edge];
  } else {
    const face = viewer.faceAt(x, y);
    if (face === null) return;
    blending.faces = blending.faces.includes(face) ? blending.faces.filter((f) => f !== face) : [...blending.faces, face];
  }
  syncBlend();
  await blendPreview?.update();
}

function syncBlend(): void {
  if (!blending) return;
  const faces = blending.faces.length;
  const edges = blending.edges.length;
  const picked = [
    faces ? text.faceCount(faces) : "",
    edges ? text.edgeCount(edges) : "",
  ]
    .filter(Boolean)
    .join(text.and);
  // Shells, press/pull and deletion pick faces only.
  const facesOnly = ["shell", "press", "delete", "draft"].includes(blending.kind);
  const ask: Record<BlendKindUi, string> = {
    chamfer: text.pickEdges,
    fillet: text.pickEdges,
    shell: text.pickShellFaces,
    press: text.pickPressFace,
    delete: text.pickDeleteFaces,
    draft: text.pickDraftFaces,
  };
  ui.blendPicked.textContent =
    blending.editing !== null
      ? facesOnly
        ? blending.kind === "draft"
          ? text.draftFacesStay
          : text.facesStay
        : text.edgesStay
      : picked === ""
        ? ask[blending.kind]
        : text.pickedMore(picked);
  viewer.highlightFaces(blending.faces);
  viewer.highlightEdges(blending.edges);
}

function openBlend(kind: BlendKindUi, feature: number | null): void {
  if (!current) return;
  closeExtrude();
  closeRevolve();
  closeHole();
  const existing = current.document.features?.find((f) => f.id === feature)?.feature;
  blending = { kind, faces: [], edges: [], editing: feature };
  const labels: Record<BlendKindUi, string> = {
    chamfer: text.chamfer,
    fillet: text.fillet,
    shell: text.shell,
    press: text.pressPull,
    delete: text.deleteFaces,
    draft: text.draft,
  };
  const sizes: Record<BlendKindUi, string> = {
    chamfer: text.distanceMm,
    fillet: text.radiusMm,
    shell: text.wallThicknessMm,
    press: text.pressDistanceMm,
    delete: "",
    draft: text.draftAngle,
  };
  ui.blendTitle.textContent = existing ? text.edit(existing.name) : labels[kind];
  ui.blendSizeLabel.textContent = sizes[kind];
  // Deleting faces takes no number.
  ui.blendSizeLabel.hidden = kind === "delete";
  ui.blendSize.hidden = kind === "delete";
  ui.blendSize.required = kind !== "delete";
  if (existing?.type === "chamfer") ui.blendSize.value = String(shown(existing.distance));
  else if (existing?.type === "fillet") ui.blendSize.value = String(shown(existing.radius));
  else if (existing?.type === "shell") ui.blendSize.value = String(shown(existing.thickness));
  else if (existing?.type === "press_pull") ui.blendSize.value = String(shown(existing.distance));
  else if (existing?.type === "draft") ui.blendSize.value = String(existing.angle);
  // An angle is the same in any units.
  else if (kind === "draft") ui.blendSize.value = "3";
  else {
    const [metric, inch] = kind === "chamfer" ? ["0.5", "0.02"] : kind === "press" ? ["5", "0.25"] : ["2", "0.0625"];
    ui.blendSize.value = inInches() ? inch! : metric!;
  }
  viewer.canvas.style.cursor = feature === null ? "pointer" : "";
  blendPreview = kind === "chamfer" || kind === "fillet" || kind === "shell" ? new Preview(sendBlend, undoOne) : null;
  ui.blendDialog.hidden = false;
  syncBlend();
}

/** The face being pulled, shown on the part as it changes. */
let press: {
  face: string;
  centre: [number, number, number];
  normal: [number, number, number];
  feature: number | null;
  /** Changes to undo on Cancel. */
  steps: number;
  busy: boolean;
  again: boolean;
} | null = null;

/** Starts pulling a picked face: the arrow appears and the part follows. */
function startPress(picked: number): void {
  const name = uniqueFaceName(picked);
  if (!name) throw new Error(text.pickedFaceNoName);
  const found = viewer.faceCentre(picked);
  if (!found) return;
  press = { face: name, ...found, feature: null, steps: 0, busy: false, again: false };
  viewer.canvas.style.cursor = "";
  viewer.highlightFaces([]);
  ui.blendPicked.textContent = text.dragArrow;
  viewer.setHandle(press.centre, press.normal, fieldMm(ui.blendSize.value) || 0);
  guarded(pushPress)();
}

/** Sends the distance to the model; changes that arrive meanwhile are merged. */
async function pushPress(): Promise<void> {
  const live = press;
  if (!live) return;
  if (live.busy) {
    live.again = true;
    return;
  }
  live.busy = true;
  try {
    do {
      live.again = false;
      const distance = fieldMm(ui.blendSize.value);
      // No move at all is not a feature.
      if (!Number.isFinite(distance) || distance === 0) break;
      const next =
        live.feature === null
          ? await execute("feature.press_pull", { face: live.face, distance })
          : await execute("feature.edit_press_pull", { feature: live.feature, distance });
      live.steps += 1;
      live.feature ??= (next.document.features ?? []).at(-1)?.id ?? null;
      render(next);
      if (press === live) viewer.setHandle(live.centre, live.normal, fieldMm(ui.blendSize.value) || 0);
    } while (live.again && press === live);
  } finally {
    live.busy = false;
  }
}

/** Undoes what the panel did to the part, then closes it. */
async function cancelBlend(): Promise<void> {
  const live = press;
  const preview = blendPreview;
  closeBlend();
  await preview?.drop();
  if (!live) return;
  // Let a send in flight finish, so its change is undone too.
  while (live.busy) await new Promise((resolve) => setTimeout(resolve, 20));
  let next: DocumentState | null = null;
  for (let i = 0; i < live.steps; i++) next = await request<DocumentState>({ method: "undo" });
  if (next) render(next);
}

function closeBlend(): void {
  if (press) viewer.setHandle(null);
  press = null;
  blendPreview = null;
  blending = null;
  ui.blendDialog.hidden = true;
  viewer.canvas.style.cursor = "";
  viewer.highlightFaces([]);
  viewer.highlightEdges([]);
}

function syncHoleFields(): void {
  const type = ui.holeType.value;
  for (const field of ui.holeDialog.querySelectorAll<HTMLElement>("[data-for]")) {
    field.hidden = !(field.dataset["for"] ?? "").split(" ").includes(type);
  }
  ui.holeDepth.disabled = ui.holeThrough.checked;
  const id = ui.holeSketch.value;
  const count = current ? freePoints(id, current).length : 0;
  ui.holePoints.textContent =
    editingHole !== null
      ? text.holeKeepsPoints
      : count === 0
        ? text.noFreePoints
        : text.holesAtPoints(count);
}

function openHole(feature: number | null): void {
  if (!current) return;
  closeBlend();
  closePattern();
  if (editor.editing !== null) {
    editor.close();
    updateSketchUi();
  }
  closeExtrude();
  closeRevolve();
  editingHole = feature;
  const sketches = Object.entries(current.document.sketches ?? {});
  ui.holeSketch.replaceChildren(
    ...sketches.map(([id, record]) => {
      const option = globalThis.document.createElement("option");
      option.value = id;
      option.textContent = text.sketchWithPoints(record.name, planeLabel(record.plane), freePoints(id, current!).length);
      return option;
    }),
  );
  const existing = current.document.features?.find((f) => f.id === feature)?.feature;
  if (existing?.type === "hole") {
    const { spec } = existing;
    ui.holeTitle.textContent = text.edit(existing.name);
    ui.holeSketch.value = String(existing.sketch);
    ui.holeSketch.disabled = true;
    ui.holeType.value = spec.thread ? "tapped" : spec.counterbore ? "counterbore" : "simple";
    ui.holeDiameter.value = String(shown(spec.diameter));
    if (spec.thread) {
      ui.holeThread.value = spec.thread.size;
      ui.holeThreadDepth.value = String(shown(spec.thread.depth));
    }
    if (spec.counterbore) {
      ui.holeCbDiameter.value = String(shown(spec.counterbore.diameter));
      ui.holeCbDepth.value = String(shown(spec.counterbore.depth));
    }
    ui.holeThrough.checked = spec.depth === "through";
    if (spec.depth !== "through") ui.holeDepth.value = String(shown(spec.depth.blind));
    ui.holeTip.value = String(spec.tip_angle);
    ui.holeFit.value = spec.fit ?? "";
  } else {
    ui.holeTitle.textContent = text.hole;
    ui.holeSketch.disabled = false;
    // The newest sketch with points is the likely one.
    const withPoints = sketches.filter(([id]) => freePoints(id, current!).length > 0).at(-1) ?? sketches.at(-1);
    if (withPoints) ui.holeSketch.value = withPoints[0];
  }
  syncHoleFields();
  ui.holeDialog.hidden = false;
  ui.holeType.focus();
  const preview = new Preview(sendHole, undoOne);
  holePreview = preview;
  if (feature === null) guarded(() => preview.update())();
}

function closeHole(): void {
  ui.holeDialog.hidden = true;
  editingHole = null;
  holePreview = null;
}

function holeArgs(): Record<string, unknown> {
  const type = ui.holeType.value;
  const args: Record<string, unknown> = {
    depth: ui.holeThrough.checked ? "through" : fieldMm(ui.holeDepth.value),
    tip_angle: Number(ui.holeTip.value),
  };
  if (type === "tapped") {
    args["thread"] = ui.holeThread.value;
    args["thread_depth"] = fieldMm(ui.holeThreadDepth.value);
  } else {
    args["diameter"] = fieldMm(ui.holeDiameter.value);
  }
  if (type === "counterbore") {
    args["counterbore_diameter"] = fieldMm(ui.holeCbDiameter.value);
    args["counterbore_depth"] = fieldMm(ui.holeCbDepth.value);
  }
  const fit = ui.holeFit.value.trim();
  if (fit) args["fit"] = fit;
  return args;
}

/** The feature being edited by the dialog, or null for a new extrude. */
let editingFeature: number | null = null;

function openExtrude(feature: number | null): void {
  if (!current) return;
  closeHole();
  closeBlend();
  closePattern();
  if (editor.editing !== null) {
    editor.close();
    updateSketchUi();
  }
  editingFeature = feature;
  const sketches = Object.entries(current.document.sketches ?? {});
  ui.extrudeSketch.replaceChildren(
    ...sketches.map(([id, record]) => {
      const option = globalThis.document.createElement("option");
      option.value = id;
      option.textContent = text.sketchInPlane(record.name, planeLabel(record.plane));
      return option;
    }),
  );
  const existing = current.document.features?.find((f) => f.id === feature)?.feature;
  // The body is chosen when the extrude is made; editing keeps it.
  ui.extrudeBodyRow.hidden = feature !== null || (current.document.features?.length ?? 0) === 0;
  const bodies = current.bodies ?? [];
  ui.extrudeBody.replaceChildren(
    ...extrudeBodyChoices(bodies).map((value) => {
      const later = bodies.find((b) => String(b.feature) === value);
      return new Option(later ? text.bodyName(later.name) : value === "new" ? text.newBody : text.firstBody, value);
    }),
  );
  ui.extrudeOperation.disabled = false;
  if (existing?.type === "extrude") {
    ui.extrudeTitle.textContent = text.edit(existing.name);
    ui.extrudeSketch.value = String(existing.sketch);
    ui.extrudeSketch.disabled = true;
    ui.extrudeDistance.value = existing.distance_expression
      ? typedExpression(existing.distance_expression)
      : String(shown(existing.distance));
    ui.extrudeOperation.value = existing.operation;
  } else {
    ui.extrudeTitle.textContent = text.extrude;
    ui.extrudeSketch.disabled = false;
    // The most recent sketch is the likely one.
    const last = sketches.at(-1);
    if (last) ui.extrudeSketch.value = last[0];
    ui.extrudeOperation.value = (current.document.features?.length ?? 0) === 0 ? "join" : ui.extrudeOperation.value;
  }
  ui.extrudeDialog.hidden = false;
  ui.extrudeDistance.focus();
  ui.extrudeDistance.select();
  extrudeLive = { steps: 0, busy: false, again: false };
  if (feature === null) {
    // Like Fusion 360: the extrusion exists at once and follows the arrow and the fields.
    guarded(startLiveExtrude)();
  } else {
    showExtrudeHandle();
  }
}

/** The extrusion being shaped on screen: how many changes to undo on Cancel. */
let extrudeLive: { steps: number; busy: boolean; again: boolean } | null = null;

/** The distance and operation as typed, or null while the field is empty. */
function extrudeValues(): { distance: number | string; operation: string } | null {
  const typed = ui.extrudeDistance.value.trim();
  if (typed === "") return null;
  return { distance: typedLength(typed), operation: ui.extrudeOperation.value };
}

async function startLiveExtrude(): Promise<void> {
  const values = extrudeValues();
  if (!extrudeLive || !values) return;
  try {
    const body = !ui.extrudeBodyRow.hidden && ui.extrudeBody.value !== "" ? { body: ui.extrudeBody.value } : {};
    const next = await execute("feature.extrude", { sketch: Number(ui.extrudeSketch.value), ...values, ...body });
    extrudeLive.steps += 1;
    const created = (next.document.features ?? []).at(-1);
    editingFeature = created?.id ?? null;
    render(next);
    showExtrudeHandle();
  } catch (error) {
    closeExtrude();
    throw error;
  }
}

/** Sends the fields to the model; changes that arrive meanwhile are merged into one more send. */
async function pushLiveExtrude(): Promise<void> {
  const live = extrudeLive;
  if (!live || editingFeature === null) return;
  if (live.busy) {
    live.again = true;
    return;
  }
  live.busy = true;
  try {
    do {
      live.again = false;
      const values = extrudeValues();
      if (!values || editingFeature === null) break;
      const next = await execute("feature.edit_extrude", { feature: editingFeature, ...values });
      live.steps += 1;
      render(next);
      showExtrudeHandle();
    } while (live.again && extrudeLive === live);
  } finally {
    live.busy = false;
  }
}

/** Puts the arrow at the middle of the sketch, as long as the distance. */
function showExtrudeHandle(): void {
  const id = ui.extrudeSketch.value;
  const record = current?.document.sketches?.[id];
  const status = current?.sketch_frames[id];
  const distance = fieldMm(ui.extrudeDistance.value);
  if (!record || status?.state !== "ok") return viewer.setHandle(null);
  const centre = viewer.sketchCentre(record, status.frame);
  if (!centre) return viewer.setHandle(null);
  viewer.setHandle(centre, status.frame.normal, Number.isFinite(distance) ? distance : 0);
}

/** Keeps the extrusion and closes the panel. */
function closeExtrude(): void {
  ui.extrudeDialog.hidden = true;
  editingFeature = null;
  extrudeLive = null;
  viewer.setHandle(null);
}

/** Undoes every change made since the panel opened, then closes it. */
async function cancelExtrude(): Promise<void> {
  const steps = extrudeLive?.steps ?? 0;
  // Let a send in flight finish, so its change is undone too.
  while (extrudeLive?.busy) await new Promise((resolve) => setTimeout(resolve, 20));
  const total = extrudeLive?.steps ?? steps;
  closeExtrude();
  let next: DocumentState | null = null;
  for (let i = 0; i < total; i++) next = await request<DocumentState>({ method: "undo" });
  if (next) render(next);
}

let editingRevolve: number | null = null;

/** The axis choices for a sketch: its own two axes, then each of its lines. */
function fillRevolveAxes(sketch: string): void {
  const options: [string, string][] = [
    ["y", text.axisY],
    ["x", text.axisX],
  ];
  const entities = current?.document.sketches?.[sketch]?.sketch.entities ?? {};
  for (const [id, entity] of Object.entries(entities)) {
    if (entity.geometry.type === "line") options.push([`line:${id}`, text.axisLine(Number(id))]);
  }
  ui.revolveAxis.replaceChildren(
    ...options.map(([value, label]) => {
      const option = globalThis.document.createElement("option");
      option.value = value;
      option.textContent = label;
      return option;
    }),
  );
}

function openRevolve(feature: number | null): void {
  if (!current) return;
  closeExtrude();
  closeHole();
  closeBlend();
  closePattern();
  if (editor.editing !== null) {
    editor.close();
    updateSketchUi();
  }
  editingRevolve = feature;
  const sketches = Object.entries(current.document.sketches ?? {});
  ui.revolveSketch.replaceChildren(
    ...sketches.map(([id, record]) => {
      const option = globalThis.document.createElement("option");
      option.value = id;
      option.textContent = text.sketchInPlane(record.name, planeLabel(record.plane));
      return option;
    }),
  );
  const existing = current.document.features?.find((f) => f.id === feature)?.feature;
  if (existing?.type === "revolve") {
    ui.revolveTitle.textContent = text.edit(existing.name);
    ui.revolveSketch.value = String(existing.sketch);
    ui.revolveSketch.disabled = true;
    fillRevolveAxes(String(existing.sketch));
    ui.revolveAxis.value =
      existing.axis.type === "line" ? `line:${existing.axis.entity}` : existing.axis.type === "sketch_x" ? "x" : "y";
    ui.revolveAngle.value = existing.angle_expression ?? String(existing.angle);
    ui.revolveOperation.value = existing.operation;
  } else {
    ui.revolveTitle.textContent = text.revolve;
    ui.revolveSketch.disabled = false;
    const last = sketches.at(-1);
    if (last) ui.revolveSketch.value = last[0];
    fillRevolveAxes(ui.revolveSketch.value);
    ui.revolveAngle.value = "360";
    ui.revolveOperation.value = (current.document.features?.length ?? 0) === 0 ? "join" : ui.revolveOperation.value;
  }
  ui.revolveDialog.hidden = false;
  ui.revolveAngle.focus();
  ui.revolveAngle.select();
  const preview = new Preview(sendRevolve, undoOne);
  revolvePreview = preview;
  if (feature === null) guarded(() => preview.update())();
}

function closeRevolve(): void {
  ui.revolveDialog.hidden = true;
  editingRevolve = null;
  revolvePreview = null;
}

function updateSketchUi(): void {
  const editing = editor.editing;
  if (editing !== null) {
    closeExtrude();
  closeRevolve();
    closeHole();
    closeBlend();
    closePattern();
  }
  // The SKETCH tab appears while a sketch is open, and takes over the ribbon.
  const sketchTab = globalThis.document.querySelector<HTMLButtonElement>('.ribbon-tab[data-tab="sketch"]');
  if (sketchTab) sketchTab.hidden = editing === null;
  if (editing !== null) showTab("sketch");
  else if (activeTab === "sketch") showTab(workspace === "design" ? "solid" : "milling");
  ui.sketchTools.parentElement?.classList.toggle("sketching", editing !== null);
  ui.viewportHint.hidden = editing !== null || ui.modelEmpty.hidden;
  for (const button of ui.sketchTools.querySelectorAll<HTMLButtonElement>("[data-tool]")) {
    button.classList.toggle("active", button.dataset["tool"] === editor.tool);
  }
  for (const item of ui.sketchList.querySelectorAll("li")) item.classList.remove("editing");
  if (editing === null || !current) {
    ui.statusSketch.hidden = true;
    return;
  }
  const id = String(editing);
  const index = Object.keys(current.document.sketches ?? {}).indexOf(id);
  ui.sketchList.querySelectorAll("li")[index]?.classList.add("editing");
  const name = current.document.sketches?.[id]?.name ?? text.sketch;
  ui.statusSketch.textContent = text.sketchStatus(name, freedomText(id, current));
  ui.statusSketch.hidden = false;
}

/** Asks before throwing away unsaved changes. Returns true to go ahead. */
async function confirmDiscard(action: string): Promise<boolean> {
  if (!current?.dirty) return true;
  return ask(text.unsavedQuestion(action), {
    title: text.unsaved,
    kind: "warning",
    okLabel: text.discardChanges,
    cancelLabel: text.cancel,
  });
}

/** After opening a project: offers the snapshot a crash left behind (decision 0026). */
async function offerRecovery(path: string): Promise<void> {
  const found = await request<{ available: boolean; modified: number | null }>({ method: "recovery", path });
  if (!found.available) return;
  const when = found.modified === null ? "earlier" : new Date(found.modified * 1000).toLocaleString();
  const restore = await ask(text.recoveryQuestion(when), {
    title: text.recoveryTitle,
    kind: "warning",
    okLabel: text.restoreRecovery,
    cancelLabel: text.discardRecovery,
  });
  if (restore) render(await request<DocumentState>({ method: "open_recovery", path }));
  else await request<unknown>({ method: "discard_recovery", path });
}

// Keep a snapshot of unsaved work, so a crash loses at most a minute.
setInterval(() => {
  if (current?.path && current.dirty) void request<DocumentState>({ method: "snapshot" }).catch(() => undefined);
}, 60_000);

async function saveAs(): Promise<boolean> {
  const path = await save({
    title: text.saveProject,
    defaultPath: `${current?.document.name ?? text.untitled}.cndt`,
    filters: [{ name: text.cndtProject, extensions: ["cndt"] }],
  });
  if (!path) return false;
  render(await request<DocumentState>({ method: "save_as", path }));
  rememberProject(path);
  return true;
}

async function saveCurrent(): Promise<boolean> {
  if (!current?.path) return saveAs();
  render(await request<DocumentState>({ method: "save" }));
  return true;
}

function showModel(info: StepInfo, path: string): void {
  const rows: [string, string][] = [
    [text.file, path.split(/[\\/]/).pop() ?? path],
    [text.solids, String(info.solids)],
    [text.faces, String(info.faces)],
    [text.edges, String(info.edges)],
    [text.vertices, String(info.vertices)],
  ];
  if (info.bounds) {
    const { min, max } = info.bounds;
    const size = [max.x - min.x, max.y - min.y, max.z - min.z].map((v) => shown(v).toFixed(inInches() ? 4 : 2));
    rows.push([text.size, text.mmSize(size)]);
  }
  ui.modelInfo.replaceChildren(
    ...rows.flatMap(([term, detail]) => {
      const dt = globalThis.document.createElement("dt");
      dt.textContent = term;
      const dd = globalThis.document.createElement("dd");
      dd.textContent = detail;
      return [dt, dd];
    }),
  );
  ui.modelInfo.hidden = false;
  ui.modelNote.hidden = false;
  ui.modelEmpty.hidden = true;
  ui.viewportHint.hidden = true;
}

element("new").addEventListener(
  "click",
  guarded(async () => {
    if (!(await confirmDiscard(text.startNewDocument))) return;
    render(
      await request<DocumentState>({
        method: "new_document",
        name: text.untitled,
        discard_changes: true,
      }),
    );
  }),
);

const RECENT_KEY = "cndt.recent";

function recentProjects(): string[] {
  try {
    return parseRecent(globalThis.localStorage?.getItem(RECENT_KEY));
  } catch {
    return [];
  }
}

function rememberProject(path: string): void {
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
async function chooseRecent(paths: string[]): Promise<{ path: string } | "browse" | null> {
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
async function previewProject(path: string): Promise<boolean> {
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

element("open").addEventListener(
  "click",
  guarded(async () => {
    const recent = recentProjects();
    const chosen = recent.length > 0 ? await chooseRecent(recent) : "browse";
    if (chosen === null) return;
    let path: string;
    if (chosen === "browse") {
      const picked = await open({
        title: text.openProject,
        multiple: false,
        directory: false,
        filters: [{ name: text.cndtProject, extensions: ["cndt"] }],
      });
      if (!picked) return;
      // A recent project's picture was on its row; a picked file's is shown now.
      if (!(await previewProject(picked))) return;
      path = picked;
    } else path = chosen.path;
    if (!(await confirmDiscard(text.openAnotherProject))) return;
    render(await request<DocumentState>({ method: "open", path, discard_changes: true }));
    rememberProject(path);
    await offerRecovery(path);
  }),
);

element("save").addEventListener(
  "click",
  guarded(async () => {
    await saveCurrent();
  }),
);
element("save-as").addEventListener(
  "click",
  guarded(async () => {
    await saveAs();
  }),
);

// A STEP solid into the design: a timeline feature, its file kept in the
// project (decision 0017).
element("import-step").addEventListener(
  "click",
  guarded(async () => {
    const path = await open({
      title: text.importStepTitle,
      multiple: false,
      directory: false,
      filters: [{ name: text.stepOrIges, extensions: ["step", "stp", "STEP", "STP", "igs", "iges", "IGS", "IGES"] }],
    });
    if (typeof path !== "string") return;
    ui.viewportHint.textContent = text.readingFile;
    ui.viewportHint.hidden = false;
    const next = await request<DocumentState>({ method: "import_step", path });
    render(next);
    viewer.fit();
  }),
);

// An STL mesh beside the part, for reference and measuring (decision 0018).
element("import-mesh").addEventListener(
  "click",
  guarded(async () => {
    const path = await open({
      title: text.importMeshTitle,
      multiple: false,
      directory: false,
      filters: [{ name: text.stlFiles, extensions: ["stl", "STL"] }],
    });
    if (typeof path !== "string") return;
    render(await request<DocumentState>({ method: "import_mesh", path }));
    await referencesShown;
    viewer.fit();
  }),
);

// A STEP file shown on its own, not added to the design.
element("preview-step").addEventListener(
  "click",
  guarded(async () => {
    const path = await open({
      title: text.lookAtStepTitle,
      multiple: false,
      directory: false,
      filters: [{ name: text.stepFiles, extensions: ["step", "stp", "STEP", "STP"] }],
    });
    if (!path) return;
    ui.viewportHint.textContent = text.readingFile;
    ui.viewportHint.hidden = false;
    try {
      const info = await request<StepInfo>({ method: "step_info", path });
      viewer.show(await stepPreview(path));
      showModel(info, path);
    } catch (error) {
      ui.viewportHint.textContent = text.importStepHint;
      throw error;
    }
  }),
);

element("fit").addEventListener("click", () => {
  if (editor.editing !== null) editor.fit();
  else viewer.zoomToFit();
});

/** Whether some sketch has not yet been made into anything. */
function hasUnusedSketch(state: DocumentState): boolean {
  const used = new Set(
    (state.document.features ?? []).flatMap(({ feature }) => [
      ...("sketch" in feature ? [feature.sketch] : []),
      ...("sketches" in feature ? feature.sketches : []),
    ]),
  );
  return Object.keys(state.document.sketches ?? {}).some((id) => !used.has(Number(id)));
}

// With no sketch left to extrude, Extrude works on a face of the part: the
// same move as Press/Pull.
ui.extrudeButton.addEventListener("click", () => {
  if (!current?.body || hasUnusedSketch(current)) return openExtrude(null);
  openBlend("press", null);
  ui.blendTitle.textContent = text.extrudeFace;
});
ui.holeButton.addEventListener("click", () => openHole(null));
element("hole-cancel").addEventListener("click", guarded(cancelHole));
for (const input of [ui.holeType, ui.holeThrough, ui.holeSketch]) input.addEventListener("change", syncHoleFields);
ui.holeDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") guarded(cancelHole)();
});
ui.holeDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const preview = holePreview;
    if (!preview) return;
    await preview.update();
    closeHole();
  })();
});
ui.holeDialog.addEventListener("change", (event) => {
  const preview = holePreview;
  if (!preview) return;
  guarded(async () => {
    // Holes are made on one sketch: another one starts again.
    if (event.target === ui.holeSketch) await preview.drop();
    await preview.update();
  })();
});

/** The hole being shaped. */
let holePreview: Preview | null = null;

async function sendHole(made: number | null): Promise<number | null> {
  const existing = editingHole ?? made;
  if (existing !== null) return previewed("feature.edit_hole", holeArgs(), existing);
  const sketch = ui.holeSketch.value;
  if (!current || freePoints(sketch, current).length === 0) return null;
  return previewed("feature.hole", { sketch: Number(sketch), ...holeArgs() }, null);
}

async function cancelHole(): Promise<void> {
  const preview = holePreview;
  closeHole();
  await preview?.drop();
}
element("extrude-cancel").addEventListener("click", guarded(cancelExtrude));

/** On a face, the normal points out of the part: a cut goes in (negative)
 * and a join goes out (positive). Switching the operation flips the sign
 * to match; the user can still type either. */
ui.extrudeOperation.addEventListener("change", () => {
  const plane = current?.document.sketches?.[ui.extrudeSketch.value]?.plane;
  if (typeof plane === "string") return;
  const value = parseLength(ui.extrudeDistance.value);
  if (value === null) return; // an expression: leave it as typed
  const distance = Math.abs(shown(value));
  ui.extrudeDistance.value = String(ui.extrudeOperation.value === "cut" ? -distance : distance);
});
ui.extrudeDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") guarded(cancelExtrude)();
});
// Every change to the fields is shown on the part at once.
ui.extrudeDistance.addEventListener("input", () => {
  const distance = parseLength(ui.extrudeDistance.value);
  // A half-typed value or a formula waits until it is finished.
  if (distance === null) return;
  viewer.moveHandle(distance);
  guarded(pushLiveExtrude)();
});
ui.extrudeDistance.addEventListener("change", () => guarded(pushLiveExtrude)());
ui.extrudeOperation.addEventListener("change", () => guarded(pushLiveExtrude)());
// Another sketch: start the extrusion again from it.
/** Takes the live extrusion back and makes it again, as after a new sketch or body. */
function restartLiveExtrude(): void {
  guarded(async () => {
    if (editingFeature === null || !extrudeLive) return;
    while (extrudeLive.busy) await new Promise((resolve) => setTimeout(resolve, 20));
    const steps = extrudeLive.steps;
    let next: DocumentState | null = null;
    for (let i = 0; i < steps; i++) next = await request<DocumentState>({ method: "undo" });
    if (next) render(next);
    editingFeature = null;
    extrudeLive = { steps: 0, busy: false, again: false };
    await startLiveExtrude();
  })();
}
ui.extrudeSketch.addEventListener("change", restartLiveExtrude);
ui.extrudeBody.addEventListener("change", () => {
  // A cut cannot start a body.
  const fresh = ui.extrudeBody.value === "new";
  if (fresh) ui.extrudeOperation.value = "join";
  ui.extrudeOperation.disabled = fresh;
  restartLiveExtrude();
});
function closeCombine(): void {
  ui.combineDialog.hidden = true;
}
ui.combineButton.addEventListener("click", () => {
  const bodies = current?.bodies ?? [];
  ui.combineTarget.replaceChildren(...bodies.map((b) => new Option(text.bodyName(b.name), String(b.feature))));
  ui.combineTools.querySelectorAll("label").forEach((label) => label.remove());
  for (const b of bodies.slice(1)) {
    const box = globalThis.document.createElement("input");
    box.type = "checkbox";
    box.value = String(b.feature);
    box.checked = true;
    const label = globalThis.document.createElement("label");
    label.append(box, ` ${text.bodyName(b.name)}`);
    ui.combineTools.append(label);
  }
  // Any body can be a tool, the first included, once another is the target.
  const first = bodies[0];
  if (first) {
    const box = globalThis.document.createElement("input");
    box.type = "checkbox";
    box.value = String(first.feature);
    const label = globalThis.document.createElement("label");
    label.append(box, ` ${text.bodyName(first.name)}`);
    ui.combineTools.append(label);
  }
  ui.combineDialog.hidden = false;
  ui.combineTarget.focus();
});
ui.combineCancel.addEventListener("click", closeCombine);
ui.combineDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") closeCombine();
});
ui.combineDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const tools = [...ui.combineTools.querySelectorAll<HTMLInputElement>("input:checked")].map((b) => Number(b.value));
    const args = combineArgs(ui.combineTarget.value, tools, ui.combineOperation.value, ui.combineKeep.checked);
    if (typeof args === "string") throw new ApiFailure("bad_request", text.combineNeedsTools);
    const next = await execute("feature.combine", args);
    closeCombine();
    render(next);
  })();
});
// Drag the arrow in the view to set the distance.
let draggingExtrude = false;
// In the capture phase on the canvas's parent, so the camera controls never see the press.
viewer.canvas.parentElement?.addEventListener(
  "pointerdown",
  (event) => {
    if ((ui.extrudeDialog.hidden && !press) || event.target !== viewer.canvas || !viewer.handleAt(event.clientX, event.clientY)) return;
    draggingExtrude = true;
    viewer.canvas.setPointerCapture(event.pointerId);
    event.stopPropagation();
  },
  true,
);
viewer.canvas.addEventListener("pointermove", (event) => {
  if (draggingExtrude) {
    const t = viewer.handleDistance(event.clientX, event.clientY);
    if (t === null) return;
    // Steps of 0.5 mm or 0.025 in; hold Shift for fine control.
    const per = inInches() ? (event.shiftKey ? 1000 : 40) : event.shiftKey ? 100 : 2;
    const distance = Math.round(shown(t) * per) / per;
    (press ? ui.blendSize : ui.extrudeDistance).value = String(distance);
    viewer.moveHandle(toMm(distance));
    guarded(press ? pushPress : pushLiveExtrude)();
  } else if (!ui.extrudeDialog.hidden || press) {
    viewer.canvas.style.cursor = viewer.handleAt(event.clientX, event.clientY) ? "grab" : "";
  }
});
for (const name of ["pointerup", "pointercancel"]) {
  viewer.canvas.addEventListener(name, () => {
    if (!draggingExtrude) return;
    draggingExtrude = false;
  });
}
ui.extrudeDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    // Make sure the last typed value is in the part, then keep it.
    await pushLiveExtrude();
    while (extrudeLive?.busy) await new Promise((resolve) => setTimeout(resolve, 20));
    closeExtrude();
  })();
});

ui.revolveButton.addEventListener("click", () => openRevolve(null));
ui.revolveSketch.addEventListener("change", () => fillRevolveAxes(ui.revolveSketch.value));
element("revolve-cancel").addEventListener("click", guarded(cancelRevolve));
ui.revolveDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") guarded(cancelRevolve)();
});
ui.revolveDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const preview = revolvePreview;
    if (!preview) return;
    await preview.update();
    closeRevolve();
  })();
});
ui.revolveDialog.addEventListener("change", (event) => {
  const preview = revolvePreview;
  if (!preview) return;
  guarded(async () => {
    if (event.target === ui.revolveSketch) await preview.drop();
    await preview.update();
  })();
});

/** The revolve being shaped. */
let revolvePreview: Preview | null = null;

async function sendRevolve(made: number | null): Promise<number | null> {
  // A number of degrees, or an expression of the parameters.
  const entered = ui.revolveAngle.value.trim();
  if (entered === "") return null;
  const angle = Number.isFinite(Number(entered)) ? Number(entered) : entered;
  const operation = ui.revolveOperation.value;
  const axis = ui.revolveAxis.value;
  const turn = axis.startsWith("line:") ? { axis_line: Number(axis.slice(5)) } : { axis };
  const existing = editingRevolve ?? made;
  if (existing !== null) return previewed("feature.edit_revolve", { angle, operation, ...turn }, existing);
  return previewed("feature.revolve", { sketch: Number(ui.revolveSketch.value), angle, operation, ...turn }, null);
}

async function cancelRevolve(): Promise<void> {
  const preview = revolvePreview;
  closeRevolve();
  await preview?.drop();
}

function showPlaneMenu(): void {
  ui.planeMenu.hidden = false;
  ui.newSketch.setAttribute("aria-expanded", "true");
  // The ribbon scrolls and would clip the menu, so it is placed in window
  // coordinates under the button and kept inside the window.
  const box = ui.newSketch.getBoundingClientRect();
  const menu = ui.planeMenu.getBoundingClientRect();
  ui.planeMenu.style.top = `${box.bottom + 2}px`;
  ui.planeMenu.style.left = `${Math.max(4, Math.min(box.left, window.innerWidth - menu.width - 4))}px`;
}

function hidePlaneMenu(): void {
  ui.planeMenu.hidden = true;
  ui.newSketch.setAttribute("aria-expanded", "false");
}

/** Picking where a new sketch goes: a face of the part, or of the plane
 * picker's cube when there is no part. */
let picking: "face" | "plane" | null = null;
const emptyHint = ui.viewportHint.textContent;

function stopPicking(): void {
  if (picking === null) return;
  picking = null;
  viewer.highlightFace(null);
  viewer.showPlanePicker(false);
  viewer.canvas.style.cursor = "";
  hidePlaneMenu();
  ui.viewportHint.textContent = emptyHint;
  ui.viewportHint.hidden = editor.editing !== null || ui.modelEmpty.hidden;
}

/** Creates a sketch on an origin plane and opens it. */
async function sketchOnPlane(plane: string): Promise<void> {
  const next = await execute("sketch.create", { plane });
  render(next);
  const ids = Object.keys(next.document.sketches ?? {}).map(Number);
  const created = Math.max(...ids);
  editor.open(created, next);
  editor.setTool("line");
  editor.fit();
}

ui.newSketch.addEventListener("click", () => {
  closePanels();
  if (picking !== null || !ui.planeMenu.hidden) {
    stopPicking();
    hidePlaneMenu();
    return;
  }
  // Over an open sketch there is nothing to click on: offer the planes alone.
  if (editor.editing !== null) {
    showPlaneMenu();
    return;
  }
  picking = current?.body ? "face" : "plane";
  viewer.canvas.style.cursor = "pointer";
  ui.viewportHint.textContent = picking === "face" ? text.clickFlatFace : text.clickPlane;
  ui.viewportHint.hidden = false;
  if (picking === "face") showPlaneMenu();
  else viewer.showPlanePicker(true);
});
for (const button of ui.planeMenu.querySelectorAll<HTMLButtonElement>("[data-plane]")) {
  button.addEventListener(
    "click",
    guarded(async () => {
      stopPicking();
      hidePlaneMenu();
      await sketchOnPlane(button.dataset["plane"] ?? "xy");
    }),
  );
}

// A drag turns the view; only a press that stays put picks.
let pressedAt = { x: 0, y: 0 };
viewer.canvas.addEventListener("pointerdown", (event) => {
  pressedAt = { x: event.clientX, y: event.clientY };
});
const dragged = (event: MouseEvent): boolean => Math.hypot(event.clientX - pressedAt.x, event.clientY - pressedAt.y) > 4;

viewer.canvas.addEventListener("click", (event) => {
  if (picking !== "plane" || dragged(event)) return;
  const plane = viewer.planeAt(event.clientX, event.clientY);
  if (plane === null) return;
  stopPicking();
  guarded(() => sketchOnPlane(plane))();
});

/** A name that belongs to this face alone, so the sketch finds exactly it. */
function uniqueFaceName(face: number): string | null {
  const faces = current?.body?.faces ?? [];
  const names = faces[face] ?? [];
  return names.find((name) => faces.filter((other) => other.includes(name)).length === 1) ?? null;
}

viewer.canvas.addEventListener("pointermove", (event) => {
  if (picking === "face") viewer.highlightFace(viewer.faceAt(event.clientX, event.clientY));
  else if (picking === "plane") viewer.planeAt(event.clientX, event.clientY);
  else if (blending && blending.editing === null && !press && !blendPreview?.applied) {
    // Only chamfers and fillets pick edges.
    const edge = blending.kind !== "chamfer" && blending.kind !== "fillet" ? null : viewer.edgeAt(event.clientX, event.clientY);
    viewer.highlightEdges(blending.edges, edge);
    viewer.highlightFaces(blending.faces, edge === null ? viewer.faceAt(event.clientX, event.clientY) : null);
  }
});

viewer.canvas.addEventListener("click", (event) => {
  if (!blending || press || dragged(event)) return;
  // While editing, the picks stay as they were made.
  if (blending.editing !== null) return;
  const { clientX, clientY } = event;
  if (blending.kind === "press") {
    const face = viewer.faceAt(clientX, clientY);
    if (face !== null) guarded(async () => startPress(face))();
    return;
  }
  if (blending.kind === "delete") {
    const face = viewer.faceAt(clientX, clientY);
    if (face === null) return;
    blending.faces = blending.faces.includes(face) ? blending.faces.filter((f) => f !== face) : [...blending.faces, face];
    syncBlend();
    return;
  }
  guarded(() => pickForBlend(clientX, clientY))();
});

ui.chamferButton.addEventListener("click", () => openBlend("chamfer", null));
ui.shellButton.addEventListener("click", () => openBlend("shell", null));
ui.pressButton.addEventListener("click", () => openBlend("press", null));
ui.deleteFacesButton.addEventListener("click", () => openBlend("delete", null));
element("draft").addEventListener("click", () => openBlend("draft", null));
element("rib").addEventListener("click", () => openRib(null));
element("cam-add-top").addEventListener(
  "click",
  guarded(async () => {
    // The first setup also brings the test block's stock allowances.
    if (!current?.document.cam?.stock) render(await execute("cam.set_stock", usualStock()));
    const setups = current?.document.cam?.setups?.length ?? 0;
    const table = element<HTMLSelectElement>("cam-turn").value === "table";
    // On the B table each side keeps its own offset, set at its angle.
    render(
      await execute(
        "cam.add_setup",
        table ? { side: "top", index: 0, work_offset: Math.min(setups + 1, 6) } : { side: "top" },
      ),
    );
  }),
);
element("cam-add-bottom").addEventListener(
  "click",
  guarded(async () => {
    if (!current?.document.cam?.stock) render(await execute("cam.set_stock", usualStock()));
    const setups = current?.document.cam?.setups?.length ?? 0;
    const table = element<HTMLSelectElement>("cam-turn").value === "table";
    // The B table turns a part standing on the pallet about its upright
    // axis, model Y.
    const turn = table ? { index: 180, flip_about: "y" } : {};
    render(await execute("cam.add_setup", { side: "bottom", work_offset: Math.min(setups + 1, 6), ...turn }));
  }),
);
element("cam-add-side").addEventListener(
  "click",
  guarded(async () => {
    if (!current?.document.cam?.stock) render(await execute("cam.set_stock", usualStock()));
    const setups = current?.document.cam?.setups?.length ?? 0;
    const table = element<HTMLSelectElement>("cam-turn").value === "table";
    const side = element<HTMLSelectElement>("cam-side").value;
    // The B table turns the part about its upright axis, model Y, so it
    // reaches the left and right sides, and a face at any angle about Y
    // (decision 0032); the front and back are turned by hand. B90 for the
    // right is assumed, and every program says to check it.
    const turned = side === "turned" ? Number(element<HTMLInputElement>("cam-angle").value) : null;
    const angle = side === "right" ? 90 : side === "left" ? 270 : turned;
    const turn = table && angle !== null ? { index: ((angle % 360) + 360) % 360 } : {};
    render(
      await execute("cam.add_setup", {
        side,
        work_offset: Math.min(setups + 1, 6),
        ...turn,
        ...(turned === null ? {} : { angle: turned }),
      }),
    );
  }),
);
/** An outside program drawn on its own (decision 0042). */
interface BackplotReport {
  moves: number;
  incomplete: boolean;
  notes: { line: number; text: string }[];
}

function closeBackplot(): void {
  element("backplot-panel").hidden = true;
  shownPath = null;
  viewer.setToolpath(null);
  viewer.setBackplot(false);
}

element("backplot-open").addEventListener(
  "click",
  guarded(async () => {
    const path = await open({
      title: text.openProgram,
      filters: [{ name: text.programFiles, extensions: ["nc", "eia", "tap", "ngc", "cnc", "iso", "txt"] }],
    });
    if (!path) return;
    // A program that states neither G20 nor G21 is read in the chosen units.
    const inch = element<HTMLSelectElement>("backplot-units").value === "inch";
    const macros = macroFolder();
    const report = await request<BackplotReport>({ method: "backplot", path, inch, ...(macros ? { macros } : {}) });
    await showToolpath(null);
    shownPath = await backplotToolpath();
    scrubOperation = null;
    scrubMoves = null;
    drawScrubbed();
    viewer.setBackplot(true);
    element("backplot-title").textContent = path.split(/[/\\]/).pop() ?? path;
    const head = report.moves === 0 ? text.backplotNothing : report.incomplete ? text.backplotIncomplete : text.backplotComplete;
    element("backplot-notes").textContent = [head, ...report.notes.map((n) => text.backplotNote(n.line, n.text))].join("\n");
    element("backplot-source").hidden = true;
    element("backplot-scrub").replaceChildren(scrubRow(shownPath, showBackplotLine));
    element("backplot-panel").hidden = false;
  }),
);
element("backplot-close").addEventListener("click", closeBackplot);

type BackplotLine = { line: number; from: number; text: string[] };

// Only the newest answer is shown when the slider runs ahead of them.
let backplotLineAsked = 0;

/** Shows the program around the line that drew the piece the slider is at. */
function showBackplotLine(segment: number): void {
  const asked = ++backplotLineAsked;
  guarded(async () => {
    const at = await request<BackplotLine>({ method: "backplot_line", segment });
    if (asked !== backplotLineAsked) return;
    const shown = element("backplot-source");
    shown.textContent = at.text
      .map((line, i) => `${at.from + i === at.line ? "▶" : " "} ${at.from + i}  ${line}`)
      .join("\n");
    shown.hidden = false;
  })();
}

/** The shared macro folder is the user's, not the project's, so it stays with the app. */
const MACRO_KEY = "cndt.macroFolder";

function macroFolder(): string | null {
  return globalThis.localStorage?.getItem(MACRO_KEY) ?? null;
}

function showMacroFolder(): void {
  const folder = macroFolder();
  element("backplot-macros").title = folder ? text.macroFolder(folder) : text.chooseMacroFolder;
  element("backplot-macros-forget").hidden = folder === null;
}

element("backplot-macros").addEventListener(
  "click",
  guarded(async () => {
    const folder = await open({ title: text.chooseMacroFolder, directory: true });
    if (typeof folder === "string") globalThis.localStorage?.setItem(MACRO_KEY, folder);
    showMacroFolder();
  }),
);
element("backplot-macros-forget").addEventListener("click", () => {
  globalThis.localStorage?.removeItem(MACRO_KEY);
  showMacroFolder();
});
showMacroFolder();
element("draw-what").addEventListener(
  "change",
  guarded(async () => {
    if (shownSetup !== null) await showToolpath(shownSetup);
  }),
);
element("cam-side").addEventListener("change", () => {
  element("cam-angle-field").hidden = element<HTMLSelectElement>("cam-side").value !== "turned";
});
// Choosing the side by clicking a face (decision 0019): only the four quarter-turn sides.
let pickingSide = false;
function stopPickingSide(): void {
  pickingSide = false;
  viewer.canvas.style.cursor = "";
  ui.viewportHint.hidden = true;
}
element("cam-pick-side").addEventListener("click", () => {
  if (!current?.body) {
    showError(new Error(text.noPartYet));
    return;
  }
  pickingSide = true;
  viewer.canvas.style.cursor = "pointer";
  ui.viewportHint.textContent = text.clickSideFace;
  ui.viewportHint.hidden = false;
});
viewer.canvas.addEventListener("click", (event) => {
  if (!pickingSide) return;
  const normal = viewer.faceNormalAt(event.clientX, event.clientY);
  if (normal === null) return;
  const pick = sideFromNormal(normal);
  if (pick.ok) {
    stopPickingSide();
    element<HTMLSelectElement>("cam-side").value = pick.side;
    element("cam-angle-field").hidden = true;
    return;
  }
  // A refused face keeps the picker open, with the reason in the hint.
  ui.viewportHint.textContent =
    pick.reason === "up"
      ? text.sidePickUp
      : pick.reason === "down"
        ? text.sidePickDown
        : pick.reason === "tilted"
          ? text.sidePickTilted
          : text.sidePickNone;
});
window.addEventListener("keydown", (event) => {
  if (pickingSide && event.key === "Escape") stopPickingSide();
});
// Projecting a model edge into the open sketch by clicking it (decision 0033). The drawing
// surface is hidden while picking so the 3D part under it can be clicked.
let pickingEdge = false;
function stopPickingEdge(): void {
  if (!pickingEdge) return;
  pickingEdge = false;
  viewer.highlightEdges([]);
  viewer.canvas.style.cursor = "";
  ui.viewportHint.hidden = true;
  editor.setSurfaceHidden(false);
}
element("project-edge").addEventListener("click", () => {
  if (editor.editing === null) return;
  if (!current?.body) {
    showError(new Error(text.noPartYet));
    return;
  }
  pickingEdge = true;
  editor.setSurfaceHidden(true);
  viewer.canvas.style.cursor = "pointer";
  ui.viewportHint.textContent = text.clickProjectEdge;
  ui.viewportHint.hidden = false;
});
viewer.canvas.addEventListener("pointermove", (event) => {
  if (pickingEdge) viewer.highlightEdges([], viewer.edgeAt(event.clientX, event.clientY));
});
viewer.canvas.addEventListener("click", (event) => {
  if (!pickingEdge) return;
  const sketch = editor.editing;
  const edge = viewer.edgeAt(event.clientX, event.clientY);
  const pick =
    edge === null || sketch === null
      ? null
      : edgePairName(current?.body?.edges ?? [], current?.body?.faces ?? [], edge);
  if (pick === null || !pick.ok) {
    // A refused edge keeps the picker open, with the reason in the hint.
    ui.viewportHint.textContent =
      pick === null || pick.reason === "unknown" || pick.reason === "same-face"
        ? text.projectEdgeNone
        : pick.reason === "unnamed"
          ? text.projectEdgeUnnamed
          : text.projectEdgeAmbiguous;
    return;
  }
  stopPickingEdge();
  guarded(async () => {
    // A lost or unprojectable edge comes back as the engine's own message.
    render(await execute("sketch.project_edge", { sketch, first: pick.first, second: pick.second }));
  })();
});
window.addEventListener("keydown", (event) => {
  if (pickingEdge && event.key === "Escape") stopPickingEdge();
});
element("finish-sketch").addEventListener("click", stopPickingEdge);
element("cam-post-all").addEventListener(
  "click",
  guarded(async () => {
    const setups = current?.document.cam?.setups ?? [];
    await postSetup(
      setups.map((s) => s.id),
      text.allSides(current?.document.name ?? text.part),
    );
  }),
);
viewer.canvas.addEventListener("pointermove", (event) => {
  if (camPick || stressPick) viewer.highlightFace(viewer.faceAt(event.clientX, event.clientY));
});
// The two faces of a stress case, held then pushed.
viewer.canvas.addEventListener("click", (event) => {
  if (!stressPick) return;
  const face = viewer.faceAt(event.clientX, event.clientY);
  if (face === null) return;
  const name = uniqueFaceName(face);
  if (!name) return showError(new Error(text.faceNoName));
  if (stressPick.fixed === undefined) {
    stressPick.fixed = name;
    ui.viewportHint.textContent = text.pickLoaded;
    return;
  }
  const fixed = stressPick.fixed;
  // A face held still cannot also be pushed: keep asking.
  if (name === fixed) {
    ui.viewportHint.textContent = text.pickLoadedOther;
    return;
  }
  stressPick = null;
  viewer.canvas.style.cursor = "";
  viewer.highlightFace(null);
  ui.viewportHint.hidden = true;
  askForce(fixed, name);
});
window.addEventListener("keydown", (event) => {
  if (!stressPick || event.key !== "Escape") return;
  stressPick = null;
  viewer.canvas.style.cursor = "";
  viewer.highlightFace(null);
  ui.viewportHint.hidden = true;
});
viewer.canvas.addEventListener("click", (event) => {
  if (!camPick) return;
  const face = viewer.faceAt(event.clientX, event.clientY);
  if (face === null) return;
  const pick = camPick;
  camPick = null;
  viewer.canvas.style.cursor = "";
  viewer.highlightFace(null);
  ui.viewportHint.hidden = true;
  guarded(async () => {
    const name = uniqueFaceName(face);
    if (!name) throw new Error(text.faceNoName);
    const rest = pick.type === "rest";
    const trochoidal = pick.type === "trochoidal";
    const adaptive = pick.type === "adaptive";
    const args: Record<string, unknown> = {
      setup: pick.setup,
      type: rest || trochoidal || adaptive ? "pocket" : pick.type,
    };
    if (trochoidal) args["trochoidal"] = true;
    if (adaptive) args["adaptive"] = true;
    if (rest) args["rest"] = true;
    if (pick.type === "pocket" || rest || trochoidal || adaptive) args["floor"] = name;
    else args["face"] = name;
    if (pick.type === "chamfer") args["width"] = 0.5;
    render(await execute("cam.add_operation", args));
    if (shownSetup === pick.setup) await showToolpath(pick.setup);
  })();
});
window.addEventListener("keydown", (event) => {
  if (camPick && event.key === "Escape") {
    camPick = null;
    viewer.canvas.style.cursor = "";
    viewer.highlightFace(null);
    ui.viewportHint.hidden = true;
  }
});
element("op-cancel").addEventListener("click", closeOperation);
element("op-dialog").addEventListener("keydown", (event) => {
  if (event.key === "Escape") closeOperation();
});
element<HTMLFormElement>("op-dialog").addEventListener("submit", (event) => {
  event.preventDefault();
  const apply = applyForm;
  if (!apply) return;
  guarded(async () => {
    await apply();
    closeOperation();
  })();
});
ui.patternButton.addEventListener("click", () => openPattern(null));
element("pattern-cancel").addEventListener("click", closePattern);
ui.patternDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") closePattern();
});
ui.patternDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const grid = {
      count_x: Number(ui.patternCountX.value),
      spacing_x: fieldMm(ui.patternSpacingX.value),
      count_y: Number(ui.patternCountY.value),
      spacing_y: fieldMm(ui.patternSpacingY.value),
    };
    const next =
      editingPattern === null
        ? await execute("feature.pattern", { feature: Number(ui.patternSource.value), ...grid })
        : await execute("feature.edit_pattern", { feature: editingPattern, ...grid });
    closePattern();
    render(next);
  })();
});
ui.mirrorButton.addEventListener("click", () => openMirror(null));
element("mirror-cancel").addEventListener("click", closePattern);
ui.mirrorSource.addEventListener("change", fillMirrorPlanes);
ui.mirrorDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") closePattern();
});
ui.mirrorDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const plane = ui.mirrorPlane.value;
    const next =
      editingMirror === null
        ? await execute("feature.mirror", { feature: Number(ui.mirrorSource.value), plane })
        : await execute("feature.edit_mirror", { feature: editingMirror, plane });
    closePattern();
    render(next);
  })();
});

element("work-kind").addEventListener("change", showWorkFields);
showWorkFields();
element("work-form").addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const value = (name: string): string => element<HTMLInputElement>(`work-${name}`).value;
    const made = workCommand({
      kind: value("kind") as WorkKind,
      name: value("name"),
      base: value("base"),
      offset: textToMm(value("offset")),
      x: textToMm(value("x")),
      y: textToMm(value("y")),
      z: textToMm(value("z")),
      dx: value("dx"),
      dy: value("dy"),
      dz: value("dz"),
    });
    if (!made.ok) throw new Error(text.workRefusal[made.reason]);
    render(await execute(made.command, made.args));
    element<HTMLInputElement>("work-name").value = "";
  })();
});

ui.circularButton.addEventListener("click", () => openCircular(null));
element("circular-cancel").addEventListener("click", closePattern);
ui.circularSource.addEventListener("change", () =>
  fillCircularCenters(Number(ui.circularSource.value), undefined),
);
ui.circularDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") closePattern();
});
ui.circularDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const args = {
      count: Number(ui.circularCount.value),
      angle: Number(ui.circularAngle.value),
      ...(ui.circularCenter.value === "" ? {} : { center: Number(ui.circularCenter.value) }),
    };
    const next =
      editingCircular === null
        ? await execute("feature.circular_pattern", { feature: Number(ui.circularSource.value), ...args })
        : await execute("feature.edit_circular_pattern", { feature: editingCircular, ...args });
    closePattern();
    render(next);
  })();
});
ui.filletButton.addEventListener("click", () => openBlend("fillet", null));
element("blend-cancel").addEventListener("click", guarded(cancelBlend));
ui.blendSize.addEventListener("input", () => {
  const distance = parseLength(ui.blendSize.value);
  if (distance === null) return;
  if (blendPreview) updateBlendPreview();
  if (!press) return;
  viewer.moveHandle(distance);
  guarded(pushPress)();
});
ui.blendDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") guarded(cancelBlend)();
});
ui.blendDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    if (!blending) return;
    if (press) {
      // Make sure the last typed value is in the part, then keep it.
      const live = press;
      await pushPress();
      while (live.busy) await new Promise((resolve) => setTimeout(resolve, 20));
      closeBlend();
      return;
    }
    const preview = blendPreview;
    if (preview) {
      await preview.update();
      // What is on the part is what was asked for.
      if (preview.applied) return closeBlend();
    }
    const size = fieldMm(ui.blendSize.value);
    let next: DocumentState;
    if (blending.kind === "draft") {
      const angle = Number(ui.blendSize.value);
      if (blending.editing !== null) {
        next = await execute("feature.edit_draft", { feature: blending.editing, angle });
      } else {
        const [neutral, ...faces] = pickedFaces();
        if (!neutral || faces.length === 0) throw new Error(text.pickDraftFaces);
        next = await execute("feature.draft", { neutral, faces, angle });
      }
    } else if (blending.kind === "press" || blending.kind === "delete") {
      if (blending.editing !== null) {
        next = await execute("feature.edit_press_pull", { feature: blending.editing, distance: size });
      } else {
        const faces = blending.faces.map((f) => {
          const name = uniqueFaceName(f);
          if (!name) throw new Error(text.pickedFaceNoName);
          return name;
        });
        const [face] = faces;
        if (!face) throw new Error(text.pickOneFace);
        if (blending.kind === "delete") {
          next = await execute("feature.delete_faces", { faces });
        } else {
          if (faces.length > 1) throw new Error(text.pickJustOneFace);
          next = await execute("feature.press_pull", { face, distance: size });
        }
      }
    } else {
      // Nothing could be previewed: nothing was picked.
      throw new Error(blending.kind === "shell" ? text.pickOneFace : text.pickOne);
    }
    closeBlend();
    render(next);
  })();
});

viewer.canvas.addEventListener("click", (event) => {
  if (picking !== "face" || dragged(event)) return;
  const face = viewer.faceAt(event.clientX, event.clientY);
  if (face === null) return;
  stopPicking();
  guarded(() => sketchOnFace(face))();
});

/** Creates a sketch on a face of the part and opens it. */
async function sketchOnFace(face: number): Promise<void> {
  const name = uniqueFaceName(face);
  if (!name) throw new Error(text.faceNoNameForSketch);
  const next = await execute("sketch.create", { face: name });
  const ids = Object.keys(next.document.sketches ?? {}).map(Number);
  const created = Math.max(...ids);
  const frame = next.sketch_frames[String(created)];
  if (frame?.state === "failed") {
    // Not a flat face: take the sketch back out and say why.
    render(await request<DocumentState>({ method: "undo" }));
    throw new Error(text.cantSketchThere(frame.reason));
  }
  render(next);
  editSketch(created, next);
  editor.setTool("line");
}

// ---------------------------------------------------------------- right click

const viewMenu = globalThis.document.createElement("div");
viewMenu.className = "menu view-menu";
viewMenu.setAttribute("role", "menu");
viewMenu.hidden = true;
globalThis.document.body.append(viewMenu);

/** A round edge or chamfer, started on the edge that was clicked. */
async function blendEdge(kind: "fillet" | "chamfer", edge: number): Promise<void> {
  openBlend(kind, null);
  if (!blending) return;
  blending.edges = [edge];
  syncBlend();
  await blendPreview?.update();
}

/** What can be done with what is under the pointer. */
function viewActions(x: number, y: number): [string, () => void][] {
  const edge = viewer.edgeAt(x, y);
  const face = viewer.faceAt(x, y);
  const actions: [string, () => void][] = [];
  if (current?.body && edge !== null) {
    actions.push([text.fillet, guarded(() => blendEdge("fillet", edge))]);
    actions.push([text.chamfer, guarded(() => blendEdge("chamfer", edge))]);
  } else if (current?.body && face !== null) {
    actions.push([text.menuSketchHere, guarded(() => sketchOnFace(face))]);
    actions.push([
      text.extrudeFace,
      guarded(async () => {
        openBlend("press", null);
        ui.blendTitle.textContent = text.extrudeFace;
        startPress(face);
      }),
    ]);
    actions.push([
      text.shell,
      guarded(async () => {
        openBlend("shell", null);
        if (!blending) return;
        blending.faces = [face];
        syncBlend();
        await blendPreview?.update();
      }),
    ]);
    actions.push([
      text.deleteFaces,
      () => {
        openBlend("delete", null);
        if (!blending) return;
        blending.faces = [face];
        syncBlend();
      },
    ]);
  } else {
    actions.push([text.menuNewSketch, () => ui.newSketch.click()]);
  }
  actions.push([text.fitView, () => viewer.zoomToFit()]);
  return actions;
}

// A right drag pans the view, so only a press that stayed put opens the menu.
viewer.canvas.addEventListener("contextmenu", (event) => {
  event.preventDefault();
  if (dragged(event) || press || picking !== null || blendPreview?.applied) return;
  viewMenu.replaceChildren(
    ...viewActions(event.clientX, event.clientY).map(([label, run]) => {
      const button = globalThis.document.createElement("button");
      button.type = "button";
      button.setAttribute("role", "menuitem");
      button.textContent = label;
      button.addEventListener("click", () => {
        viewMenu.hidden = true;
        run();
      });
      return button;
    }),
  );
  viewMenu.hidden = false;
  viewMenu.style.left = `${Math.min(event.clientX, window.innerWidth - viewMenu.offsetWidth - 4)}px`;
  viewMenu.style.top = `${Math.min(event.clientY, window.innerHeight - viewMenu.offsetHeight - 4)}px`;
});
globalThis.document.addEventListener("pointerdown", (event) => {
  if (!viewMenu.contains(event.target as Node)) viewMenu.hidden = true;
});
window.addEventListener("keydown", (event) => {
  if (event.key === "Escape") viewMenu.hidden = true;
});

window.addEventListener("keydown", (event) => {
  if (event.key === "Escape") stopPicking();
});

globalThis.document.addEventListener("pointerdown", (event) => {
  const target = event.target as Node;
  if (ui.planeMenu.contains(target) || ui.newSketch.contains(target)) return;
  // Reaching for another command drops the pick; turning the view does not.
  if (element("viewport").contains(target)) {
    if (picking === null) hidePlaneMenu();
    return;
  }
  stopPicking();
  hidePlaneMenu();
});

for (const button of ui.sketchTools.querySelectorAll<HTMLButtonElement>("[data-tool]")) {
  button.addEventListener("click", () => editor.setTool(button.dataset["tool"] as Tool));
}
for (const button of ui.sketchTools.querySelectorAll<HTMLButtonElement>("[data-constraint]")) {
  button.addEventListener(
    "click",
    guarded(() => editor.constrain(button.dataset["constraint"] ?? "")),
  );
}
element("construction").addEventListener("click", guarded(() => editor.toggleConstruction()));
element("sketch-mirror").addEventListener("click", guarded(() => editor.mirror()));
element("sketch-pattern-linear").addEventListener("click", guarded(() => editor.patternLinear()));
element("sketch-pattern-circular").addEventListener("click", guarded(() => editor.patternCircular()));
element("sketch-fit").addEventListener("click", () => editor.fit());
element("finish-sketch").addEventListener("click", () => {
  editor.close();
  updateSketchUi();
  viewer.fit();
});

ui.undo.addEventListener(
  "click",
  guarded(async () => render(await request<DocumentState>({ method: "undo" }))),
);
ui.redo.addEventListener(
  "click",
  guarded(async () => render(await request<DocumentState>({ method: "redo" }))),
);

ui.docName.addEventListener(
  "change",
  guarded(async () => {
    const name = ui.docName.value.trim();
    if (!current || name === current.document.name) return;
    try {
      render(await execute("document.rename", { name }));
    } catch (error) {
      ui.docName.value = current.document.name;
      throw error;
    }
  }),
);
ui.docName.addEventListener("keydown", (event) => {
  if (event.key === "Enter") ui.docName.blur();
});

ui.parameterForm.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    render(
      await execute("parameter.set", {
        name: ui.paramName.value.trim(),
        value: ui.paramUnit.value === "mm" ? fieldMm(ui.paramValue.value) : Number(ui.paramValue.value),
        unit: ui.paramUnit.value,
      }),
    );
    ui.parameterForm.reset();
    ui.paramName.focus();
  })();
});

// Keyboard shortcuts. Text fields keep their own undo.
const toolKeys: Record<string, Tool> = {
  l: "line",
  r: "rectangle",
  c: "circle",
  a: "arc",
  s: "spline",
  p: "point",
  d: "dimension",
};

window.addEventListener("keydown", (event) => {
  const target = event.target as HTMLElement | null;
  if (target && (target.tagName === "INPUT" || target.tagName === "SELECT")) return;
  const mod = event.metaKey || event.ctrlKey;
  if (!mod && editor.editing !== null) {
    const key = event.key.toLowerCase();
    const tool = toolKeys[key];
    if (event.key === "Escape") editor.escape();
    else if (editor.typeSize(event.key)) event.preventDefault();
    else if (event.key === "Enter" && editor.finishSpline()) event.preventDefault();
    else if (event.key === "Delete" || event.key === "Backspace") guarded(() => editor.deleteSelection())();
    else if (tool) editor.setTool(tool);
    else if (key === "x") guarded(() => editor.toggleConstruction())();
    else if (key === "f") editor.fit();
    else return;
    event.preventDefault();
    return;
  }
  if (!mod && editor.editing === null && event.key.toLowerCase() === "e" && !ui.extrudeButton.disabled) {
    event.preventDefault();
    openExtrude(null);
    return;
  }
  if (!mod && editor.editing === null && event.key.toLowerCase() === "h" && !ui.holeButton.disabled) {
    event.preventDefault();
    openHole(null);
    return;
  }
  if (!mod) return;
  const key = event.key.toLowerCase();
  if (key === "z" && !event.shiftKey) {
    event.preventDefault();
    ui.undo.click();
  } else if ((key === "z" && event.shiftKey) || key === "y") {
    event.preventDefault();
    ui.redo.click();
  } else if (key === "s") {
    event.preventDefault();
    guarded(async () => {
      if (event.shiftKey) await saveAs();
      else await saveCurrent();
    })();
  }
});

// Never lose work by closing the window.
appWindow
  .onCloseRequested(async (event) => {
    if (!(await confirmDiscard(text.close))) event.preventDefault();
  })
  .catch(showError);

/** Opens the project the system handed the app, if there is one. */
async function openRequested(): Promise<void> {
  const path = await invoke<string | null>("take_opened_file");
  if (!path || !(await confirmDiscard(text.openAnotherProject))) return;
  render(await request<DocumentState>({ method: "open", path, discard_changes: true }));
  rememberProject(path);
  await offerRecovery(path);
}

// The first state first, so it cannot draw over the opened project.
state()
  .then(render)
  .then(() => listen("open-file", guarded(openRequested)))
  .then(openRequested)
  .catch(showError);

// ---------------------------------------------------------------- window layout

/** Which workspace is showing: modelling, or programming the machine. */
let workspace: "design" | "manufacture" = "design";
/** Which ribbon tab is showing. */
let activeTab = "solid";

function showTab(tab: string): void {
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

element<HTMLSelectElement>("workspace").addEventListener("change", (event) => {
  const value = (event.target as HTMLSelectElement).value;
  showWorkspace(value === "manufacture" ? "manufacture" : "design");
});
for (const tab of globalThis.document.querySelectorAll<HTMLButtonElement>(".ribbon-tab")) {
  tab.addEventListener("click", () => showTab(tab.dataset["tab"] ?? "solid"));
}
showWorkspace("design");

/** Opens a small menu under `anchor`; any click elsewhere closes it. */
function popup(anchor: HTMLElement, items: { label: string; title: string; run: () => void; disabled: boolean }[]): void {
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

// The File menu.
const fileButton = element<HTMLButtonElement>("file-menu-button");
const fileMenu = element<HTMLDivElement>("file-menu");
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
const wire = element<HTMLButtonElement>("nav-wire");
wire.addEventListener("click", () => {
  const on = wire.getAttribute("aria-pressed") !== "true";
  wire.setAttribute("aria-pressed", String(on));
  viewer.setWireframe(on);
});

// The rendered view (decision 0080): appearance only, kept in this window.
const looks = element<HTMLSelectElement>("nav-look");
looks.add(new Option(text.lookOff, ""));
looks.add(new Option(text.lookStock, "stock"));
for (const [value, label] of Object.entries(text.looks)) looks.add(new Option(label, value));
const applyLook = () => {
  const chosen = looks.value;
  const name = chosen === "stock" ? lookFor(current?.document.cam?.material) : (chosen as LookName);
  viewer.setRendered(chosen === "" ? null : LOOKS[name]);
};
looks.addEventListener("change", applyLook);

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

// The browser: docked beside the view, floating over it, or hidden.
const stage = element("stage");
const dock = element<HTMLButtonElement>("browser-dock");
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

// The timeline's playback buttons move the history marker.
const built = () => current?.rollback ?? current?.document.features?.length ?? 0;
element("tl-start").addEventListener("click", guarded(() => rollTo(0)));
element("tl-back").addEventListener("click", guarded(() => rollTo(built() - 1)));
element("tl-forward").addEventListener("click", guarded(() => rollTo(built() + 1)));
element("tl-end").addEventListener("click", guarded(() => rollTo(Number.MAX_SAFE_INTEGER)));

// Simulate from the ribbon: the setup whose toolpath is shown, or the first.
element("cam-simulate").addEventListener(
  "click",
  guarded(async () => {
    const setups = current?.document.cam?.setups ?? [];
    const target = shownSetup ?? setups[0]?.id;
    if (target === undefined) throw new Error(text.addSetupFirst);
    await simulateSetup(target);
  }),
);

// Verify from the ribbon: every setup as one program, shown, not saved.
element("cam-verify").addEventListener(
  "click",
  guarded(async () => {
    const setups = (current?.document.cam?.setups ?? []).map((s) => s.id);
    if (setups.length === 0) throw new Error(text.addSetupFirst);
    const { post, machine, definition } = chosenTarget;
    const report = await withJob(text.jobVerifying, () =>
      request<Verification>({ method: "verify", post, definition, machine, setups }),
    );
    if (report !== null) showReport(report);
  }),
);
element("report-close").addEventListener("click", () => {
  element("report-dialog").hidden = true;
});

/** The tool library in the browser, with each tool's assembly. */
function renderTools(state: DocumentState): void {
  const list = element("tool-list");
  list.replaceChildren();
  for (const [number, tool] of Object.entries(state.document.cam?.tools ?? {})) {
    const a = state.tool_assemblies?.[number];
    const item = globalThis.document.createElement("li");
    const name = globalThis.document.createElement("span");
    name.className = "name";
    name.textContent = text.toolName(number, tool.description);
    const detail = globalThis.document.createElement("span");
    detail.className = "detail";
    if (a) {
      detail.textContent = text.stickoutDetail(len(a.stickout));
      item.title = text.toolTitle(
        len(a.flute_length),
        len(a.stickout),
        len(a.shank_diameter),
        len(a.holder_diameter),
        len(a.holder_length),
        a.measured,
      );
      item.classList.toggle("typical", !a.measured);
    }
    item.append(name, detail);
    item.tabIndex = 0;
    item.addEventListener("click", () => openTool(Number(number)));
    item.addEventListener("keydown", (event) => {
      if (event.key === "Enter") openTool(Number(number));
    });
    list.append(item);
  }
}

// ---------------------------------------------------------------- tool editor

const toolDialog = element<HTMLFormElement>("tool-dialog");
const toolField = (id: string) => element<HTMLInputElement>(id);
const ASSEMBLY_FIELDS = [
  ["tool-flute", "flute_length"],
  ["tool-stickout", "stickout"],
  ["tool-shank", "shank_diameter"],
  ["tool-holder-diameter", "holder_diameter"],
  ["tool-holder-length", "holder_length"],
] as const;
let editingTool: number | null = null;

/** Shows the thread only for a tap, and the assembly only when measured. */
function syncToolFields(): void {
  const kind = element<HTMLSelectElement>("tool-kind").value;
  for (const row of toolDialog.querySelectorAll<HTMLElement>("[data-tool-for]")) {
    row.hidden = row.dataset["toolFor"] !== kind;
  }
  const measured = toolField("tool-measured").checked;
  for (const row of toolDialog.querySelectorAll<HTMLElement>("[data-tool-measured]")) row.hidden = !measured;
}

/** Opens the tool editor on a library tool, or on a new one for `null`. */
function openTool(number: number | null): void {
  if (!current) return;
  const tools = current.document.cam?.tools ?? {};
  const tool = number === null ? undefined : (tools[String(number)] as Record<string, unknown> | undefined);
  editingTool = number;
  element("tool-dialog-title").textContent = text.toolDialogTitle(number);
  const used = Object.keys(tools).map(Number);
  toolField("tool-number").value = String(number ?? Math.max(0, ...used) + 1);
  const kind = (tool?.["kind"] as { type: string; thread?: string } | undefined) ?? { type: "end_mill" };
  element<HTMLSelectElement>("tool-kind").value = kind.type;
  if (kind.thread) element<HTMLSelectElement>("tool-thread").value = kind.thread;
  toolField("tool-diameter").value = tool ? String(shown(Number(tool["diameter"]))) : inInches() ? "0.375" : "10";
  toolField("tool-rpm").value = String(tool?.["rpm"] ?? 8000);
  toolField("tool-feed").value = tool ? String(shown(Number(tool["feed"]))) : inInches() ? "40" : "1000";
  toolField("tool-description").value = String(tool?.["description"] ?? "");
  toolField("tool-flutes").value = String(tool?.["flutes"] ?? "");
  // The assembly the checks use now: measured, or typical for the kind.
  const assembly = number === null ? undefined : current.tool_assemblies?.[String(number)];
  toolField("tool-measured").checked = assembly?.measured ?? false;
  for (const [id, key] of ASSEMBLY_FIELDS) toolField(id).value = assembly ? String(shown(assembly[key])) : "";
  element("tool-typical").textContent =
    assembly && !assembly.measured
      ? text.typicalSizes(
          len(assembly.flute_length),
          len(assembly.stickout),
          len(assembly.shank_diameter),
          len(assembly.holder_diameter),
          len(assembly.holder_length),
        )
      : "";
  element<HTMLButtonElement>("tool-delete").hidden = number === null;
  syncToolFields();
  toolDialog.hidden = false;
  toolField("tool-diameter").focus();
}

function closeTool(): void {
  toolDialog.hidden = true;
  editingTool = null;
}

for (const [value, label] of Object.entries(text.materials))
  element<HTMLSelectElement>("material").add(new Option(label, value));
for (const [value, label] of Object.entries(text.toolings))
  element<HTMLSelectElement>("tooling").add(new Option(label, value));
element("material-apply").addEventListener(
  "click",
  guarded(async () => {
    const material = element<HTMLSelectElement>("material").value;
    const tooling = element<HTMLSelectElement>("tooling").value;
    render(await execute("cam.apply_material", { material, tooling }));
    if (shownSetup !== null) await showToolpath(shownSetup);
  }),
);
element("tool-add").addEventListener("click", () => openTool(null));
element("tool-cancel").addEventListener("click", closeTool);
element("tool-kind").addEventListener("change", syncToolFields);
toolField("tool-measured").addEventListener("change", syncToolFields);
toolDialog.addEventListener("keydown", (event) => {
  if (event.key === "Escape") closeTool();
});
element("tool-delete").addEventListener(
  "click",
  guarded(async () => {
    if (editingTool === null) return;
    render(await execute("cam.remove_tool", { number: editingTool }));
    closeTool();
  }),
);
toolDialog.addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const number = Number(toolField("tool-number").value);
    const kind = element<HTMLSelectElement>("tool-kind").value;
    const args: Record<string, unknown> = {
      number,
      kind,
      diameter: fieldMm(toolField("tool-diameter").value),
      rpm: Number(toolField("tool-rpm").value),
      feed: fieldMm(toolField("tool-feed").value),
      description: toolField("tool-description").value,
    };
    if (kind === "tap") args["thread"] = element<HTMLSelectElement>("tool-thread").value;
    const flutes = toolField("tool-flutes").value.trim();
    if (flutes !== "") args["flutes"] = Number(flutes);
    if (toolField("tool-measured").checked) {
      for (const [id, key] of ASSEMBLY_FIELDS) args[key] = fieldMm(toolField(id).value);
    }
    // A new number that another tool already has replaces it, once asked.
    const taken = number !== editingTool && current?.document.cam?.tools?.[String(number)] !== undefined;
    if (taken && !(await ask(text.replaceTool(number), { kind: "warning" }))) return;
    let next = await execute("cam.set_tool", args);
    // Renumbered: the old number goes.
    if (editingTool !== null && editingTool !== number) {
      next = await execute("cam.remove_tool", { number: editingTool });
    }
    render(next);
    closeTool();
  })();
});

// ---------------------------------------------------------------- post editor

const editorPanel = element("post-editor");
const editorText = element<HTMLTextAreaElement>("post-editor-text");
const editorPreview = element("post-editor-preview");
const editorStatus = element("post-editor-status");
const editorBase = element<HTMLSelectElement>("post-editor-base");
let previewTimer: number | undefined;

/** Shows the setup posted through the definition being edited, the lines
 * that differ from the shipped post marked. */
async function refreshPostPreview(): Promise<void> {
  const setups = current?.document.cam?.setups ?? [];
  const setup = shownSetup ?? setups[0]?.id;
  if (setup === undefined) {
    editorStatus.textContent = text.addSetupForProgram;
    editorPreview.replaceChildren();
    return;
  }
  try {
    const preview = await request<{ gcode: string; changed: number[] | null; base: string | null }>({
      method: "post_preview",
      definition: editorText.value,
      setup,
    });
    const changed = new Set(preview.changed ?? []);
    const lines = preview.gcode.replace(/\n$/, "").split("\n");
    editorPreview.replaceChildren(
      ...lines.map((line, i) => {
        const row = globalThis.document.createElement("div");
        row.textContent = line || " ";
        if (changed.has(i)) row.className = "changed";
        return row;
      }),
    );
    const count = changed.size;
    editorStatus.classList.remove("error");
    editorStatus.textContent = preview.base
      ? count === 0
        ? text.sameAsShipped(preview.base)
        : text.differsFromShipped(count, preview.base)
      : text.notShipped;
  } catch (error) {
    editorStatus.classList.add("error");
    editorStatus.textContent = error instanceof Error ? error.message : String(error);
  }
}

async function loadBase(id: string): Promise<void> {
  const source = await request<{ text: string }>({ method: "post_source", post: id });
  editorText.value = source.text;
  await refreshPostPreview();
}

element("cam-post-editor").addEventListener(
  "click",
  guarded(async () => {
    editorPanel.hidden = false;
    if (editorText.value === "") {
      editorBase.value = chosenTarget.post;
      await loadBase(chosenTarget.post);
    } else {
      await refreshPostPreview();
    }
  }),
);
element("post-editor-close").addEventListener("click", () => {
  editorPanel.hidden = true;
});
editorBase.addEventListener(
  "change",
  guarded(() => loadBase(editorBase.value)),
);
editorText.addEventListener("input", () => {
  window.clearTimeout(previewTimer);
  previewTimer = window.setTimeout(() => void refreshPostPreview(), 400);
});
element("post-editor-load").addEventListener(
  "click",
  guarded(async () => {
    const path = await open({ title: text.openPost, filters: [{ name: text.postFiles, extensions: ["toml"] }] });
    if (typeof path !== "string") return;
    editorText.value = (await request<{ text: string }>({ method: "read_post", path })).text;
    await refreshPostPreview();
  }),
);
element("post-editor-save").addEventListener(
  "click",
  guarded(async () => {
    const path = await save({ title: text.savePost, defaultPath: "my-post.toml", filters: [{ name: text.postFiles, extensions: ["toml"] }] });
    if (!path) return;
    await request({ method: "write_post", definition: editorText.value, path });
    editorStatus.textContent = text.savedTo(path);
  }),
);
element("post-editor-use").addEventListener(
  "click",
  guarded(async () => {
    // Checked by the engine before it is offered for posting.
    await request({ method: "post_preview", definition: editorText.value });
    const id = /^\s*id\s*=\s*"([^"]*)"/m.exec(editorText.value)?.[1] ?? "custom";
    const custom: Target = { key: "edited", label: text.editedPost(id), post: id, definition: editorText.value };
    // Same post id as the chosen machine's: the machine still checks it.
    if (chosenTarget.post === id && chosenTarget.machine) custom.machine = chosenTarget.machine;
    const at = TARGETS.findIndex((t) => t.key === "edited");
    if (at >= 0) TARGETS.splice(at, 1);
    TARGETS.push(custom);
    chosenTarget = custom;
    if (current) renderSetups(current);
    editorStatus.textContent = text.usingEditedPost(custom.label);
  }),
);

// Export the part, as built at the history marker.
element("export").addEventListener(
  "click",
  guarded(async () => {
    const name = current?.document.name ?? text.part;
    const path = await save({
      title: text.exportPart,
      defaultPath: `${name}.step`,
      filters: [
        { name: text.stepFiles, extensions: ["step", "stp"] },
        { name: text.stlMesh, extensions: ["stl"] },
      ],
    });
    if (!path) return;
    const result = await request<{ format: string; triangles?: number }>({ method: "export", path });
    const what = result.format === "stl" ? text.anStlMesh(result.triangles ?? 0) : text.stepFiles;
    const rolled = current?.rollback !== null && current?.rollback !== undefined;
    showError(new Error(text.exportedPart(rolled, what, path)));
  }),
);

// Components, joints and interference (decision 0072).
let assemblyShown = false;

function renderAssembly(): void {
  const assembly = current?.document.assembly;
  const components = assembly?.components ?? [];
  const nameOf = (id: number): string => components.find((c) => c.id === id)?.name ?? String(id);
  const button = (label: string, action: () => Promise<void>): HTMLButtonElement => {
    const made = globalThis.document.createElement("button");
    made.type = "button";
    made.className = "secondary";
    made.textContent = label;
    made.addEventListener("click", guarded(action));
    return made;
  };
  const change = async (command: string, args: Record<string, unknown>): Promise<void> => {
    render(await execute(command, args));
    renderAssembly();
  };
  element("assembly-components").replaceChildren(
    ...components.map((component) => {
      const row = globalThis.document.createElement("li");
      row.append(component.name);
      const inputs = [...component.translate, ...component.rotate].map((value, i) => {
        const input = globalThis.document.createElement("input");
        input.type = "text";
        input.inputMode = "decimal";
        input.value = String(value);
        const label = globalThis.document.createElement("label");
        label.append(text.placeAxes[i] ?? "", input);
        row.append(label);
        return input;
      });
      row.append(
        button(text.componentMove, async () => {
          const args = placeArgs(component.id, inputs.map((input) => input.value));
          if (!args) throw new Error(text.componentBad);
          await change("assembly.place", args);
        }),
        button(text.deleteAnnotation, () => change("assembly.remove", { component: component.id })),
      );
      return row;
    }),
  );
  element("assembly-joints").replaceChildren(
    ...(assembly?.joints ?? []).map((joint) => {
      const row = globalThis.document.createElement("li");
      row.append(text.jointText(joint.kind, nameOf(joint.parent), nameOf(joint.child)));
      if (joint.kind !== "rigid") {
        const input = globalThis.document.createElement("input");
        input.type = "number";
        input.step = "any";
        input.value = String(joint.value);
        input.addEventListener(
          "change",
          guarded(() => change("assembly.set_joint", { joint: joint.id, value: Number(input.value) })),
        );
        row.append(input);
      }
      row.append(button(text.deleteAnnotation, () => change("assembly.remove_joint", { joint: joint.id })));
      return row;
    }),
  );
  const fill = (id: string, options: [string, string][]): void => {
    const select = element<HTMLSelectElement>(id);
    const kept = select.value;
    select.replaceChildren(...options.map(([value, label]) => new Option(label, value)));
    if (options.some(([value]) => value === kept)) select.value = kept;
  };
  const bodies: [string, string][] = (current?.bodies ?? []).map((b) => [String(b.feature), b.name]);
  if (bodies.length === 0 && current?.first_body !== undefined) {
    const feature = current.document.features?.find((f) => f.id === current?.first_body);
    bodies.push([String(current.first_body), feature?.feature.name ?? String(current.first_body)]);
  }
  fill("assembly-body", bodies);
  const parts: [string, string][] = components.map((c) => [String(c.id), c.name]);
  fill("joint-parent", parts);
  fill("joint-child", parts);
  const faces: [string, string][] = (current?.body?.faces ?? [])
    .map((names) => names[0])
    .filter((name): name is string => name !== undefined)
    .map((name) => [name, name]);
  fill("joint-face", [["", text.noFace], ...faces]);
  element<HTMLInputElement>("assembly-show").checked = assemblyShown;
}

element("assembly").addEventListener("click", () => {
  element("assembly-result").textContent = "";
  renderAssembly();
  element("assembly-dialog").hidden = false;
});
element("assembly-close").addEventListener("click", () => (element("assembly-dialog").hidden = true));
element("assembly-show").addEventListener(
  "change",
  guarded(async () => {
    assemblyShown = element<HTMLInputElement>("assembly-show").checked;
    if (current) render(current);
  }),
);
element("assembly-add").addEventListener(
  "click",
  guarded(async () => {
    const body = element<HTMLSelectElement>("assembly-body").value;
    if (body === "") return;
    render(await execute("assembly.add", { bodies: [Number(body)] }));
    renderAssembly();
  }),
);
element("joint-add").addEventListener(
  "click",
  guarded(async () => {
    const value = (id: string): string => element<HTMLSelectElement>(id).value;
    const args: Record<string, unknown> = {
      type: value("joint-type"),
      parent: Number(value("joint-parent")),
      child: Number(value("joint-child")),
    };
    if (value("joint-face") !== "") args["face"] = value("joint-face");
    render(await execute("assembly.joint", args));
    renderAssembly();
  }),
);
element("assembly-check").addEventListener(
  "click",
  guarded(async () => {
    const { clashes } = await request<{ clashes: { first: number; second: number; volume: number }[] }>({
      method: "interference",
    });
    const components = current?.document.assembly?.components ?? [];
    const nameOf = (id: number): string => components.find((c) => c.id === id)?.name ?? String(id);
    element("assembly-result").textContent =
      clashes.length === 0
        ? text.noClash
        : clashes.map((c) => text.clash(nameOf(c.first), nameOf(c.second), c.volume.toFixed(1))).join(" ");
  }),
);

// The drawing sheet (decision 0068).
const drawingFields = ["title", "number", "revision", "drawn_by", "date", "material"] as const;

async function showDrawing(): Promise<void> {
  const sheet = await request<Sheet>({ method: "drawing" });
  const view = element<HTMLElement>("drawing-sheet") as unknown as SVGSVGElement;
  view.setAttribute("viewBox", `0 0 ${sheet.width} ${sheet.height}`);
  view.replaceChildren(
    ...sheetPaths(sheet).map(({ style, d }) => {
      const path = globalThis.document.createElementNS("http://www.w3.org/2000/svg", "path");
      path.setAttribute("class", style);
      path.setAttribute("d", d);
      return path;
    }),
  );
  element("drawing-notes").textContent = sheet.notes.join(" ");
  const rows = (current?.document.drawing?.annotations ?? []).map(({ id, annotation }) => {
    const row = globalThis.document.createElement("li");
    const kind = text.annotation[annotation.type] ?? annotation.type;
    row.textContent = `${id}. ${kind} ${annotation.text ?? text.annotationOn(annotation.view ?? "")} `;
    const remove = globalThis.document.createElement("button");
    remove.type = "button";
    remove.className = "secondary";
    remove.textContent = text.deleteAnnotation;
    remove.addEventListener(
      "click",
      guarded(async () => {
        render(await execute("drawing.remove", { annotation: id }));
        await showDrawing();
      }),
    );
    row.append(remove);
    return row;
  });
  element("drawing-annotations").replaceChildren(...rows);
}

/** Overall sizes of the front and top views, and a callout for each hole. */
async function dimensionDrawing(): Promise<void> {
  const key = (a: Record<string, unknown>): string =>
    [a["type"], a["view"], a["vertical"] === true, a["face"] ?? ""].join(" ");
  const have = new Set((current?.document.drawing?.annotations ?? []).map((a) => key(a.annotation)));
  const wanted: Record<string, unknown>[] = [
    { type: "overall", view: "front" },
    { type: "overall", view: "front", vertical: true },
    { type: "overall", view: "top", vertical: true },
  ];
  // One wall face of each hole feature.
  const seen = new Set<string>();
  for (const names of current?.body?.faces ?? []) {
    const face = names.find((n) => /^f\d+\/hole\/e\d+\/wall$/.test(n));
    const feature = face?.split("/")[0];
    if (!face || !feature || seen.has(feature)) continue;
    seen.add(feature);
    wanted.push({ type: "hole_callout", view: "top", face });
  }
  for (const args of wanted) {
    if (have.has(key(args))) continue;
    render(await execute("drawing.annotate", args));
  }
  await showDrawing();
}

function fillDrawingForm(): void {
  const settings = current?.document.drawing ?? {};
  for (const key of drawingFields) toolField(`drawing-${key}`).value = settings[key] ?? "";
  element<HTMLSelectElement>("drawing-sheet-size").value = settings.sheet ?? "a4";
  toolField("drawing-scale").value = settings.scale === undefined ? "" : String(settings.scale);
  toolField("drawing-hidden").checked = !settings.no_hidden;
  element<HTMLSelectElement>("drawing-section").value = settings.section?.axis ?? "none";
  toolField("drawing-section_at").value = settings.section ? len(settings.section.at) : "";
  toolField("drawing-note").value = "";
}
element("drawing-dimension").addEventListener("click", guarded(dimensionDrawing));

element("drawing").addEventListener(
  "click",
  guarded(async () => {
    fillDrawingForm();
    await showDrawing();
    element("drawing-dialog").hidden = false;
  }),
);
element("drawing-close").addEventListener("click", () => (element("drawing-dialog").hidden = true));
element<HTMLFormElement>("drawing-form").addEventListener("submit", (event) => {
  event.preventDefault();
  guarded(async () => {
    const typed = toolField("drawing-scale").value.trim();
    const scale = typed === "" ? 0 : Number(typed);
    if (!Number.isFinite(scale)) throw new Error(text.badScale);
    const args: Record<string, unknown> = {
      sheet: element<HTMLSelectElement>("drawing-sheet-size").value,
      scale,
      no_hidden: !toolField("drawing-hidden").checked,
    };
    for (const key of drawingFields) args[key] = toolField(`drawing-${key}`).value;
    const axis = element<HTMLSelectElement>("drawing-section").value;
    args["section"] = axis;
    if (axis !== "none") args["section_at"] = fieldMm(toolField("drawing-section_at").value) || 0;
    render(await execute("drawing.set", args));
    const note = toolField("drawing-note").value.trim();
    if (note !== "") {
      // Above the bottom left corner, each new one above the last.
      const notes = (current?.document.drawing?.annotations ?? []).filter((a) => a.annotation.type === "note").length;
      render(await execute("drawing.annotate", { type: "note", x: 15, y: 16 + 6 * notes, text: note }));
      toolField("drawing-note").value = "";
    }
    await showDrawing();
  })();
});
element("drawing-export").addEventListener(
  "click",
  guarded(async () => {
    const path = await save({
      title: text.exportDrawing,
      defaultPath: `${current?.document.name ?? text.untitled}.pdf`,
      filters: [{ name: text.drawingFiles, extensions: ["pdf", "dxf", "svg"] }],
    });
    if (!path) return;
    await request({ method: "export_drawing", path });
    showError(new Error(text.wroteDrawing(path)));
  }),
);

// DXF of a sketch, or of the part's top or bottom face, for 2D cutting.
element("export-dxf").addEventListener("click", () => {
  const exportDxf = async (choice: { sketch?: number; section?: number }, name: string) => {
    const path = await save({
      title: text.exportDxf,
      defaultPath: `${name}.dxf`,
      filters: [{ name: text.dxfFiles, extensions: ["dxf"] }],
    });
    if (!path) return;
    const result = await request<{ entities: number }>({ method: "export_dxf", path, ...choice });
    showError(new Error(text.exportedDxf(result.entities, path)));
  };
  const doc = current?.document;
  const items = [
    {
      label: text.profileLabel,
      title: text.profileTitle,
      disabled: !current?.body,
      run: guarded(() => {
        const bounds = current?.body?.bounds;
        const z = bounds ? (bounds.min.z + bounds.max.z) / 2 : 0;
        return exportDxf({ section: z }, text.profileName(doc?.name ?? text.part));
      }),
    },
    ...Object.entries(doc?.sketches ?? {}).map(([id, record]) => ({
      label: text.sketchLabel(record.name),
      title: text.sketchExportTitle,
      disabled: false,
      run: guarded(() => exportDxf({ sketch: Number(id) }, record.name)),
    })),
  ];
  popup(element("file-menu-button"), items);
});

// A DXF drawing into a new sketch on the XY plane.
element("import-dxf").addEventListener(
  "click",
  guarded(async () => {
    const path = await open({ title: text.importDxfTitle, filters: [{ name: text.dxfFiles, extensions: ["dxf"] }] });
    if (typeof path !== "string") return;
    const next = await request<DocumentState & { import_notes?: string[] }>({ method: "import_dxf", path });
    render(next);
    viewer.fit();
    const notes = next.import_notes ?? [];
    showError(new Error(text.importedDrawing(notes)));
  }),
);

// The setup sheet: a printable page for the operator at the machine.
element("cam-setup-sheet").addEventListener(
  "click",
  guarded(async () => {
    const path = await save({
      title: text.saveSetupSheet,
      defaultPath: text.setupSheetFile(current?.document.name ?? text.untitled),
      filters: [{ name: text.setupSheetFiles, extensions: ["html"] }],
    });
    if (!path) return;
    await request({
      method: "setup_sheet",
      post: chosenTarget.post,
      definition: chosenTarget.definition,
      machine: chosenTarget.machine,
      path,
    });
    showError(new Error(text.savedSetupSheet(path)));
  }),
);

// The command palette (Ctrl+K or Cmd+K): every engine command and every button
// of the window, searched by name. A command that has a button runs that
// button; one without says what it takes.
interface PaletteItem extends PaletteEntry {
  button: HTMLButtonElement | null;
  note: string;
}

/** The button that stands for each engine command that has one. */
const commandButtons: Record<string, string> = {
  "feature.extrude": "extrude",
  "feature.edit_extrude": "extrude",
  "feature.revolve": "revolve",
  "feature.edit_revolve": "revolve",
  "feature.hole": "hole",
  "feature.edit_hole": "hole",
  "feature.mirror": "mirror",
  "feature.edit_mirror": "mirror",
  "feature.pattern": "pattern",
  "feature.edit_pattern": "pattern",
  "feature.chamfer": "chamfer",
  "feature.fillet": "fillet",
  "feature.edit_blend": "chamfer",
  "feature.shell": "shell",
  "feature.edit_shell": "shell",
  "feature.press_pull": "press-pull",
  "feature.edit_press_pull": "press-pull",
  "feature.delete_faces": "delete-faces",
  "feature.draft": "draft",
  "feature.rib": "rib",
  "feature.edit_rib": "rib",
  "feature.edit_draft": "draft",
  "feature.import": "insert-step",
  "sketch.create": "new-sketch",
  "sketch.add_slot": "tool-slot",
  "sketch.trim": "tool-trim",
  "sketch.offset": "tool-offset",
  "sketch.mirror": "sketch-mirror",
  "sketch.pattern_linear": "sketch-pattern-linear",
  "sketch.pattern_circular": "sketch-pattern-circular",
  "cam.add_setup": "cam-add-top",
  "document.set_units": "status-units",
};

interface CommandSpec {
  name: string;
  description: string;
  args: { name: string; required: boolean }[];
}

const palette = element<HTMLDivElement>("palette");
const paletteInput = element<HTMLInputElement>("palette-input");
const paletteList = element<HTMLUListElement>("palette-list");
const paletteNote = element<HTMLParagraphElement>("palette-note");
let paletteItems: PaletteItem[] = [];
let paletteShown: PaletteItem[] = [];
let paletteIndex = 0;

function buttonLabel(button: HTMLButtonElement): string {
  // Menu entries are an icon and words; ribbon tools put the words in a span.
  const own = (button.querySelector("span")?.textContent ?? button.textContent ?? "").trim();
  if (own) return own;
  return (button.title || button.id).replace(/\s*\([^)]*\)\s*$/, "").trim();
}

/** `sketch.add_point` as "Sketch: add point". */
function readableCommand(name: string): string {
  const [area = "", action = ""] = name.split(".");
  const words = action.replaceAll("_", " ");
  return `${area.charAt(0).toUpperCase()}${area.slice(1)}: ${words}`;
}

async function buildPalette(): Promise<PaletteItem[]> {
  const specs = await request<CommandSpec[]>({ method: "commands" });
  const buttons = [
    ...globalThis.document.querySelectorAll<HTMLButtonElement>(".ribbon button.tool[id], .menu button[id]"),
  ];
  const items: PaletteItem[] = buttons.map((button) => ({
    label: buttonLabel(button),
    detail: button.title,
    keywords: specs.filter((spec) => commandButtons[spec.name] === button.id).map((spec) => spec.name),
    button,
    note: "",
  }));
  for (const spec of specs) {
    if (commandButtons[spec.name]) continue;
    const args = spec.args.map((arg) => (arg.required ? arg.name : `${arg.name}?`)).join(", ");
    items.push({
      label: readableCommand(spec.name),
      detail: firstSentence(spec.description),
      keywords: [spec.name],
      button: null,
      note: text.paletteNoForm(args || text.paletteNoArgs),
    });
  }
  return items;
}

function paletteRender(): void {
  paletteShown = matchEntries(paletteInput.value, paletteItems);
  paletteIndex = Math.min(paletteIndex, Math.max(0, paletteShown.length - 1));
  paletteList.replaceChildren();
  paletteShown.forEach((item, index) => {
    const row = globalThis.document.createElement("li");
    row.id = `palette-item-${index}`;
    row.setAttribute("role", "option");
    const name = globalThis.document.createElement("span");
    name.textContent = item.label;
    const detail = globalThis.document.createElement("span");
    detail.className = "palette-detail";
    detail.textContent = item.detail;
    row.append(name, detail);
    if (item.button?.disabled) row.setAttribute("aria-disabled", "true");
    row.addEventListener("click", () => paletteRun(item));
    paletteList.append(row);
  });
  paletteNote.textContent = "";
  paletteSelect(paletteIndex);
  if (paletteShown.length === 0) paletteNote.textContent = text.paletteNone;
}

function paletteSelect(index: number): void {
  paletteIndex = index;
  for (const [position, row] of [...paletteList.children].entries()) {
    row.setAttribute("aria-selected", String(position === index));
  }
  const item = paletteShown[index];
  paletteList.children[index]?.scrollIntoView({ block: "nearest" });
  paletteInput.setAttribute("aria-activedescendant", item ? `palette-item-${index}` : "");
  if (!item) return;
  paletteNote.textContent = item.button?.disabled ? text.paletteDisabled : item.note;
}

function paletteClose(): void {
  palette.hidden = true;
  paletteInput.value = "";
}

function paletteRun(item: PaletteItem): void {
  if (!item.button) {
    paletteNote.textContent = item.note; // stays open: there is nothing to run
    return;
  }
  if (item.button.disabled) {
    paletteNote.textContent = text.paletteDisabled;
    return;
  }
  paletteClose();
  item.button.click();
}

async function paletteOpen(): Promise<void> {
  if (!palette.hidden) {
    paletteInput.focus();
    return;
  }
  palette.hidden = false;
  paletteIndex = 0;
  paletteInput.focus();
  try {
    paletteItems = await buildPalette();
  } catch (error) {
    paletteClose();
    showError(error);
    return;
  }
  paletteRender();
}

element("palette-open").addEventListener("click", () => void paletteOpen());
paletteInput.addEventListener("input", () => {
  paletteIndex = 0;
  paletteRender();
});
paletteInput.addEventListener("keydown", (event) => {
  const last = paletteShown.length - 1;
  if (event.key === "ArrowDown") paletteSelect(Math.min(paletteIndex + 1, last));
  else if (event.key === "ArrowUp") paletteSelect(Math.max(paletteIndex - 1, 0));
  else if (event.key === "Enter") {
    const item = paletteShown[paletteIndex];
    if (item) paletteRun(item);
  } else if (event.key === "Escape") paletteClose();
  else return;
  event.preventDefault();
});
globalThis.document.addEventListener("pointerdown", (event) => {
  const target = event.target as Node;
  if (!palette.hidden && !palette.contains(target) && !element("palette-open").contains(target)) paletteClose();
});
window.addEventListener("keydown", (event) => {
  if ((event.metaKey || event.ctrlKey) && !event.shiftKey && !event.altKey && event.key.toLowerCase() === "k") {
    event.preventDefault();
    if (palette.hidden) void paletteOpen();
    else paletteClose();
  }
});

// ------------------------------------------------------------ one at a time

/** Every command panel over the view, and how to put it away. A live extrude
 * stays on the part, as it does when another command closes its panel. */
const PANELS: [HTMLElement, () => void][] = [
  [ui.extrudeDialog, closeExtrude],
  [ui.revolveDialog, closeRevolve],
  [ui.holeDialog, closeHole],
  [ui.blendDialog, closeBlend],
  [ui.combineDialog, closeCombine],
  [ui.patternDialog, () => (ui.patternDialog.hidden = true)],
  [ui.circularDialog, () => (ui.circularDialog.hidden = true)],
  [ui.mirrorDialog, () => (ui.mirrorDialog.hidden = true)],
  [toolDialog, closeTool],
  [element("op-dialog"), closeOperation],
  [editorPanel, () => (editorPanel.hidden = true)],
  [element("report-dialog"), () => (element("report-dialog").hidden = true)],
  [element("backplot-panel"), closeBackplot],
  [element("drawing-dialog"), () => (element("drawing-dialog").hidden = true)],
  [element("assembly-dialog"), () => (element("assembly-dialog").hidden = true)],
];

/** Closes every open panel but `keep`, and any face a CAM command waits for. */
function closePanels(keep: HTMLElement | null = null): void {
  for (const [panel, close] of PANELS) if (panel !== keep && !panel.hidden) close();
  if (camPick) {
    camPick = null;
    viewer.canvas.style.cursor = keep === ui.blendDialog ? "pointer" : "";
    ui.viewportHint.hidden = true;
  }
}

// Whatever opens a panel, the others close: a new command needs no list.
for (const [panel] of PANELS) {
  new MutationObserver(() => {
    if (!panel.hidden) closePanels(panel);
  }).observe(panel, { attributes: true, attributeFilter: ["hidden"] });
}
