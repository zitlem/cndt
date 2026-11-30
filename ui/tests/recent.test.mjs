// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import { addRecent, parseRecent } from "../src/recent.ts";

test("the newest path comes first and appears once", () => {
  assert.deepEqual(addRecent([], "a"), ["a"]);
  assert.deepEqual(addRecent(["a", "b", "c"], "c"), ["c", "a", "b"]);
});

test("only the last ten distinct paths are kept", () => {
  let list = [];
  for (let i = 0; i < 12; i++) list = addRecent(list, `p${i}`);
  assert.equal(list.length, 10);
  assert.equal(list[0], "p11");
  assert.equal(list[9], "p2");
});

test("a damaged store reads as what is usable", () => {
  assert.deepEqual(parseRecent(null), []);
  assert.deepEqual(parseRecent("not json"), []);
  assert.deepEqual(parseRecent('{"a":1}'), []);
  assert.deepEqual(parseRecent('["a", 3, "", "a", "b"]'), ["a", "b"]);
});
