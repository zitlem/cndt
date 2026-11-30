// SPDX-License-Identifier: AGPL-3.0-or-later
// Run with `npm --prefix ui test` (Node's own test runner; no dependency).
import assert from "node:assert/strict";
import { test } from "node:test";
import {
  circularPatternArgs,
  linearPatternArgs,
  mirrorArgs,
  offsetArgs,
  slotArgs,
  splineTangent,
  trimArgs,
} from "../src/sketchsel.ts";

const point = { geometry: { type: "point", at: { x: 0, y: 0 } } };
// Points 1-6; spline 10 runs 1 to 3; line 11 meets its start, line 12 its end,
// line 13 both ends, line 14 neither; 15 is a circle, 16 a closed spline.
const entities = {
  1: point,
  2: point,
  3: point,
  4: point,
  5: point,
  6: point,
  10: { geometry: { type: "spline", through: [1, 2, 3] } },
  11: { geometry: { type: "line", start: 4, end: 1 } },
  12: { geometry: { type: "arc", center: 4, start: 3, end: 5 } },
  13: { geometry: { type: "line", start: 3, end: 1 } },
  14: { geometry: { type: "line", start: 5, end: 6 } },
  15: { geometry: { type: "circle", center: 4, radius: 2 } },
  16: { geometry: { type: "spline", through: [1, 2, 3], closed: true } },
};

const refused = (result, reason) => assert.deepEqual(result, { ok: false, reason });
const args = (result) => {
  assert.equal(result.ok, true, JSON.stringify(result));
  return result.args;
};
const tangent = (end, to) => ({ constraint: { type: "spline_tangent", spline: 10, end, to } });

test("a spline tangent takes the end the line or arc shares", () => {
  assert.deepEqual(args(splineTangent(entities, [10, 11])), tangent("start", 11));
  assert.deepEqual(args(splineTangent(entities, [12, 10])), tangent("end", 12));
});

test("a line meeting both ends needs the end point selected", () => {
  refused(splineTangent(entities, [10, 13]), "tangent-both-ends");
  assert.deepEqual(args(splineTangent(entities, [10, 13, 3])), tangent("end", 13));
  assert.deepEqual(args(splineTangent(entities, [10, 13, 1])), tangent("start", 13));
});

test("a spline tangent that cannot be made says why", () => {
  refused(splineTangent(entities, [10, 14]), "tangent-not-shared");
  refused(splineTangent(entities, [10, 11, 3]), "tangent-not-shared");
  refused(splineTangent(entities, [10, 11, 2]), "tangent-not-shared");
  refused(splineTangent(entities, [16, 11]), "tangent-closed");
  refused(splineTangent(entities, [10]), "tangent-pick");
  refused(splineTangent(entities, [10, 15]), "tangent-pick");
  refused(splineTangent(entities, [10, 11, 12]), "tangent-pick");
  refused(splineTangent(entities, [10, 11, 15]), "tangent-pick");
});

test("mirror takes the last selected line as the mirror line", () => {
  assert.deepEqual(args(mirrorArgs(entities, [15, 11])), { entities: [15], axis: 11 });
  assert.deepEqual(args(mirrorArgs(entities, [11, 15, 14])), { entities: [11, 15], axis: 14 });
});

test("mirror refuses no selection, no line, and a line alone", () => {
  refused(mirrorArgs(entities, []), "nothing");
  refused(mirrorArgs(entities, [15, 12]), "no-line");
  refused(mirrorArgs(entities, [11]), "only-the-line");
});

test("a linear pattern reads its fields", () => {
  assert.deepEqual(args(linearPatternArgs([15], { count: "3", dx: "10", dy: "" })), {
    entities: [15],
    count: 3,
    step: { x: 10, y: 0 },
  });
  refused(linearPatternArgs([], { count: "3", dx: "10", dy: "" }), "nothing");
  for (const count of ["", "1", "2.5", "201", "x"])
    refused(linearPatternArgs([15], { count, dx: "10", dy: "0" }), "bad-count");
  refused(linearPatternArgs([15], { count: "2", dx: "0", dy: "" }), "bad-step");
  refused(linearPatternArgs([15], { count: "2", dx: "ten", dy: "1" }), "bad-step");
});

test("a circular pattern defaults to a full turn about the origin", () => {
  assert.deepEqual(args(circularPatternArgs([15], { count: "6", angle: "", x: "", y: "" })), {
    entities: [15],
    count: 6,
    center: { x: 0, y: 0 },
    angle: 360,
  });
  refused(circularPatternArgs([], { count: "6", angle: "", x: "", y: "" }), "nothing");
  refused(circularPatternArgs([15], { count: "1", angle: "", x: "", y: "" }), "bad-count");
  for (const angle of ["0", "361", "-90", "x"])
    refused(circularPatternArgs([15], { count: "2", angle, x: "", y: "" }), "bad-angle");
  refused(circularPatternArgs([15], { count: "2", angle: "90", x: "a", y: "" }), "bad-centre");
});

test("a trim click names the curve and the place", () => {
  assert.deepEqual(args(trimArgs(entities, 11, { x: 1, y: 2 })), { entity: 11, at: { x: 1, y: 2 } });
  refused(trimArgs(entities, null, { x: 1, y: 2 }), "not-a-curve");
  refused(trimArgs(entities, 1, { x: 1, y: 2 }), "not-a-curve");
  refused(trimArgs(entities, 10, { x: 1, y: 2 }), "not-a-curve");
});

test("offset needs curves and a distance above zero", () => {
  assert.deepEqual(args(offsetArgs(entities, [11, 12], "2.5", { x: 1, y: 1 })), {
    entities: [11, 12],
    distance: 2.5,
    toward: { x: 1, y: 1 },
  });
  refused(offsetArgs(entities, [], "2", { x: 0, y: 0 }), "nothing");
  refused(offsetArgs(entities, [11, 1], "2", { x: 0, y: 0 }), "curves-only");
  for (const d of ["", "0", "-1", "x"]) refused(offsetArgs(entities, [11], d, { x: 0, y: 0 }), "bad-distance");
});

test("a slot needs a width and two different centres", () => {
  assert.deepEqual(args(slotArgs({ x: 0, y: 0 }, { x: 20, y: 0 }, "8")), {
    from: { x: 0, y: 0 },
    to: { x: 20, y: 0 },
    width: 8,
  });
  refused(slotArgs({ x: 0, y: 0 }, { x: 20, y: 0 }, ""), "bad-width");
  refused(slotArgs({ x: 0, y: 0 }, { x: 20, y: 0 }, "0"), "bad-width");
  refused(slotArgs({ x: 1, y: 1 }, { x: 1, y: 1 }, "8"), "no-length");
});
