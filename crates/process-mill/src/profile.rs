// SPDX-License-Identifier: AGPL-3.0-or-later
//! Facing, contouring, slots and chamfers.

use super::*;

/// Most material a face mill takes in one pass, in millimetres.
pub(super) const FACE_DEPTH_PER_PASS: f64 = 1.0;
/// Sideways step between passes, as a fraction of the cutter diameter.
pub(super) const FACE_STEPOVER: f64 = 0.7;
/// How far past the stock every plunge and step-over happens.
pub(super) const FACE_CLEAR: f64 = 2.0;

/// Faces the stock down to Z0 with zig-zag passes along X: each level is
/// plunged outside the stock, every row runs fully past it, and rows are
/// joined outside it, so the cutter never plunges into material.
pub(super) fn face(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    library: &ToolLibrary,
    tool: Option<u32>,
) -> Result<Operation, CamError> {
    let stock = document.cam().stock.ok_or(CamError::NoStock)?;
    let bounds = rebuilt.properties.ok_or(CamError::NoPart)?.bounds;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .map(|t| (n, t))
            .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?,
        None => library
            .find(|t| t.kind == ToolKind::FaceMill)
            .ok_or_else(|| CamError::NoTool(String::from("face mill")))?,
    };
    let allowance = match setup.side {
        Side::Bottom => stock.bottom,
        Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => stock.top,
    };
    let [length, width, _] = bounds.size();
    // The stock outline in program coordinates (the same for both sides:
    // turning about X or Y maps the box onto itself).
    let (x_min, x_max) = (-stock.side, length + stock.side);
    let (y_min, y_max) = (-stock.side, width + stock.side);
    let r = cutter.diameter / 2.0;
    let step = cutter.diameter * FACE_STEPOVER;
    // Rows: the first overhangs the near edge by a tenth of the cutter, and
    // they continue until the far edge is covered.
    let mut rows = Vec::new();
    let mut y = y_min + r - 0.1 * cutter.diameter;
    loop {
        rows.push(round3(y));
        if y + r >= y_max + 0.1 * cutter.diameter || rows.len() > 1000 {
            break;
        }
        y += step;
    }
    let (left, right) = (
        round3(x_min - r - FACE_CLEAR),
        round3(x_max + r + FACE_CLEAR),
    );
    // Levels from the stock top down to Z0, equal and at most 1 mm each.
    let passes = ((allowance / FACE_DEPTH_PER_PASS).ceil() as usize).max(1);
    let levels: Vec<f64> = (1..=passes)
        .map(|k| round3(allowance - allowance * k as f64 / passes as f64))
        .collect();
    let top = round3(allowance);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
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
    let plunge = cutter.feed / 3.0;
    for z in levels {
        let first = rows.first().copied().unwrap_or(0.0);
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(left, first, safe),
        }));
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(left, first, top + setup.clearance),
        }));
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(left, first, z),
            feed: plunge,
        }));
        for (i, &row) in rows.iter().enumerate() {
            let (from, to) = if i % 2 == 0 {
                (left, right)
            } else {
                (right, left)
            };
            if i > 0 {
                // Step over outside the stock.
                steps.push(Step::Move(Move::Linear {
                    to: Point3::new(from, row, z),
                    feed: cutter.feed,
                }));
            }
            steps.push(Step::Move(Move::Linear {
                to: Point3::new(to, row, z),
                feed: cutter.feed,
            }));
        }
        let end_x = if rows.len() % 2 == 1 { right } else { left };
        let last = rows.last().copied().unwrap_or(0.0);
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(end_x, last, safe),
        }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Face {} mm", round3(allowance)),
        steps,
    })
}

/// Depth per contour pass, as a multiple of the cutter diameter.
pub(super) const CONTOUR_DEPTH_PER_PASS: f64 = 1.0;

/// One piece of a cutter path in program coordinates.
#[derive(Debug, Clone, Copy)]
pub(super) enum Piece {
    Line {
        start: Point3,
        end: Point3,
    },
    Arc {
        start: Point3,
        end: Point3,
        center: Point3,
        ccw: bool,
    },
}

impl Piece {
    pub(super) fn reversed(self) -> Self {
        match self {
            Self::Line { start, end } => Self::Line {
                start: end,
                end: start,
            },
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => Self::Arc {
                start: end,
                end: start,
                center,
                ccw: !ccw,
            },
        }
    }

    /// Points along it for area and length sums.
    pub(super) fn samples(&self) -> Vec<Point3> {
        match *self {
            Self::Line { start, .. } => vec![start],
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                let a0 = (start.y - center.y).atan2(start.x - center.x);
                let a1 = (end.y - center.y).atan2(end.x - center.x);
                let tau = std::f64::consts::TAU;
                let sweep = if ccw {
                    (a1 - a0).rem_euclid(tau)
                } else {
                    -(a0 - a1).rem_euclid(tau)
                };
                let sweep = if sweep.abs() < 1e-12 {
                    if ccw { tau } else { -tau }
                } else {
                    sweep
                };
                (0..16)
                    .map(|k| {
                        let a = a0 + sweep * f64::from(k) / 16.0;
                        Point3::new(center.x + r * a.cos(), center.y + r * a.sin(), start.z)
                    })
                    .collect()
            }
        }
    }
}

/// The one face named `token`.
pub(super) fn unique_face(rebuilt: &Rebuilt, token: &str) -> Result<u32, CamError> {
    let found: Vec<usize> = rebuilt
        .faces
        .iter()
        .enumerate()
        .filter(|(_, names)| names.iter().any(|n| n.to_string() == token))
        .map(|(i, _)| i)
        .collect();
    match found.as_slice() {
        [one] => u32::try_from(*one).map_err(|_| CamError::Contour(String::from("too many faces"))),
        [] => Err(CamError::Contour(format!(
            "the face {token} no longer exists; pick it again"
        ))),
        _ => Err(CamError::Contour(format!(
            "the face {token} is split into {} faces; pick one",
            found.len()
        ))),
    }
}

/// The outside profile: the outline of a flat face, offset by the cutter's
/// radius, climb-milled (clockwise) in equal levels no deeper than the
/// cutter diameter. Each level starts and ends at the middle of the longest
/// straight side, fed in square to the wall from a point outside the
/// stock, where the cutter also plunges.
#[allow(clippy::too_many_arguments)]
pub(super) fn contour(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    face: &str,
    tool: Option<u32>,
    depth: Option<f64>,
    compensation: bool,
    approach: Approach,
    held: Option<Tabs>,
) -> Result<Operation, CamError> {
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .map(|t| (n, t))
            .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?,
        None => library
            .find(|t| t.kind == ToolKind::EndMill)
            .ok_or_else(|| CamError::NoTool(String::from("end mill")))?,
    };
    let r = cutter.diameter / 2.0;
    let index = unique_face(rebuilt, face)?;
    let (point, normal) = kernel
        .face_plane(body, index)
        .map_err(|e| CamError::Contour(e.to_string()))?;
    if normal[2].abs() < 1.0 - 1e-9 {
        return Err(CamError::Contour(String::from(
            "the face is not square to the spindle",
        )));
    }
    let face_z = setup.program_point(point).z;
    let total = depth.unwrap_or(-face_z);
    if !(total.is_finite() && total > 0.0) {
        return Err(CamError::Contour(format!(
            "the depth must be more than zero, not {total}"
        )));
    }
    // The cut runs from Z0 down to -total. Follow the wall half-way down it,
    // not the face's own edges: a chamfer or fillet along them would pull
    // the path into the part.
    let section = setup.model_point(Point3::new(0.0, 0.0, -total / 2.0)).z;
    let outline = kernel
        .section_outline(body, section, r)
        .map_err(|e| CamError::Contour(e.to_string()))?;
    let flip = setup.side == Side::Bottom;
    let mut path: Vec<Piece> = outline
        .into_iter()
        .map(|s| match s {
            cndt_kernel::OutlineSegment::Line { start, end } => Piece::Line {
                start: setup.program_point(start),
                end: setup.program_point(end),
            },
            // Turning the part over mirrors the arcs' sense.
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
    // Climb milling outside a part with a clockwise spindle: go clockwise.
    let samples: Vec<Point3> = path.iter().flat_map(Piece::samples).collect();
    let n = samples.len();
    let area: f64 = (0..n)
        .filter_map(|i| Some((samples.get(i)?, samples.get((i + 1) % n)?)))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum::<f64>()
        / 2.0;
    if area > 0.0 {
        path = path.into_iter().rev().map(Piece::reversed).collect();
    }
    // Start in the middle of the longest straight side.
    let longest = path
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match *p {
            Piece::Line { start, end } => Some((
                i,
                round3((end.x - start.x).hypot(end.y - start.y)),
                (start.y + end.y, -(start.x + end.x)),
            )),
            Piece::Arc { .. } => None,
        })
        // Equal sides tie-break to the back, then the left, so the start
        // does not depend on where the kernel happens to begin the loop.
        .max_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then(a.2.0.total_cmp(&b.2.0))
                .then(a.2.1.total_cmp(&b.2.1))
        })
        .map(|(i, _, _)| i)
        .ok_or_else(|| {
            CamError::Contour(String::from(
                "the outline has no straight side to start from",
            ))
        })?;
    path.rotate_left(longest);
    let Some(Piece::Line { start, end }) = path.first().copied() else {
        return Err(CamError::Contour(String::from(
            "the outline has no straight side to start from",
        )));
    };
    let mid = Point3::new(
        round3((start.x + end.x) / 2.0),
        round3((start.y + end.y) / 2.0),
        0.0,
    );
    path.remove(0);
    path.insert(0, Piece::Line { start: mid, end });
    path.push(Piece::Line { start, end: mid });
    // Outward from a clockwise loop is to the left of travel.
    let length = (end.x - start.x).hypot(end.y - start.y);
    let (ux, uy) = ((end.x - start.x) / length, (end.y - start.y) / length);
    let side = document.cam().stock.map_or(0.0, |s| s.side);
    let size = approach.size()?;
    let (radius, lead_length) = match approach.lead {
        LeadStyle::Line => {
            let lead = size.unwrap_or(side + 2.0);
            if lead < side + 0.5 {
                return Err(CamError::Contour(format!(
                    "the lead must be at least {} mm to start outside the stock",
                    round3(side + 0.5)
                )));
            }
            (None, lead)
        }
        LeadStyle::Arc => {
            let radius = size.unwrap_or((cutter.diameter / 2.0).min(length / 2.0));
            if radius > length / 2.0 + 1e-9 {
                return Err(CamError::Contour(format!(
                    "the lead's radius must be at most {} mm, half the side it starts on",
                    round3(length / 2.0)
                )));
            }
            (Some(radius), side + 2.0)
        }
    };
    let lead_in = lead::lead_in(mid, [ux, uy], radius, lead_length);
    let lead_out = lead::lead_out(mid, [ux, uy], radius, lead_length);
    let entry = lead_in.first().map_or(mid, lead::start_of);
    let exit = lead_out.last().map_or(mid, lead::end_of);
    let mut moves_outside = lead_in.clone();
    moves_outside.extend(lead_out.iter().copied());
    moves_outside.push(Piece::Line {
        start: exit,
        end: entry,
    });
    if lead::gouges(&moves_outside, &path, true) {
        return Err(CamError::Contour(String::from(
            "the lead-in or lead-out would cut into the part; use a smaller lead",
        )));
    }
    let passes = ((total / (cutter.diameter * CONTOUR_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let levels: Vec<f64> = (1..=passes)
        .map(|k| round3(-total * k as f64 / passes as f64))
        .collect();
    let stock_top = document.cam().stock.map_or(0.0, |s| match setup.side {
        Side::Bottom => s.bottom,
        Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => s.top,
    });
    let safe = round3(setup.safe_z.max(stock_top + setup.clearance));
    let at = |p: Point3, z: f64| Point3::new(round3(p.x), round3(p.y), z);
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
            to: at(entry, safe),
        }),
        Step::Move(Move::Rapid {
            to: at(entry, round3(stock_top + setup.clearance)),
        }),
    ];
    let held = match held {
        Some(held) => tabs::place(held, &path, cutter.diameter, total)?,
        None => tabs::Placed::default(),
    };
    let plunge = cutter.feed / 3.0;
    let lap: f64 = path.iter().map(piece_length).sum();
    // Ramps and helices start from the level above, the first from the top
    // of the stock.
    let mut above = round3(stock_top.max(0.0));
    let mut height = round3(stock_top + setup.clearance);
    // Out in the air, further from the wall than the entry.
    let helix_radius = cutter.diameter / 4.0;
    let helix_center = at(
        Point3::new(
            entry.x - uy * helix_radius,
            entry.y + ux * helix_radius,
            0.0,
        ),
        0.0,
    );
    for z in levels {
        // The height the lead in is made at.
        let from = match approach.entry {
            EntryStyle::Ramp => above,
            _ => z,
        };
        // Down to where the entry starts, unless the tool is there already:
        // a move of no length would be left out of the posted program.
        let start = if approach.entry == EntryStyle::Helix {
            above
        } else {
            from
        };
        if height.total_cmp(&start).is_ne() {
            steps.push(Step::Move(Move::Linear {
                to: at(entry, start),
                feed: plunge,
            }));
        }
        if approach.entry == EntryStyle::Helix {
            steps.extend(lead::helix(
                entry,
                helix_center,
                above,
                z,
                RAMP_DEGREES,
                plunge,
            ));
        }
        height = z;
        if compensation {
            steps.push(compensation_on(number));
        }
        for piece in &lead_in {
            steps.push(Step::Move(piece_move(piece, from, cutter.feed)));
        }
        if approach.entry == EntryStyle::Ramp {
            // Down along the wall, then once round at the level.
            let per_lap = lap * RAMP_DEGREES.to_radians().tan();
            let laps = ((above - z) / per_lap).ceil().max(1.0) as usize;
            let total = lap * laps as f64;
            for turn in 0..laps {
                let base =
                    |s: f64| above - (above - z) * ((lap * turn as f64 + s) / total).min(1.0);
                for (piece, h) in held.along(&path, base) {
                    steps.push(Step::Move(piece_move(&piece, h, plunge)));
                }
            }
        }
        for (piece, h) in held.along(&path, |_| z) {
            steps.push(Step::Move(piece_move(&piece, h, cutter.feed)));
        }
        for (k, piece) in lead_out.iter().enumerate() {
            // Compensation ends over the straight line out.
            if compensation && k + 1 == lead_out.len() {
                steps.push(Step::Event(Event::CompensationOff));
            }
            steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
        }
        if at(exit, z) != at(entry, z) {
            steps.push(Step::Move(Move::Linear {
                to: at(entry, z),
                feed: cutter.feed,
            }));
        }
        above = z;
    }
    steps.push(Step::Move(Move::Rapid {
        to: at(entry, safe),
    }));
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Contour {} mm deep", round3(total)),
        steps,
    })
}

/// How an operation's finishing cut approaches the wall and gets down
/// (decision 0059).
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Approach {
    pub(super) lead: LeadStyle,
    pub(super) size: Option<f64>,
    pub(super) entry: EntryStyle,
}

impl Approach {
    pub(super) fn is_default(self) -> bool {
        self.lead.is_line() && self.size.is_none() && self.entry.is_auto()
    }

    /// The lead's size, if one was given, checked.
    pub(super) fn size(self) -> Result<Option<f64>, CamError> {
        match self.size {
            Some(size) if !(size.is_finite() && size >= COMPENSATION_LEAD) => {
                Err(CamError::Contour(format!(
                    "the lead's size must be at least {COMPENSATION_LEAD} mm, not {size}"
                )))
            }
            size => Ok(size),
        }
    }
}

/// Turns wear compensation on (decision 0058): climb milling with a
/// clockwise spindle keeps the tool to the left of the wall, and the
/// register is the tool's own number.
pub(super) const fn compensation_on(tool: u32) -> Step {
    Step::Event(Event::CompensationOn {
        side: CompSide::Left,
        register: tool,
    })
}

/// The shortest finishing lap lead-in compensation may start over.
pub(super) const COMPENSATION_LEAD: f64 = 0.1;

/// How far inside an inner boundary the floor is looked at, in millimetres.
pub(super) const ISLAND_PROBE: f64 = 0.05;

/// A floor shaped as a slot (two straight sides joined by two half-circle
/// ends of the same radius): the centres of its ends and its width, in
/// program coordinates.
pub(super) fn slot_centreline(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    face: u32,
) -> Option<(Point3, Point3, f64)> {
    let outline = inner_loop(kernel, body, setup, face, 0.0)?;
    // The outline may start part way along a side, splitting it in two.
    let mut ends = Vec::new();
    let mut sides = Vec::new();
    for piece in &outline {
        match *piece {
            Piece::Arc {
                start, end, center, ..
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                // A half circle: its ends a diameter apart.
                if ((start.x - end.x).hypot(start.y - end.y) - 2.0 * r).abs() > 1e-6 {
                    return None;
                }
                ends.push((center, r));
            }
            Piece::Line { start, end } => sides.push((start, end)),
        }
    }
    let [(a, ra), (b, rb)] = ends[..] else {
        return None;
    };
    let length = (a.x - b.x).hypot(a.y - b.y);
    if (ra - rb).abs() > 1e-6 || length < 0.5 {
        return None;
    }
    let (ux, uy) = ((b.x - a.x) / length, (b.y - a.y) / length);
    let mut total = 0.0;
    for (start, end) in sides {
        let (dx, dy) = (end.x - start.x, end.y - start.y);
        // Every side runs along the centreline.
        if (dx * uy - dy * ux).abs() > 1e-6 {
            return None;
        }
        total += dx.hypot(dy);
    }
    if (total - 2.0 * length).abs() > 1e-6 {
        return None;
    }
    Some((a, b, round3(2.0 * ra)))
}

/// Mills a slot as wide as the cutter along its centreline from `a` to
/// `b`: each level is reached by ramping back and forth along it at most
/// 3° down, then one flat pass clears the ramp. Starts on the face, or
/// above the raw stock when nothing has faced it.
pub(super) fn slot_op(
    number: u32,
    cutter: &Tool,
    setup: &Setup,
    a: Point3,
    b: Point3,
    depth: f64,
    raw_top: Option<f64>,
) -> Operation {
    // Full-width slotting takes half the depth of cut of a pocket.
    let passes = ((depth / (cutter.diameter * POCKET_DEPTH_PER_PASS / 2.0)).ceil() as usize).max(1);
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let at = |p: Point3, z: f64| Point3::new(round3(p.x), round3(p.y), round3(z));
    let length = (a.x - b.x).hypot(a.y - b.y);
    let per_pass = length * RAMP_DEGREES.to_radians().tan();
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
        Step::Move(Move::Rapid { to: at(a, safe) }),
        Step::Move(Move::Rapid {
            to: at(a, top + 0.5),
        }),
        Step::Move(Move::Linear {
            to: at(a, top),
            feed: ramp_feed,
        }),
    ];
    let (mut here, mut there) = (a, b);
    let mut above = top;
    for k in 1..=passes {
        let z = -depth * k as f64 / passes as f64;
        let drop = above - z;
        let ramps = (drop / per_pass).ceil().max(1.0) as usize;
        for r in 1..=ramps {
            let h = above - drop * r as f64 / ramps as f64;
            steps.push(Step::Move(Move::Linear {
                to: at(there, h),
                feed: ramp_feed,
            }));
            std::mem::swap(&mut here, &mut there);
        }
        // One flat pass at the level clears what the ramp left.
        steps.push(Step::Move(Move::Linear {
            to: at(there, z),
            feed: cutter.feed,
        }));
        std::mem::swap(&mut here, &mut there);
        above = z;
    }
    steps.push(Step::Move(Move::Rapid { to: at(here, safe) }));
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: format!("Slot {} mm", round3(cutter.diameter)),
        steps,
    }
}

pub(super) fn piece_length(piece: &Piece) -> f64 {
    let samples = match piece {
        Piece::Line { start, end } => vec![*start, *end],
        Piece::Arc { end, .. } => {
            let mut s = piece.samples();
            s.push(*end);
            s
        }
    };
    samples
        .windows(2)
        .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
        .sum()
}

/// The centre of a helix down to the start of the innermost loop: to the
/// left of travel, far enough from every wall that the whole circle stays
/// where the pocket is cleared.
pub(super) fn pocket_helix(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    floor: u32,
    innermost: &[Piece],
    r: f64,
    finish: f64,
) -> Result<Point3, CamError> {
    let no_room = || {
        CamError::Contour(String::from(
            "there is no room for a helix in this pocket; ramp in instead",
        ))
    };
    let first = innermost.first().ok_or_else(no_room)?;
    let (s, t) = (lead::start_of(first), tangent_at_start(first));
    let flip = setup.side == Side::Bottom;
    let walls: Vec<Piece> = kernel
        .face_outline(body, floor, 0.0)
        .map_err(|e| CamError::Contour(e.to_string()))?
        .into_iter()
        .map(|segment| match segment {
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
    [0.9, 0.6, 0.3]
        .into_iter()
        .map(|part| r * part)
        .map(|h| {
            (
                h,
                Point3::new(round3(s.x - t[1] * h), round3(s.y + t[0] * h), 0.0),
            )
        })
        .find(|&(h, center)| {
            walls
                .iter()
                .map(|w| w.distance(center))
                .fold(f64::INFINITY, f64::min)
                >= r + finish + h - 0.001
        })
        .map(|(_, center)| center)
        .ok_or_else(no_room)
}

/// The unit direction of travel at a piece's start.
pub(super) fn tangent_at_start(piece: &Piece) -> [f64; 2] {
    let [x, y] = match *piece {
        Piece::Line { start, end } => [end.x - start.x, end.y - start.y],
        Piece::Arc {
            start, center, ccw, ..
        } => {
            let (rx, ry) = (start.x - center.x, start.y - center.y);
            if ccw { [-ry, rx] } else { [ry, -rx] }
        }
    };
    let length = x.hypot(y);
    if length > 0.0 {
        [x / length, y / length]
    } else {
        [1.0, 0.0]
    }
}

/// The move that cuts along a piece, ending at height `z`.
pub(super) fn piece_move(piece: &Piece, z: f64, feed: f64) -> Move {
    let at = |p: Point3| Point3::new(round3(p.x), round3(p.y), round3(z));
    match *piece {
        Piece::Line { end, .. } => Move::Linear { to: at(end), feed },
        Piece::Arc {
            end, center, ccw, ..
        } => Move::Arc {
            to: at(end),
            center: at(center),
            direction: if ccw {
                ArcDirection::CounterClockwise
            } else {
                ArcDirection::Clockwise
            },
            feed,
        },
    }
}

impl Piece {
    /// The arc's start angle and signed sweep (anticlockwise positive).
    pub(super) fn angles(start: Point3, end: Point3, center: Point3, ccw: bool) -> (f64, f64) {
        let tau = std::f64::consts::TAU;
        let a0 = (start.y - center.y).atan2(start.x - center.x);
        let a1 = (end.y - center.y).atan2(end.x - center.x);
        let sweep = if ccw {
            (a1 - a0).rem_euclid(tau)
        } else {
            -(a0 - a1).rem_euclid(tau)
        };
        if sweep.abs() < 1e-12 {
            (a0, if ccw { tau } else { -tau })
        } else {
            (a0, sweep)
        }
    }

    /// The point a fraction `t` of the way along.
    pub(super) fn point_at(&self, t: f64) -> Point3 {
        match *self {
            Self::Line { start, end } => Point3::new(
                start.x + (end.x - start.x) * t,
                start.y + (end.y - start.y) * t,
                start.z,
            ),
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                let (a0, sweep) = Self::angles(start, end, center, ccw);
                let a = a0 + sweep * t;
                Point3::new(center.x + r * a.cos(), center.y + r * a.sin(), start.z)
            }
        }
    }

    /// The stretch from fraction `t0` to fraction `t1`.
    pub(super) fn stretch(&self, t0: f64, t1: f64) -> Self {
        let round = |p: Point3| Point3::new(round3(p.x), round3(p.y), round3(p.z));
        let start = round(self.point_at(t0));
        let end = round(self.point_at(t1));
        match *self {
            Self::Line { .. } => Self::Line { start, end },
            Self::Arc { center, ccw, .. } => Self::Arc {
                start,
                end,
                center,
                ccw,
            },
        }
    }

    /// The distance from `p` to the nearest point of the piece, in plan.
    pub(super) fn distance(&self, p: Point3) -> f64 {
        let to = |q: Point3| (p.x - q.x).hypot(p.y - q.y);
        match *self {
            Self::Line { start, end } => {
                let (dx, dy) = (end.x - start.x, end.y - start.y);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 1e-12 {
                    (((p.x - start.x) * dx + (p.y - start.y) * dy) / l2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                to(self.point_at(t))
            }
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                let (a0, sweep) = Self::angles(start, end, center, ccw);
                let a = (p.y - center.y).atan2(p.x - center.x);
                let tau = std::f64::consts::TAU;
                let turned = if sweep > 0.0 {
                    (a - a0).rem_euclid(tau)
                } else {
                    (a0 - a).rem_euclid(tau)
                };
                if turned <= sweep.abs() {
                    ((p.x - center.x).hypot(p.y - center.y) - r).abs()
                } else {
                    to(start).min(to(end))
                }
            }
        }
    }
}

/// How far below a chamfer the 90° tool's tip goes, so it never rubs.
pub(super) const CHAMFER_TIP_CLEARANCE: f64 = 1.0;

/// Mills 45° chamfers of `width` round every edge of a flat face with a 90°
/// chamfer mill. The face, as modelled, already has the chamfers, so its
/// loops are inset by `width`; with the tip `t` below the face, the
/// cutter's centre runs on those loops offset by `t` into the air. Outer
/// loops run clockwise and holes anticlockwise (climb). Each loop is
/// entered from the air: outside the part, or the middle of the opening.
pub(super) fn chamfer_mill(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    face: &str,
    width: f64,
    tool: Option<u32>,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .map(|t| (n, t))
            .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?,
        None => library
            .find(|t| t.kind == ToolKind::ChamferMill)
            .ok_or_else(|| CamError::NoTool(String::from("chamfer mill")))?,
    };
    if !(width.is_finite() && width > 0.0) {
        return Err(bad(format!(
            "the chamfer width must be more than zero, not {width}"
        )));
    }
    let t = width + CHAMFER_TIP_CLEARANCE;
    if t > cutter.diameter / 2.0 {
        return Err(bad(format!(
            "a {width} mm chamfer is too wide for the {} mm chamfer mill",
            cutter.diameter
        )));
    }
    let index = unique_face(rebuilt, face)?;
    let (point, normal) = kernel
        .face_plane(body, index)
        .map_err(|e| bad(e.to_string()))?;
    if (normal[2] - setup.facing()).abs() > 1e-9 {
        return Err(bad(String::from(
            "the chamfered face does not face the spindle in this setup",
        )));
    }
    let face_z = setup.program_point(point).z;
    let z = round3(face_z - t);
    let flip = setup.side == Side::Bottom;
    let loops = kernel
        .face_loops(body, index, t)
        .map_err(|e| bad(e.to_string()))?;
    let mut paths: Vec<(f64, Vec<Piece>)> = loops
        .into_iter()
        .map(|l| {
            let path: Vec<Piece> = l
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
                .sum::<f64>()
                / 2.0;
            (area, path)
        })
        .collect();
    // The outer loop encloses the most.
    let outer = paths
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.0.abs().total_cmp(&b.1.0.abs()))
        .map(|(i, _)| i)
        .ok_or_else(|| bad(String::from("the face has no boundary")))?;
    let safe = round3(setup.safe_z);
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
    // Outer loop first, then the openings in a fixed order.
    let order: Vec<usize> = std::iter::once(outer)
        .chain((0..paths.len()).filter(|i| *i != outer))
        .collect();
    for i in order {
        let Some((area, path)) = paths.get_mut(i) else {
            continue;
        };
        let is_outer = i == outer;
        // Clockwise outside, anticlockwise inside.
        if (is_outer && *area > 0.0) || (!is_outer && *area < 0.0) {
            *path = std::mem::take(path)
                .into_iter()
                .rev()
                .map(Piece::reversed)
                .collect();
        }
        // Start mid-way along the longest line, or at the first piece.
        if let Some((k, length)) = path
            .iter()
            .enumerate()
            .filter_map(|(k, p)| match *p {
                Piece::Line { start, end } => Some((k, (end.x - start.x).hypot(end.y - start.y))),
                Piece::Arc { .. } => None,
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            && length > 1e-6
        {
            path.rotate_left(k);
            if let Some(Piece::Line { start, end }) = path.first().copied() {
                let mid = Point3::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0, start.z);
                path.remove(0);
                path.insert(0, Piece::Line { start: mid, end });
                path.push(Piece::Line { start, end: mid });
            }
        }
        let Some(first) = path.first().copied() else {
            continue;
        };
        // Travel direction at the start, and the lead into the air to its left.
        let (start, lead) = match first {
            Piece::Line { start, end } => {
                let length = (end.x - start.x).hypot(end.y - start.y).max(1e-12);
                let (dx, dy) = ((end.x - start.x) / length, (end.y - start.y) / length);
                (
                    start,
                    Point3::new(start.x - dy * 2.0, start.y + dx * 2.0, 0.0),
                )
            }
            // A round opening: lead from its centre.
            Piece::Arc { start, center, .. } => (start, center),
        };
        let at = |p: Point3, h: f64| Point3::new(round3(p.x), round3(p.y), h);
        steps.push(Step::Move(Move::Rapid { to: at(lead, safe) }));
        steps.push(Step::Move(Move::Rapid {
            to: at(lead, round3(face_z + setup.clearance)),
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(lead, z),
            feed: cutter.feed / 3.0,
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(start, z),
            feed: cutter.feed,
        }));
        for piece in path.iter() {
            steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
        }
        steps.push(Step::Move(Move::Linear {
            to: at(lead, z),
            feed: cutter.feed,
        }));
        steps.push(Step::Move(Move::Rapid { to: at(lead, safe) }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Chamfer {width} mm"),
        steps,
    })
}
