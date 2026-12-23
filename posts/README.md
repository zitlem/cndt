# Post-processors

Each `.toml` file here turns CNDT's neutral toolpaths into G-code for one controller. Posts are plain text so a shop can read, edit, version and share them.

| Post | Controller | Verified on a real machine |
| --- | --- | --- |
| `fanuc-mill.toml` | Fanuc-style milling | No |
| `grbl.toml` | GRBL routers and mills | No |
| `haas-mill.toml` | Haas milling (Fanuc-style, rigid G84 without M29) | No |
| `linuxcnc-mill.toml` | LinuxCNC milling (rigid tapping with G33.1) | No |
| `mach3-mill.toml` | Mach3 (no tapping, no cutter compensation) | No |
| `mach4-mill.toml` | Mach4 (no tapping, no cutter compensation) | No |
| `mazak-smoothg.toml` | Mazak SmoothG in EIA/ISO mode (G30 tool change position, synchronous tapping with G84.2, B table index) | No |

**Unverified posts have never run on a real controller.** Every program they produce says so in its header. Prove out any program carefully before running it: see [docs/safety.md](../docs/safety.md).

## Sections

| Section | What it sets |
| --- | --- |
| `[post]` | `id`, `name`, `version`, and `verified`, which may only be `true` after the post's output has cut a test part on that controller |
| `[format]` | Decimals, trailing zeros and decimal point, block numbers, comment style, `%` wrapping, program number width |
| `[units]` | The words for `metric` and `inch`, written by `{units}`. Without them the post writes millimetres only; so does a post with a unit word or a non-zero length typed into a line (write `{mm:0.01}` for a length of its own) |
| `[program]` | An optional unnumbered `first_line`, the `start` lines (one must be exactly `{header}`), and the `end` lines |
| `[codes]` | The code for each motion and event, the `tool_change` lines, and optional `tool_length_compensation` |

## Placeholders

| Where | Available |
| --- | --- |
| `program.first_line`, `program.start` | `{program_number}`, `{program_name}`, `{work_offset}`; `{units}` with a `[units]` table |
| `codes.spindle_cw`, `codes.spindle_ccw` | `{rpm}` |
| `codes.dwell` | `{seconds}`, `{milliseconds}` |
| `codes.tool_change`, `codes.tool_length_compensation` | `{tool}` |
| `codes.index` | `{axis}`, `{angle}` |

`codes.home` lists the lines that take the tool clear of the part before the operator turns it over or the table turns (both optional). A post without `home` refuses programs that need it, and one without `index` refuses to turn a rotary axis. After going home, tool length compensation is applied again with the first Z move.

A misspelled field or placeholder makes the post fail to load, so a typo can never silently produce wrong G-code.

## Rules the engine enforces

- **Safety header.** Every program states the CNDT version, the post and its version, and whether the post is verified. Preview builds add a not-for-production notice.
- **Validated input.** The program is checked before posting: no motion before the position is known, no cutting without a tool or with the spindle off, and every arc consistent.
- **Tool length compensation.** When a post sets `tool_length_compensation`, the first move after every tool change must be a rapid. It is output as an XY move, then the compensation code with the Z move.
- **Deterministic output.** The same program and post always give the same bytes.

## Editing a post in the app

**Manufacture → ACTIONS → Edit post** opens the post editor. Start from a shipped post or open a `.toml` file. As you type, the current setup's program is posted through your text, and every line that differs from the shipped post's output is highlighted: review each one. Mistakes show the engine's own message. **Save as…** writes the file; **Use for posting** makes Post… and Verify use it. A program from a changed shipped post says `EDITED POST` in its header, and one from a post that is not shipped says `CUSTOM POST`.

## Extending a shipped post

A post can start from a shipped one and change only what differs, so later fixes to the shipped post still reach it. Put `extends = "haas-mill"` in `[post]`, set your own `id`, `name` and `version`, and write only the settings you change. Tables merge key by key; a number, string or list you write replaces the base's whole (a `program.end` list is not appended to). An extending post is always unverified, and `verified = true` is refused. See `crates/post/tests/posts/shop-haas.toml` and decision 0024.

## Changing a post

Every shipped post has a golden-file test in `crates/post/tests/golden/`. If you change a post or the engine and the output changes on purpose, regenerate with:

```sh
CNDT_UPDATE_GOLDEN=1 cargo test -p cndt-post
```

Then review every changed line in the diff before committing.

## Canned cycles

A post may have a `[cycles]` section with templates for drilling (`drill`, G81), peck drilling (`peck`, G83), rigid tapping (`tap`, G84, with an optional `tap_prefix` such as Fanuc's `M29 S{rpm}`), reaming (`ream`, G85), further holes (`repeat`), the return mode (`retract`, such as G98) and the cancel code (`cancel`, G80). Placeholders: `{x} {y} {z} {r} {feed}`, `{peck}` for pecking and `{rpm}` in `tap_prefix`.

With `tap_each_hole = true`, tapping is written one hole at a time: a rapid over the hole, a rapid down to the clearance plane, the `tap` line (which may use `{pitch}` and `{rpm}`, such as LinuxCNC's `G33.1 Z{z} K{pitch}`), and a rapid back up.

A `[cycles]` section without `tap` refuses tapping. A post without `[cycles]` gets every cycle written out as G0 and G1 moves, and refuses to tap, since tapping needs a synchronised spindle.
