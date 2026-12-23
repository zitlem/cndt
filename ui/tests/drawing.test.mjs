// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import { sheetPaths } from "../src/drawing.ts";

test("lines are grouped by style with Y turned down", () => {
  const sheet = {
    width: 100,
    height: 50,
    scale: 1,
    notes: [],
    items: [
      { style: "visible", points: [[0, 0], [10, 0]] },
      { style: "hidden", points: [[1, 1], [1, 2]] },
      { style: "visible", points: [[0, 50], [0, 40]] },
    ],
  };
  assert.deepEqual(sheetPaths(sheet), [
    { style: "visible", d: "M0 50L10 50M0 0L0 10" },
    { style: "hidden", d: "M1 49L1 48" },
  ]);
});
