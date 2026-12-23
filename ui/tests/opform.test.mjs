// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import { opDefinition, opFields, repeatArgs, repeatFields } from "../src/opform.ts";

const contour = { type: "contour", face: "f0/end/1", tool: 3 };

test("a contour offers its depth and compensation", () => {
  assert.deepEqual(opFields(contour), [
    { key: "depth", kind: "number", value: "", length: true },
    { key: "compensation", kind: "flag", value: false },
    { key: "tabs.count", kind: "number", value: "", length: false },
    { key: "tabs.width", kind: "number", value: "", length: true },
    { key: "tabs.height", kind: "number", value: "", length: true },
    { key: "lead", kind: "choice", choices: ["line", "arc"], value: "line" },
    { key: "lead_size", kind: "number", value: "", length: true },
    { key: "entry", kind: "choice", choices: ["auto", "plunge", "ramp", "helix"], value: "auto" },
  ]);
});

test("the form keeps what it does not show and leaves defaults out", () => {
  const fields = opFields({ ...contour, depth: 5, compensation: true });
  fields[0].value = " ";
  fields[1].value = false;
  assert.deepEqual(opDefinition({ ...contour, depth: 5, compensation: true }, fields), { ok: true, definition: contour });
});

test("a typed value is sent as a number, and a bad one is named", () => {
  const fields = opFields(contour);
  fields[0].value = "2,5";
  assert.equal(opDefinition(contour, fields).definition.depth, 2.5);
  fields[0].value = "deep";
  assert.deepEqual(opDefinition(contour, fields), { ok: false, key: "depth" });
});

test("a pocket without a finishing lap offers nothing", () => {
  assert.deepEqual(opFields({ type: "pocket", floor: "f", adaptive: true }), []);
});

test("tabs are sent as one group, and not at all without a count", () => {
  const fields = opFields(contour);
  const set = (key, value) => (fields.find((f) => f.key === key).value = value);
  set("tabs.width", "6");
  assert.equal(opDefinition(contour, fields).definition.tabs, undefined);
  set("tabs.count", "4");
  assert.deepEqual(opDefinition(contour, fields).definition.tabs, { count: 4, width: 6 });
  const kept = { ...contour, tabs: { count: 2, width: 5, height: 1.5 } };
  assert.deepEqual(opDefinition(kept, opFields(kept)).definition, kept);
});

test("repeat offers every work offset but the setup's own", () => {
  const fields = repeatFields(2, [3], true);
  assert.deepEqual(
    fields.map((f) => f.key),
    ["G54", "G56", "G57", "G58", "G59", "by_tool"],
  );
  assert.deepEqual(repeatArgs(fields), { offsets: [3], by_tool: true });
});
