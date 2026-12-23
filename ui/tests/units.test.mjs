// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { test } from "node:test";
import { convertField, relabel, shown, textToMm, toMm, typedExpression, typedLength, useInches } from "../src/units.ts";

test("millimetres pass through", () => {
  useInches(false);
  assert.equal(shown(7.62), 7.62);
  assert.equal(typedLength("10"), 10);
  assert.equal(typedLength("width / 2"), "width / 2");
  assert.equal(relabel("Depth (mm)"), "Depth (mm)");
});

test("inches convert at the edges", () => {
  useInches(true);
  assert.equal(toMm(0.3), 7.62);
  assert.equal(shown(25.4), 1);
  assert.equal(textToMm(""), "");
  assert.equal(typedLength("1"), 25.4);
  assert.equal(typedLength("width + 0.25"), "in(width + 0.25)");
  assert.equal(typedLength("in(2) + 1"), "in(2) + 1");
  assert.equal(typedExpression("in(width + (1))"), "width + (1)");
  assert.equal(typedExpression("in(a) + in(b)"), "in(a) + in(b)");
  assert.equal(relabel("Feed (mm/min)"), "Feed (in/min)");
  assert.equal(convertField(convertField("10", true), false), "10");
  useInches(false);
});
