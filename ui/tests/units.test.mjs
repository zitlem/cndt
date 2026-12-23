// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { test } from "node:test";
import { convertField, fieldMm, inShownUnits, parseLength, relabel, shown, textToMm, toMm, typedExpression, typedLength, useInches } from "../src/units.ts";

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

test("a length may carry its unit in either mode", () => {
  useInches(false);
  assert.equal(parseLength("10"), 10);
  assert.equal(parseLength("1in"), 25.4);
  assert.equal(parseLength("-1/4\""), -6.35);
  assert.equal(parseLength("1 1/4 in"), 31.75);
  assert.equal(parseLength("1/4"), null);
  assert.equal(parseLength("10m"), null);
  assert.equal(parseLength("-"), null);
  assert.equal(fieldMm(""), 0);
  assert.ok(Number.isNaN(fieldMm("abc")));
  assert.equal(inShownUnits("1in"), "25.4");
  assert.equal(inShownUnits("12"), "12");
  useInches(true);
  assert.equal(parseLength("25.4mm"), 25.4);
  assert.equal(parseLength("1"), 25.4);
  assert.equal(inShownUnits("25.4mm"), "1");
  assert.equal(typedLength("w + 2mm"), "in(w + 2mm)");
  useInches(false);
});
