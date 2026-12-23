// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import { placeArgs } from "../src/assembly.ts";

test("a placement leaves zeros out and refuses words", () => {
  assert.deepEqual(placeArgs(2, ["5", "", " 0", "", "90", "1,5"]), { component: 2, x: 5, ry: 90, rz: 1.5 });
  assert.equal(placeArgs(2, ["five"]), null);
});
