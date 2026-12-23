// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The 3D viewport. Z is up, as on a machine tool. Units are millimetres.

import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import type { Look } from "./looks";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { Frame, Mesh, SketchRecord, XY } from "./api";
import { ui as text } from "./strings";

/** A sketch point in model coordinates. */
function onFrame(frame: Frame, p: XY): THREE.Vector3 {
  const { origin: o, x, y } = frame;
  return new THREE.Vector3(
    o.x + p.x * x[0] + p.y * y[0],
    o.y + p.x * x[1] + p.y * y[1],
    o.z + p.x * x[2] + p.y * y[2],
  );
}

/** Line segments (pairs of sketch points) tracing a sketch's curves. */
function sketchSegments(record: SketchRecord): { segments: XY[]; construction: XY[] } {
  const segments: XY[] = [];
  const construction: XY[] = [];
  const { entities } = record.sketch;
  const at = (id: number): XY | null => {
    const g = entities[String(id)]?.geometry;
    return g?.type === "point" ? g.at : null;
  };
  const ring = (out: XY[], c: XY, r: number, from: number, sweep: number) => {
    const steps = Math.max(8, Math.ceil((sweep / (Math.PI * 2)) * 72));
    for (let i = 0; i < steps; i++) {
      const a0 = from + (sweep * i) / steps;
      const a1 = from + (sweep * (i + 1)) / steps;
      out.push(
        { x: c.x + r * Math.cos(a0), y: c.y + r * Math.sin(a0) },
        { x: c.x + r * Math.cos(a1), y: c.y + r * Math.sin(a1) },
      );
    }
  };
  for (const entity of Object.values(entities)) {
    const out = entity.construction ? construction : segments;
    const g = entity.geometry;
    if (g.type === "line") {
      const a = at(g.start);
      const b = at(g.end);
      if (a && b) out.push(a, b);
    } else if (g.type === "circle") {
      const c = at(g.center);
      if (c) ring(out, c, g.radius, 0, Math.PI * 2);
    } else if (g.type === "arc") {
      const c = at(g.center);
      const s = at(g.start);
      const e = at(g.end);
      if (!c || !s || !e) continue;
      const from = Math.atan2(s.y - c.y, s.x - c.x);
      const to = Math.atan2(e.y - c.y, e.x - c.x);
      const sweep = (((to - from) % (Math.PI * 2)) + Math.PI * 2) % (Math.PI * 2);
      ring(out, c, Math.hypot(s.x - c.x, s.y - c.y), from, sweep);
    }
  }
  return { segments, construction };
}

/** The standard views: where the camera looks from, and which way is up. */
export const VIEWS = {
  home: { from: [1, -1.4, 1], up: [0, 0, 1] },
  // A hair off vertical: orbiting keeps Z up, which a camera straight
  // above cannot have.
  top: { from: [0, -1e-4, 1], up: [0, 0, 1] },
  bottom: { from: [0, -1e-4, -1], up: [0, 0, 1] },
  front: { from: [0, -1, 0], up: [0, 0, 1] },
  back: { from: [0, 1, 0], up: [0, 0, 1] },
  right: { from: [1, 0, 0], up: [0, 0, 1] },
  left: { from: [-1, 0, 0], up: [0, 0, 1] },
} as const;
export type ViewName = keyof typeof VIEWS;

/** What can be shown or hidden, like layers. */
/** Line and grid colours for each theme; shaded surfaces read on both. */
const PALETTES = {
  dark: { gridMajor: 0x3a4149, gridMinor: 0x262b31, ground: 0x30363d, cut: 0x4fd1c5, rapid: 0xf6c343, sketch: 0x8fc1ff, construction: 0xc98a4b, wire: 0xe6edf3 },
  light: { gridMajor: 0xa9b1ba, gridMinor: 0xd3d8de, ground: 0x8a939c, cut: 0x0e8379, rapid: 0xb07a00, sketch: 0x1d5fd1, construction: 0x9a5a1c, wire: 0x1b2026 },
} as const;

type Role = "cut" | "rapid" | "sketch" | "construction";

export type Layer = "bodies" | "sketches" | "toolpaths" | "grid" | "origin" | "references";

/** A face of the view cube: its label, and the view it turns to. */
const CUBE_FACES: { name: ViewName; label: string }[] = [
  // BoxGeometry's face order: +x, −x, +y, −y, +z, −z.
  { name: "right", label: text.cubeFaces.right },
  { name: "left", label: text.cubeFaces.left },
  { name: "back", label: text.cubeFaces.back },
  { name: "front", label: text.cubeFaces.front },
  { name: "top", label: text.cubeFaces.top },
  { name: "bottom", label: text.cubeFaces.bottom },
];

/**
 * A small cube in the corner that turns with the view. Clicking a face
 * looks at the part from that side.
 */
class ViewCube {
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.OrthographicCamera(-1.6, 1.6, 1.6, -1.6, 0.1, 10);
  private readonly cube: THREE.Mesh;
  private readonly raycaster = new THREE.Raycaster();

  constructor(host: HTMLElement, onPick: (view: ViewName) => void, onTurn: (dx: number, dy: number) => void) {
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    this.renderer.setPixelRatio(window.devicePixelRatio);
    this.renderer.setSize(104, 104, false);
    const canvas = this.renderer.domElement;
    canvas.className = "view-cube";
    canvas.title = text.cubeTitle;
    host.appendChild(canvas);
    const materials = CUBE_FACES.map(({ label }) => new THREE.MeshBasicMaterial({ map: cubeFaceTexture(label) }));
    this.cube = new THREE.Mesh(new THREE.BoxGeometry(1.6, 1.6, 1.6), materials);
    this.scene.add(this.cube);
    this.camera.up.set(0, 0, 1);
    // Dragging the cube turns the view; a press that stays put picks a face.
    let last: { x: number; y: number } | null = null;
    let travelled = 0;
    canvas.addEventListener("pointerdown", (event) => {
      last = { x: event.clientX, y: event.clientY };
      travelled = 0;
      canvas.setPointerCapture(event.pointerId);
    });
    canvas.addEventListener("pointermove", (event) => {
      if (!last || event.buttons === 0) return;
      const dx = event.clientX - last.x;
      const dy = event.clientY - last.y;
      travelled += Math.hypot(dx, dy);
      last = { x: event.clientX, y: event.clientY };
      onTurn(dx, dy);
    });
    canvas.addEventListener("click", (event) => {
      if (travelled > 4) return;
      const rect = canvas.getBoundingClientRect();
      const pointer = new THREE.Vector2(
        ((event.clientX - rect.left) / rect.width) * 2 - 1,
        -((event.clientY - rect.top) / rect.height) * 2 + 1,
      );
      this.raycaster.setFromCamera(pointer, this.camera);
      const hit = this.raycaster.intersectObject(this.cube)[0];
      const face = hit?.face ? CUBE_FACES[hit.face.materialIndex] : undefined;
      if (face) onPick(face.name);
    });
  }

  /** Turns the cube to match the main camera. */
  render(main: THREE.PerspectiveCamera, target: THREE.Vector3): void {
    const direction = main.position.clone().sub(target).normalize();
    this.camera.position.copy(direction.multiplyScalar(4));
    this.camera.up.copy(main.up);
    this.camera.lookAt(0, 0, 0);
    this.renderer.render(this.scene, this.camera);
  }
}

/** An origin plane a sketch can start on. */
export type PlaneName = "xy" | "xz" | "yz";

/** The plane picker's faces: the plane each stands for, its label, and the
 * axes that keep the label upright when seen from outside. */
const PICKER_FACES: { plane: PlaneName; view: Exclude<ViewName, "home">; u: [number, number, number]; v: [number, number, number] }[] = [
  { plane: "xy", view: "top", u: [1, 0, 0], v: [0, 1, 0] },
  { plane: "xy", view: "bottom", u: [1, 0, 0], v: [0, -1, 0] },
  { plane: "xz", view: "front", u: [1, 0, 0], v: [0, 0, 1] },
  { plane: "xz", view: "back", u: [-1, 0, 0], v: [0, 0, 1] },
  { plane: "yz", view: "right", u: [0, 1, 0], v: [0, 0, 1] },
  { plane: "yz", view: "left", u: [0, -1, 0], v: [0, 0, 1] },
];
/** The picker cube's edge length, in millimetres. */
const PICKER_SIZE = 60;

/** A square face of a labelled cube, painted in the theme's cube colours. */
function cubeFaceTexture(label: string, small = ""): THREE.CanvasTexture {
  const paint = globalThis.document.createElement("canvas");
  paint.width = paint.height = 128;
  const g = paint.getContext("2d");
  if (g) {
    const tokens = getComputedStyle(globalThis.document.documentElement);
    const token = (name: string): string => tokens.getPropertyValue(name).trim();
    g.fillStyle = token("--cube-face");
    g.fillRect(0, 0, 128, 128);
    g.strokeStyle = token("--cube-edge");
    g.lineWidth = 6;
    g.strokeRect(3, 3, 122, 122);
    g.fillStyle = token("--cube-label");
    g.font = "600 26px system-ui, sans-serif";
    g.textAlign = "center";
    g.textBaseline = "middle";
    g.fillText(label, 64, small ? 52 : 64);
    if (small) {
      g.font = "500 20px system-ui, sans-serif";
      g.fillText(small, 64, 84);
    }
  }
  const texture = new THREE.CanvasTexture(paint);
  texture.colorSpace = THREE.SRGBColorSpace;
  return texture;
}

export class Viewer {
  private readonly renderer: THREE.WebGLRenderer;
  private readonly scene = new THREE.Scene();
  private readonly camera = new THREE.PerspectiveCamera(40, 1, 0.1, 100_000);
  private readonly controls: OrbitControls;
  private grid: THREE.GridHelper;
  private palette: (typeof PALETTES)["dark" | "light"] = PALETTES.dark;
  private readonly hemisphere: THREE.HemisphereLight;
  private model: THREE.Group | null = null;
  private surface: THREE.Mesh | null = null;
  private triangleFaces: Uint32Array | null = null;
  private highlight: THREE.Group | null = null;
  private edgeLines: Float32Array[] = [];
  private edgeHighlight: THREE.Group | null = null;
  private toolpath: THREE.Group | null = null;
  private stock: THREE.Mesh | null = null;
  private readonly cube: ViewCube;
  private readonly hidden = new Set<Layer>();
  private wireframe = false;
  /** The rendered view (decision 0080): what the part is made of, or null. */
  private rendered: Look | null = null;
  private studio: { environment: THREE.Texture; floor: THREE.Mesh; light: THREE.DirectionalLight } | null = null;
  /** The X, Y and Z axes at program zero. */
  private readonly axes = new THREE.AxesHelper(20);
  private readonly raycaster = new THREE.Raycaster();
  private sketches = new THREE.Group();
  /** Reference meshes (decision 0018): shown beside the part, never part of it. */
  private references = new THREE.Group();
  /** A draggable arrow for the tool in use (see setHandle). */
  private handle: { group: THREE.Group; tip: THREE.Group; pick: THREE.Mesh; origin: THREE.Vector3; dir: THREE.Vector3; length: number } | null = null;

  constructor(private readonly host: HTMLElement) {
    this.renderer = new THREE.WebGLRenderer({ antialias: true, alpha: true });
    this.renderer.setPixelRatio(window.devicePixelRatio);
    host.appendChild(this.renderer.domElement);

    THREE.Object3D.DEFAULT_UP.set(0, 0, 1);
    this.camera.up.set(0, 0, 1);
    this.camera.position.set(160, -220, 160);

    this.hemisphere = new THREE.HemisphereLight(0xdfe6ee, this.palette.ground, 1.6);
    this.scene.add(this.hemisphere);
    const key = new THREE.DirectionalLight(0xffffff, 1.6);
    key.position.set(1, -2, 3);
    this.scene.add(key);
    // A soft light from below, so undersides (a part's second setup) read.
    const fill = new THREE.DirectionalLight(0xffffff, 0.7);
    fill.position.set(-1, 1.5, -2.5);
    this.scene.add(fill);

    // GridHelper lies in XZ; turn it into the XY plane.
    this.grid = new THREE.GridHelper(200, 20, this.palette.gridMajor, this.palette.gridMinor);
    this.grid.rotation.x = Math.PI / 2;
    this.scene.add(this.grid);
    this.scene.add(this.axes);
    this.scene.add(this.sketches);
    this.scene.add(this.references);

    this.controls = new OrbitControls(this.camera, this.renderer.domElement);
    this.controls.enableDamping = true;
    this.controls.addEventListener("change", () => this.render());

    this.cube = new ViewCube(
      host,
      (view) => this.look(view),
      (dx, dy) => this.turn(dx, dy),
    );

    new ResizeObserver(() => this.resize()).observe(host);
    this.resize();
    this.loop();
  }

  /** Shows a mesh, replacing anything shown before, and frames it unless
   * `keepView` is set (for a rebuild while the user is looking). */
  show(mesh: Mesh, keepView = false): void {
    this.clear();
    this.setStock(null);
    const geometry = new THREE.BufferGeometry();
    geometry.setAttribute("position", new THREE.BufferAttribute(mesh.positions, 3));
    geometry.setIndex(new THREE.BufferAttribute(mesh.indices, 1));
    // Every face has its own vertices, so this is smooth within a face and
    // sharp across face edges.
    geometry.computeVertexNormals();
    geometry.computeBoundingSphere();

    const surface = new THREE.Mesh(
      geometry,
      new THREE.MeshStandardMaterial({
        color: 0xaeb6bd,
        metalness: 0.25,
        roughness: 0.55,
        polygonOffset: true,
        polygonOffsetFactor: 1,
        polygonOffsetUnits: 1,
      }),
    );
    const edges = new THREE.LineSegments(
      new THREE.EdgesGeometry(geometry, 25),
      this.edgeMaterial(),
    );
    this.surface = surface;
    this.triangleFaces = mesh.triangleFaces;
    this.model = new THREE.Group();
    this.model.add(surface, edges);
    surface.visible = !this.wireframe;
    this.model.visible = !this.hidden.has("bodies");
    this.scene.add(this.model);
    this.dress();
    if (keepView) this.render();
    else this.fit();
  }

  /** Lit and finished as a material, without edges or grid; null goes back to
   * the working view. */
  setRendered(look: Look | null): void {
    this.rendered = look;
    this.dress();
    this.render();
  }

  private dress(): void {
    const look = this.rendered;
    if (look && !this.studio) {
      const generator = new THREE.PMREMGenerator(this.renderer);
      const environment = generator.fromScene(new RoomEnvironment(), 0.04).texture;
      generator.dispose();
      const floor = new THREE.Mesh(new THREE.PlaneGeometry(1, 1), new THREE.ShadowMaterial({ opacity: 0.25 }));
      floor.receiveShadow = true;
      const light = new THREE.DirectionalLight(0xffffff, 1.5);
      light.castShadow = true;
      light.shadow.mapSize.set(2048, 2048);
      this.scene.add(floor, light, light.target);
      this.studio = { environment, floor, light };
    }
    this.renderer.shadowMap.enabled = look !== null;
    this.renderer.shadowMap.type = THREE.PCFSoftShadowMap;
    this.renderer.toneMapping = look ? THREE.ACESFilmicToneMapping : THREE.NoToneMapping;
    this.scene.environment = look && this.studio ? this.studio.environment : null;
    this.grid.visible = !look && !this.hidden.has("grid");
    this.axes.visible = !look && !this.hidden.has("origin");
    this.model?.traverse((object) => {
      if (object instanceof THREE.LineSegments) object.visible = !look;
      if (!(object instanceof THREE.Mesh)) return;
      const material = object.material as THREE.MeshStandardMaterial;
      // Remember the working look the first time it is changed.
      const plain = (material.userData.plain ??= {
        color: material.color.getHex(),
        metalness: material.metalness,
        roughness: material.roughness,
      }) as Look;
      const wanted = look ?? plain;
      material.color.setHex(wanted.color);
      material.metalness = wanted.metalness;
      material.roughness = wanted.roughness;
      material.needsUpdate = true;
      object.castShadow = look !== null;
      object.receiveShadow = look !== null;
      if (look) object.visible = true;
      else object.visible = !this.wireframe;
    });
    if (!this.studio) return;
    const box = new THREE.Box3();
    if (this.model) box.expandByObject(this.model);
    const shown = look !== null && !box.isEmpty();
    this.studio.floor.visible = shown;
    this.studio.light.visible = shown;
    if (!shown) return;
    const sphere = box.getBoundingSphere(new THREE.Sphere());
    const size = Math.max(sphere.radius, 1);
    this.studio.floor.position.set(sphere.center.x, sphere.center.y, box.min.z - size * 0.001);
    this.studio.floor.scale.setScalar(size * 12);
    const light = this.studio.light;
    light.position.copy(sphere.center).add(new THREE.Vector3(1, -1.5, 3).normalize().multiplyScalar(size * 4));
    light.target.position.copy(sphere.center);
    const shadow = light.shadow.camera;
    shadow.left = shadow.bottom = -size * 2;
    shadow.right = shadow.top = size * 2;
    shadow.near = size;
    shadow.far = size * 8;
    shadow.updateProjectionMatrix();
  }

  /** A cube at the origin whose faces stand for the origin planes, for
   * starting a sketch when there is no part to click on. */
  private planePicker: THREE.Group | null = null;

  /** Shows the plane picker and frames it, or takes it away. */
  showPlanePicker(on: boolean): void {
    if (this.planePicker) {
      this.scene.remove(this.planePicker);
      this.planePicker.traverse((object) => {
        if (!(object instanceof THREE.Mesh || object instanceof THREE.LineSegments)) return;
        object.geometry.dispose();
        const material = object.material as THREE.MeshBasicMaterial;
        material.map?.dispose();
        material.dispose();
      });
      this.planePicker = null;
    }
    if (on) {
      const group = new THREE.Group();
      for (const { plane, view, u, v } of PICKER_FACES) {
        const x = new THREE.Vector3(...u);
        const y = new THREE.Vector3(...v);
        const normal = x.clone().cross(y);
        const face = new THREE.Mesh(
          new THREE.PlaneGeometry(PICKER_SIZE, PICKER_SIZE),
          new THREE.MeshBasicMaterial({
            map: cubeFaceTexture(text.cubeFaces[view], plane.toUpperCase()),
            transparent: true,
            opacity: 0.75,
          }),
        );
        face.quaternion.setFromRotationMatrix(new THREE.Matrix4().makeBasis(x, y, normal));
        face.position.copy(normal).multiplyScalar(PICKER_SIZE / 2);
        face.userData.plane = plane;
        group.add(face);
      }
      this.planePicker = group;
      this.scene.add(group);
      this.fit(undefined, undefined, new THREE.Box3().setFromObject(group).expandByScalar(PICKER_SIZE / 4));
    }
    this.render();
  }

  /** The picker face under a point of the canvas, highlighted; or null. */
  planeAt(clientX: number, clientY: number): PlaneName | null {
    if (!this.planePicker) return null;
    this.raycaster.setFromCamera(this.pointer(clientX, clientY), this.camera);
    const hit = this.raycaster.intersectObjects(this.planePicker.children)[0]?.object;
    for (const face of this.planePicker.children) {
      ((face as THREE.Mesh).material as THREE.MeshBasicMaterial).opacity = face === hit ? 1 : 0.75;
    }
    this.render();
    return (hit?.userData.plane as PlaneName | undefined) ?? null;
  }

  /** The face number under a point of the canvas, or null. */
  faceAt(clientX: number, clientY: number): number | null {
    if (!this.surface || !this.triangleFaces) return null;
    const rect = this.renderer.domElement.getBoundingClientRect();
    const pointer = new THREE.Vector2(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1,
    );
    this.raycaster.setFromCamera(pointer, this.camera);
    const hit = this.raycaster.intersectObject(this.surface)[0];
    if (hit?.faceIndex === undefined || hit.faceIndex === null) return null;
    return this.triangleFaces[hit.faceIndex] ?? null;
  }

  /** The outward normal (model axes) of the triangle under a point of the canvas, or null. */
  faceNormalAt(clientX: number, clientY: number): [number, number, number] | null {
    if (!this.surface) return null;
    const rect = this.renderer.domElement.getBoundingClientRect();
    const pointer = new THREE.Vector2(
      ((clientX - rect.left) / rect.width) * 2 - 1,
      -((clientY - rect.top) / rect.height) * 2 + 1,
    );
    this.raycaster.setFromCamera(pointer, this.camera);
    const hit = this.raycaster.intersectObject(this.surface)[0];
    if (!hit?.face) return null;
    const n = hit.face.normal.clone().transformDirection(this.surface.matrixWorld);
    return [n.x, n.y, n.z];
  }

  /** A face's middle (its triangles weighted by area) and outward normal, in
   * model coordinates, or null. */
  faceCentre(face: number): { centre: [number, number, number]; normal: [number, number, number] } | null {
    const geometry = this.surface?.geometry;
    const index = geometry?.getIndex();
    const position = geometry?.getAttribute("position");
    if (!index || !position || !this.triangleFaces) return null;
    const sum = new THREE.Vector3();
    const normal = new THREE.Vector3();
    const triangle = new THREE.Triangle();
    const middle = new THREE.Vector3();
    let area = 0;
    this.triangleFaces.forEach((f, t) => {
      if (f !== face) return;
      triangle.setFromAttributeAndIndices(position, index.getX(t * 3), index.getX(t * 3 + 1), index.getX(t * 3 + 2));
      const a = triangle.getArea();
      area += a;
      sum.addScaledVector(triangle.getMidpoint(middle), a);
      normal.addScaledVector(triangle.getNormal(middle), a);
    });
    if (area <= 0) return null;
    sum.divideScalar(area);
    normal.normalize();
    return { centre: [sum.x, sum.y, sum.z], normal: [normal.x, normal.y, normal.z] };
  }

  /** Tints one face, or none. */
  highlightFace(face: number | null): void {
    this.highlightFaces(face === null ? [] : [face]);
  }

  /** Tints picked faces, and more strongly the one under the pointer. */
  highlightFaces(faces: number[], hover: number | null = null): void {
    if (this.highlight) {
      this.scene.remove(this.highlight);
      this.highlight.traverse((object) => {
        if (object instanceof THREE.Mesh) {
          object.geometry.dispose();
          (object.material as THREE.Material).dispose();
        }
      });
      this.highlight = null;
    }
    const source = this.surface?.geometry;
    const index = source?.getIndex();
    if (source && index && this.triangleFaces) {
      const group = new THREE.Group();
      const tint = (wanted: Set<number>, color: number, opacity: number) => {
        const picked: number[] = [];
        this.triangleFaces?.forEach((f, t) => {
          if (wanted.has(f)) picked.push(index.getX(t * 3), index.getX(t * 3 + 1), index.getX(t * 3 + 2));
        });
        if (picked.length === 0) return;
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute("position", source.getAttribute("position"));
        geometry.setIndex(picked);
        group.add(
          new THREE.Mesh(
            geometry,
            new THREE.MeshBasicMaterial({
              color,
              transparent: true,
              opacity,
              polygonOffset: true,
              polygonOffsetFactor: -1,
              polygonOffsetUnits: -1,
            }),
          ),
        );
      };
      tint(new Set(faces), 0xffb454, 0.55);
      if (hover !== null && !faces.includes(hover)) tint(new Set([hover]), 0xffb454, 0.3);
      this.highlight = group;
      this.scene.add(group);
    }
    this.render();
  }

  /** Keeps the part's edges, for picking. */
  setEdges(lines: Float32Array[]): void {
    this.edgeLines = lines;
    this.highlightEdges([]);
  }

  /** The edge near a point of the canvas (within 7 px, not hidden behind
   * the part), or null. */
  edgeAt(clientX: number, clientY: number): number | null {
    const rect = this.renderer.domElement.getBoundingClientRect();
    const px = clientX - rect.left;
    const py = clientY - rect.top;
    const toScreen = (v: THREE.Vector3) => {
      const p = v.clone().project(this.camera);
      return { x: ((p.x + 1) / 2) * rect.width, y: ((1 - p.y) / 2) * rect.height, z: p.z };
    };
    let best: { edge: number; distance: number; point: THREE.Vector3 } | null = null;
    this.edgeLines.forEach((line, edge) => {
      for (let k = 0; k + 5 < line.length; k += 3) {
        const a = new THREE.Vector3(line[k], line[k + 1], line[k + 2]);
        const b = new THREE.Vector3(line[k + 3], line[k + 4], line[k + 5]);
        const sa = toScreen(a);
        const sb = toScreen(b);
        if (sa.z > 1 || sb.z > 1) continue;
        const dx = sb.x - sa.x;
        const dy = sb.y - sa.y;
        const len2 = dx * dx + dy * dy;
        const t = len2 > 0 ? Math.max(0, Math.min(1, ((px - sa.x) * dx + (py - sa.y) * dy) / len2)) : 0;
        const d = Math.hypot(px - (sa.x + t * dx), py - (sa.y + t * dy));
        if (d < 7 && (!best || d < best.distance)) best = { edge, distance: d, point: a.clone().lerp(b, t) };
      }
    });
    if (!best) return null;
    const found: { edge: number; distance: number; point: THREE.Vector3 } = best;
    // Hidden behind the part? Compare with the surface under the pointer.
    if (this.surface) {
      const pointer = new THREE.Vector2((px / rect.width) * 2 - 1, -(py / rect.height) * 2 + 1);
      this.raycaster.setFromCamera(pointer, this.camera);
      const hit = this.raycaster.intersectObject(this.surface)[0];
      const edgeDistance = this.camera.position.distanceTo(found.point);
      if (hit && edgeDistance > hit.distance * 1.01 + 0.05) return null;
    }
    return found.edge;
  }

  /** Draws picked edges, and more faintly the one under the pointer. */
  highlightEdges(edges: number[], hover: number | null = null): void {
    if (this.edgeHighlight) {
      this.scene.remove(this.edgeHighlight);
      this.edgeHighlight.traverse((o) => {
        if (o instanceof THREE.Line) {
          o.geometry.dispose();
          (o.material as THREE.Material).dispose();
        }
      });
      this.edgeHighlight = null;
    }
    const group = new THREE.Group();
    const draw = (edge: number, color: number) => {
      const line = this.edgeLines[edge];
      if (!line || line.length < 6) return;
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute("position", new THREE.BufferAttribute(line, 3));
      const material = new THREE.LineBasicMaterial({ color, depthTest: false });
      const drawn = new THREE.Line(geometry, material);
      drawn.renderOrder = 10;
      group.add(drawn);
    };
    for (const edge of edges) draw(edge, 0xffb454);
    if (hover !== null && !edges.includes(hover)) draw(hover, 0xffe0b0);
    if (group.children.length > 0) {
      this.edgeHighlight = group;
      this.scene.add(group);
    }
    this.render();
  }

  /**
   * Draws simulated stock in place of the part, coloured by each triangle's
   * class: 0 machined to size, 1 material left, 2 gouged, 3 off the part.
   * `null` hides it and shows the part again.
   */
  setStock(mesh: Mesh | null): void {
    if (this.stock) {
      this.scene.remove(this.stock);
      this.stock.geometry.dispose();
      (this.stock.material as THREE.Material).dispose();
      this.stock = null;
    }
    if (this.model) this.model.visible = mesh === null && !this.hidden.has("bodies");
    if (mesh) {
      const colors = [0x9fb0c2, 0xf6c343, 0xe5484d, 0x5b6b7c].map((c) => new THREE.Color(c));
      const count = mesh.triangleFaces.length;
      const positions = new Float32Array(count * 9);
      const tints = new Float32Array(count * 9);
      for (let t = 0; t < count; t++) {
        const color = colors[mesh.triangleFaces[t] ?? 3] ?? colors[3]!;
        for (let k = 0; k < 3; k++) {
          const v = mesh.indices[3 * t + k] ?? 0;
          for (let a = 0; a < 3; a++) positions[9 * t + 3 * k + a] = mesh.positions[3 * v + a] ?? 0;
          tints.set([color.r, color.g, color.b], 9 * t + 3 * k);
        }
      }
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
      geometry.setAttribute("color", new THREE.BufferAttribute(tints, 3));
      geometry.computeVertexNormals();
      this.stock = new THREE.Mesh(
        geometry,
        new THREE.MeshStandardMaterial({ vertexColors: true, metalness: 0.2, roughness: 0.6, side: THREE.DoubleSide }),
      );
      this.scene.add(this.stock);
    }
    this.render();
  }

  /** Draws a toolpath: cuts solid, rapids dashed; `null` hides it. */
  setToolpath(path: { rapids: Float32Array; cuts: Float32Array } | null): void {
    if (this.toolpath) {
      this.scene.remove(this.toolpath);
      this.toolpath.traverse((o) => {
        if (o instanceof THREE.LineSegments) {
          o.geometry.dispose();
          (o.material as THREE.Material).dispose();
        }
      });
      this.toolpath = null;
    }
    if (path) {
      const group = new THREE.Group();
      const add = (points: Float32Array, material: THREE.LineBasicMaterial | THREE.LineDashedMaterial) => {
        if (points.length === 0) return;
        const geometry = new THREE.BufferGeometry();
        geometry.setAttribute("position", new THREE.BufferAttribute(points, 3));
        const lines = new THREE.LineSegments(geometry, material);
        lines.computeLineDistances();
        lines.renderOrder = 5;
        group.add(lines);
      };
      add(path.cuts, this.role("cut", new THREE.LineBasicMaterial({ color: this.palette.cut, depthTest: false, transparent: true, opacity: 0.9 })));
      add(path.rapids, this.role("rapid", new THREE.LineDashedMaterial({ color: this.palette.rapid, dashSize: 2, gapSize: 2, depthTest: false, transparent: true, opacity: 0.8 })));
      group.visible = !this.hidden.has("toolpaths");
      this.toolpath = group;
      this.scene.add(group);
    }
    this.render();
  }

  /** Shows an outside program alone: the part is in other coordinates. */
  setBackplot(on: boolean): void {
    if (this.model) this.model.visible = !on;
    this.sketches.visible = !on;
    if (on && this.toolpath) this.fit(undefined, undefined, new THREE.Box3().setFromObject(this.toolpath));
    this.render();
  }

  /** The canvas, for pointer events. */
  get canvas(): HTMLCanvasElement {
    return this.renderer.domElement;
  }

  /** Whether a model is shown. */
  get hasModel(): boolean {
    return this.model !== null;
  }

  /** Draws the document's sketches on their planes. */
  setSketches(records: { record: SketchRecord; frame: Frame }[]): void {
    for (const child of [...this.sketches.children]) {
      this.sketches.remove(child);
      if (child instanceof THREE.LineSegments) {
        child.geometry.dispose();
        (child.material as THREE.Material).dispose();
      }
    }
    for (const { record, frame } of records) {
      const { segments, construction } = sketchSegments(record);
      const add = (points: XY[], material: THREE.LineBasicMaterial | THREE.LineDashedMaterial) => {
        if (points.length === 0) return;
        const geometry = new THREE.BufferGeometry().setFromPoints(
          points.map((p) => onFrame(frame, p)),
        );
        const lines = new THREE.LineSegments(geometry, material);
        lines.computeLineDistances();
        this.sketches.add(lines);
      };
      add(segments, this.role("sketch", new THREE.LineBasicMaterial({ color: this.palette.sketch })));
      add(construction, this.role("construction", new THREE.LineDashedMaterial({ color: this.palette.construction, dashSize: 2, gapSize: 1.5 })));
    }
    this.render();
  }

  /** Removes the model. */
  /** Draws the bodies after the first. They cannot be picked. */
  setOtherBodies(meshes: Mesh[]): void {
    if (!this.model) return;
    for (const mesh of meshes) {
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute("position", new THREE.BufferAttribute(mesh.positions, 3));
      geometry.setIndex(new THREE.BufferAttribute(mesh.indices, 1));
      geometry.computeVertexNormals();
      const surface = new THREE.Mesh(
        geometry,
        new THREE.MeshStandardMaterial({ color: 0x8c99a8, metalness: 0.25, roughness: 0.55 }),
      );
      surface.visible = !this.wireframe;
      const edges = new THREE.LineSegments(
        new THREE.EdgesGeometry(geometry, 25),
        this.edgeMaterial(),
      );
      // Inside the model group, so hiding and clearing take them along.
      this.model.add(surface, edges);
    }
    this.render();
  }

  clear(): void {
    this.highlightFace(null);
    this.surface = null;
    this.triangleFaces = null;
    if (!this.model) return;
    this.scene.remove(this.model);
    this.model.traverse((object) => {
      if (object instanceof THREE.Mesh || object instanceof THREE.LineSegments) {
        object.geometry.dispose();
        (object.material as THREE.Material).dispose();
      }
    });
    this.model = null;
    this.render();
  }

  /** Shows or hides a layer. */
  setLayer(layer: Layer, visible: boolean): void {
    if (visible) this.hidden.delete(layer);
    else this.hidden.add(layer);
    if (layer === "bodies" && this.model) this.model.visible = visible && this.stock === null;
    if (layer === "sketches") this.sketches.visible = visible;
    if (layer === "toolpaths" && this.toolpath) this.toolpath.visible = visible;
    if (layer === "grid") this.grid.visible = visible;
    if (layer === "origin") this.axes.visible = visible;
    if (layer === "references") this.references.visible = visible;
    this.render();
  }

  /** Part edges: dark over shaded faces, and the theme's contrast when there
   * are no faces behind them. */
  private edgeColour(): number {
    return this.wireframe ? this.palette.wire : 0x0e1013;
  }

  private edgeMaterial(): THREE.LineBasicMaterial {
    const material = new THREE.LineBasicMaterial({ color: this.edgeColour() });
    material.userData.edge = true;
    return material;
  }

  private colourEdges(): void {
    this.model?.traverse((object) => {
      if (!(object instanceof THREE.LineSegments)) return;
      const material = object.material as THREE.LineBasicMaterial;
      if (material.userData.edge) material.color.setHex(this.edgeColour());
    });
  }

  /** Replaces the reference meshes: see-through, so the part shows inside. */
  setReferences(meshes: Mesh[]): void {
    for (const child of [...this.references.children]) {
      this.references.remove(child);
      if (child instanceof THREE.Mesh) {
        child.geometry.dispose();
        (child.material as THREE.Material).dispose();
      }
    }
    for (const mesh of meshes) {
      const geometry = new THREE.BufferGeometry();
      geometry.setAttribute("position", new THREE.BufferAttribute(mesh.positions, 3));
      geometry.setIndex(new THREE.BufferAttribute(mesh.indices, 1));
      geometry.computeVertexNormals();
      this.references.add(
        new THREE.Mesh(
          geometry,
          new THREE.MeshStandardMaterial({
            color: 0x4fb3a9,
            transparent: true,
            opacity: 0.4,
            depthWrite: false,
            side: THREE.DoubleSide,
            roughness: 0.8,
          }),
        ),
      );
    }
    this.references.visible = !this.hidden.has("references");
    this.render();
  }

  /** Tags a line material with what it draws, so a theme change recolours it. */
  private role<M extends THREE.LineBasicMaterial>(role: Role, material: M): M {
    material.userData.role = role;
    return material;
  }

  /** Switches line and grid colours between the dark and light themes. */
  setTheme(theme: "dark" | "light"): void {
    this.palette = PALETTES[theme];
    this.hemisphere.groundColor.setHex(this.palette.ground);
    const grid = new THREE.GridHelper(200, 20, this.palette.gridMajor, this.palette.gridMinor);
    grid.rotation.copy(this.grid.rotation);
    grid.scale.copy(this.grid.scale);
    grid.visible = this.grid.visible;
    this.scene.remove(this.grid);
    this.grid.geometry.dispose();
    (this.grid.material as THREE.Material).dispose();
    this.grid = grid;
    this.scene.add(grid);
    this.scene.traverse((object) => {
      if (!(object instanceof THREE.LineSegments)) return;
      const material = object.material as THREE.LineBasicMaterial;
      const role = material.userData.role as Role | undefined;
      if (role) material.color.setHex(this.palette[role]);
    });
    this.colourEdges();
    this.render();
  }

  /** Whether a layer is shown. */
  isShown(layer: Layer): boolean {
    return !this.hidden.has(layer);
  }

  /** Shaded faces with edges, or edges only. */
  setWireframe(on: boolean): void {
    this.wireframe = on;
    // Every body's faces, not only the first one's.
    this.model?.traverse((object) => {
      if (object instanceof THREE.Mesh) object.visible = !on;
    });
    this.colourEdges();
    this.render();
  }

  /** Looks at the whole model from a standard view. */
  look(view: ViewName): void {
    const { from, up } = VIEWS[view];
    this.fit(new THREE.Vector3(...from).normalize(), new THREE.Vector3(...up));
  }

  /** Turns the view about the target by a drag of this many pixels, Z up. */
  private turn(dx: number, dy: number): void {
    const offset = this.camera.position.clone().sub(this.controls.target);
    const radius = offset.length();
    const about = Math.atan2(offset.y, offset.x) - dx * 0.012;
    const down = THREE.MathUtils.clamp(Math.acos(offset.z / radius) - dy * 0.012, 0.001, Math.PI - 0.001);
    offset.set(Math.sin(down) * Math.cos(about), Math.sin(down) * Math.sin(about), Math.cos(down)).multiplyScalar(radius);
    this.camera.up.set(0, 0, 1);
    this.camera.position.copy(this.controls.target).add(offset);
    this.controls.update();
    this.render();
  }

  /** Centres and zooms to the whole model without turning the view. */
  zoomToFit(): void {
    const direction = this.camera.position.clone().sub(this.controls.target).normalize();
    this.fit(direction, this.camera.up.clone());
  }

  /** Points the camera at the whole model, from an isometric-style view
   * unless a direction is given. */
  fit(
    direction = new THREE.Vector3(...VIEWS.home.from).normalize(),
    up = new THREE.Vector3(0, 0, 1),
    only?: THREE.Box3,
  ): void {
    const box = only?.clone() ?? new THREE.Box3();
    if (!only) {
      if (this.model) box.expandByObject(this.model);
      if (this.planePicker) box.expandByObject(this.planePicker);
      if (this.sketches.children.length > 0) box.expandByObject(this.sketches);
      if (this.references.visible && this.references.children.length > 0) box.expandByObject(this.references);
    }
    if (box.isEmpty()) box.set(new THREE.Vector3(-50, -50, 0), new THREE.Vector3(50, 50, 50));
    const sphere = box.getBoundingSphere(new THREE.Sphere());
    const radius = Math.max(sphere.radius, 1);
    const distance = radius / Math.sin(THREE.MathUtils.degToRad(this.camera.fov / 2));
    this.camera.up.copy(up);
    this.camera.position.copy(sphere.center).addScaledVector(direction, distance * 1.1);
    this.camera.near = distance / 100;
    this.camera.far = distance * 100;
    this.camera.updateProjectionMatrix();
    this.controls.target.copy(sphere.center);
    this.controls.update();

    // Size the grid to the part: about four times its footprint.
    const size = Math.max(box.max.x - box.min.x, box.max.y - box.min.y, 10);
    const scale = Math.pow(10, Math.ceil(Math.log10(size * 4))) / 200;
    this.grid.scale.setScalar(scale);
    this.render();
  }

  private resize(): void {
    const { clientWidth: width, clientHeight: height } = this.host;
    if (width === 0 || height === 0) return;
    this.renderer.setSize(width, height, false);
    this.camera.aspect = width / height;
    this.camera.updateProjectionMatrix();
    this.render();
  }

  private loop = (): void => {
    requestAnimationFrame(this.loop);
    // Damping keeps the camera moving briefly after the mouse stops.
    this.controls.update();
  };

  /**
   * Shows an arrow from `origin` along `direction`, `length` long (negative
   * points the other way), or none when `origin` is null. It keeps a steady
   * size on screen. Drag it with `handleAt` and `handleDistance`.
   */
  setHandle(origin: [number, number, number] | null, direction: [number, number, number] = [0, 0, 1], length = 0): void {
    if (this.handle) {
      this.scene.remove(this.handle.group);
      this.handle.group.traverse((o) => {
        if (o instanceof THREE.Mesh || o instanceof THREE.Line) {
          o.geometry.dispose();
          (o.material as THREE.Material).dispose();
        }
      });
      this.handle = null;
    }
    if (origin) {
      const o = new THREE.Vector3(...origin);
      const dir = new THREE.Vector3(...direction).normalize();
      const material = () => new THREE.MeshBasicMaterial({ color: 0xf59e0b, depthTest: false, transparent: true });
      const group = new THREE.Group();
      const tip = new THREE.Group();
      const cone = new THREE.Mesh(new THREE.ConeGeometry(0.5, 1.6, 16), material());
      cone.position.y = 0.8;
      const pick = new THREE.Mesh(new THREE.SphereGeometry(1.4, 8, 8), new THREE.MeshBasicMaterial({ visible: false }));
      pick.position.y = 0.8;
      tip.add(cone, pick);
      const line = new THREE.Line(
        new THREE.BufferGeometry().setFromPoints([new THREE.Vector3(), new THREE.Vector3(0, 1, 0)]),
        new THREE.LineBasicMaterial({ color: 0xf59e0b, depthTest: false }),
      );
      group.add(line, tip);
      group.renderOrder = 10;
      cone.renderOrder = 10;
      line.renderOrder = 10;
      this.scene.add(group);
      this.handle = { group, tip, pick, origin: o, dir, length };
    }
    this.placeHandle();
    this.render();
  }

  /** Moves the shown arrow's tip to `length` along its direction. */
  moveHandle(length: number): void {
    if (!this.handle) return;
    this.handle.length = length;
    this.placeHandle();
    this.render();
  }

  private placeHandle(): void {
    const h = this.handle;
    if (!h) return;
    const size = Math.max(0.5, this.camera.position.distanceTo(this.controls.target) * 0.03);
    const sign = h.length < 0 ? -1 : 1;
    const dir = h.dir.clone().multiplyScalar(sign);
    const quaternion = new THREE.Quaternion().setFromUnitVectors(new THREE.Vector3(0, 1, 0), dir);
    h.group.position.copy(h.origin);
    h.group.quaternion.copy(quaternion);
    // The shaft runs the full length; the head sits at the end at a fixed size.
    h.group.scale.set(1, 1, 1);
    const line = h.group.children[0] as THREE.Line;
    line.scale.set(1, Math.abs(h.length), 1);
    h.tip.position.set(0, Math.abs(h.length), 0);
    h.tip.scale.setScalar(size);
  }

  /** Whether the arrow is under a point of the canvas. */
  handleAt(clientX: number, clientY: number): boolean {
    if (!this.handle) return false;
    this.raycaster.setFromCamera(this.pointer(clientX, clientY), this.camera);
    return this.raycaster.intersectObject(this.handle.pick)[0] !== undefined;
  }

  /** How far along the arrow's direction the pointer is: the nearest point of the arrow's line to the pointer's ray. */
  handleDistance(clientX: number, clientY: number): number | null {
    const h = this.handle;
    if (!h) return null;
    this.raycaster.setFromCamera(this.pointer(clientX, clientY), this.camera);
    const { origin: ro, direction: r } = this.raycaster.ray;
    const w = h.origin.clone().sub(ro);
    const b = h.dir.dot(r);
    const denominator = 1 - b * b;
    if (denominator < 1e-6) return null; // looking along the arrow: cannot tell
    return (b * r.dot(w) - h.dir.dot(w)) / denominator;
  }

  /** Stops or starts the camera following the mouse, while an arrow is dragged. */
  set orbiting(on: boolean) {
    this.controls.enabled = on;
  }

  private pointer(clientX: number, clientY: number): THREE.Vector2 {
    const rect = this.renderer.domElement.getBoundingClientRect();
    return new THREE.Vector2(((clientX - rect.left) / rect.width) * 2 - 1, -((clientY - rect.top) / rect.height) * 2 + 1);
  }

  /** The middle of a sketch's curves in model coordinates, or null for an empty sketch. */
  sketchCentre(record: SketchRecord, frame: Frame): [number, number, number] | null {
    const { segments } = sketchSegments(record);
    if (segments.length === 0) return null;
    const xs = segments.map((p) => p.x);
    const ys = segments.map((p) => p.y);
    const c = onFrame(frame, { x: (Math.min(...xs) + Math.max(...xs)) / 2, y: (Math.min(...ys) + Math.max(...ys)) / 2 });
    return [c.x, c.y, c.z];
  }

  private render(): void {
    this.placeHandle();
    this.renderer.render(this.scene, this.camera);
    this.cube?.render(this.camera, this.controls.target);
  }
}
