# Finished tasks

Moved out of `TODO.md` to keep it short.

## A. CAD: solid features (spec v1.0: shell, mirror, patterns, boolean combine; revolve is done)

- [x] **A1 Circular pattern** (PR #62, merged) (approved). Decision 0022 is drafted on branch `v1/circular-pattern-decision`
      (commit 17d5bf4, unpushed) and was **Accepted by the owner on 2026-11-18**: change its status line to
      Accepted (and the README row), build on that same branch, push it and open one PR for record and code. Done: `feature.circular_pattern`
      and `feature.edit_circular_pattern`; tests for a bolt circle of holes (volume, count), a partial
      angle, a pattern of a revolve, names stable under editing the original, refusals; file version +1.
- [x] **A2 Mirror** (PR #65) (approved; continue on the existing branch `v1/mirror`, where the work is already written and uncommitted in the worktree: do NOT start a new branch; check what is there, run `cargo xtask ci`, commit, push, open the PR). Decision first. Mirror an earlier extrude, hole or revolve across one of
      the sketch plane's axes or a plane of the origin. Done: command, tests (volume doubles, names
      carried as `Copy`), refusals, version +1.
- [x] **A3 Shell** (PR #75; format change, so not self-merged) (approved). Decision first (kernel call for a hollowed solid with picked faces open,
      thickness, failure messages for a thickness that is too large). Done: kernel shim + wrapper with
      tests, `Feature::Shell`, faces picked by name, command, UI face picking like chamfer, tests for a
      box shelled with one open face (volume against closed form), a thickness too large, names stable.

## B. CAD: sketcher and history (spec v1.0)

- [x] **B1 Slot** (PR #63, merged) (approved; no format change: a command that draws two lines and two arcs with the
      right constraints). Tests: the profile is closed, one region, dimensions drive it.
- [x] **B2 Trim** (PR #66; not merged: GitHub reported no ubuntu/macos/windows checks for the branch) (approved; command). Tests: trimming a line at an intersection, an arc, refusal when
      nothing intersects.
- [x] **B3 Offset** (PR #74; not merged: no CI checks reported) (approved; command using `geom`'s 2D offsets). Tests: inside and outside, arcs,
      refusal when the offset collapses.
- [x] **B4 Sketch mirror and sketch pattern** (PR #76, merged) (approved; commands that create geometry plus
      symmetric/equal constraints). Tests per command.
- [x] **B5 Timeline suppress and reorder** (PR #77; format change, not self-merged) (approved; format +1: a `suppressed` flag). Tests: a
      suppressed feature leaves the part and its names, later features that depend on it fail with the
      reason, undo, reorder refuses an order that puts a feature before its sketch or source.
- [x] **B6 Reference geometry: work planes, axes, points** (PR #78; format change, not self-merged) (approved; decision first, format +1). Sketch
      on a work plane; revolve and circular pattern about a work axis. Tests.
- [x] **B7 Projected edges into a sketch** (PR #84, merged) (approved; decision first, format +1). Project a model edge by
      its two-face name; a lost edge says so.
- [x] **B8 Splines** (PR #85; decision 0034, format 30; format change, so not self-merged). Done in this
      PR: fit-point spline entity, profile detection, kernel curve (extrude, cut, revolve), command
      `sketch.add_spline`, mirror/pattern/delete, DXF export, tests. **Still to do (new tasks, in order):**
      B8b a solver constraint for a spline end tangent (tangent to a line or arc at an end point);
      B8c drawing, showing and dragging splines in the UI (`sketch.ts`, `viewer.ts`: the UI does not draw
      them yet, and their points show as loose points).

## C. Milling operations (spec v1.0: 2D group)

- [x] **C1 Slot operation** (PR #80, by cndt-b5, stacked on #79) (approved; decision first, format +1). Slot milling for a slot-shaped pocket
      or a through slot; detection offers it. Golden files for all five posts.
- [x] **C2 Bore operation** (PR #79, by cndt-b5) (approved; decision first, format +1). Bore or circular-pocket by helical
      interpolation for holes larger than the tool library's drills; detection offers it; golden files.

## D. Platform items the spec lists for v1.0

- [x] **D1 Command palette** (PR #64, merged) (approved; UI only). Every registered command searchable by name, Ctrl/Cmd+K,
      keyboard reachable, strings through `strings.ts`. Tests: a pure function matching names, build.
- [x] **D2 Stale markers** (PR #70) (approved). Operations affected by a design edit show a stale marker until
      regenerated: the engine computes a hash of what an operation was last planned from; the UI marks it.
      Tests for the hash changing on a relevant edit and not on an irrelevant one.
- [x] **D3 Toolpath scrubbing** (PR #68; not merged: no CI checks reported) (approved; UI). Scrub the preview by operation and by move. Build + headless
      load check.
- [x] **D4 Project thumbnail** (PR #71; not merged: no CI checks reported) (approved; format +1 or an optional extra file that old builds ignore:
      decide in the record). Written on save, shown in Open.
- [x] **D5 Crash recovery snapshots** (PR #72; not merged: no CI checks reported) (approved; decision first). Periodic snapshot next to the project,
      offered on next open after a crash; atomic writes already exist. Tests with a simulated crash.
- [x] **D6 Post inheritance** (PR #69, merged) (approved; decision first). A post may `extends` a shipped base so upstream
      fixes still apply; the post editor shows the merged result. Golden tests for an extending post.
- [x] **D7 Cancellable background jobs** (PR #87, not merged: no CI checks reported; decision 0035: simulation and verification only; cancel
      and progress through `Api::job_control` and the desktop's `job_cancel`/`job_progress`).
      Left: rebuild and toolpath planning are not interruptible, and the UI has no cancel button or
      progress bar yet (`ui/src/api.ts` wrappers and a button).

## G. Refill of 2026-11-19 (safety and verification first)

- [x] **G1 Read-back compares feeds and rapids** (PR #89) (decision 0016, docs/safety.md "Known gap"). `verify`'s read-back
      today compares material removed only. Also compare, move by move, the feed rate and the rapid/feed kind of
      the read-back toolpath with the planned one; a difference is a **problem**. Done: tests where a post
      writes a wrong F, and where a cutting move is posted as G0, each fail without the code; the shipped posts
      still verify clean; `docs/safety.md` "Known gap" updated.
- [x] **G2 Vise body and floor** (PR #90; format 31; format change, so not self-merged; no UI field for `body` yet, the command sets it and the UI keeps it) (decision 0020 "Not yet"). Amend 0020 (still Accepted) so the vise has a fixed
      body and floor under the parallels, entered as one number (`body` height, default none). The simulation
      reports a tool going below the parallels onto it as a fixture problem. Done: a drill through the full stock
      into the floor is a problem, with the finding naming it; no change to setups without a vise; format +1
      only if a field is added (refuse older builds' files with the update message); setup sheet and
      `docs/safety.md` updated.
- [x] **G3 Test gaps, process-mill and sim** (PR #95: 5 sim tests, 7 process-mill tests; a pocket
      wider than its tool and a step-over above the tool are still untested) (`process-mill` has 11 tests for 3300 lines, `sim` 10 for 1100).
      Refusal paths and boundaries: tool wider than a pocket or slot, depth below the part, step-over above the
      tool, zero-length contours, a vise along `y`, a carried-stock chain of three setups. Done: at least 12
      new tests across the two crates, each failing when the code it covers is changed; `cargo xtask ci` exits 0.
- [x] **G4 Test gaps, verify and post gate** (PR pending; `crates/api/tests/post_gate.rs`; covers the read-back problem kind, not machine-limit or rapid-through-material kinds yet) (docs/safety.md gates 2 and 4). Tests through the API that: `post`
      refuses each problem kind without the override; the override is listed in the program header; an
      unverified post and machine are flagged for review; an edited or custom post is named in the header.
      Done: one test per item, each failing without the code it covers.
- [x] **G5 Pick a side by picking a face** (PR #92, not merged: no CI checks reported) (decision 0019 "Not yet"). Choose a side setup's side by clicking a
      face of the part in the 3D view; only the four quarter-turn sides, anything else says so. Done: a pure
      function mapping a face normal to a side with tests (including a tilted face refused), UI build passes,
      page loads headless with no `[[` marker, strings in `strings.ts`.
- [x] **G6 Pick an edge for projection** (PR #96, merged) (decision 0033 "Not covered here"). In the sketcher, pick a model edge in
      the 3D view to run the project-edge command; a lost edge shows its message. Done: a pure function
      from a pick to the edge's two-face name with tests, UI build passes, headless load check, strings in
      `strings.ts`.
- [x] **G7 README and docs in step with the code** (PR #93; not merged: no CI checks reported). The README status table still says Phase 1 is "done for the
      test block" and Phase 3 is "in progress: stock simulation"; list what `cndt commands` and the decisions
      0017 to 0033 now provide and what remains. Done: a table row per phase that matches the code, every
      command named in docs exists in `cndt commands`, no code change.
- [x] **G8 Spline end tangent** (PR #97; format 32; format change, so not self-merged; the UI has no button for it yet: use `sketch.constrain`) (decision 0034 "Not in this record", follow-up B8b). A solver constraint that makes a
      spline's end tangent to a line or arc at a shared end point. Done: solver tests (converges, refuses a
      conflicting or over-constrained set with a message), command `sketch.add_constraint` accepts it, file
      version +1 only if the constraint list needs a new kind (decision amended first), `cargo xtask ci` exits 0.
- [x] **G9 Splines in the sketcher UI** (PR #98, merged; draw, show, pick and drag through points; no headless browser was available, so the load check was the build only) (follow-up B8c). Draw, show, select and drag splines in `sketch.ts` and
      `viewer.ts`; their points no longer show as loose points. Done: a pure function for the spline's sampled
      polyline with tests, UI build passes, headless load check with no `[[` marker, strings in `strings.ts`.
- [x] **G10 Cancel button and progress bar** (PR #99; no headless browser was available, so the load check was the build only) (decision 0035, follow-up of D7). Wrappers for `job_cancel` and
      `job_progress` in `ui/src/api.ts`, a cancel button and a progress bar for simulation and verification.
      Done: a pure function turning progress into a label with tests, UI build passes, headless load check,
      strings in `strings.ts`.
- [x] **G11 Interruptible rebuild and toolpath planning** (decision 0035 "Left as a follow-up"). Extend the job
      control to rebuild and operation planning, checked between features and between passes. Done: a test
      cancels a planning of a pocket and gets a "cancelled" result with the document unchanged, another cancels
      a rebuild; no change to any golden file; `cargo xtask ci` exits 0.
