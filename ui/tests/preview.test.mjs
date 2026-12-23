// SPDX-License-Identifier: AGPL-3.0-or-later
import assert from "node:assert/strict";
import { test } from "node:test";
import { Preview } from "../src/preview.ts";

test("a preview is made once, edited after, and undone whole", async () => {
  const sent = [];
  let undone = 0;
  const preview = new Preview(
    async (feature) => (sent.push(feature), 7),
    async () => void (undone += 1),
  );
  assert.equal(preview.applied, false);
  await preview.update();
  await preview.update();
  assert.deepEqual(sent, [null, 7]);
  await preview.drop();
  assert.equal(undone, 2);
  assert.equal(preview.applied, false);
});

test("changes during a send are merged, and nothing to send is no change", async () => {
  let sends = 0;
  let undone = 0;
  const preview = new Preview(
    async () => {
      sends += 1;
      await null;
      return null;
    },
    async () => void (undone += 1),
  );
  const first = preview.update();
  void preview.update();
  void preview.update();
  await first;
  assert.equal(sends, 2);
  await preview.drop();
  assert.equal(undone, 0);
});
