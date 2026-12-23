// SPDX-License-Identifier: AGPL-3.0-or-later
import { test } from "node:test";
import assert from "node:assert/strict";
import { surfaceTakes, surfaceTypes } from "../src/surfacefields.ts";

test("each kind of surface asks only for its own fields", () => {
  const keys = ["sketch", "sketches", "surface", "surfaces", "distance", "angle", "thickness", "keep_inside"];
  const asked = Object.fromEntries(surfaceTypes.map((t) => [t, keys.filter((k) => surfaceTakes(t, k))]));
  assert.deepEqual(asked.extrude, ["sketch", "distance"]);
  assert.deepEqual(asked.thicken, ["surface", "thickness"]);
  assert.deepEqual(asked.trim, ["sketch", "surface", "keep_inside"]);
  // Every field belongs to some kind, so none can vanish from the form.
  for (const key of keys) assert.ok(surfaceTypes.some((t) => surfaceTakes(t, key)), key);
});
