# 0037: Post script hooks are written in Rhai

- **Status:** Accepted (by agent: on 2026-11-30 the owner asked it to make this decision for them)
- **Date:** 2026-11-30

## Context

The specification lists a script hook in posts for what templates cannot say (TODO D8). The language was an open decision, and either choice is a new dependency.

## Decision

Use **Rhai** (MIT or Apache-2.0), added to `cndt-post` only. This record is the owner-delegated approval of that one dependency.

- A script may only rewrite the text of blocks the engine is about to write, and header comments. It never sees model geometry and cannot add, remove or reorder toolpath moves.
- No file, network, process or clock access; no module imports; fixed limits on operations, call depth, string and array size. Hitting a limit is a post error, not a partial program.
- Deterministic: built with `no_time`; hashing randomness off; floating-point math functions whose result differs between platforms are not exposed (rule 9).
- A post with a script is treated like any edited post: **unverified** unless that exact text has cut a part, and the read-back checks (docs/safety.md) run on its output unchanged.

## Options considered

- **Lua** (through mlua). Better known among post writers, but brings C code, a larger surface to lock down, and a harder WebAssembly build.
- **Rhai (chosen).** Pure Rust, sandboxed by default, builds for WebAssembly.
- **No scripting.** Keeps posts simplest, but shops with unusual controls would have to change the engine.

## Consequences

Shops learn a small language that is not Lua. Output now depends on the Rhai version, so it is pinned and every golden file must stay unchanged on upgrade.

## As built (TODO D8)

- A post's top-level `script` key holds the Rhai source. It may define `fn block(line)`, which returns the text to write in place of `line` (before block numbering), and `fn header()`, which returns an array of comment lines.
- `header()` lines are **added** after the safety header. The safety header itself cannot be rewritten (docs/safety.md, gates 5 and 6), which is narrower than "header comments" above. The header of a post with a script also says so.
- `block` must return exactly one non-empty line, so blocks cannot be added or removed. The first line, `%` lines and comments are not passed to it.
- Floats are compiled out altogether (`no_float`), as are time and modules; `eval` and `sleep` are refused. Hashing uses a fixed seed.
- `smartstring`, which Rhai needs, is MPL-2.0 or later; `MPL-2.0+` was added to the licence allow list beside `MPL-2.0`.
