# Safety

CNDT produces programs that move real machines. Wrong output can break tools, wreck machines and injure people. Output safety is a release gate, not a best effort.

## For users

- Do not run output from a preview release on a machine.
- Always simulate and review a program before running it.
- Prove out new programs carefully: reduced feed, single block, hand on feed hold.
- Check which post you used. A post marked **unverified** has never been run on a real controller by the project.
- The software has no warranty. You are responsible for what your machine does.

## Gates

1. No operation type is marked production-ready until it has cut a test part on a real machine.
2. No post is marked verified until its output has run on that controller. The record names the machine, the controller, the date and the person.
3. A change that alters any golden G-code file needs explicit review of every difference.
4. Posting with unresolved verification errors needs an explicit user override. The override is recorded in the program header.
5. Every program header states the post name, post version, application version and verification status.
6. Preview releases show a not-for-production notice in the app and in every posted program.

## Verification before posting

Each setup produces a report covering:

- gouges against the target model
- collisions of tool, shank and holder with stock and fixtures
- rapid moves through material
- moves outside the machine's travel limits

What is checked today (decisions 0015 and 0016): rapid moves through material, shanks rubbing above the flutes and holders hitting the stock, and gouges against the exact part, from a stock simulation of each setup; material left; the machine's spindle speed, tool numbers, rigid tapping, rotary steps and the program's extent against its travel; and whether the post accepts the program. Shank and holder checks use each tool's measured assembly, or typical sizes for its kind until it is measured, which the report flags for review. A vise, when a setup has one (decision 0020): any part of the tool coming down onto its jaws, or below the stock onto the 4 mm parallels under its clamped faces, is a problem; so is going below the stock into the vise's floor, when the setup gives its depth (`body`). Clamps and plates entered as fixtures (decision 0038), boxes and upright cylinders, are checked against their true outlines in every setup that lists them; fixtures that were not entered are not checked. Not yet: spindle collisions, and travel against the machine's actual coordinates.

`post` verifies first. Rapids through material and a program that does not cut what was planned are **problems**: the program is refused unless the user overrides them, and the override is listed in the program header (gate 4). A broken machine limit is stricter: `post` refuses it with a "machine" error and the override does not lift it. Gouges, material left, notes and unverified definitions are listed for **review** and do not block. The app saves the report as `<program>.report.txt` beside the G-code.

## Prove-out

`post` with `prove_out` (the app's PROVE-OUT setting, or `cndt post --prove-out <mm>`) writes the same program with every Z and R word raised by that distance, so the machine runs every move, tool change and cycle in the air above the part. The header says `PROVE-OUT: ... THIS PROGRAM CUTS AIR` and the app names the file `-air-cut-<mm>`. Moves in machine coordinates (G53, G30) are not part coordinates and are not raised; peck and tap values are relative and stay the same.

- The real program is verified as usual; the air cut is checked against the machine's travel too.
- A lift too small to clear the stock (the lowest point within 5 mm of the stock top) is refused, saying how far is enough.
- It shows the motion, the order and the tool changes. It does not check the work offset or the tool lengths: if those are wrong by more than the lift, the air cut hits the part too. Check them first.

## Other kinds of program

The stock simulation above is for milling with an upright tool. Other work is checked more narrowly, and each check has limits to know before trusting it. None of it has run on a machine. Posting is refused on any problem, and these cannot be overridden where the program says so.

| Work | What is checked | Not checked |
| --- | --- | --- |
| Lathe (decision 0073) | The bar as a radius along its length: rapids into it, moves into the chuck, cuts below the part's outline; every move, feed, tool, speed and event read back | The holder's sides, the turret, the tailstock |
| Live tooling on a lathe | Read back with the lathe program | Cutting by the live tool beyond its position |
| Wire (0074) | Every lower-path point stays off the outline by the offset, on the waste side; read back | The upper path against the part; slugs; flushing |
| Wrapped, fourth axis (0076) | The flat path against a plain cylinder; read back | What the part itself does to the cylinder; the chuck and tailstock |
| Leaning tool (0077) | Tool, shank and holder on a stock of 0.75 mm cubes (coarser on large parts): gouges, rapids; read back | Gouges smaller than the cubes; the table, head and vise; the rotary centre and tool lengths |
| Probing (0071) | Approaches against stock; calls read back | The macros' own motion, and the probe's calibration |

A rendered view and the stress analysis (0081) are design aids, not checks. The stress figures are rough and are not for anything that can hurt someone.

## Posted G-code is read back

Simulating the internal toolpath alone would let a post bug through: the plan is right, the G-code is not. So `verify` (and therefore `post`) posts each setup, reads the G-code back into a toolpath (`cndt_post::read_back`), simulates it on exactly the same stock, and compares the stock both leave, cell by cell. A difference over 0.01 mm is a **problem**: the G-code does not cut what was planned. The report says "Posted G-code read back and simulated: it cuts what was planned" for each setup that passed.

The same read-back draws the posted program in the 3D view (Milling ribbon → Draw → Posted G-code, or the `posted_preview` call), so the motion can be looked at as the machine will run it before an air cut.

The reader reads what the shipped posts write: G0 to G3 with I and J, canned cycles with G98 (G81, G82, G83, G84, G84.2, G85), LinuxCNC's G33.1, homing (G28, G30, G53), work offsets, tool changes with T and M6 (or, for a post without them such as GRBL, its request to load a tool in a comment followed by `M0`; a request with a digit written against the tool number is not read), spindle, coolant and table turns. It never guesses. A program it cannot read (an arc by radius, an incremental move, G99, a cut before any tool number) is listed for **review** as not read back, with the line and the reason. A post without canned cycles is compared with the plan's cycles written out as plain moves.

## Cutter compensation

A compensated program (decision 0058) keeps the tool-centre path and needs the control's D (or diameter) value for the tool to hold **wear only**, 0 for a new tool. The header says so. A register holding the tool's radius would move the tool a second radius off the path. The simulation shows the nominal size and does not model a wear value; compensation has not been proven on any control.

## Known gap

The read-back compares material removed and, in order, the kind (rapid, cutting move, drilling cycle) and the feed rate of every move of the posted G-code with the plan's. It also compares the machine state each cutting stretch runs in: tool number, spindle speed and direction, coolant, and cutter compensation side and register. A wrong `F`, a cutting move posted as a rapid, a wrong `S`, a missing coolant code or a wrong `T` is a problem. It also compares, within 0.01 mm and in order, where every move ends, so a rapid to a different but harmless place is a problem too; left out are heights the reader cannot know (after homing, before Z is set) and straight-move positions on the axis of a drilled, reamed or tapped hole, where posts position differently around a cycle. Every arc must also turn the same way about the same centre (within 0.01 mm), including a full circle in air. In the program as posted, whole, with its handovers between setups, the spindle must be stopped and the coolant off at every tool change, table turn and program stop and at the end (nothing after M2 or M30 counts); otherwise it is a problem. The posted program's way home is checked on its words, whether or not it can be read back: `G28` and `G30` must be incremental (`G91`) and to zero, `G53` absolute and to machine zero, Z must go home in an earlier block than X or Y, and Z must have gone home since the last programmed move at every tool change (`M6`) and table turn; otherwise it is a problem. This is stricter than some controls need: a post that relies on `M6` to retract by itself is refused unless overridden. Not compared yet: positions on a hole's axis, and the order of X and Y among the moves in machine coordinates (G53, G28, G30) once Z is home, or whether machine zero in X and Y is clear of the fixture; the golden-file tests and verified posts cover these. The check that Z has gone home before a tool change looks for `M6`, so it does not apply to a hand tool change such as GRBL's. A post that cannot be read back is flagged for review, not passed.

## Rules for contributors

- Never weaken a verification check, tolerance or test to make something pass.
- Anything that emits G-code has a golden-file test. Regenerate golden files only with `CNDT_UPDATE_GOLDEN=1 cargo test -p cndt-post`, and only after reviewing every changed line.
- Defaults must be conservative. When a value is unknown, choose the safer one or refuse.
- A toolpath generator that cannot produce a safe result fails with a reason. It never emits a partial or best-guess path.
- Report a suspected unsafe-output bug as high priority, with the part, the post and the program.
