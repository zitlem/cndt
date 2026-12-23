// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { test } from "node:test";
import { LOOKS, lookFor } from "../src/looks.ts";

test("a stock material picks a look, and every pick exists", () => {
  assert.equal(lookFor(undefined), "aluminium");
  assert.equal(lookFor("mild_steel"), "steel");
  assert.equal(lookFor("stainless"), "stainless");
  assert.equal(lookFor("brass"), "brass");
  for (const id of ["aluminium", "brass", "titanium", "acetal", "something"]) assert.ok(LOOKS[lookFor(id)]);
});
