// SPDX-License-Identifier: AGPL-3.0-or-later
//! Pockets: plain, adaptive, trochoidal and rest.

use super::*;

/// Sideways step between pocket loops, as a fraction of the cutter.
pub(super) const POCKET_STEPOVER: f64 = 0.4;
/// Depth per pocket level, as a fraction of the cutter.
pub(super) const POCKET_DEPTH_PER_PASS: f64 = 0.5;
/// Ramp angle into a pocket.
pub(super) const RAMP_DEGREES: f64 = 3.0;

/// A flat face's outline offset inwards by `distance`, in program
/// coordinates, anticlockwise (climb milling inside a pocket), starting at
/// the middle of its longest straight side if it has one.
/// Whether a floor is open to the spindle: at each sample point (program
/// coordinates), the first material met coming down is the floor itself.
/// A wall inside the part that faces this side (a pocket's wall, seen from
/// the side) is covered, and pocketing it would cut through the part.
pub(super) fn floor_open(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    samples: &[Point3],
    depth: f64,
) -> Result<(), CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let every = samples.len().div_ceil(200).max(1);
    let model: Vec<[f64; 2]> = samples
        .iter()
        .step_by(every)
        .map(|p| {
            let m = setup.model_point(Point3::new(p.x, p.y, -depth));
            [m.x, m.y]
        })
        .collect();
    let hits = kernel
        .heights(body, &model, setup.facing() > 0.0)
        .map_err(|e| bad(e.to_string()))?;
    for (hit, [x, y]) in hits.iter().zip(&model) {
        if let Some(z) = hit {
            let above = setup.program_point(Point3::new(*x, *y, *z)).z;
            if above > -depth + 0.01 {
                return Err(bad(format!(
                    "the pocket's floor is covered by material {:.3} mm above it; \
                     it cannot be reached from this side",
                    above + depth
                )));
            }
        }
    }
    Ok(())
}

/// Refuses a floor with material standing on it: the pocket's paths are
/// made from its outer boundary alone and would cut straight through. Each
/// inner boundary is looked at just inside itself: material there above the
/// floor is an island, none is a hole going down.
pub(super) fn no_island(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    face: u32,
    depth: f64,
) -> Result<(), CamError> {
    // Growing the face moves its outer loop out and shrinks its holes.
    let loops = kernel
        .face_loops(body, face, ISLAND_PROBE)
        .map_err(|e| CamError::Contour(e.to_string()))?;
    let points = |l: &[cndt_kernel::OutlineSegment]| -> Vec<Point3> {
        l.iter()
            .map(|s| match s {
                cndt_kernel::OutlineSegment::Line { start, .. }
                | cndt_kernel::OutlineSegment::Arc { start, .. } => setup.program_point(*start),
            })
            .collect()
    };
    // The outer loop is the one whose box is largest.
    let area = |l: &Vec<Point3>| {
        let span = |f: fn(&Point3) -> f64| {
            let (lo, hi) = l
                .iter()
                .map(f)
                .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            hi - lo
        };
        span(|p| p.x) * span(|p| p.y) + span(|p| p.x) + span(|p| p.y)
    };
    let mut loops: Vec<Vec<Point3>> = loops.iter().map(|l| points(l)).collect();
    loops.sort_by(|a, b| area(b).total_cmp(&area(a)));
    for inner in loops.iter().skip(1) {
        floor_open(kernel, body, setup, inner, depth).map_err(|_| {
            CamError::Contour(String::from(
                "an island stands on the pocket's floor, and pocketing round one is not \
                 supported yet",
            ))
        })?;
    }
    Ok(())
}

pub(super) fn inner_loop(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    face: u32,
    distance: f64,
) -> Option<Vec<Piece>> {
    let outline = kernel.face_outline(body, face, -distance).ok()?;
    let flip = setup.side == Side::Bottom;
    let mut path: Vec<Piece> = outline
        .into_iter()
        .map(|s| match s {
            cndt_kernel::OutlineSegment::Line { start, end } => Piece::Line {
                start: setup.program_point(start),
                end: setup.program_point(end),
            },
            cndt_kernel::OutlineSegment::Arc {
                start,
                end,
                center,
                ccw,
            } => Piece::Arc {
                start: setup.program_point(start),
                end: setup.program_point(end),
                center: setup.program_point(center),
                ccw: ccw != flip,
            },
        })
        .collect();
    let samples: Vec<Point3> = path.iter().flat_map(Piece::samples).collect();
    let n = samples.len();
    let area: f64 = (0..n)
        .filter_map(|i| Some((samples.get(i)?, samples.get((i + 1) % n)?)))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum::<f64>();
    if area < 0.0 {
        path = path.into_iter().rev().map(Piece::reversed).collect();
    }
    let longest = path
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match *p {
            Piece::Line { start, end } => Some((i, (end.x - start.x).hypot(end.y - start.y))),
            Piece::Arc { .. } => None,
        })
        .max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, length)) = longest
        && length > 1e-6
    {
        path.rotate_left(i);
        if let Some(Piece::Line { start, end }) = path.first().copied() {
            let mid = Point3::new(
                round3((start.x + end.x) / 2.0),
                round3((start.y + end.y) / 2.0),
                start.z,
            );
            path.remove(0);
            path.insert(0, Piece::Line { start: mid, end });
            path.push(Piece::Line { start, end: mid });
        }
    }
    Some(path)
}

/// Clears a pocket: offset loops from the middle outwards, the last one a
/// cutter radius from the wall, in levels of half the cutter. Each level is
/// entered by a 3° ramp along the innermost loop, never by plunging.
/// How a pocket is cut, beyond its floor.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct PocketOptions {
    /// The tool; by default the largest end mill that fits.
    pub(super) tool: Option<u32>,
    /// Left on the walls for one finishing lap, in millimetres.
    pub(super) finish: f64,
    /// How high the unfaced stock stands above Z0, if nothing faced it.
    pub(super) raw_top: Option<f64>,
    /// For rest machining: the diameter of the end mill that cleared the
    /// pocket before (decision 0048).
    pub(super) after: Option<f64>,
    /// Trochoidal slotting, with each circle's advance if given (decision
    /// 0049).
    pub(super) trochoidal: Option<Option<f64>>,
    /// Adaptive clearing, with the width to take if given (decision 0050).
    pub(super) adaptive: Option<Option<f64>>,
    /// Wear compensation on the finishing lap (decision 0058).
    pub(super) compensation: bool,
    /// Leads and the way down (decision 0059).
    pub(super) approach: Approach,
}

/// Default width adaptive clearing takes, as a fraction of the cutter, and
/// the most that may be asked for.
pub(super) const ADAPTIVE_STEP: f64 = 0.15;
pub(super) const ADAPTIVE_STEP_MOST: f64 = 0.3;
/// The most of a pocket adaptive clearing may leave for the lap round the
/// wall, and the most that may stay standing after it.
pub(super) const ADAPTIVE_LEFT: f64 = 0.02;
pub(super) const ADAPTIVE_UNREACHED: f64 = 0.002;
/// Spacing of the points standing for an arc of the wall's path.
pub(super) const ADAPTIVE_ARC_SPACING: f64 = 0.2;

/// Clears a pocket adaptively (decision 0050): a helix, then runs that hold
/// the width taken near `engagement`, then one lap round the wall, at each
/// level of at most one diameter.
#[allow(clippy::too_many_arguments)]
pub(super) fn adaptive_op(
    number: u32,
    cutter: &Tool,
    rebuilt_body: &cndt_kernel::Body,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    face: u32,
    engagement: f64,
    depth: f64,
    raw_top: Option<f64>,
) -> Result<Operation, CamError> {
    let bad = |reason: &str| CamError::Contour(reason.to_owned());
    let r = cutter.diameter / 2.0;
    let wall = inner_loop(kernel, rebuilt_body, setup, face, r)
        .ok_or_else(|| bad("the cutter does not fit the pocket"))?;
    // The wall's path as a polygon, and where each of its pieces starts.
    let mut polygon = Vec::new();
    let mut starts = Vec::new();
    for piece in &wall {
        starts.push(polygon.len());
        let n = match piece {
            Piece::Line { .. } => 1,
            Piece::Arc { .. } => {
                (piece_length(piece) / ADAPTIVE_ARC_SPACING).ceil().max(8.0) as usize
            }
        };
        for k in 0..n {
            let p = piece.point_at(k as f64 / n as f64);
            // Rounded, so the last bits of a platform's sine cannot move
            // a wall across a grid point.
            polygon.push([round3(p.x), round3(p.y)]);
        }
    }
    let plan = adaptive::plan(&polygon, r, engagement).map_err(bad)?;
    if plan.left > ADAPTIVE_LEFT || plan.unreached > ADAPTIVE_UNREACHED {
        return Err(bad(
            "adaptive clearing cannot reach all of this pocket with this cutter: \
             pocket it the plain way",
        ));
    }
    // The lap starts where the cutter can be fed straight down.
    let first = starts
        .iter()
        .position(|&i| plan.clear.get(i) == Some(&true))
        .ok_or_else(|| bad("the lap round the wall has nowhere clear to start"))?;
    let [cx, cy] = plan.center;
    let samples: Vec<Point3> = plan
        .runs
        .iter()
        .flatten()
        .chain([&plan.center])
        .map(|p| Point3::new(p[0], p[1], 0.0))
        .collect();
    floor_open(kernel, rebuilt_body, setup, &samples, depth)?;
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let passes = ((depth / (cutter.diameter * TROCHOID_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let ramp_feed = cutter.feed / 2.0;
    let at = |x: f64, y: f64, z: f64| Point3::new(round3(x), round3(y), round3(z));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    let half = |x: f64, z: f64, feed: f64| {
        Step::Move(Move::Arc {
            to: at(x, cy, z),
            center: at(cx, cy, z),
            direction: ArcDirection::CounterClockwise,
            feed,
        })
    };
    let (east, west) = (cx + plan.radius, cx - plan.radius);
    let per_turn = std::f64::consts::TAU * plan.radius * RAMP_DEGREES.to_radians().tan();
    let mut above = top;
    for k in 1..=passes {
        let z = -depth * k as f64 / passes as f64;
        steps.push(Step::Move(Move::Rapid {
            to: at(east, cy, safe),
        }));
        steps.push(Step::Move(Move::Rapid {
            to: at(east, cy, top + 0.5),
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(east, cy, above),
            feed: ramp_feed,
        }));
        let turns = ((above - z) / per_turn).ceil().max(1.0) as usize;
        let drop = (above - z) / turns as f64;
        for t in 0..turns {
            let from = above - drop * t as f64;
            steps.push(half(west, from - drop / 2.0, ramp_feed));
            steps.push(half(east, from - drop, ramp_feed));
        }
        steps.push(half(west, z, cutter.feed));
        steps.push(half(east, z, cutter.feed));
        for (i, run) in plan.runs.iter().enumerate() {
            let Some(&[x, y]) = run.first() else { continue };
            // The first run goes on from the helix; the rest are reached
            // over the top and fed down in cleared space.
            if i > 0 || (x - east).hypot(y - cy) > 1e-6 {
                steps.push(Step::Move(Move::Rapid { to: at(x, y, safe) }));
                steps.push(Step::Move(Move::Rapid {
                    to: at(x, y, top + 0.5),
                }));
                steps.push(Step::Move(Move::Linear {
                    to: at(x, y, z),
                    feed: ramp_feed,
                }));
            }
            for &[x, y] in run.iter().skip(1) {
                steps.push(Step::Move(Move::Linear {
                    to: at(x, y, z),
                    feed: cutter.feed,
                }));
            }
            let end = run.last().copied().unwrap_or([x, y]);
            steps.push(Step::Move(Move::Rapid {
                to: at(end[0], end[1], safe),
            }));
        }
        if let Some(start) = wall.get(first).map(|p| p.point_at(0.0)) {
            steps.push(Step::Move(Move::Rapid {
                to: at(start.x, start.y, safe),
            }));
            steps.push(Step::Move(Move::Rapid {
                to: at(start.x, start.y, top + 0.5),
            }));
            steps.push(Step::Move(Move::Linear {
                to: at(start.x, start.y, z),
                feed: ramp_feed,
            }));
            for piece in wall.iter().cycle().skip(first).take(wall.len()) {
                steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
            }
            steps.push(Step::Move(Move::Rapid {
                to: at(start.x, start.y, safe),
            }));
        }
        above = z;
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Adaptive pocket {} mm deep", round3(depth)),
        steps,
    })
}

/// Default advance of a trochoidal circle, as a fraction of the cutter.
pub(super) const TROCHOID_STEP: f64 = 0.1;
/// Depth per trochoidal level, as a fraction of the cutter.
pub(super) const TROCHOID_DEPTH_PER_PASS: f64 = 1.0;
/// The least room between a trochoidal cutter and each slot's width.
pub(super) const TROCHOID_CLEARANCE: f64 = 0.2;

/// Clears a slot wider than the cutter from the end `a` to the end `b` by
/// full circles that advance along it, each level entered by a 3° helix in
/// the round end (decision 0049). The cutter is at least half the slot's
/// width, so neither the helix nor a circle leaves a core.
#[allow(clippy::too_many_arguments)]
pub(super) fn trochoid_op(
    number: u32,
    cutter: &Tool,
    setup: &Setup,
    a: Point3,
    b: Point3,
    width: f64,
    step: f64,
    depth: f64,
    raw_top: Option<f64>,
) -> Operation {
    let length = (b.x - a.x).hypot(b.y - a.y);
    let (ux, uy) = ((b.x - a.x) / length, (b.y - a.y) / length);
    let radius = width / 2.0 - cutter.diameter / 2.0;
    // The points of a circle about the centre `d` along the slot: to the
    // right of travel, and to the left.
    let side = |d: f64, turn: f64, z: f64| {
        Point3::new(
            round3(a.x + ux * d + uy * radius * turn),
            round3(a.y + uy * d - ux * radius * turn),
            round3(z),
        )
    };
    let centre =
        |d: f64, z: f64| Point3::new(round3(a.x + ux * d), round3(a.y + uy * d), round3(z));
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let passes = ((depth / (cutter.diameter * TROCHOID_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let advances = (length / step).ceil().max(1.0) as usize;
    let ramp_feed = cutter.feed / 2.0;
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    // Half a turn anticlockwise (climb milling inside the slot).
    let half = |to: Point3, d: f64, z: f64, feed: f64| {
        Step::Move(Move::Arc {
            to,
            center: centre(d, z),
            direction: ArcDirection::CounterClockwise,
            feed,
        })
    };
    let mut above = top;
    for k in 1..=passes {
        let z = -depth * k as f64 / passes as f64;
        let entry = side(0.0, 1.0, safe);
        steps.push(Step::Move(Move::Rapid { to: entry }));
        steps.push(Step::Move(Move::Rapid {
            to: side(0.0, 1.0, top + 0.5),
        }));
        steps.push(Step::Move(Move::Linear {
            to: side(0.0, 1.0, above),
            feed: ramp_feed,
        }));
        let per_turn = std::f64::consts::TAU * radius * RAMP_DEGREES.to_radians().tan();
        let turns = ((above - z) / per_turn).ceil().max(1.0) as usize;
        let drop = (above - z) / turns as f64;
        for t in 0..turns {
            let from = above - drop * t as f64;
            steps.push(half(
                side(0.0, -1.0, from - drop / 2.0),
                0.0,
                from - drop / 2.0,
                ramp_feed,
            ));
            steps.push(half(
                side(0.0, 1.0, from - drop),
                0.0,
                from - drop,
                ramp_feed,
            ));
        }
        // One flat circle clears what the helix left, then advance.
        for i in 0..=advances {
            let d = length * i as f64 / advances as f64;
            if i > 0 {
                steps.push(Step::Move(Move::Linear {
                    to: side(d, 1.0, z),
                    feed: cutter.feed,
                }));
            }
            steps.push(half(side(d, -1.0, z), d, z, cutter.feed));
            steps.push(half(side(d, 1.0, z), d, z, cutter.feed));
        }
        steps.push(Step::Move(Move::Rapid {
            to: side(length, 1.0, safe),
        }));
        above = z;
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: format!("Trochoidal slot {} mm", round3(width)),
        steps,
    }
}

/// How far the rest cutter may reach past the cleared area before a stretch
/// of its path counts as cutting something.
pub(super) const REST_TOLERANCE: f64 = 0.01;
/// Spacing of the points at which a path is tested for rest material.
pub(super) const REST_SAMPLE: f64 = 0.05;

/// The stretches of the closed path `path` where a cutter reaches material
/// left by a larger one whose centre ran along `core` and inside it: those
/// further than `limit` from `core`. `None` if that is the whole path, which
/// then has no point where the cutter can start in cleared space.
pub(super) fn rest_chains(path: &[Piece], core: &[Piece], limit: f64) -> Option<Vec<Vec<Piece>>> {
    let kept = |p: Point3| {
        core.iter()
            .map(|c| c.distance(p))
            .fold(f64::INFINITY, f64::min)
            > limit
    };
    let mut chains: Vec<Vec<Piece>> = Vec::new();
    // Whether the last chain runs on into the next stretch.
    let mut open = false;
    let mut whole = true;
    let starts_kept = path.first().is_some_and(|p| kept(p.point_at(0.0)));
    for piece in path {
        let n = (piece_length(piece) / REST_SAMPLE).ceil().max(1.0) as usize;
        let at = |k: usize| k as f64 / n as f64;
        // Where between two samples the answer changes.
        let change = |mut a: f64, mut b: f64, was: bool| {
            for _ in 0..30 {
                let m = (a + b) / 2.0;
                if kept(piece.point_at(m)) == was {
                    a = m;
                } else {
                    b = m;
                }
            }
            (a + b) / 2.0
        };
        let mut was = kept(piece.point_at(0.0));
        let mut from = 0.0;
        let mut push = |a: f64, b: f64, open: &mut bool| {
            if b - a > 1e-9 {
                let stretch = piece.stretch(a, b);
                match chains.last_mut() {
                    Some(chain) if *open => chain.push(stretch),
                    _ => chains.push(vec![stretch]),
                }
                *open = true;
            }
        };
        for k in 1..=n {
            let now = kept(piece.point_at(at(k)));
            if now != was {
                let t = change(at(k - 1), at(k), was);
                if was {
                    push(from, t, &mut open);
                    open = false;
                } else {
                    from = t;
                }
                was = now;
                whole = false;
            }
            whole &= now;
        }
        if was {
            push(from, 1.0, &mut open);
        } else {
            open = false;
            whole = false;
        }
    }
    if whole && starts_kept {
        return None;
    }
    // A chain across the path's start was found in two halves.
    if starts_kept
        && open
        && chains.len() > 1
        && let Some(mut last) = chains.pop()
        && let Some(first) = chains.first_mut()
    {
        last.append(first);
        *first = last;
    }
    Some(chains)
}

/// Cuts what the previous cutter left: the stretches of the small cutter's
/// offset loops that reach past what that one cleared, innermost first. Each
/// starts where the small cutter lies wholly in cleared space, so it is fed
/// straight down there (decision 0048).
#[allow(clippy::too_many_arguments)]
pub(super) fn rest_op(
    number: u32,
    cutter: &Tool,
    previous: f64,
    rebuilt_body: &cndt_kernel::Body,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    face: u32,
    depth: f64,
    raw_top: Option<f64>,
) -> Result<Operation, CamError> {
    let bad = |reason: &str| CamError::Contour(reason.to_owned());
    let (r, big) = (cutter.diameter / 2.0, previous / 2.0);
    let core = inner_loop(kernel, rebuilt_body, setup, face, big)
        .ok_or_else(|| bad("rest machining needs the previous cutter's path to be one loop"))?;
    if inner_loop(kernel, rebuilt_body, setup, face, r).is_none() {
        return Err(bad("the rest cutter does not fit the pocket"));
    }
    let limit = big - r + REST_TOLERANCE;
    let mut offsets = Vec::new();
    let mut offset = r;
    while offset < big - REST_TOLERANCE && offsets.len() <= 500 {
        offsets.push(offset);
        offset += cutter.diameter * POCKET_STEPOVER;
    }
    let mut chains = Vec::new();
    for offset in offsets.into_iter().rev() {
        // An offset that splits the outline gives no loop: the ones nearer
        // the wall still follow it.
        let Some(path) = inner_loop(kernel, rebuilt_body, setup, face, offset) else {
            continue;
        };
        chains.extend(rest_chains(&path, &core, limit).ok_or_else(|| {
            bad("the previous cutter cleared nothing beside one of the loops: pocket it instead")
        })?);
    }
    if chains.is_empty() {
        return Err(bad("the previous cutter leaves nothing this one can reach"));
    }
    let samples: Vec<Point3> = chains
        .iter()
        .flatten()
        .map(|piece| piece.point_at(0.5))
        .collect();
    floor_open(kernel, rebuilt_body, setup, &samples, depth)?;
    // A narrow spot is cut full width, so take a slot's depth per pass.
    let passes = ((depth / (cutter.diameter * POCKET_DEPTH_PER_PASS / 2.0)).ceil() as usize).max(1);
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let ramp_feed = cutter.feed / 2.0;
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for chain in &chains {
        let Some(start) = chain.first().map(|p| p.point_at(0.0)) else {
            continue;
        };
        let at = |z: f64| Point3::new(round3(start.x), round3(start.y), round3(z));
        steps.push(Step::Move(Move::Rapid { to: at(safe) }));
        steps.push(Step::Move(Move::Rapid { to: at(top + 0.5) }));
        for k in 1..=passes {
            let z = round3(-depth * k as f64 / passes as f64);
            if k > 1 {
                steps.push(Step::Move(Move::Rapid { to: at(top + 0.5) }));
            }
            steps.push(Step::Move(Move::Linear {
                to: at(z),
                feed: ramp_feed,
            }));
            for piece in chain {
                steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
            }
            let end = chain.last().map_or(start, |p| p.point_at(1.0));
            steps.push(Step::Move(Move::Rapid {
                to: Point3::new(round3(end.x), round3(end.y), safe),
            }));
        }
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Rest pocket {} mm deep", round3(depth)),
        steps,
    })
}

pub(super) fn pocket(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    floor: &str,
    options: PocketOptions,
) -> Result<Operation, CamError> {
    let PocketOptions {
        tool,
        finish,
        raw_top,
        after,
        trochoidal,
        adaptive,
        compensation,
        approach,
    } = options;
    let bad = |reason: String| CamError::Contour(reason);
    if !(finish.is_finite() && finish >= 0.0) {
        return Err(bad(format!(
            "the finishing allowance must be zero or more, not {finish}"
        )));
    }
    if compensation && finish < COMPENSATION_LEAD {
        return Err(bad(format!(
            "cutter compensation works on the finishing lap: set a finishing allowance of at \
             least {COMPENSATION_LEAD} mm"
        )));
    }
    let lead_size = approach.size()?;
    if finish <= 0.0 && (!approach.lead.is_line() || lead_size.is_some()) {
        return Err(bad(String::from(
            "a pocket's leads are on its finishing lap: set a finishing allowance",
        )));
    }
    if !approach.is_default() && (trochoidal.is_some() || adaptive.is_some() || after.is_some()) {
        return Err(bad(String::from(
            "trochoidal, adaptive and rest pockets choose their own leads and entry",
        )));
    }
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let index = unique_face(rebuilt, floor)?;
    let (point, normal) = kernel
        .face_plane(body, index)
        .map_err(|e| bad(e.to_string()))?;
    if (normal[2] - setup.facing()).abs() > 1e-9 {
        return Err(bad(String::from(
            "the pocket's floor does not face the spindle in this setup",
        )));
    }
    let depth = -setup.program_point(point).z;
    if depth.is_nan() || depth <= 1e-6 {
        return Err(bad(String::from("the pocket's floor is not below Z0")));
    }
    no_island(kernel, body, setup, index, depth)?;
    if adaptive.is_some() && (trochoidal.is_some() || after.is_some()) {
        return Err(bad(String::from(
            "a pocket is adaptive, trochoidal or rest machining, one of them",
        )));
    }
    if let Some(step) = trochoidal {
        if finish > 0.0 || after.is_some() {
            return Err(bad(String::from(
                "trochoidal slotting takes no finishing allowance and no rest machining",
            )));
        }
        let Some((a, b, width)) = slot_centreline(kernel, body, setup, index) else {
            return Err(bad(String::from(
                "trochoidal slotting needs a slot: two straight sides with round ends",
            )));
        };
        let fits = |t: &Tool| {
            t.kind == ToolKind::EndMill
                && t.diameter >= width / 2.0 - 1e-9
                && t.diameter <= width - TROCHOID_CLEARANCE
        };
        let chosen = match tool {
            Some(n) => library.tools.get(&n).filter(|t| fits(t)).map(|t| (n, t)),
            None => library
                .tools
                .iter()
                .filter(|(_, t)| fits(t))
                .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
                .map(|(n, t)| (*n, t)),
        };
        let Some((number, cutter)) = chosen else {
            return Err(bad(format!(
                "trochoidal slotting a {width} mm slot needs an end mill from {} to {} mm",
                round3(width / 2.0),
                round3(width - TROCHOID_CLEARANCE)
            )));
        };
        let step = step.unwrap_or(cutter.diameter * TROCHOID_STEP);
        if !(step.is_finite() && step >= 0.05 && step <= cutter.diameter * 0.25) {
            return Err(bad(format!(
                "the step must be from 0.05 to {} mm (a quarter of the cutter), not {step}",
                round3(cutter.diameter * 0.25)
            )));
        }
        let mid = Point3::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, 0.0);
        floor_open(kernel, body, setup, &[a, b, mid], depth)?;
        return Ok(trochoid_op(
            number, cutter, setup, a, b, width, step, depth, raw_top,
        ));
    }
    // A slot exactly as wide as an end mill: cut along its centreline in
    // one width (decision 0031), unless a finishing allowance asks for a
    // separate lap.
    if after.is_none()
        && adaptive.is_none()
        && finish <= 0.0
        && let Some((a, b, width)) = slot_centreline(kernel, body, setup, index)
    {
        let matches = |t: &Tool| t.kind == ToolKind::EndMill && (t.diameter - width).abs() < 0.01;
        let chosen = match tool {
            Some(n) => library.tools.get(&n).filter(|t| matches(t)).map(|t| (n, t)),
            None => library
                .tools
                .iter()
                .filter(|(_, t)| matches(t))
                .min_by_key(|(n, _)| **n)
                .map(|(n, t)| (*n, t)),
        };
        if let Some((number, cutter)) = chosen {
            if !approach.is_default() || compensation {
                return Err(bad(String::from(
                    "a slot as wide as the cutter has no leads or entry to choose",
                )));
            }
            let mid = Point3::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, 0.0);
            floor_open(kernel, body, setup, &[a, b, mid], depth)?;
            return Ok(slot_op(number, cutter, setup, a, b, depth, raw_top));
        }
    }
    // The tightest corner the cutter must fit into.
    let outline = kernel
        .face_outline(body, index, 0.0)
        .map_err(|e| bad(e.to_string()))?;
    let tightest = outline
        .iter()
        .filter_map(|s| match s {
            cndt_kernel::OutlineSegment::Arc { start, center, .. } => {
                Some((start.x - center.x).hypot(start.y - center.y))
            }
            cndt_kernel::OutlineSegment::Line { .. } => None,
        })
        .fold(f64::INFINITY, f64::min);
    let fits = |t: &Tool| {
        after.is_none_or(|previous| t.diameter < previous - 0.01)
            && t.diameter / 2.0 <= tightest + 1e-9
            && inner_loop(kernel, body, setup, index, t.diameter / 2.0 + finish).is_some()
    };
    let (number, cutter) = match tool {
        Some(n) => {
            let t = library
                .tools
                .get(&n)
                .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?;
            if let Some(previous) = after
                && t.diameter >= previous - 0.01
            {
                return Err(bad(format!(
                    "rest machining needs a cutter smaller than the {previous} mm one before it"
                )));
            }
            if !fits(t) {
                return Err(bad(format!(
                    "tool {n} ({} mm) does not fit the pocket",
                    t.diameter
                )));
            }
            (n, t)
        }
        None => library
            .tools
            .iter()
            .filter(|(_, t)| t.kind == ToolKind::EndMill && fits(t))
            .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| {
                CamError::NoTool(String::from("end mill small enough for the pocket"))
            })?,
    };
    if let Some(previous) = after {
        if finish > 0.0 {
            return Err(bad(String::from(
                "a rest pocket takes no finishing allowance",
            )));
        }
        return rest_op(
            number, cutter, previous, body, kernel, setup, index, depth, raw_top,
        );
    }
    if let Some(engagement) = adaptive {
        if finish > 0.0 {
            return Err(bad(String::from(
                "adaptive clearing takes no finishing allowance yet",
            )));
        }
        let engagement = engagement.unwrap_or(cutter.diameter * ADAPTIVE_STEP);
        let most = cutter.diameter * ADAPTIVE_STEP_MOST;
        if !(engagement.is_finite() && engagement >= 0.1 && engagement <= most) {
            return Err(bad(format!(
                "the width adaptive clearing takes must be from 0.1 to {} mm, not {engagement}",
                round3(most)
            )));
        }
        return adaptive_op(
            number, cutter, body, kernel, setup, index, engagement, depth, raw_top,
        );
    }
    let r = cutter.diameter / 2.0;
    // Loops from the wall (less the finishing allowance) inwards, then cut
    // from the middle outwards.
    let wall = if finish > 0.0 {
        Some(
            inner_loop(kernel, body, setup, index, r)
                .ok_or_else(|| bad(String::from("the finishing lap cannot be made")))?,
        )
    } else {
        None
    };
    let mut loops = Vec::new();
    let mut offset = r + finish;
    while let Some(path) = inner_loop(kernel, body, setup, index, offset) {
        loops.push(path);
        offset += cutter.diameter * POCKET_STEPOVER;
        if loops.len() > 500 {
            break;
        }
    }
    loops.reverse();
    // The floor must be open to the spindle along the cutter's path.
    let samples: Vec<Point3> = loops
        .iter()
        .flatten()
        .map(|piece| match *piece {
            Piece::Line { start, .. } | Piece::Arc { start, .. } => start,
        })
        .collect();
    floor_open(kernel, body, setup, &samples, depth)?;
    let passes = ((depth / (cutter.diameter * POCKET_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let levels: Vec<f64> = (1..=passes)
        .map(|k| round3(-depth * k as f64 / passes as f64))
        .collect();
    let safe = round3(setup.safe_z);
    let start = |path: &[Piece]| {
        path.first()
            .map_or(Point3::new(0.0, 0.0, 0.0), |p| match *p {
                Piece::Line { start, .. } | Piece::Arc { start, .. } => start,
            })
    };
    let innermost = loops.first().cloned().unwrap_or_default();
    let entry = start(&innermost);
    let lap: f64 = innermost.iter().map(piece_length).sum();
    let helix = if approach.entry == EntryStyle::Helix {
        Some(pocket_helix(
            kernel, body, setup, index, &innermost, r, finish,
        )?)
    } else {
        None
    };
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
        Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, safe),
        }),
    ];
    let ramp_feed = cutter.feed / 2.0;
    // From the face, or from above the raw stock when nothing has faced it.
    let mut above = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(safe.max(above + setup.clearance));
    if let Some(Step::Move(Move::Rapid { to })) = steps.last_mut() {
        to.z = safe;
    }
    for z in levels {
        // Down to just above the last level (already cleared), then ramp.
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, round3(above + 0.5)),
        }));
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(entry.x, entry.y, round3(above)),
            feed: ramp_feed,
        }));
        let drop = above - z;
        let per_lap = lap * RAMP_DEGREES.to_radians().tan();
        if let Some(center) = helix {
            steps.extend(lead::helix(
                entry,
                center,
                round3(above),
                z,
                RAMP_DEGREES,
                ramp_feed,
            ));
        } else if approach.entry == EntryStyle::Plunge {
            steps.push(Step::Move(Move::Linear {
                to: Point3::new(entry.x, entry.y, z),
                feed: ramp_feed / 2.0,
            }));
        } else if per_lap > 1e-6 {
            let laps = (drop / per_lap).ceil().max(1.0) as usize;
            let total = lap * laps as f64;
            let mut travelled = 0.0;
            for _ in 0..laps {
                for piece in &innermost {
                    travelled += piece_length(piece);
                    let h = above - drop * (travelled / total).min(1.0);
                    steps.push(Step::Move(piece_move(piece, h, ramp_feed)));
                }
            }
        } else {
            // A loop too short to ramp along: feed straight down slowly.
            steps.push(Step::Move(Move::Linear {
                to: Point3::new(entry.x, entry.y, z),
                feed: ramp_feed / 2.0,
            }));
        }
        // One flat lap to clear the ramp, then each loop outwards.
        for (k, path) in loops.iter().enumerate() {
            if k > 0 {
                let s = start(path);
                steps.push(Step::Move(Move::Linear {
                    to: Point3::new(round3(s.x), round3(s.y), z),
                    feed: cutter.feed,
                }));
            }
            for piece in path {
                steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
            }
        }
        // Back to the middle for the next level.
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, round3(z + 0.5)),
        }));
        above = z;
    }
    // The finishing lap: from the middle, out to the wall at full depth and
    // once round it, climbing, then back off the wall to the middle.
    if let Some(wall) = wall {
        let bottom = round3(-depth);
        let s = start(&wall);
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(entry.x, entry.y, bottom),
            feed: ramp_feed,
        }));
        // Leads start and end inside the wall path, where roughing has
        // already cleared.
        let leads = match wall.first() {
            Some(first) if compensation || !approach.lead.is_line() || lead_size.is_some() => {
                let t = tangent_at_start(first);
                let (radius, length) = match approach.lead {
                    LeadStyle::Line => (None, lead_size.unwrap_or(finish)),
                    LeadStyle::Arc => (Some(lead_size.unwrap_or(r / 2.0)), finish),
                };
                let lead_in = lead::lead_in(s, t, radius, length);
                let lead_out = lead::lead_out(s, t, radius, length);
                let mut both = lead_in.clone();
                both.extend(lead_out.iter().copied());
                if lead::gouges(&both, &wall, false) {
                    return Err(bad(String::from(
                        "the lead-in or lead-out would cut into the wall; use a smaller lead",
                    )));
                }
                Some((lead_in, lead_out))
            }
            _ => None,
        };
        let at = |p: Point3| Point3::new(round3(p.x), round3(p.y), bottom);
        let from = leads
            .as_ref()
            .and_then(|(i, _)| i.first())
            .map_or(s, lead::start_of);
        steps.push(Step::Move(Move::Linear {
            to: at(from),
            feed: cutter.feed,
        }));
        if let Some((lead_in, _)) = &leads {
            if compensation {
                steps.push(compensation_on(number));
            }
            for piece in lead_in {
                steps.push(Step::Move(piece_move(piece, bottom, cutter.feed)));
            }
        }
        for piece in &wall {
            steps.push(Step::Move(piece_move(piece, bottom, cutter.feed)));
        }
        if let Some((_, lead_out)) = &leads {
            for (k, piece) in lead_out.iter().enumerate() {
                if compensation && k + 1 == lead_out.len() {
                    steps.push(Step::Event(Event::CompensationOff));
                }
                steps.push(Step::Move(piece_move(piece, bottom, cutter.feed)));
            }
        }
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(entry.x, entry.y, bottom),
            feed: cutter.feed,
        }));
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, round3(bottom + 0.5)),
        }));
    }
    steps.push(Step::Move(Move::Rapid {
        to: Point3::new(entry.x, entry.y, safe),
    }));
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: if finish > 0.0 {
            format!(
                "Pocket {} mm deep, {} mm finish",
                round3(depth),
                round3(finish)
            )
        } else {
            format!("Pocket {} mm deep", round3(depth))
        },
        steps,
    })
}
