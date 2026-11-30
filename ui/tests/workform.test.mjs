// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import { workCommand } from "../src/workform.ts";

const empty = { kind: "plane", name: "", base: "xy", offset: "", x: "", y: "", z: "", dx: "", dy: "", dz: "" };
const of = (changes) => workCommand({ ...empty, ...changes });
const refused = (changes, reason) => assert.deepEqual(of(changes), { ok: false, reason });

test("a work plane takes a base and an offset, either way", () => {
  assert.deepEqual(of({ base: "xz", offset: " -5 ", name: " Top " }), {
    ok: true,
    command: "reference.add_work_plane",
    args: { plane: "xz", offset: -5, name: "Top" },
  });
});

test("a refused offset says why", () => {
  refused({ offset: "" }, "bad-offset");
  refused({ offset: "ten" }, "bad-offset");
  refused({ offset: "Infinity" }, "bad-offset");
});

test("a work point reads empty coordinates as zero", () => {
  assert.deepEqual(of({ kind: "point", y: "2" }), {
    ok: true,
    command: "reference.add_work_point",
    args: { x: 0, y: 2, z: 0 },
  });
  refused({ kind: "point", x: "a" }, "bad-position");
});

test("a work axis needs a direction", () => {
  assert.deepEqual(of({ kind: "axis", x: "1", dz: "1" }), {
    ok: true,
    command: "reference.add_work_axis",
    args: { x: 1, y: 0, z: 0, dx: 0, dy: 0, dz: 1 },
  });
  refused({ kind: "axis" }, "no-direction");
  refused({ kind: "axis", dx: "up" }, "bad-direction");
  refused({ kind: "axis", z: "?", dz: "1" }, "bad-position");
});
