// SPDX-License-Identifier: AGPL-3.0-or-later
//
// What an operation's settings form shows and what it means. Kept free of the
// page so it can be tested on its own (ui/tests/opform.test.mjs). The engine
// checks everything again.

export type OpDefinition = { type: string; [key: string]: unknown };

/** One row of the form. A number left empty means "the default". */
export type OpField =
  | { key: string; kind: "number"; value: string; length: boolean }
  | { key: string; kind: "flag"; value: boolean }
  | { key: string; kind: "choice"; value: string; choices: string[]; labels?: string[] };

type Spec =
  | { key: string; kind: "number"; length: boolean }
  | { key: string; kind: "flag" }
  | { key: string; kind: "choice"; choices: string[] };

/** Leads and entry, for the operations that finish a wall (decision 0059). */
const approach: Spec[] = [
  { key: "lead", kind: "choice", choices: ["line", "arc"] },
  { key: "lead_size", kind: "number", length: true },
  { key: "entry", kind: "choice", choices: ["auto", "plunge", "ramp", "helix"] },
];

/** The settings each kind of operation offers. */
function specs(op: OpDefinition): Spec[] {
  switch (op.type) {
    case "contour":
      return [
        { key: "depth", kind: "number", length: true },
        { key: "compensation", kind: "flag" },
        { key: "tabs.count", kind: "number", length: false },
        { key: "tabs.width", kind: "number", length: true },
        { key: "tabs.height", kind: "number", length: true },
        ...approach,
      ];
    case "pocket":
      // Rest, trochoidal and adaptive pockets take no finishing lap.
      if (op["rest"] || op["trochoidal"] || op["adaptive"]) return [];
      return [
        { key: "finish", kind: "number", length: true },
        { key: "compensation", kind: "flag" },
        ...approach,
      ];
    case "surface":
      return [
        { key: "stepover", kind: "number", length: true },
        { key: "pattern", kind: "choice", choices: ["parallel", "spiral", "radial", "scallop", "morph"] },
        { key: "curves", kind: "number", length: false },
        { key: "tilt", kind: "number", length: false },
      ];
    case "turn":
      if (op["kind"] === "rough")
        return [
          { key: "cut_depth", kind: "number", length: true },
          { key: "allowance", kind: "number", length: true },
        ];
      return op["kind"] === "drill" ? [{ key: "cut_depth", kind: "number", length: true }] : [];
    case "wire":
      return [
        { key: "hole", kind: "number", length: false },
        { key: "lead", kind: "number", length: true },
        { key: "taper", kind: "number", length: false },
      ];
    case "probe":
      return [
        { key: "set_offset", kind: "flag" },
        { key: "tolerance", kind: "number", length: true },
      ];
    case "engrave":
      return [{ key: "depth", kind: "number", length: true }];
    default:
      return [];
  }
}

/** A setting's value; `a.b` is the setting `b` inside `a`. */
function read(op: OpDefinition, key: string): unknown {
  const [outer = key, inner] = key.split(".");
  const value = op[outer];
  return inner === undefined ? value : (value as Record<string, unknown> | undefined)?.[inner];
}

export function opFields(op: OpDefinition): OpField[] {
  return specs(op).map((spec): OpField => {
    const value = read(op, spec.key);
    if (spec.kind === "flag") return { key: spec.key, kind: "flag", value: value === true };
    if (spec.kind === "choice")
      return { key: spec.key, kind: "choice", choices: spec.choices, value: typeof value === "string" ? value : (spec.choices[0] ?? "") };
    return { key: spec.key, kind: "number", length: spec.length, value: typeof value === "number" ? String(value) : "" };
  });
}

/** The operation with the form's values, or the key of the field that is not a number. */
export function opDefinition(
  op: OpDefinition,
  fields: OpField[],
): { ok: true; definition: OpDefinition } | { ok: false; key: string } {
  const definition: OpDefinition = { ...op };
  // Cleared first, so a group left empty is not sent at all.
  for (const field of fields) delete definition[field.key.split(".")[0] ?? field.key];
  for (const field of fields) {
    // What is left at its default is left out, as the document stores it.
    if (field.kind === "flag") {
      if (field.value) definition[field.key] = true;
    } else if (field.kind === "choice") {
      if (field.value !== field.choices[0]) definition[field.key] = field.value;
    } else if (field.value.trim() !== "") {
      const number = Number(field.value.trim().replace(",", "."));
      if (!Number.isFinite(number)) return { ok: false, key: field.key };
      const [outer = field.key, inner] = field.key.split(".");
      if (inner === undefined) definition[outer] = number;
      else definition[outer] = { ...(definition[outer] as object | undefined), [inner]: number };
    }
  }
  // Tabs are a count; a width or height alone asks for none.
  const tabs = definition["tabs"] as { count?: number } | undefined;
  if (tabs && !tabs.count) delete definition["tabs"];
  return { ok: true, definition };
}

/** A setup's further work offsets as tick boxes: every offset but its own. */
export function repeatFields(own: number, repeat: number[], byTool: boolean): OpField[] {
  const offsets = [1, 2, 3, 4, 5, 6].filter((offset) => offset !== own);
  return [
    ...offsets.map((offset): OpField => ({ key: `G${53 + offset}`, kind: "flag", value: repeat.includes(offset) })),
    { key: "by_tool", kind: "flag", value: byTool },
  ];
}

export function repeatArgs(fields: OpField[]): { offsets: number[]; by_tool: boolean } {
  const ticked = fields.filter((field) => field.value === true).map((field) => field.key);
  return {
    offsets: ticked.filter((key) => key.startsWith("G")).map((key) => Number(key.slice(1)) - 53),
    by_tool: ticked.includes("by_tool"),
  };
}
