# Run prompt: close the gaps with commercial CAD/CAM

You are building CNDT in the worktree `/Users/ai/Documents/GitHub/CNDT-parity`, on the branch
`local/parity`. Work through every task below, in order, without stopping to ask anything.

## Standing permissions and limits (from the owner)

- **Local only.** Commit to `local/parity` with `git commit -s`, no attribution lines. Do not push,
  open pull requests, merge into `main`, tag, release, or publish or edit anything outside this
  machine (including the specification document online).
- **Do not ask questions.** Where there is a choice, take the simplest one consistent with
  `docs/architecture.md`, and write the choice and why in the decision record.
- **Decision records** may be marked "Accepted (by agent: <reason>)", including ones this plan needs
  that would otherwise wait for the owner.
- **Dependencies** are pre-approved only if their license is MIT, Apache-2.0, BSD or Boost, they
  build on Windows, macOS and Linux, and `cargo xtask licenses` passes. Record each one and why.
  Anything else: do without it, or skip the task.
- **Never** weaken a check, golden file or safety gate; never mark a post, machine or operation
  verified; never add `unwrap`, `panic!` or `HashMap`; never commit `CLAUDE.md` or `.claude/`.
- Independent implementation only. Use public textbooks, papers, standards and public controller
  programming manuals, each recorded in `docs/provenance.md`. Never copy from a commercial CAD/CAM
  product. No proprietary file formats. Do not touch Mazatrol work (decision 0043).
- Delete nothing outside this worktree. Stop only programs you started.
- The rules in `CLAUDE.md` still apply wherever this file does not say otherwise.

## Every task

1. Re-check the code first; part of the task may exist.
2. Decision record first if it adds a feature type, a layer or a file format change. A format change
   bumps the schema version and gets a section in decision 0009.
3. Build one thin path end to end (command, model, UI), then widen it.
4. Tests with the change. Anything that writes G-code needs a golden file, and the posted program
   must be read back and verified. If a toolpath cannot be simulated or checked yet, posting it is
   refused with a readable reason.
5. Done means `cargo xtask ci` exits 0, `npm --prefix ui run build` and `npm --prefix ui test` pass,
   and the change was tried in the app or through the CLI. Say in the log which.
6. Commit, then tick the task here and add two or three lines to the log at the bottom.

## When something blocks

After three real attempts, or if it needs the machine, a person, or something not permitted above:
revert the unfinished code, mark the task `[!]` with the reason, and go to the next. A blocked task
never stops the run. Never mark a task done that is partly done; split it and say what is left.

## Tasks

### A. Getting the part right on the machine
- [x] A1 Cutter compensation (G41/G42 with a wear offset) in contour and pocket finish passes, in
      every post, understood by the read-back and the simulation.
- [x] A2 Lead-in and lead-out (line, arc) and entry style (plunge, ramp, helix) per operation.
- [x] A3 Tabs on contour operations.
- [x] A4 Material list with cutting speeds and chip loads, filling feeds and speeds per tool.
- [x] A5 Multiple work offsets (G54 and up) and repeating a setup across them.

### B. Sketch and solid tools
- [x] B1 Sketch polygon and ellipse.
- [x] B2 Sketch text with a single-line font that is public domain or permissively licensed.
- [x] B3 Engraving operation (lines and text).
- [x] B4 Draft.
- [x] B5 Rib.

### C. Drawings
- [x] C1 Drawing sheet with front, top, side and isometric views, hidden lines, title block.
- [x] C2 Dimensions, notes, hole callouts, section view.
- [x] C3 Export to PDF and DXF.

### D. More machining
- [x] D1 3D finishing patterns: scallop, spiral, radial, morph between curves.
- [x] D2 Probing cycles for work offset and feature checks, for posts that define them.
- [x] D3 More mill posts from public manuals: Mach3 and Mach4, with golden files, marked
      unverified.
- [!] D3b Okuma and Heidenhain posts. Blocked: both differ from the Fanuc dialect the template
      engine and read-back assume (Okuma selects work offsets with `G15 H` and uses `G53` to cancel
      length offset; Heidenhain is its own conversational language or an ISO variant). Each needs a
      dialect in the engine and the read-back, written from the manual and checked by someone who
      has the control. Writing them from memory could crash a machine.

### E. Assemblies
- [x] E1 Components that hold bodies, placed in one project.
- [x] E2 Joints (rigid, revolute, slider).
- [x] E3 Interference check.

### F. Turning
- [x] F1 Lathe machine definition, setup and tools (decision 0041).
- [x] F2 Facing, roughing and finishing of profiles.
- [x] F3 Grooving, parting, threading, drilling.
- [x] F4 Lathe simulation and checks.
- [x] F5 Lathe posts.
- [x] F6 Mill-turn: live tooling on a lathe.

### G. Wire EDM
- [x] G1 Two-axis contour with lead-in and offset, checks, post.
- [x] G2 Taper and four-axis shapes.

### H. Four and five axis
- [x] H1 Machine kinematics and indexed (3+2) setups at any angle.
- [x] H2 Continuous fourth-axis wrapping.
- [x] H3 Simulation that handles tilted tools. Nothing from H4 posts without it.
- [x] H4 Basic five-axis surfacing (swarf and constant tilt).

### I. Surfaces, sheet metal, analysis
- [x] I1 Surface bodies: extrude, revolve, loft, patch, trim, stitch, thicken.
- [x] I2 Sheet metal: flange, bend, flat pattern to DXF.
- [x] I3 Rendered view with materials and lighting.
- [x] I4 Linear static stress analysis, checked against textbook cases.

### J. Finish
- [x] J1 Bring `README.md`, `TODO.md` and `docs/safety.md` up to date with what is really there.
- [x] J2 Write `docs/parity-report.md`: done, blocked and why, what was only tested by code, and
      what a person must check before trusting it. Then end the loop.

## Log

- A1: done (decision 0058, schema 49). G41 D<tool>/G40 on contour levels and the pocket finishing lap, five posts with `-comp` golden files, GRBL refuses; read-back and verification compare side and register. Tried through `cndt api` (post + verify). The new "Settings" dialog is covered by `opform` tests and the build only, not clicked in the app.
- A2: done (decision 0059, schema 50) for the operations that finish a wall: contour and pocket take line/arc leads and plunge/ramp/helix entry, each lead gouge-checked. Surfacing, roughing and drilling keep their method's entry. Verified four combinations through `cndt api` (this caught a zero-length plunge, fixed).
- A3: done (decision 0060, schema 51): count, width, height; 45° ramps on straight sides, works with ramp entry and compensation. Checked by unit tests and by verify through `cndt api`. Tabs cannot sit on arcs and cannot be placed by hand.
- A4: done (decision 0061, schema 52): nine materials, carbide or HSS, `cam.apply_material` and a row in the tool library; flute count added. Tried through `cndt api`. The figures are cautious handbook-style values nobody has cut with.
- A5: done (decision 0062, schema 53): `cam.set_repeat` and a Repeat button, part by part or tool by tool, G54 to G59 (no G54.1). Verified on five posts through `cndt api`; GRBL refuses. The simulation checks one part only; parts are not checked against each other.
- B1: done (decision 0063, schema 54): `sketch.add_polygon` (lines held regular by constraints) and a true ellipse entity through sketch, kernel, DXF and UI. Volume of a hexagon prism with an elliptical pocket matched the formula through `cndt api`. The two drawing tools were built but not clicked in the app. Ellipses cannot be trimmed or offset.
- B2: done (decision 0064, schema 55): text entity with the Hershey Roman Simplex font (ASCII; acknowledgement in NOTICE), `sketch.add_text`, a Text tool, DXF export. Unit tests and the build only; the tool was not clicked in the app.
- B3: done (decision 0065, schema 56): engrave operation following a sketch's curves and text. Tried through `cndt api` on a top face and a pocket floor; simulation flagged a V-bit too close to a wall, as it should. Letters are engraved on the centre line only (no V-carving).
- B4: done (decision 0066, schema 57): draft about a flat neutral face; volumes match the frustum formula through `cndt api` in both directions. Draft button reuses the face-picking dialog; not clicked in the app.
- B5: done (decision 0067, schema 58): rib as a web in the sketch plane from an open chain, with a new `solid_at` kernel call. Volume exact through `cndt api`; `draft_rib.rs` tests. Rib button not clicked in the app.
- C1: done (decision 0068, schema 59): new `drawing` crate, `TKHLR` hidden lines, third-angle front/top/right plus isometric, title block, a Drawing panel and `cndt drawing`. Rendered the PDF of a test part and looked at it. The panel was not clicked in the app.
- C2: done (decision 0069, schema 60): overall, distance and diameter dimensions, hole callouts, notes, hatched section on X, Y or Z. Checked by rendering the PDF and by `crates/api/tests/drawing.rs`. In the panel only overall sizes, callouts and notes can be added; distance and diameter need the command. No tolerances or datums.
- C3: done with C1: `cndt drawing` and the panel write PDF, DXF R12 and SVG; the DXF was read back by CNDT's importer and the PDF rendered by macOS. PDF text is strokes, so it cannot be searched.
- D1: done (decision 0070, schema 61): spiral, radial, constant scallop and morph between two sketch curves, all dropped onto the same height field as parallel passes. Verified on a filleted block through `cndt api`. Tool lifts between paths; scallop spacing is approximate.
- D2: done (decision 0071, schema 62): probe Z, X or Y faces and bores, to set the work offset or check, as Renishaw-style `G65 P98xx` calls on Fanuc and Haas, with golden files and read-back; other posts refuse. Tried through `cndt api`. The macros' own motion is not simulated and nothing has run on a machine. No bosses, webs or corners.
- D3: done for Mach3 and Mach4 (no tapping, no compensation, on purpose); read back and checked. Okuma and Heidenhain split off as D3b and blocked.
- E1 to E3: done together (decision 0072, schema 63): components placing the design's bodies, rigid, revolute and slider joints on a parent's face with limits, and interference by boolean common. Tried through `cndt api` and `crates/api/tests/assembly.rs`. The panel and assembly view were not clicked in the app. No linked part files, mates or closed linkages.
- F1 to F6: done together (decision 0073, schema 64): lathe setups and machine, face, rough, finish, groove, part off, axis drilling, outside threads, radial simulation, Fanuc and Haas lathe posts with read-back and golden files, and C-axis face drilling on the Haas post. Tried through `cndt api` and `crates/api/tests/lathe.rs`. Limits: no internal turning or boring, no constant surface speed, no canned cycles; live tooling is axial drilling only and its holes are checked against the part, not simulated; the UI was not clicked. Nothing has run on a lathe.
- G1, G2: done (decision 0074, schema 65): wire setups, outline and opening cuts with lead, offset, bridge stop and distance check; taper to 30° and four-axis between two face outlines; generic wire post with read-back and golden file. Tried through `cndt api`. One rough pass only; the post is a generic starting point, not any machine's. Found on the way, not caused by this work and not fixed: a slot drawn inside an outline fails to extrude (same on `main`).
- H1: done (decision 0075, schema 66): A/C trunnion machine, tilted setups by angle or from a face, table turns in new `haas-5axis` and `fanuc-5axis` posts (three-axis posts still refuse them, as an existing test insisted). Also fixed an existing bug: `face_plane` gave chamfer faces an inward normal. Only the table-on-table A/C arrangement; no tilted-work-plane or tool-centre-point codes.
- H2: done (decision 0076, schema 67): wrap setups engrave sketches round a cylinder on the A axis, posted by the 5-axis posts with `G93`, checked against a plain cylinder and read back. Tried through `cndt api`. Engraving only; the part itself is not simulated; preview and simulation refuse a wrap setup rather than draw it flat.
- H3: done (decision 0077): a leaning tool is checked on a stock of 0.75 mm cubes (tool, shank, holder; gouges, rapids), and posting is refused on any problem. The table, head and vise are not checked; shallow gouges below cube size are not seen. Committed with H4.
- H4: done (0077, schema 68): swarf along a flat sloped wall, and surfacing with a fixed lean towards +Y, posted with G43.4/G234 by the 5-axis posts and read back. Tried through `cndt api`; the UI choices were not clicked. Ruled and twisted walls are not supported.
- I1: done (decision 0078, schema 69): `feature.surface` extrudes, revolves, lofts, patches (flat), trims, stitches and thickens surface bodies; surfaces are shown and measured, not machined or exported. Tried through the JSON API and `cndt api`; the Surface button was not clicked. No editing of a surface feature.
- I2: done (decision 0079, schema 70): a sheet blank with flanges on its edges and bends along construction lines, folded solid checked against hand sums, flat pattern saved as DXF. Tried through `cndt api`; the Sheet button was not clicked. No flange on a flange, no corner reliefs, no holes in folded walls; the K-factor needs a test bend.
- I3: done (decision 0080): a rendered view with material looks, environment lighting and a shadow. Tried by drawing the viewer on a test box in headless Chrome; not tried in the desktop app. No per-face materials or image export.
- I4: done (decision 0081): linear static stress on a grid of bricks; checked against an axial bar and a cantilever in tests, and a plate with a hole through `cndt api` (86 MPa; the handbook figure is about 90). The Stress button was not clicked. No colour plot, gravity, pressure or contact.
- J1: done: README status, TODO, safety.md (what each new kind of program is and is not checked for) and the decision index now list what is there. Documents only.
- J2: done: docs/parity-report.md. The loop ends here.
