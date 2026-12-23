// SPDX-License-Identifier: AGPL-3.0-or-later
// A style that sets `display` wins over the `hidden` attribute, unless the
// style sheet also says what hidden means for it.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const read = (path) => readFileSync(new URL(path, import.meta.url), "utf8");
const html = read("../index.html").replace(/<!--[\s\S]*?-->/g, "");
const css = read("../src/style.css").replace(/\/\*[\s\S]*?\*\//g, "");

const rules = [...css.matchAll(/([^{}]+)\{([^{}]*)\}/g)].flatMap(([, selectors, body]) =>
  selectors.split(",").map((selector) => ({ selector: selector.trim(), body })),
);
const shows = (selector) =>
  rules.some((r) => r.selector === selector && /(^|;)\s*display\s*:\s*(?!none)/.test(r.body));
const hides = (selector) =>
  rules.some((r) => r.selector === `${selector}[hidden]` && /display\s*:\s*none/.test(r.body));

test("every element that starts hidden stays hidden", () => {
  if (hides("")) return; // one rule for all
  const shown = [];
  for (const [tag] of html.matchAll(/<[a-z][^<>]*\shidden(?=[\s/>=])[^<>]*>/g)) {
    const id = /\sid="([^"]*)"/.exec(tag)?.[1];
    const classes = /\sclass="([^"]*)"/.exec(tag)?.[1].split(/\s+/).filter(Boolean) ?? [];
    const names = [...classes.map((c) => `.${c}`), ...(id ? [`#${id}`] : [])];
    const shower = names.find(shows);
    if (shower && !names.some(hides)) shown.push(`${id ?? tag} (${shower})`);
  }
  assert.deepEqual(shown, []);
});
