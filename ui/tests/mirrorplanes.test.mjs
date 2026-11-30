// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import { mirrorPlanes } from "../src/mirrorplanes.ts";

test("extrudes, holes and revolves are offered all six planes", () => {
  for (const type of ["extrude", "hole", "revolve"])
    assert.deepEqual(mirrorPlanes(type), ["sketch_x", "sketch_y", "sketch_z", "model_x", "model_y", "model_z"]);
});

test("other features are offered none", () => {
  for (const type of ["fillet", "chamfer", "shell", "pattern", "mirror", "import", "reference", ""])
    assert.deepEqual(mirrorPlanes(type), []);
});
