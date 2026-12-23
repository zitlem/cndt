# Parity report

The work of [parity-plan.md](parity-plan.md), on the local branch `local/parity`. Nothing was pushed, merged, tagged or released. CI on GitHub has not run it; only the local checks have, on macOS. Windows and Linux were not built.

**Nothing has run on a machine. Do not run any of it on one until the checks below are done.**

## Done

| Tasks | What | Decisions |
| --- | --- | --- |
| A1-A5 | Cutter compensation, leads and entry, tabs, materials, repeated work offsets | 0058-0062 |
| B1-B5 | Polygon and ellipse, text, engraving, draft, rib | 0063-0067 |
| C1-C3 | Drawing sheets, dimensions and section, PDF/DXF/SVG | 0068, 0069 |
| D1-D3 | 3D finishing patterns, probing, Mach3 and Mach4 posts | 0070, 0071 |
| E1-E3 | Components, joints, interference | 0072 |
| F1-F6 | Lathe setups, operations, simulation, posts, live drilling | 0073 |
| G1, G2 | Wire EDM, two-axis, taper and four-axis | 0074 |
| H1-H4 | A/C indexed setups, fourth-axis wrapping, leaning-tool check, swarf and fixed lean | 0075-0077 |
| I1-I4 | Surface bodies, sheet metal, rendered view, static stress | 0078-0081 |
| J1 | README, TODO, safety and decision index brought up to date | |

The project file format went from schema 48 to 70; each step is in [decision 0009](decisions/0009-project-file-format.md). An older CNDT will say to update rather than open newer files. No new third-party dependency was added.

## Blocked

- **D3b, Okuma and Heidenhain posts.** Their dialects differ from what the post templates and the read-back assume. Writing them from memory could crash a machine. They need each control's manual and someone who has the control.

## Tested only by code

Unit tests, API tests and `cndt api` runs, unless said otherwise. **None of the new dialogs, buttons or drawing tools was clicked in the desktop app.** That covers operation settings, repeat, polygon, ellipse, text, draft, rib, the drawing and assembly panels, lathe, wire, wrap, tilt, the five-axis choices, surfaces, sheet metal and stress. Start the app and try each. Expect rough edges:

- The newest forms (surfaces, parts of sheet metal) ask for sketch and feature numbers, which the app does not show well.
- The rendered view was drawn on a test box in headless Chrome, not in the app. Its shadow is faint on the dark theme.
- The drawing PDF was rendered and looked at; the DXF files were not opened in another CAD program.

Golden files show what the posts write today. They do not show that it is right for any control.

## Changes to existing checks

A reviewer should look at these, since they touch safety code:

- The test that every golden program goes home clear of the part now skips lathe and wire files. The lathe has its own check in `crates/post/tests/lathe.rs`; wire programs have no homing to check.
- The check that Z has gone home before a table turns now allows A or C words inside `G93` wrapping and inside tool-centre-point control (`G43.4`, `G234`), where they are part of the cut.
- The read-back learned compensation, probe macros, `G93` and tool-centre-point words.
- Wrapped and five-axis setups do not go through the usual stock simulation. They have their own narrower checks ([safety.md](safety.md)), take no machine limits and are posted one at a time.

## Before trusting it, a person must

1. **Read each new post's output against its control's manual**: compensation (`G41 D`, wear only), probing (`G65 P98xx`, macros installed and probe calibrated), Mach3/4, lathe (`G97 G98`, diameter X, `G32`), live tooling, wire, `G93` wrapping, `G43.4`/`G234`.
2. **Check directions on the machine**: which way A and C turn (H1, H2, H4), the sign of a lathe's C, the side of G41.
3. **Set up and prove out**: rotary centre and tool lengths for tool-centre-point control; lathe tools set to the imaginary tip; air cuts, single block, reduced feed. Five-axis and probing programs cannot use the built-in prove-out.
4. **Measure the tools.** Collision checks use typical holder sizes until then.
5. **Check the figures**: cutting speeds and chip loads (A4), the sheet K-factor with a test bend, material strengths for stress.
6. **Know the simulation limits.** The leaning-tool check is on 0.75 mm cubes and sees neither the table, head nor vise. Lathe checks ignore the holder's sides. Wire has no cutting simulation.
7. **Treat stress results as a rough guide**, never as proof that a part is safe.

## Found along the way

- **Not fixed, also on `main`:** a slot drawn inside an outline fails to extrude ("the operation produced an invalid solid").
- **Fixed:** chamfer faces reported an inward normal.

## Main limits

No flange on a flange or corner reliefs; no editing of a surface feature; no STEP export of surfaces; no full simultaneous five-axis or tilted-work-plane codes; wrapping is engraving only; no lathe boring, constant surface speed or canned cycles; wire cuts are a single rough pass; assemblies have no mates or linked files; stress has no gravity, pressure, contact or colour plot.
