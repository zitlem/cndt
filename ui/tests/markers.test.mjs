// SPDX-License-Identifier: AGPL-3.0-or-later
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");

test("every attribute of the page that carries a marker is one that gets filled", () => {
  const filled = read("../src/strings.ts").match(/const attributes = \[([^\]]*)\]/)[1];
  const used = new Set([...read("../index.html").matchAll(/([a-z-]+)="[^"]*\[\[/g)].map((m) => m[1]));
  for (const name of used) assert.ok(filled.includes(`"${name}"`), `${name} is never filled`);
});

test("every marker in the page is one the pattern can read", () => {
  const source = read("../src/strings.ts").match(/const MARKER = \/(.*)\/g;/)[1];
  const whole = new RegExp(`^${source}$`);
  const markers = read("../index.html").match(/\[\[[^\]]*\]\]/g);
  assert.deepEqual(markers.filter((marker) => !whole.test(marker)), []);
});
