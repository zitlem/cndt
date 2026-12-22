// SPDX-License-Identifier: AGPL-3.0-or-later
import { test } from "node:test";
import assert from "node:assert/strict";
import { combineArgs, extrudeBodyChoices } from "../src/bodies.ts";

const bodies = [
  { feature: 0, name: "Extrude1", volume: 1 },
  { feature: 3, name: "Extrude2", volume: 1 },
];

test("an extrude can join the first body, start one, or name a later one", () => {
  assert.deepEqual(extrudeBodyChoices([]), ["", "new"]);
  assert.deepEqual(extrudeBodyChoices(bodies), ["", "new", "3"]);
});

test("a combine needs a target and a tool that is not the target", () => {
  assert.equal(combineArgs("", [3], "join", false), "target");
  assert.equal(combineArgs("0", [0], "join", false), "tools");
  assert.deepEqual(combineArgs("0", [0, 3], "cut", true), { target: 0, tools: [3], operation: "cut", keep_tools: true });
});
