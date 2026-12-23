# 0073: Turning

- **Status:** Accepted (by agent: decision 0041 asks for turning; the plan delegates the choices)
- **Date:** 2026-12-23

## Context

Decision 0041 puts turning beside milling. The toolpath format, machines and program reader must not assume milling.

## Decision

- **Setup.** A setup may be a lathe's: a model axis through the origin to turn about, the bar's diameter, facing stock and the bar left behind the part before the chuck. The front is the end furthest along the axis; program Z0 is there and X is the radius.
- **Outline.** The part is seen as its largest radius at every station (0.02 mm) along the axis, from its mesh. Turning to it never cuts into flats, holes or bosses. Inside features are not turned.
- **Operations.** Face, rough (straight passes), finish (the nose's centre dropped onto the outline, so tapers and arcs are exact without `G41`), groove, part off, drill on the axis, outside thread on a round face, and drilling an off-axis face hole with a live tool and the C axis.
- **Program.** The neutral format is used, with feeds per minute at a fixed spindle speed, and new events for threading, the C axis and a live spindle.
- **Simulation.** The bar is a radius at each station. Rapids into it, moves into the chuck and cuts below the outline are problems.
- **Posts.** Lathe posts are their own small format (`posts/*-lathe.toml`): Fanuc and Haas, `G97 G98`, X a diameter, `G32` threads; live tooling only in Haas. Their read-back must give back every move, feed, tool, speed and event, or the program is refused.
- **Machine.** `layout = "lathe"`, X and Z travel.

## Options considered

- **Nose offset in the program's points (chosen).** No compensation register to get wrong; tool offsets are set to the imaginary tip.
- **G41/G42 on the lathe.** Depends on tip direction settings per tool on each control.
- **Canned cycles (G71, G76).** Shorter programs, far more control-specific, and they cannot be read back without emulating them.

## Consequences

Threads and roughing are longhand, so programs are long. No constant surface speed, internal turning or boring, back turning, or tailstock. The simulation does not know the tool holder's sides. Nothing has run on a lathe.
