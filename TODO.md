# CNDT: what is left to finish v1.0

"Finished" here means: everything the specification lists for **v1.0** that can be built and checked
without a real machine. The first real cut and verified posts on two machines (the Phase 2 and Phase 3
exit gates) need the Mazak and a person; they are listed at the bottom and are never to be attempted
or marked done by an automated run (CLAUDE.md, safety rules).

Status marks: `[ ]` to do · `[~]` PR open, waiting for merge · `[x]` merged · `[!]` needs the owner (a
decision, a dependency or the machine); never started by the loop.

**The `local/parity` branch** holds the work of [docs/parity-plan.md](docs/parity-plan.md), committed but not
pushed or merged. What it built and what a person must check is in [docs/parity-report.md](docs/parity-report.md).

Source of the list: the specification's v1.0 columns (CAD, milling, post-processor, UI, file format)
compared with `cndt commands`, the code, and `docs/`. Re-check a line against the code before starting it.
Finished tasks are in [docs/todo-done.md](docs/todo-done.md); do not read it unless a task refers to one.

## How every task is done (the loop follows this)

1. Work in your own fresh worktree off `origin/main`, never in another session's checkout.
2. One task per iteration. New branch `loop/<task-id>-<slug>` from a fresh `origin/main`. Read `docs/architecture.md`
   and the decisions the task touches first.
3. A decision record `docs/decisions/00NN-*.md` first when the task adds a feature type or changes the
   file format (the next free number; check `origin/main` and open PRs). Unless it touches an owner-only
   area (see "Delegation" in `docs/decisions/README.md`), mark it **Accepted (by agent, with a one-line
   reason)** and build on it. If it is owner-only, mark it Proposed, move the task under `[!] Needs owner`
   and pick another. Tasks marked `[!]` get no record and no code.
4. File format changes take the next version after the highest on `origin/main` **and** in open PRs,
   add a section to `docs/decisions/0009-project-file-format.md`, and refuse older builds' files with
   the update message (see how version 22 was done).
5. Tests are part of the change. Anything that emits G-code needs a golden file. A failed feature
   explains itself; nothing panics.
6. A row in `docs/provenance.md` for every algorithm.
7. Commit with `git commit -s`, no attribution lines. Never commit `CLAUDE.md` or `.claude/`.
8. Push the branch, open a PR against `main`, mark the task `[~]` with the PR number. **Never merge**
   unless the owner has switched on self-merge (see `.claude/auto-loop.sh`); with it on, merge only
   your own PR, only after all three CI checks passed, with `gh pr merge --merge`. Never force-push.
9. Waiting for review is not a reason to stop. While a PR is open, move on to a task that does not depend
   on unmerged work. A task depends on unmerged work if it needs the code of an open PR, or if it changes
   the file format while another open PR (yours or another session's) already holds the next version.
   Take those later; prefer tasks with no format change (B1 to B4, D1, D3, E1, E3) meanwhile. Branch every
   task from `origin/main`, never from another open branch.
10. Do not touch what the other session (cndt-b5) is working on: see `gh pr list`; at the time of
   writing that is the vise, parallels, setup sheet, `crates/sim`, `crates/api/src/simulate.rs`,
   `verify.rs`, `setup_sheet.rs` and `model/cam.rs`. If a task needs one of them, mark it `[!]` with why.

**Done check for every task** (all must hold, and be quoted in the PR):
`cargo xtask ci` exits 0 · `npm --prefix ui run build` exits 0 when `ui/` changed · the task's own tests
named below exist and pass · the page still loads headless with no `[[` marker left (when `ui/` changed).

## A. CAD: solid features (spec v1.0: shell, mirror, patterns, boolean combine; revolve is done)

- [x] **A4a Several bodies** (decision 0036, slice 1). A body list and new-body extrude; single-body files stay
      byte-identical. Done: tests for two bodies, naming across an edit, file round trip; `cargo xtask ci` exits 0.
- [x] **A4b Combine** (0036, slice 2): join, cut, intersect, keep tools; an empty or split result explains itself.
- [x] **A4c A setup machines one body** (0036, slice 3); the report says which bodies are ignored.
- [x] **A4d Bodies and combine in the interface** (0036, slice 4).

## D. Platform items the spec lists for v1.0

- [x] **D8 Post script hook in Rhai** (decision 0037, which approves the dependency). Done: block rewrite works;
      each limit and each forbidden access refuses with a message; golden files unchanged; `cargo xtask licenses`
      and `ci` exit 0.
- [x] **D9 Fixtures: boxes and cylinders in a setup** (decision 0038). Done: a test per shape where a tool entering
      it blocks posting, failing without the code; setup sheet lists them; setups without fixtures byte-identical.
- [x] **D10 Installers**: turn on Tauri bundling for the three systems with OpenCascade included, built by CI on a
      tag. Signing needs the owner's certificates. Done: each artifact starts on a machine without OpenCascade.

## E. Hygiene

- [x] **E1 UI strings, the rest** (PR #113; finished at the owner's request from the saved patch of the old worktree; the load check also found and filled one `[[` marker in an `alt` attribute): the unit suffixes in `main.ts`, and the visible text in `sketch.ts` and
      `viewer.ts`, into `strings.ts`. Done: the rendered page is byte-identical before and after (headless
      DOM dump), build passes.
- [x] **E2 Spec and repo in step** (done 2026-11-30: spec status paragraph added, README status row corrected, decisions README current through 0035; repeat after later merges): after each merged task update the status paragraph of the
      specification (Claude Docs `Lggasf4Ee1ytaEG73FnpAf`, edit with the docs tools, never recreate) and
      `docs/decisions/README.md`. `CLAUDE.md` is local only: write the proposed status text to
      `.claude/claude-md-status.txt` for the owner, do not edit CLAUDE.md.
- [x] **E3 Test gaps** (PR #73; not merged: no CI checks reported): kernel (6 tests), cam-core, post refusal paths; each new test must fail without
      the code it covers.

## H. Refill of 2026-11-19 (third)

Added by the refill run. Same rules as above.

- [x] **H1 Read-back compares spindle, coolant and tool numbers** (PR #102; compared per cutting stretch, before the simulation) (docs/safety.md "Known gap"). Compare, in order, the
      spindle speed and direction, coolant state and tool number of the read-back program with the plan; a
      difference is a **problem**. Done: tests where a post writes a wrong S, a missing coolant code and a wrong T
      each fail without the code; shipped posts still verify clean; GRBL (no tool numbers) is still review-only;
      `docs/safety.md` "Known gap" updated; `cargo xtask ci` exits 0.
- [x] **H2 Post gate tests, machine limits and rapids through material** (PR #103; machine limit half done: it is a hard "machine" refusal the override does not lift, docs/safety.md corrected; the rapid-through-material half is H2b) (G4 left these two problem kinds). Through the
      API, `post` refuses a program that breaks a machine travel limit and one with a rapid through material,
      without the override, and with it lists each in the header. Done: one test per kind, each failing without
      the code it covers.
- [~] **H2b Post gate test, rapid through material** (done in two halves, because no planned program has a rapid
      into stock: the planner keeps rapids above it). A unit test in `verify.rs` checks that such a finding is a
      problem; `post_gate.rs` checks that a problem refuses the post and is listed with the override. Revisit if
      operations get user-set heights.
- [x] **H3 Test gaps, pocket and step-over** (PR #104; the step-over is the constant `POCKET_STEPOVER`, not an input, so only the pocket-narrower-than-tool half exists) (G3 left these). In `process-mill`: a pocket narrower than its tool is
      refused with the size needed; a step-over above the tool diameter is refused or clamped as the code says.
      Done: tests for both, each failing when the check is removed; `cargo xtask ci` exits 0.
- [x] **H4 Vise floor depth in the UI** (PR #105, merged; no headless browser was available, so the load check was the build only) (G2 left it). A field for the vise `body` height in the setup panel in
      `main.ts`, empty meaning none, sent through the existing command. Done: a pure function parsing the field
      (empty, number, negative refused) with tests, UI build passes, headless load check, strings in `strings.ts`.
- [x] **H5 Rings for holes over twice the largest end mill** (PR #112) (decision 0030 "Not in this slice", still Accepted). Bore
      such holes by concentric helical rings instead of refusing. Amend 0030 first. Done: tests for a hole needing
      two rings (material removed against the closed form, no uncut ring), the refusal when even rings cannot fit,
      golden files for all five posts, no change to existing goldens, `cargo xtask ci` exits 0.

## I. Refill of 2026-11-20

Added by the refill run. Same rules as above. Re-check each line against the code before starting it.

- [x] **I1 Every command refuses bad input** (PR #109; test gap; a failed command must leave the document unchanged). One test walks the
      registry (`cndt commands`) and calls each command with an empty parameter set and with a wrong-type value.
      Done: each call returns an error message, never a panic, and the document is byte-identical afterwards; the
      test fails if a command is added that panics on empty input; `cargo xtask ci` exits 0.
- [x] **I2 Spline end tangent button** (PR #110) (G8 left the UI out). A button in the sketcher to make a selected spline end
      tangent to a selected line or arc, sent through `sketch.constrain`; a refusal shows its message. Done: a pure
      function from a selection to the constraint's parameters (or a reason it cannot be one) with tests, UI build
      passes, headless load check, strings in `strings.ts`.
- [x] **I3 Mirror in the ribbon** (PR #111) (decision 0023 "a ribbon button follows"). Buttons for `feature.mirror` and
      `feature.edit_mirror` with a plane choice, the source picked in the timeline. Done: a pure function listing the
      planes offered for a feature with tests, UI build passes, headless load check, strings in `strings.ts`.
- [x] **I4 Slot, trim and offset sketch tools** (PR #110) (B1 to B3 are commands only). Tools in `sketch.ts` for
      `sketch.add_slot`, `sketch.trim` (click the piece to remove) and `sketch.offset` (distance field). Done: a pure
      function from a click to the trim's parameters with tests, UI build passes, headless load check, strings in
      `strings.ts`.
- [x] **I5 Sketch mirror and patterns in the UI** (PR #110) (B4 is commands only). Tools for `sketch.mirror`,
      `sketch.pattern_linear` and `sketch.pattern_circular` using the selection. Done: a pure function from a
      selection and a mirror line to the command's parameters, with tests and the refusal when nothing or no line is
      selected; UI build passes, headless load check, strings in `strings.ts`.
- [x] **I6 Work planes, axes and points in the UI** (PR #111) (decision 0029, B6 is commands only). Add, list and delete them in
      the timeline panel, sketch on a work plane. Done: a pure function from the form to the command's parameters
      with tests (a refused offset says why), UI build passes, headless load check, strings in `strings.ts`.
- [x] **I7 Recent projects list** (PR #111) (decision 0025 "a later addition"). Remember opened paths in per-user state and show them
      with their thumbnails in Open; a missing file is shown as missing, not an error. Done: a pure function keeping
      the last 10 distinct paths with tests, UI build passes, headless load check, strings in `strings.ts`.

## J. Refill of 2026-11-30

Added by the refill run, from the "Known gap" in `docs/safety.md`. Same rules as above.

- [x] **J1 Nothing left running** (PR #114, merged). In the posted program, whole, the spindle is stopped and the coolant off
      at every tool change, table turn and program stop and at the end; nothing after M2 or M30 counts. A difference
      is a **problem**. Done: tests where a post leaves out the final M5, or writes it after M30, each failing
      without the code; shipped posts still verify clean; `docs/safety.md` updated; `cargo xtask ci` exits 0.
- [x] **J2 Read-back compares where moves end** (PR #114, merged). A rapid to a different but harmless place is a
      **problem**. Done: a test where a post adds such a rapid, failing without the code; shipped posts still verify
      clean over the test block; `docs/safety.md` updated; `cargo xtask ci` exits 0.

## K. Refill of 2026-11-30 (second)

From the "Known gap" in `docs/safety.md`. Same rules as above.

- [x] **K1 The way home is checked** (PR #115, merged). In the posted program, G28 and G30 are incremental and to zero,
      G53 absolute and to zero, Z goes home before X or Y, and Z is home at every tool change and table turn.
      A difference is a **problem**. Done: tests for each rule with the line; an edited post returning home in
      absolute mode and one turning the table without going home each fail without the code; every golden program
      passes; `docs/safety.md` updated; `cargo xtask ci` exits 0.

## L. After v1.0, in roadmap order (decision 0039)

Asked for by the owner on 2026-11-30. One decision record per item before code. Nothing here passes an exit gate.

- [x] **L1 Thread milling** (Phase 4).
- [x] **L2 Rest machining** (Phase 4, decision 0048).
- [x] **L3 Adaptive clearing** (Phase 4, decision 0050), then **L4 trochoidal slotting** (done, decision 0049).
- [x] **L5 Siemens post** (Phase 4), unverified.
- [x] **L7 Loft** (decision 0046).
- [x] **L6 Sweep** (decision 0047).
- [x] **L8 direct edit** (Phase 4, decision 0051: press/pull and delete faces).
- [x] **L9 Turning and mill-turn** (decisions 0041, 0073): on `local/parity`, not merged. Lathe setups, core
      operations, posts, simulation, live drilling. Unverified; see `docs/parity-report.md`.
- [~] **M1 Backplot outside G-code** (decision 0042). Done: Mazak milling (PR #118), XZ and YZ arcs, a shared
      macro folder, the program line shown as the drawing is scrubbed; G31 is listed as not drawn, which is
      right. Left: rotary moves, lathe, Integrex.
- [!] **M2 Conversion between machines** (decision 0041; needs M1 and its own record).
- [!] **M3 G-code to Mazatrol, all units** (decisions 0041, 0043): needs a fresh clean-room session and files saved at
      the owner's controls.
- [x] **L10 3D milling** (Phase 6, decision 0052: parallel surfacing with a ball end mill only; no roughing, waterline or pencil passes).
- [x] **L11 Wire EDM** (Phase 7, decision 0074): rough cuts only; on `local/parity`, not merged.
- [ ] **L12 Expansion** (Phase 8). On `local/parity`: 3+2 and limited five-axis (0075-0077) and assemblies (0072).
      Left: web version, plugin API, full simultaneous five-axis.

## F. Never by the loop (need the machine or the owner)

- [!] First real cut on the Mazak HCN-5000 from CNDT G-code (Phase 2 exit gate).
- [!] Verified posts on two machines (Phase 3 exit gate); machine and post `verified = true` flags.
- [!] Trademark search before the v1.0 release (decision 0040).
- [!] Spindle and spine collisions, and travel checked against the machine's real coordinates (docs/safety.md
      "Not yet"): need the machine's measured geometry and work offsets.
- [!] Fixtures that turn with the B table: need the machine's measured table position (decision 0038).
