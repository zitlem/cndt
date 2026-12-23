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

/** A field's text in millimetres; an empty field stays empty. */
export function textToMm(text: string): string {
  return text.trim() === "" ? text : String(toMm(Number(text)));
}

/**
 * What to send for a typed length: a number in millimetres, or the
 * expression. In inches an expression is wrapped in `in()`, so it keeps its
 * meaning if the units change.
 */
export function typedLength(text: string): number | string {
  const typed = text.trim();
  const value = Number(typed);
  if (Number.isFinite(value)) return toMm(value);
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
