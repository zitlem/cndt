// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import { timelineOrder } from "../src/timelineorder.ts";

test("a sketch stands before the first feature that uses it", () => {
  const items = timelineOrder([3, 1], [1, null, 3, 1]);
  assert.deepEqual(items, [
    { kind: "sketch", id: 1 },
    { kind: "feature", index: 0 },
    { kind: "feature", index: 1 },
    { kind: "sketch", id: 3 },
    { kind: "feature", index: 2 },
    { kind: "feature", index: 3 },
  ]);
});

test("sketches nothing uses follow the last feature, oldest first", () => {
  const items = timelineOrder([5, 2], [null]);
  assert.deepEqual(items, [
    { kind: "feature", index: 0 },
    { kind: "sketch", id: 2 },
    { kind: "sketch", id: 5 },
  ]);
});

test("a feature naming a deleted sketch adds nothing", () => {
  assert.deepEqual(timelineOrder([], [9]), [{ kind: "feature", index: 0 }]);
});
