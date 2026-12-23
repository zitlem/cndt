// SPDX-License-Identifier: AGPL-3.0-or-later
//! Drilling, boring, counterboring and thread milling.

use super::*;

/// One hole to make, in program coordinates.
#[derive(Debug, Clone)]
pub(super) struct Hole {
    pub(super) at: Point3,
    /// Full-diameter depth below the hole's top; `None` for through.
    pub(super) depth: Option<f64>,
    /// The finished diameter.
    pub(super) diameter: f64,
    pub(super) thread: Option<(&'static threads::ThreadSize, f64)>,
    pub(super) reamed: bool,
    /// Counterbore diameter and depth.
    pub(super) counterbore: Option<(f64, f64)>,
}

/// How far a drill's 118° point reaches below its full diameter.
pub(super) fn point_length(diameter: f64) -> f64 {
    diameter / 2.0 / 59f64.to_radians().tan()
}

/// Plans the hole operations for one setup.
///
/// # Errors
///
/// [`CamError`] when there is no part, no holes, or a needed tool is
/// missing from the library.
pub fn hole_program(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    library: &ToolLibrary,
    name: &str,
    faced: bool,
) -> Result<Planned, CamError> {
    // Where milled holes (counterbores, bores) start: on their face when an
    // earlier operation in the setup faced the stock, else above the raw
    // stock, so the tool never rapids into it.
    let raw_top = raw_top(document, setup, faced);
    let bounds = rebuilt.properties.ok_or(CamError::NoPart)?.bounds;
    // The far side of the part, in program Z.
    let bottom = round3(-(bounds.max.z - bounds.min.z));
    let mut notes = Vec::new();
    let mut holes: Vec<Hole> = Vec::new();
    for entry in document.features() {
        let Feature::Hole {
            name,
            sketch,
            points,
            spec,
        } = &entry.feature
        else {
            continue;
        };
        if !matches!(
            rebuilt.status.get(&entry.id),
            Some(cndt_model::FeatureStatus::Ok)
        ) {
            notes.push(format!("{name}: skipped, it does not build"));
            continue;
        }
        let Some(FrameStatus::Ok { frame }) = rebuilt.frames.get(sketch) else {
            continue;
        };
        if (frame.normal[2] - setup.facing()).abs() > 1e-9 {
            notes.push(format!(
                "{name}: skipped, its holes do not face the spindle in this setup"
            ));
            continue;
        }
        if spec.tip_angle >= 180.0 - 1e-9 && matches!(spec.depth, HoleDepth::Blind(_)) {
            notes.push(format!(
                "{name}: the model has a flat bottom, but the drill's point goes deeper than the full-diameter depth; a flat bottom needs milling"
            ));
        }
        let Some(record) = document.sketch(*sketch) else {
            continue;
        };
        for point in points {
            let Some(p) = record.sketch.point(*point) else {
                continue;
            };
            let at = setup.program_point(frame.at(p.x, p.y));
            let thread = spec
                .thread
                .as_ref()
                .and_then(|t| threads::thread(&t.size).map(|size| (size, t.depth)));
            let depth = match spec.depth {
                HoleDepth::Blind(d) => Some(d),
                HoleDepth::Through => None,
            };
            holes.push(Hole {
                at,
                depth,
                diameter: spec.diameter,
                thread,
                reamed: spec.fit.is_some(),
                counterbore: spec.counterbore.map(|c| (c.diameter, c.depth)),
            });
        }
    }
    if holes.is_empty() {
        return Err(CamError::Nothing);
    }
    let mut operations = Vec::new();

    // Spot every hole: to a depth that leaves a small chamfer on the drill.
    // The largest drill there is: holes beyond it are bored.
    let largest_drill = library
        .tools
        .values()
        .filter(|t| t.kind == ToolKind::Drill)
        .map(|t| t.diameter)
        .fold(0.0, f64::max);
    let spot = library
        .find(|t| t.kind == ToolKind::SpotDrill)
        .ok_or_else(|| CamError::NoTool(String::from("spot drill")))?;
    let mut by_depth: BTreeMap<u64, Vec<Point3>> = BTreeMap::new();
    for hole in &holes {
        let drill = if hole.reamed {
            hole.diameter - 0.2
        } else {
            hole.diameter
        };
        // A hole too large for any drill is bored, and needs no spot.
        if drill > largest_drill + 1e-6 {
            continue;
        }
        // Never deeper than the spot drill's 90° point is long: past it,
        // its full width would plunge.
        let depth = round3((drill / 2.0 + 0.2).min(spot.1.diameter / 2.0));
        by_depth
            .entry((depth * 1000.0) as u64)
            .or_default()
            .push(hole.at);
    }
    let cycles = by_depth
        .into_iter()
        .map(|(depth, at)| (CycleKind::Drill, at, -(depth as f64) / 1000.0, spot.1.feed))
        .collect::<Vec<_>>();
    if !cycles.is_empty() {
        operations.push(operation("Spot drill", spot, setup, cycles));
    }

    // Drill each size, deepest-first within a size never matters: one cycle
    // per depth.
    let mut drills: BTreeMap<u64, Vec<&Hole>> = BTreeMap::new();
    for hole in &holes {
        let size = if hole.reamed {
            hole.diameter - 0.2
        } else {
            hole.diameter
        };
        drills
            .entry((size * 1000.0).round() as u64)
            .or_default()
            .push(hole);
    }
    for (size, group) in drills {
        let diameter = size as f64 / 1000.0;
        if library.drill(diameter).is_none() && diameter > largest_drill + 1e-6 {
            // Larger than any drill: bored with an end mill by helical
            // interpolation (decision 0030), one depth at a time.
            let tool = boring_mill(library, diameter)?;
            let mut by_depth: BTreeMap<u64, Vec<&Hole>> = BTreeMap::new();
            for hole in group {
                // Through: 1 mm past the bottom; blind: to the full
                // diameter's depth, flat (a drill point is not milled).
                let depth = match hole.depth {
                    Some(d) => d,
                    None => hole.at.z - bottom + 1.0,
                };
                by_depth
                    .entry((round3(depth) * 1000.0) as u64)
                    .or_default()
                    .push(hole);
            }
            for (depth, holes) in by_depth {
                let depth = depth as f64 / 1000.0;
                let mut op =
                    counterbore_op(tool.0, tool.1, setup, &holes, diameter, depth, raw_top);
                op.name = format!("Bore {diameter} mm x {depth} mm");
                operations.push(op);
            }
            continue;
        }
        let tool = library
            .drill(diameter)
            .ok_or_else(|| CamError::NoTool(format!("{diameter} mm drill")))?;
        let mut by_depth: BTreeMap<i64, Vec<Point3>> = BTreeMap::new();
        for hole in group {
            // Through: 1 mm past the bottom, plus the point.
            let z = match hole.depth {
                Some(d) => hole.at.z - d - point_length(diameter),
                None => bottom - 1.0 - point_length(diameter),
            };
            by_depth
                .entry((round3(z) * 1000.0) as i64)
                .or_default()
                .push(hole.at);
        }
        let cycles = by_depth
            .into_iter()
            .map(|(z, at)| {
                let z = z as f64 / 1000.0;
                let depth = at.first().map_or(0.0, |p| p.z) - z;
                // Peck holes deeper than three diameters, one diameter a peck.
                let kind = if depth > 3.0 * diameter {
                    CycleKind::Peck { step: diameter }
                } else {
                    CycleKind::Drill
                };
                (kind, at, z, tool.1.feed)
            })
            .collect();
        operations.push(operation(
            &format!("Drill {diameter} mm"),
            tool,
            setup,
            cycles,
        ));
    }

    // Counterbores: milled with a helix, after the through drill.
    let mut counterbores: BTreeMap<(u64, u64), Vec<&Hole>> = BTreeMap::new();
    for hole in &holes {
        if let Some((d, depth)) = hole.counterbore {
            counterbores
                .entry(((d * 1000.0).round() as u64, (depth * 1000.0).round() as u64))
                .or_default()
                .push(hole);
        }
    }
    for ((d, depth), group) in counterbores {
        let (diameter, depth) = (d as f64 / 1000.0, depth as f64 / 1000.0);
        // One circle must also clear the middle: at least half the bore.
        let (number, tool) = library
            .tools
            .iter()
            .filter(|(_, t)| {
                t.kind == ToolKind::EndMill
                    && t.diameter >= diameter / 2.0
                    && t.diameter < diameter - 0.2
            })
            .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| {
                CamError::NoTool(format!(
                    "end mill between {} and {} mm for the {diameter} mm counterbores",
                    diameter / 2.0,
                    diameter - 0.2
                ))
            })?;
        operations.push(counterbore_op(
            number, tool, setup, &group, diameter, depth, raw_top,
        ));
    }

    // Tap: rigid, feed = rpm × pitch.
    let mut taps: BTreeMap<&str, Vec<&Hole>> = BTreeMap::new();
    for hole in &holes {
        if let Some((size, _)) = hole.thread {
            taps.entry(size.designation).or_default().push(hole);
        }
    }
    for (designation, group) in taps {
        let tap = library.find(|t| {
            t.kind
                == ToolKind::Tap {
                    thread: designation.to_owned(),
                }
        });
        // Without the tap, a thread mill of the pitch that fits the drilled
        // hole, if there is one (decision 0045).
        let Some(tool) = tap else {
            let Some((size, _)) = group.first().and_then(|h| h.thread) else {
                continue;
            };
            let (number, mill) = library
                .tools
                .iter()
                .filter(|(_, t)| {
                    matches!(t.kind, ToolKind::ThreadMill { pitch } if (pitch - size.pitch).abs() < 1e-6)
                        && group.iter().all(|h| t.diameter <= h.diameter - 0.4)
                })
                .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
                .map(|(n, t)| (*n, t))
                .ok_or_else(|| {
                    CamError::NoTool(format!("{designation} tap or thread mill that fits"))
                })?;
            operations.push(thread_mill_op(
                number, mill, setup, &group, size, raw_top, bottom,
            )?);
            continue;
        };
        let pitch = group
            .first()
            .and_then(|h| h.thread)
            .map_or(1.0, |(s, _)| s.pitch);
        let mut by_depth: BTreeMap<i64, Vec<Point3>> = BTreeMap::new();
        for hole in group {
            let depth = hole.thread.map_or(0.0, |(_, d)| d);
            by_depth
                .entry((round3(hole.at.z - depth) * 1000.0) as i64)
                .or_default()
                .push(hole.at);
        }
        let mut tapping = tool.1.clone();
        tapping.feed = tapping.rpm * pitch;
        let cycles = by_depth
            .into_iter()
            .map(|(z, at)| {
                (
                    CycleKind::Tap { pitch },
                    at,
                    z as f64 / 1000.0,
                    tapping.feed,
                )
            })
            .collect();
        operations.push(operation(
            &format!("Tap {designation}"),
            (tool.0, &tapping),
            setup,
            cycles,
        ));
    }

    // Ream holes with a fit.
    let mut reams: BTreeMap<u64, Vec<&Hole>> = BTreeMap::new();
    for hole in holes.iter().filter(|h| h.reamed) {
        reams
            .entry((hole.diameter * 1000.0).round() as u64)
            .or_default()
            .push(hole);
    }
    for (size, group) in reams {
        let diameter = size as f64 / 1000.0;
        let tool = library
            .find(|t| t.kind == ToolKind::Reamer && (t.diameter - diameter).abs() < 1e-6)
            .ok_or_else(|| CamError::NoTool(format!("{diameter} mm reamer")))?;
        let mut by_depth: BTreeMap<i64, Vec<Point3>> = BTreeMap::new();
        for hole in group {
            let z = match hole.depth {
                Some(d) => hole.at.z - d,
                None => bottom - 1.0,
            };
            by_depth
                .entry((round3(z) * 1000.0) as i64)
                .or_default()
                .push(hole.at);
        }
        let cycles = by_depth
            .into_iter()
            .map(|(z, at)| (CycleKind::Ream, at, z as f64 / 1000.0, tool.1.feed))
            .collect();
        operations.push(operation(
            &format!("Ream {diameter} mm"),
            tool,
            setup,
            cycles,
        ));
    }

    let program = Program {
        name: name.to_owned(),
        number: 1000,
        work_offset: setup.work_offset,
        operations,
    };
    Ok(Planned {
        program,
        notes,
        setup: None,
    })
}

/// The end mill that bores a hole of `diameter` larger than every drill:
/// the largest that is at least half the hole (so one circle clears its
/// middle) and leaves at least 0.2 mm to its wall. Failing that, the
/// largest smaller one, which bores the hole in rings (decision 0030).
pub(super) fn boring_mill(library: &ToolLibrary, diameter: f64) -> Result<(u32, &Tool), CamError> {
    library
        .tools
        .iter()
        .filter(|(_, t)| t.kind == ToolKind::EndMill && t.diameter < diameter - 0.2)
        .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
        .map(|(n, t)| (*n, t))
        .ok_or_else(|| {
            CamError::NoTool(format!(
                "end mill under {} mm to bore the {diameter} mm holes, which no drill is large \
                 enough for",
                diameter - 0.2
            ))
        })
}

/// The radii of the tool centre's circles that bore a hole of `diameter`,
/// inside out; the last one finishes the wall. A tool at least half the hole
/// needs one. A smaller one takes equal radial steps of at most the pocket
/// step-over, so the first circle covers the middle and no ring is left.
pub(super) fn ring_radii(diameter: f64, tool: f64) -> Vec<f64> {
    let r = tool / 2.0;
    let wall = diameter / 2.0 - r;
    if wall <= r + 1e-9 {
        return vec![round3(wall)];
    }
    let count = (wall / (tool * POCKET_STEPOVER) - 1e-9).ceil() as usize;
    (1..=count)
        .map(|k| round3(wall * k as f64 / count as f64))
        .collect()
}

/// Mills counterbores and bores: for each, a helix down at most 3° per turn
/// to the floor, one flat circle to finish it, then to the centre and out;
/// repeated on each of the [`ring_radii`], inside out. Each helix starts on the hole's face, or at `raw_top` (program Z) when the
/// stock above it has not been faced yet.
pub(super) fn counterbore_op(
    number: u32,
    tool: &Tool,
    setup: &Setup,
    holes: &[&Hole],
    diameter: f64,
    depth: f64,
    raw_top: Option<f64>,
) -> Operation {
    let r = tool.diameter / 2.0;
    let radii = ring_radii(diameter, tool.diameter);
    let safe = round3(setup.safe_z.max(raw_top.unwrap_or(0.0) + setup.clearance));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if tool.description.is_empty() {
                format!("tool {number}")
            } else {
                tool.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: tool.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for (hole, e) in holes
        .iter()
        .flat_map(|hole| radii.iter().map(move |e| (hole, *e)))
    {
        let circumference = std::f64::consts::TAU * e;
        let pitch = (circumference * RAMP_DEGREES.to_radians().tan()).min(r);
        let c = hole.at;
        let start = |z: f64| Point3::new(round3(c.x + e), round3(c.y), round3(z));
        let center = |z: f64| Point3::new(round3(c.x), round3(c.y), round3(z));
        let floor = c.z - depth;
        let top = raw_top.map_or(c.z, |t| t.max(c.z));
        let length = top - floor;
        let turns = (length / pitch).ceil().max(1.0) as usize;
        steps.push(Step::Move(Move::Rapid { to: start(safe) }));
        steps.push(Step::Move(Move::Rapid {
            to: start(top + 0.5),
        }));
        steps.push(Step::Move(Move::Linear {
            to: start(top),
            feed: tool.feed / 2.0,
        }));
        for turn in 1..=turns {
            let z = top - length * turn as f64 / turns as f64;
            steps.push(Step::Move(Move::Arc {
                to: start(z),
                center: center(z),
                direction: ArcDirection::CounterClockwise,
                feed: tool.feed / 2.0,
            }));
        }
        steps.push(Step::Move(Move::Arc {
            to: start(floor),
            center: center(floor),
            direction: ArcDirection::CounterClockwise,
            feed: tool.feed,
        }));
        steps.push(Step::Move(Move::Linear {
            to: center(floor),
            feed: tool.feed,
        }));
        steps.push(Step::Move(Move::Rapid { to: center(safe) }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: format!("Counterbore {diameter} mm x {depth} mm"),
        steps,
    }
}

/// Mills right-hand internal threads with a single-point cutter (decision
/// 0045): down the middle of the drilled hole, onto the wall on a half
/// circle, up one pitch a turn anticlockwise (climb milling), off on a half
/// circle and out.
pub(super) fn thread_mill_op(
    number: u32,
    tool: &Tool,
    setup: &Setup,
    holes: &[&Hole],
    size: &threads::ThreadSize,
    raw_top: Option<f64>,
    bottom: f64,
) -> Result<Operation, CamError> {
    let pitch = size.pitch;
    let major = size.major;
    let lead = pitch / 4.0;
    // The tool's centre circles at this radius; half of it for the leads.
    let half = round3((major - tool.diameter) / 4.0);
    let e = 2.0 * half;
    // The programmed feed moves the tool's centre; the tooth, further out,
    // goes faster by this ratio.
    let feed = round3(tool.feed * (major - tool.diameter) / major);
    let safe = round3(setup.safe_z.max(raw_top.unwrap_or(0.0) + setup.clearance));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if tool.description.is_empty() {
                format!("tool {number}")
            } else {
                tool.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: tool.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for hole in holes {
        let c = hole.at;
        let thread_depth = hole.thread.map_or(0.0, |(_, d)| d);
        let start = round3(c.z - thread_depth);
        let lowest = round3(start - lead);
        // The bottom of the full-diameter hole, or past the part.
        let floor = hole.depth.map_or(bottom - 1.0, |d| c.z - d);
        if lowest < floor - 1e-9 {
            return Err(CamError::Contour(format!(
                "a {} thread {thread_depth} mm deep needs its hole drilled at least {} mm deep",
                size.designation,
                round3(thread_depth + lead)
            )));
        }
        let at = |dx: f64, z: f64| Point3::new(round3(c.x + dx), round3(c.y), round3(z));
        let turns = (((c.z - start) / pitch) - 1e-9).ceil().max(1.0) as usize;
        steps.push(Step::Move(Move::Rapid { to: at(0.0, safe) }));
        steps.push(Step::Move(Move::Linear {
            to: at(0.0, lowest),
            feed: tool.feed,
        }));
        steps.push(Step::Move(Move::Arc {
            to: at(e, start),
            center: at(half, start),
            direction: ArcDirection::CounterClockwise,
            feed,
        }));
        let mut z = start;
        for turn in 1..=turns {
            z = round3(start + pitch * turn as f64);
            steps.push(Step::Move(Move::Arc {
                to: at(e, z),
                center: at(0.0, z),
                direction: ArcDirection::CounterClockwise,
                feed,
            }));
        }
        steps.push(Step::Move(Move::Arc {
            to: at(0.0, z + lead),
            center: at(half, z + lead),
            direction: ArcDirection::CounterClockwise,
            feed,
        }));
        steps.push(Step::Move(Move::Rapid { to: at(0.0, safe) }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Thread mill {}", size.designation),
        steps,
    })
}
