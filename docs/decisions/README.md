# Decision records

One short file per decision that would be expensive to reverse. A record states the context, the decision and its consequences.

## Status values

- **Accepted**: decided by the project owner, or by the agent under the delegation rules below. Build on it. A record accepted by the agent says so in its status line, with a one-line reason.
- **Proposed**: a working assumption. Confirm it before building on it.
- **Superseded**: replaced by a later record, which it links to.

## Delegation

The loop (the agent) may accept its own decisions, except these, which stay with the owner. A record that touches any of them is written as **Proposed**, its task goes under `[!] Needs owner` in TODO.md, and nothing is built on it:

- the license (decision 0001) and the no-CLA rule;
- a new dependency of any kind;
- the post script language;
- safety checks and verified status: weakening a check, golden-file test or gate, or marking an operation or post verified;
- new processes or scope: turning, wire EDM, 3D milling, anything outside the v1.0 column of the specification;
- changes to the rules in docs/architecture.md.

The owner can overturn any agent-accepted record in review; the record is then superseded.

## Index

| # | Decision | Status |
| --- | --- | --- |
| [0001](0001-license-agpl-no-cla.md) | AGPL-3.0-or-later, DCO, no CLA | Accepted |
| [0002](0002-independent-implementation.md) | Independent, feature-based implementation | Accepted |
| [0003](0003-unified-cad-cam-scope.md) | Unified CAD + CAM, multi-process scope | Accepted |
| [0004](0004-ui-stack.md) | Tauri + TypeScript + Three.js frontend | Accepted |
| [0005](0005-engine-first-architecture.md) | Engine-first layered workspace with a command engine | Accepted |
| [0006](0006-rust-core.md) | Rust for the core | Accepted |
| [0007](0007-geometry-kernel.md) | New app on OpenCascade behind a trait | Accepted |
| [0008](0008-opencascade-bridge.md) | Own C bridge to OpenCascade 7.9.3 | Accepted |
| [0009](0009-project-file-format.md) | Project file format, version 1 | Accepted |
| [0010](0010-first-user-story.md) | First user story: the CNDT test block | Accepted |
| [0011](0011-constraint-solver.md) | Sketch constraint solver adapted from CADCraft | Accepted |
| [0012](0012-stable-references.md) | Stable references through edits, the Fusion 360 way | Accepted |
| [0013](0013-phase-2-plan.md) | Phase 2 plan: programming the test block | Accepted |
| [0014](0014-cam-data-in-the-document.md) | CAM data lives in the document | Accepted |
| [0015](0015-machine-definitions.md) | Machine definitions | Accepted |
| [0016](0016-phase-3-plan.md) | Phase 3 plan: trust before the first cut | Accepted |
| [0017](0017-imported-solids.md) | Imported solids in the timeline | Accepted |
| [0018](0018-reference-meshes.md) | STL files as reference meshes | Accepted |
| [0019](0019-side-setups.md) | Setups on the part's sides | Accepted |
| [0020](0020-vise.md) | A vise per setup, checked in the simulation | Accepted |
| [0021](0021-revolve-feature.md) | Revolve as a solid feature | Accepted |
| [0022](0022-circular-pattern.md) | Circular pattern | Accepted |
| [0023](0023-mirror.md) | Mirror | Accepted |
| [0024](0024-post-inheritance.md) | Post inheritance | Accepted |
| [0025](0025-project-thumbnail.md) | Project thumbnail | Accepted |
| [0026](0026-crash-recovery.md) | Crash recovery snapshots | Accepted |
| [0027](0027-shell.md) | Shell | Accepted |
| [0028](0028-suppress-and-reorder.md) | Suppress and reorder features | Accepted |
| [0029](0029-reference-geometry.md) | Reference geometry: work planes, work axes, work points | Accepted |
| [0030](0030-bore-large-holes.md) | Holes larger than every drill are bored | Accepted |
| [0031](0031-slot-milling.md) | A slot as wide as an end mill is milled along its centreline | Accepted |
| [0032](0032-turned-setups.md) | Setups turned to any angle about the upright axis | Accepted |
| [0033](0033-projected-edges.md) | Model edges projected into a sketch, by the two faces that meet at them | Accepted |
| [0034](0034-splines.md) | Splines in sketches: fit-point curves through sketch points | Accepted |
| [0035](0035-cancellable-jobs.md) | Cancel and progress for simulation and verification | Accepted |
| [0036](0036-multiple-bodies.md) | Several bodies in one part, and combining them | Accepted |
| [0037](0037-post-script-hook.md) | Post script hooks are written in Rhai | Accepted |
| [0038](0038-fixtures.md) | Fixtures are solids placed in a setup | Accepted |
| [0039](0039-v1-scope.md) | What stays out of v1.0: turning and cloud sync | Accepted |
| [0040](0040-product-name.md) | The name stays CNDT for now | Accepted |
| [0041](0041-turning-mill-turn-and-backplot.md) | Mill, turn and mill-turn together, with backplot and conversion | Accepted |
| [0042](0042-backplot-outside-programs.md) | Backplot of outside G-code programs | Accepted |
| [0043](0043-mazatrol-format-source.md) | Where knowledge of the Mazatrol format may come from | Accepted |
| [0052](0052-3d-surfacing.md) | 3D milling, first slice: parallel surfacing | Accepted |
| [0053](0053-3d-roughing.md) | 3D roughing in parallel passes | Accepted |
| [0054](0054-waterline-and-pencil.md) | Waterline and pencil passes | Accepted |
| [0055](0055-inch-units.md) | Inches for display, entry and posting | Accepted |
| [0056](0056-macos-project-files.md) | CNDT projects in Finder | Accepted |
| [0057](0057-inch-threads-and-tools.md) | Unified threads and an inch tool library | Accepted |
| [0051](0051-direct-edit.md) | Direct edit: press/pull and delete faces | Accepted |
| [0050](0050-adaptive-clearing.md) | Adaptive clearing | Accepted |
| [0049](0049-trochoidal-slotting.md) | Trochoidal slotting | Accepted |
| [0048](0048-rest-machining.md) | Rest machining | Accepted |
| [0047](0047-sweep.md) | Sweep along a sketch path | Accepted |
| [0046](0046-loft.md) | Loft through sketch outlines | Accepted |
| [0045](0045-thread-milling.md) | Thread milling with a single-point cutter | Accepted |
| [0044](0044-design-system-in-ui.md) | Design system lives in the frontend | Accepted |
| [0058](0058-cutter-compensation.md) | Cutter compensation with a wear offset | Accepted |
| [0059](0059-leads-and-entries.md) | Lead-in, lead-out and entry styles | Accepted |
| [0060](0060-holding-tabs.md) | Holding tabs on contours | Accepted |
| [0061](0061-materials-and-cutting-data.md) | Stock materials and cutting data | Accepted |
| [0062](0062-repeating-a-setup.md) | Repeating a setup at several work offsets | Accepted |
| [0063](0063-polygon-and-ellipse.md) | Sketch polygon and ellipse | Accepted |
| [0064](0064-sketch-text.md) | Sketch text in a single-line font | Accepted |
| [0065](0065-engraving.md) | Engraving operation | Accepted |
| [0066](0066-draft.md) | Draft | Accepted |
| [0067](0067-rib.md) | Rib | Accepted |
| [0068](0068-drawings.md) | Drawing sheets | Accepted |
| [0069](0069-drawing-annotations.md) | Dimensions, notes, hole callouts and section views | Accepted |
| [0070](0070-finishing-patterns.md) | Spiral, radial, scallop and morph finishing | Accepted |
| [0071](0071-probing.md) | Probing cycles | Accepted |
| [0072](0072-assemblies.md) | Components, joints and interference | Accepted |
| [0073](0073-turning.md) | Turning | Accepted |
| [0074](0074-wire-edm.md) | Wire EDM | Accepted |
| [0075](0075-tilted-setups.md) | Indexed setups at any angle (3+2) | Accepted |
| [0076](0076-fourth-axis-wrapping.md) | Wrapping round a fourth axis | Accepted |
| [0077](0077-leaning-tool.md) | Leaning tool: simulation, swarf and tilted surfacing | Accepted |
| [0078](0078-surface-bodies.md) | Surface bodies | Accepted |
| [0079](0079-sheet-metal.md) | Sheet metal | Accepted |
| [0080](0080-rendered-view.md) | Rendered view | Accepted |
| [0081](0081-static-stress.md) | Linear static stress analysis | Accepted |

## Open decisions

None at present.

## Adding a record

Copy [template.md](template.md), take the next number, and add it to the index.
