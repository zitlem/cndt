// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The only way the UI talks to the core (architecture rule 5): JSON requests
// through the `api` command, and binary meshes through `step_preview`
// (rule 12). Nothing here knows about the engine or the kernel.

import { invoke } from "@tauri-apps/api/core";
import type { Toolpath } from "./scrub";

export type { Toolpath };

export type Unit = "millimetre" | "degree" | "unitless";

export interface Parameter {
  value: number;
  unit: Unit;
  comment?: string;
}

export interface XY {
  x: number;
  y: number;
}

export type Geometry =
  | { type: "point"; at: XY }
  | { type: "line"; start: number; end: number }
  | { type: "circle"; center: number; radius: number }
  | { type: "arc"; center: number; start: number; end: number }
  | { type: "spline"; through: number[]; closed?: boolean }
  | { type: "ellipse"; center: number; major: number; minor: number }
  | { type: "text"; at: number; text: string; height: number; angle?: number };

export interface Entity {
  geometry: Geometry;
  construction?: boolean;
}

/** A constraint as the core stores it: a type plus its references. */
export interface Constraint {
  type: string;
  value?: number;
  [reference: string]: unknown;
}

export interface Sketch {
  entities: Record<string, Entity>;
  constraints: Record<string, Constraint>;
  next_entity: number;
  next_constraint: number;
}

export type Plane = "xy" | "xz" | "yz" | { face: string } | { work: number };

/** Where a sketch sits in the model, in model coordinates. */
export interface Frame {
  origin: Point3;
  x: [number, number, number];
  y: [number, number, number];
  normal: [number, number, number];
}

export type FrameStatus = { state: "ok"; frame: Frame } | { state: "failed"; reason: string };

/** A short label for a plane: XY, XZ, YZ, Face or Work plane. */
export function planeLabel(plane: Plane): string {
  if (typeof plane === "string") return plane.toUpperCase();
  return "work" in plane ? "Work plane" : "Face";
}

export interface SketchRecord {
  name: string;
  plane: Plane;
  sketch: Sketch;
  /** Dimensions driven by an expression, by constraint id. */
  expressions?: Record<string, string>;
}

export type FreedomStatus = "under" | "fully" | "over" | "unknown";

export interface Freedom {
  dof: number | null;
  redundant: number;
  status: FreedomStatus;
  entities: { id: number; dof: number | null; status: FreedomStatus }[];
}

export interface HoleSpec {
  diameter: number;
  depth: { blind: number } | "through";
  tip_angle: number;
  counterbore?: { diameter: number; depth: number };
  thread?: { size: string; depth: number };
  fit?: string;
}

export type Feature =
  | {
      type: "extrude";
      name: string;
      sketch: number;
      profiles: number[][];
      distance: number;
      distance_expression?: string;
      operation: "join" | "cut";
    }
  | {
      type: "revolve";
      name: string;
      sketch: number;
      profiles: number[][];
      axis: { type: "line"; entity: number } | { type: "sketch_x" } | { type: "sketch_y" } | { type: "work"; reference: number };
      angle: number;
      angle_expression?: string;
      operation: "join" | "cut";
    }
  | { type: "hole"; name: string; sketch: number; points: number[]; spec: HoleSpec }
  | { type: "chamfer"; name: string; edges: EdgeTarget[]; distance: number }
  | { type: "fillet"; name: string; edges: EdgeTarget[]; radius: number }
  | { type: "shell"; name: string; faces: string[]; thickness: number }
  | { type: "press_pull"; name: string; face: string; distance: number }
  | { type: "delete_faces"; name: string; faces: string[] }
  | { type: "reference"; name: string; source: string; bytes: number; hash: string }
  | {
      type: "import";
      name: string;
      source: string;
      format?: "iges";
      operation: "join" | "cut";
      bytes: number;
      hash: string;
    }
  | { type: "sweep"; name: string; sketch: number; path: number; operation: "join" | "cut" }
  | { type: "rib"; name: string; sketch: number; thickness: number; flip?: boolean }
  | { type: "draft"; name: string; faces: string[]; neutral: string; angle: number }
  | { type: "sheet_metal"; name: string; sketch: number; sheet: { thickness: number; folds?: unknown[] } }
  | { type: "surface"; name: string; surface: { type: string } }
  | { type: "loft"; name: string; sketches: number[]; operation: "join" | "cut" }
  | { type: "combine"; name: string; target: number; tools: number[]; operation: "join" | "cut" | "intersect"; keep_tools: boolean }
  | { type: "mirror"; name: string; feature: number; plane: import("./mirrorplanes").MirrorPlane }
  | { type: "circular_pattern"; name: string; feature: number; count: number; angle: number; center?: number }
  | {
      type: "pattern";
      name: string;
      feature: number;
      count_x: number;
      spacing_x: number;
      count_y: number;
      spacing_y: number;
    };

export type EdgeTarget = { face: string } | { between: [string, string] };

export type FeatureStatus = { state: "ok" } | { state: "suppressed" } | { state: "failed"; reason: string };

export interface BodyView {
  volume: number;
  bounds: { min: Point3; max: Point3 };
  faces: string[][];
  /** The two faces each edge joins, by edge number. */
  edges: [number, number][];
}

export type CamOperation =
  | { type: "holes" }
  | { type: "wire"; face: string; hole?: number; lead?: number; taper?: number; top?: string }
  | { type: "turn"; kind: string; tool?: number; cut_depth?: number; allowance?: number; pitch?: number; face?: string }
  | { type: "probe"; face: string; set_offset?: boolean; tolerance?: number; tool?: number }
  | { type: "engrave"; sketch: number; depth?: number; tool?: number }
  | { type: "face"; tool?: number }
  | { type: "waterline"; tool?: number; stepdown?: number }
  | { type: "pencil"; tool?: number }
  | { type: "surface"; tool?: number; stepover?: number; tilt?: number }
  | { type: "swarf"; face: string; tool?: number }
  | { type: "rough"; tool?: number; stepover?: number; stepdown?: number; allowance?: number }
  | { type: "contour"; face: string; tool?: number; depth?: number }
  | { type: "pocket"; floor: string; tool?: number; rest?: boolean; trochoidal?: boolean; adaptive?: boolean }
  | { type: "chamfer"; face: string; width: number; tool?: number };

export interface Cam {
  material?: string;
  stock?: { side: number; top: number; bottom: number };
  tools?: Record<string, { kind: { type: string }; diameter: number; description: string }>;
  setups?: {
    id: number;
    setup: {
      name: string;
      side: "top" | "bottom" | "front" | "back" | "left" | "right";
      work_offset: number;
      tilt?: { a: number; c: number; table?: boolean };
      wire?: { diameter: number; gap: number };
      wrap?: { radius: number };
      lathe?: { axis: string; stock_diameter: number; face_stock: number; behind: number };
      repeat?: number[];
      repeat_by_tool?: boolean;
      flip_about?: "x" | "y";
      index?: number;
      body?: number;
      vise?: { grip: number; along?: "y"; jaw: number; body?: number };
      operations: { id: number; operation: CamOperation }[];
    };
  }[];
}

export type WorkGeometry =
  | { type: "work_plane"; name: string; base: "xy" | "xz" | "yz"; offset: number }
  | { type: "work_axis"; name: string; through: [number, number, number]; direction: [number, number, number] }
  | { type: "work_point"; name: string; position: [number, number, number] };

export interface DocumentState {
  document: {
    name: string;
    /** Absent means millimetres. */
    length_units?: "millimetre" | "inch";
    parameters: Record<string, Parameter>;
    sketches?: Record<string, SketchRecord>;
    assembly?: {
      components?: { id: number; name: string; bodies: number[]; translate: number[]; rotate: number[] }[];
      joints?: { id: number; kind: string; parent: number; child: number; value: number; face?: string }[];
    };
    drawing?: {
      sheet?: string;
      scale?: number;
      no_hidden?: boolean;
      title?: string;
      number?: string;
      revision?: string;
      drawn_by?: string;
      date?: string;
      material?: string;
      section?: { axis: string; at: number };
      annotations?: { id: number; annotation: { type: string; view?: string; face?: string; text?: string } }[];
    };
    features?: { id: number; feature: Feature; suppressed?: boolean }[];
    cam?: Cam;
    /** Work planes, axes and points, by id (decision 0029). */
    references?: Record<string, WorkGeometry>;
  };
  path: string | null;
  dirty: boolean;
  undo: string | null;
  redo: string | null;
  freedom: Record<string, Freedom>;
  /** The feature that made the first body. */
  first_body?: number;
  /** The pen strokes of each sketch's text, by sketch and entity id. */
  text_strokes?: Record<string, Record<string, [number, number][][]>>;
  feature_status: Record<string, FeatureStatus>;
  sketch_frames: Record<string, FrameStatus>;
  body: BodyView | null;
  /** Every body, when there are several (decision 0036). */
  bodies?: import("./bodies").BodyInfo[];
  body_revision: number;
  /** Operations whose toolpath was planned and whose design changed since. */
  stale_operations: number[];
  /** How many timeline features are built while the history is rolled back. */
  rollback: number | null;
  /** Each reference mesh that read: its size, for measuring (decision 0018). */
  references?: Record<string, { triangles: number; bounds: { min: Point3; max: Point3 }; size: [number, number, number] }>;
  /** Each library tool's assembly as the checks use it. */
  tool_assemblies: Record<
    string,
    {
      flute_length: number;
      stickout: number;
      shank_diameter: number;
      holder_diameter: number;
      holder_length: number;
      measured: boolean;
    }
  >;
}

export interface Point3 {
  x: number;
  y: number;
  z: number;
}

/** The picture saved inside a project file; null when it has none (decision 0025). */
export interface ProjectThumbnail {
  png_base64: string | null;
}

export interface StepInfo {
  solids: number;
  shells: number;
  faces: number;
  edges: number;
  vertices: number;
  bounds: { min: Point3; max: Point3 } | null;
}

/** A failed request, with the API's stable error kind. */
export class ApiFailure extends Error {
  constructor(
    readonly kind: string,
    message: string,
    /** For `conflict` and `redundant`: `{constraints: number[]}`. */
    readonly details?: { constraints?: number[] },
  ) {
    super(message);
  }
}

interface Reply<T> {
  ok: boolean;
  result?: T;
  error?: { kind: string; message: string; details?: { constraints?: number[] } };
}

/** Sends one request and returns its result, or throws an ApiFailure. */
export async function request<T>(body: Record<string, unknown>): Promise<T> {
  const text = await invoke<string>("api", { request: JSON.stringify(body) });
  const reply = JSON.parse(text) as Reply<T>;
  if (reply.ok && reply.result !== undefined) {
    return reply.result;
  }
  throw new ApiFailure(
    reply.error?.kind ?? "internal",
    reply.error?.message ?? "the API sent an unreadable reply",
    reply.error?.details,
  );
}

export const state = () => request<DocumentState>({ method: "state" });

export const execute = (command: string, args: Record<string, unknown>) =>
  request<DocumentState>({ method: "execute", command, args });

export interface Mesh {
  positions: Float32Array;
  indices: Uint32Array;
  triangleFaces: Uint32Array;
  faceCount: number;
}

const MAGIC = "CNDTMSH1";

/** Decodes the binary layout documented on `Api::step_preview`. */
export function decodeMesh(buffer: ArrayBuffer): Mesh {
  const view = new DataView(buffer);
  const magic = new TextDecoder().decode(new Uint8Array(buffer, 0, 8));
  if (buffer.byteLength < 20 || magic !== MAGIC) {
    throw new ApiFailure("internal", "the mesh data is not in the expected format");
  }
  const vertices = view.getUint32(8, true);
  const triangles = view.getUint32(12, true);
  const faceCount = view.getUint32(16, true);
  const expected = 20 + 4 * (vertices * 3 + triangles * 4);
  if (buffer.byteLength !== expected) {
    throw new ApiFailure("internal", "the mesh data has the wrong length");
  }
  let offset = 20;
  const positions = new Float32Array(buffer, offset, vertices * 3);
  offset += vertices * 3 * 4;
  const indices = new Uint32Array(buffer, offset, triangles * 3);
  offset += triangles * 3 * 4;
  const triangleFaces = new Uint32Array(buffer, offset, triangles);
  return { positions, indices, triangleFaces, faceCount };
}

/** Triangulates a STEP file in the core and returns the mesh. */
export async function stepPreview(path: string): Promise<Mesh> {
  try {
    const buffer = await invoke<ArrayBuffer>("step_preview", { path });
    return decodeMesh(buffer);
  } catch (error) {
    if (error instanceof ApiFailure) throw error;
    throw new ApiFailure("kernel", String(error));
  }
}

/** Triangulates the rebuilt part in the core and returns the mesh. */
export async function bodyMesh(): Promise<Mesh> {
  try {
    return decodeMesh(await invoke<ArrayBuffer>("body_mesh"));
  } catch (error) {
    if (error instanceof ApiFailure) throw error;
    throw new ApiFailure("kernel", String(error));
  }
}

/** Every component of the assembly where it is, as one mesh. */
export async function assemblyMesh(): Promise<Mesh> {
  try {
    return decodeMesh(await invoke<ArrayBuffer>("assembly_mesh"));
  } catch (error) {
    if (error instanceof ApiFailure) throw error;
    throw new ApiFailure("kernel", String(error));
  }
}

/** A body after the first, by the feature that made it. */
export async function otherBodyMesh(feature: number): Promise<Mesh> {
  try {
    return decodeMesh(await invoke<ArrayBuffer>("other_body_mesh", { feature }));
  } catch (error) {
    if (error instanceof ApiFailure) throw error;
    throw new ApiFailure("kernel", String(error));
  }
}

/** The rebuilt part's edges as polylines (x, y, z per point), by edge number. */
export async function bodyEdges(): Promise<Float32Array[]> {
  let buffer: ArrayBuffer;
  try {
    buffer = await invoke<ArrayBuffer>("body_edges");
  } catch (error) {
    throw new ApiFailure("kernel", String(error));
  }
  const view = new DataView(buffer);
  const magic = new TextDecoder().decode(new Uint8Array(buffer, 0, 8));
  if (buffer.byteLength < 12 || magic !== "CNDTEDG1") {
    throw new ApiFailure("internal", "the edge data is not in the expected format");
  }
  const count = view.getUint32(8, true);
  let offset = 12 + 4 * count;
  if (buffer.byteLength < offset) throw new ApiFailure("internal", "the edge data is too short");
  const lines: Float32Array[] = [];
  for (let i = 0; i < count; i++) {
    const points = view.getUint32(12 + 4 * i, true);
    if (offset + points * 12 > buffer.byteLength) throw new ApiFailure("internal", "the edge data is too short");
    lines.push(new Float32Array(buffer.slice(offset, offset + points * 12)));
    offset += points * 12;
  }
  return lines;
}

/** A reference mesh's triangles (decision 0018). */
export async function referenceMesh(feature: number): Promise<Mesh> {
  try {
    return decodeMesh(await invoke<ArrayBuffer>("reference_mesh", { feature }));
  } catch (error) {
    if (error instanceof ApiFailure) throw error;
    throw new ApiFailure("reference", String(error));
  }
}

/** A setup's simulated stock, from the last `simulate` of it (decision 0016). */
export async function simulationMesh(setup: number): Promise<Mesh> {
  try {
    return decodeMesh(await invoke<ArrayBuffer>("simulation_mesh", { setup }));
  } catch (error) {
    if (error instanceof ApiFailure) throw error;
    throw new ApiFailure("simulation", String(error));
  }
}

/** A setup's posted G-code, read back and drawn (a backplot). */
export async function postedPreview(setup: number, post: string, definition?: string): Promise<Toolpath> {
  let buffer: ArrayBuffer;
  try {
    buffer = await invoke<ArrayBuffer>("posted_preview", { setup, post, definition: definition ?? null });
  } catch (error) {
    throw new ApiFailure("read_back", String(error));
  }
  return decodeToolpath(buffer);
}

/** The drawing of the program the last `backplot` request read (decision 0042). */
export async function backplotToolpath(): Promise<Toolpath> {
  let buffer: ArrayBuffer;
  try {
    buffer = await invoke<ArrayBuffer>("backplot_toolpath");
  } catch (error) {
    throw new ApiFailure("backplot", String(error));
  }
  return decodeToolpath(buffer);
}

export async function toolpathPreview(setup: number): Promise<Toolpath> {
  let buffer: ArrayBuffer;
  try {
    buffer = await invoke<ArrayBuffer>("toolpath_preview", { setup });
  } catch (error) {
    throw new ApiFailure("cam", String(error));
  }
  return decodeToolpath(buffer);
}

function decodeToolpath(buffer: ArrayBuffer): Toolpath {
  const view = new DataView(buffer);
  const magic = new TextDecoder().decode(new Uint8Array(buffer, 0, Math.min(8, buffer.byteLength)));
  if (buffer.byteLength < 16 || magic !== "CNDTTPH2") {
    throw new ApiFailure("internal", "the toolpath data is not in the expected format");
  }
  const wrong = () => new ApiFailure("internal", "the toolpath data has the wrong length");
  const count = view.getUint32(8, true);
  const operationCount = view.getUint32(12, true);
  const operations: Toolpath["operations"] = [];
  let at = 16;
  for (let i = 0; i < operationCount; i++) {
    if (at + 8 > buffer.byteLength) throw wrong();
    const first = view.getUint32(at, true);
    const length = view.getUint32(at + 4, true);
    if (at + 8 + length > buffer.byteLength) throw wrong();
    operations.push({ name: new TextDecoder().decode(new Uint8Array(buffer, at + 8, length)), first });
    at += 8 + length;
  }
  if (buffer.byteLength !== at + count * 25) throw wrong();
  const coords = new Float32Array(count * 6);
  const kinds = new Uint8Array(count);
  for (let i = 0; i < count; i++) {
    const start = at + i * 25;
    kinds[i] = view.getUint8(start);
    for (let k = 0; k < 6; k++) coords[i * 6 + k] = view.getFloat32(start + 1 + 4 * k, true);
  }
  return { coords, kinds, operations };
}

/** Asks the running simulation or verification to stop (decision 0035). Does not wait for the document. */
export const jobCancel = () => invoke<void>("job_cancel");

/** Steps done and steps in all of the running simulation; [0, 0] when nothing runs. */
export const jobProgress = () => invoke<[number, number]>("job_progress");
