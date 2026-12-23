// SPDX-License-Identifier: AGPL-3.0-or-later
//
// Millimetres or inches (decision 0055). The model is always millimetres:
// this converts what is shown and typed. Kept free of the page so it can be
// tested on its own (ui/tests/units.test.mjs).

const INCH = 25.4;

let inches = false;

export function useInches(on: boolean): void {
  inches = on;
}

export function inInches(): boolean {
  return inches;
}

/** The unit word for a length. */
export function unit(): "mm" | "in" {
  return inches ? "in" : "mm";
}

/** Rounds away what a conversion adds, such as 7.619999999999999. */
const tidy = (value: number, places: number): number => Number(value.toFixed(places));

/** A length or feed from the model, in the units shown. */
export function shown(mm: number): number {
  return inches ? tidy(mm / INCH, 5) : mm;
}

/** A length or feed typed in the units shown, in millimetres. */
export function toMm(value: number): number {
  return inches ? tidy(value * INCH, 9) : value;
}

/** A number, fraction or whole-and-fraction, with an optional unit. */
const QUANTITY =
  /^\s*([+-])?\s*(?:(\d+)\s+(\d+)\/(\d+)|(\d+)\/(\d+)|((?:\d+\.?\d*|\.\d+)(?:e[+-]?\d+)?))\s*(mm|in|")?\s*$/i;

/**
 * A typed length in millimetres: `10`, `10mm`, `1in`, `1/4"` or `1 1/4in`.
 * Without a unit it is in the units shown. Null if it is not one of these.
 */
export function parseLength(text: string): number | null {
  const match = QUANTITY.exec(text);
  if (!match) return null;
  const [, sign, ones, top, bottom, top2, bottom2, plain, suffix] = match;
  // A fraction needs its unit: on its own it is a formula.
  if (plain === undefined && suffix === undefined) return null;
  const value =
    plain !== undefined ? Number(plain) : Number(ones ?? 0) + Number(top ?? top2) / Number(bottom ?? bottom2);
  if (!Number.isFinite(value)) return null;
  const signed = sign === "-" ? -value : value;
  if (suffix === undefined) return toMm(signed);
  return suffix.toLowerCase() === "mm" ? signed : tidy(signed * INCH, 9);
}

/** A number field's value in millimetres: 0 when empty, NaN when unreadable. */
export function fieldMm(text: string): number {
  return text.trim() === "" ? 0 : (parseLength(text) ?? NaN);
}

/** A field's text as millimetres; an empty field stays empty. */
export function textToMm(text: string): string {
  return text.trim() === "" ? text : String(fieldMm(text));
}

/** A field with a unit written in it, shown in the current units instead. */
export function inShownUnits(text: string): string {
  const mm = /[a-z"]\s*$/i.test(text) ? parseLength(text) : null;
  return mm === null ? text : String(tidy(shown(mm), 5));
}

/**
 * What to send for a typed length: a number in millimetres, or the
 * expression. In inches an expression is wrapped in `in()`, so it keeps its
 * meaning if the units change.
 */
export function typedLength(text: string): number | string {
  const typed = text.trim();
  const value = parseLength(typed);
  if (value !== null) return value;
  return inches && !/\bin\s*\(/.test(typed) ? `in(${typed})` : typed;
}

/** A stored expression as it was typed: without an outer `in()` in inches. */
export function typedExpression(expression: string): string {
  if (!inches || !expression.startsWith("in(") || !expression.endsWith(")")) return expression;
  const inner = expression.slice(3, -1);
  let depth = 0;
  for (const c of inner) {
    if (c === "(") depth += 1;
    if (c === ")" && --depth < 0) return expression; // the outer brackets are not a pair
  }
  return inner;
}

/** A field's default or current value, converted when the units change. */
export function convertField(text: string, toInches: boolean): string {
  const value = Number(text);
  if (text.trim() === "" || !Number.isFinite(value)) return text;
  return String(toInches ? tidy(value / INCH, 4) : tidy(value * INCH, 3));
}

/** A field label such as "Depth (mm)" in the units shown. */
export function relabel(text: string): string {
  return inches ? text.replace(/\(mm([),/])/g, "(in$1") : text;
}
