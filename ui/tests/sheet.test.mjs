// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { test } from "node:test";
import { sheetChoices } from "../src/sheet.ts";

test("the sheet form offers flanges on outline lines and bends on construction lines", () => {
  const entities = {
    0: { type: "point", x: 0, y: 0 },
    1: { type: "point", x: 10, y: 0 },
    2: { type: "line", start: 0, end: 1 },
    3: { type: "line", start: 0, end: 1, construction: true },
  };
  const words = {
    blank: (s) => `blank ${s}`,
    flange: (s, l) => `flange ${s} ${l}`,
    bend: (s, l) => `bend ${s} ${l}`,
    flat: (s) => `flat ${s}`,
  };
  const choices = sheetChoices(
    [{ id: 4, feature: { type: "sheet_metal", name: "Sheet1", sketch: 0 } }],
    { 0: { name: "Sketch1", sketch: { entities } } },
    words,
    String,
  );
  assert.deepEqual(
    choices.map(([value]) => value),
    ["flange:4:2", "bend:4:3", "flat:4:0", "blank:0:0"],
  );
  assert.equal(choices[0][1], "flange Sheet1 (0, 0) – (10, 0)");
});
