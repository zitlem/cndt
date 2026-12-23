// SPDX-License-Identifier: AGPL-3.0-or-later
//! Engraving a sketch's lines, curves and text along their centres (decision
//! 0065).

use cndt_cam_core::{ArcDirection, Coolant, Event, Move, Operation, SpindleDirection, Step};
use cndt_geom::{Point2, Point3};
use cndt_model::cam::{OperationDef, Tool, ToolKind};
use cndt_model::sketch::{Geometry, ellipse_samples, spline_samples, text_strokes};
use cndt_model::{Document, FrameStatus, Rebuilt, SketchId};

use super::{CamError, Setup, ToolLibrary, round3};

/// The default depth, and the least.
const DEPTH: f64 = 0.2;

/// One piece of a stroke, in sketch coordinates.
enum Seg {
    /// Straight to the point.
    Line(Point2),
    /// Anticlockwise (in the sketch) about `center` to `to`.
    Arc { to: Point2, center: Point2 },
}

/// One pass of the tool without lifting.
struct Stroke {
    start: Point2,
    segments: Vec<Seg>,
}

fn polyline(points: &[Point2]) -> Option<Stroke> {
    let (&start, rest) = points.split_first()?;
    (!rest.is_empty()).then(|| Stroke {
        start,
        segments: rest.iter().map(|&p| Seg::Line(p)).collect(),
    })
}

/// The strokes of every non-construction curve and every text of a sketch,
/// in the order drawn.
fn strokes(sketch: &cndt_model::Sketch) -> Vec<Stroke> {
    let at = |id| sketch.point(id);
    let mut out = Vec::new();
    for (_, entity) in sketch.entities() {
        if entity.construction {
            continue;
        }
        match &entity.geometry {
            Geometry::Point { .. } => {}
            Geometry::Line { start, end } => {
                if let (Some(a), Some(b)) = (at(*start), at(*end)) {
                    out.extend(polyline(&[a, b]));
                }
            }
            Geometry::Arc { center, start, end } => {
                if let (Some(c), Some(s), Some(e)) = (at(*center), at(*start), at(*end)) {
                    // The end as far from the centre as the start, to the
                    // last digit the program keeps.
                    let r = c.distance(s);
                    let d = c.distance(e).max(1e-12);
                    let end = Point2::new(c.x + (e.x - c.x) * r / d, c.y + (e.y - c.y) * r / d);
                    out.push(Stroke {
                        start: s,
                        segments: vec![Seg::Arc { to: end, center: c }],
                    });
                }
            }
            Geometry::Circle { center, radius } => {
                if let Some(c) = at(*center) {
                    let right = Point2::new(c.x + radius, c.y);
                    let left = Point2::new(c.x - radius, c.y);
                    out.push(Stroke {
                        start: right,
                        segments: vec![
                            Seg::Arc {
                                to: left,
                                center: c,
                            },
                            Seg::Arc {
                                to: right,
                                center: c,
                            },
                        ],
                    });
                }
            }
            Geometry::Ellipse {
                center,
                major,
                minor,
            } => {
                if let (Some(c), Some(m)) = (at(*center), at(*major)) {
                    let mut run = ellipse_samples(c, m, *minor, 256);
                    run.extend(run.first().copied());
                    out.extend(polyline(&run));
                }
            }
            Geometry::Spline { through, closed } => {
                let points: Vec<_> = through.iter().filter_map(|p| at(*p)).collect();
                let mut run = spline_samples(&points, *closed, 32);
                if *closed {
                    run.extend(run.first().copied());
                }
                out.extend(polyline(&run));
            }
            Geometry::Text {
                at: anchor,
                text,
                height,
                angle,
            } => {
                if let Some(anchor) = at(*anchor) {
                    out.extend(
                        text_strokes(text, anchor, *height, *angle)
                            .iter()
                            .filter_map(|s| polyline(s)),
                    );
                }
            }
        }
    }
    out
}

/// The engraving operation of `sketch` in `setup`. `raw_top` is how high
/// unfaced stock stands above Z0; `cleared` whether an earlier operation
/// has machined below the top.
#[allow(clippy::too_many_arguments)]
pub(super) fn engrave(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    library: &ToolLibrary,
    sketch: u32,
    depth: Option<f64>,
    tool: Option<u32>,
    raw_top: Option<f64>,
    cleared: &[&OperationDef],
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let id = SketchId(sketch);
    let record = document
        .sketch(id)
        .ok_or_else(|| bad(format!("the sketch to engrave, {sketch}, no longer exists")))?;
    let frame = match rebuilt.frames.get(&id) {
        Some(FrameStatus::Ok { frame }) => *frame,
        Some(FrameStatus::Failed { reason }) => {
            return Err(bad(format!("{} has no place: {reason}", record.name)));
        }
        None => return Err(bad(format!("{} has not been placed", record.name))),
    };
    let found: Option<(u32, &Tool)> = match tool {
        Some(n) => library.tools.get(&n).map(|t| (n, t)),
        None => library
            .find(|t| t.kind == ToolKind::ChamferMill)
            .or_else(|| library.find(|t| t.kind == ToolKind::BallMill)),
    };
    let (number, cutter) = found.ok_or_else(|| {
        CamError::NoTool(tool.map_or_else(
            || String::from("chamfer or ball mill to engrave with"),
            |n| format!("tool {n}"),
        ))
    })?;
    if !matches!(
        cutter.kind,
        ToolKind::ChamferMill | ToolKind::BallMill | ToolKind::EndMill
    ) {
        return Err(bad(format!(
            "tool {number} cannot engrave; use a chamfer, ball or end mill"
        )));
    }
    let depth = depth.unwrap_or(DEPTH);
    if !(depth.is_finite() && depth > 0.0 && depth <= cutter.diameter / 2.0) {
        return Err(bad(format!(
            "an engraving depth must be more than zero and at most half the tool's \
             diameter ({} mm), not {depth}",
            round3(cutter.diameter / 2.0)
        )));
    }
    // The sketch must lie flat to the spindle.
    let origin = setup.program_point(frame.origin);
    let along = |v: [f64; 3], length: f64| {
        setup.program_point(Point3::new(
            frame.origin.x + v[0] * length,
            frame.origin.y + v[1] * length,
            frame.origin.z + v[2] * length,
        ))
    };
    let (px, py) = (along(frame.x, 1.0), along(frame.y, 1.0));
    let x = [px.x - origin.x, px.y - origin.y, px.z - origin.z];
    let y = [py.x - origin.x, py.y - origin.y, py.z - origin.z];
    if x[2].abs() > 1e-9 || y[2].abs() > 1e-9 {
        return Err(bad(format!(
            "{} is not square to the spindle in this setup",
            record.name
        )));
    }
    // Whether the sketch's anticlockwise is the program's.
    let same_hand = x[0] * y[1] - x[1] * y[0] > 0.0;
    let surface = origin.z;
    let stock_top = raw_top.unwrap_or(0.0).max(0.0);
    if surface > -1e-3 && stock_top > surface + 1e-3 {
        return Err(bad(format!(
            "there is {} mm of stock above {}: face it before engraving, or the cut would \
             be that much deeper",
            round3(stock_top - surface),
            record.name
        )));
    }
    if surface < -1e-3
        && !cleared.iter().any(|o| {
            matches!(
                o,
                OperationDef::Pocket { .. }
                    | OperationDef::Rough { .. }
                    | OperationDef::Surface { .. }
            )
        })
    {
        return Err(bad(format!(
            "{} is {} mm below the top: machine down to it first (a pocket or 3D operation \
             earlier in this setup)",
            record.name,
            round3(-surface)
        )));
    }
    let strokes = strokes(&record.sketch);
    if strokes.is_empty() {
        return Err(bad(format!(
            "{} has no lines, curves or text to engrave",
            record.name
        )));
    }
    let z = round3(surface - depth);
    let place = |p: Point2, z: f64| {
        let q = along_both(&frame, setup, p);
        Point3::new(round3(q.x), round3(q.y), z)
    };
    // Rapids stay above the stock: the tool is fed all the way down.
    let above = round3(stock_top.max(surface) + setup.clearance);
    let safe = round3(setup.safe_z.max(above));
    let plunge = cutter.feed / 3.0;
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
    for stroke in &strokes {
        let start = place(stroke.start, z);
        for to in [safe, above] {
            steps.push(Step::Move(Move::Rapid {
                to: Point3::new(start.x, start.y, to),
            }));
        }
        steps.push(Step::Move(Move::Linear {
            to: start,
            feed: plunge,
        }));
        let mut last = start;
        for segment in &stroke.segments {
            match *segment {
                Seg::Line(p) => {
                    let to = place(p, z);
                    if (to.x - last.x).hypot(to.y - last.y) > 1e-6 {
                        steps.push(Step::Move(Move::Linear {
                            to,
                            feed: cutter.feed,
                        }));
                        last = to;
                    }
                }
                Seg::Arc { to, center } => {
                    let to = place(to, z);
                    steps.push(Step::Move(Move::Arc {
                        to,
                        center: place(center, z),
                        direction: if same_hand {
                            ArcDirection::CounterClockwise
                        } else {
                            ArcDirection::Clockwise
                        },
                        feed: cutter.feed,
                    }));
                    last = to;
                }
            }
        }
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(last.x, last.y, safe),
        }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Engrave {} {} mm deep", record.name, round3(depth)),
        steps,
    })
}

/// The curves of a sketch flat to the spindle, joined end to end into
/// chains, as points in program X and Y about `spacing` apart on arcs.
pub(super) fn curves_in_program(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    sketch: u32,
    spacing: f64,
) -> Result<Vec<Vec<[f64; 2]>>, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let id = SketchId(sketch);
    let record = document
        .sketch(id)
        .ok_or_else(|| bad(format!("the sketch {sketch} no longer exists")))?;
    let Some(FrameStatus::Ok { frame }) = rebuilt.frames.get(&id) else {
        return Err(bad(format!("{} has no place", record.name)));
    };
    let origin = along_both(frame, setup, Point2::new(0.0, 0.0));
    for axis in [Point2::new(1.0, 0.0), Point2::new(0.0, 1.0)] {
        if (along_both(frame, setup, axis).z - origin.z).abs() > 1e-9 {
            return Err(bad(format!(
                "{} is not square to the spindle in this setup",
                record.name
            )));
        }
    }
    let mut chains: Vec<Vec<Point2>> = Vec::new();
    for stroke in strokes(&record.sketch) {
        let mut points = vec![stroke.start];
        let mut at = stroke.start;
        for segment in &stroke.segments {
            match *segment {
                Seg::Line(p) => points.push(p),
                Seg::Arc { to, center } => arc_points(&mut points, at, to, center, spacing),
            }
            at = match *segment {
                Seg::Line(p) | Seg::Arc { to: p, .. } => p,
            };
        }
        chains.push(points);
    }
    // Strokes that share an end are one chain.
    let near = |a: Option<&Point2>, b: Option<&Point2>| {
        a.zip(b).is_some_and(|(a, b)| a.distance(*b) < 1e-6)
    };
    let mut joined: Vec<Vec<Point2>> = Vec::new();
    while !chains.is_empty() {
        let mut chain = chains.remove(0);
        loop {
            let found = chains.iter().enumerate().find_map(|(i, other)| {
                let (cf, cl) = (chain.first(), chain.last());
                let (of, ol) = (other.first(), other.last());
                if near(cl, of) {
                    Some((i, false, false))
                } else if near(cl, ol) {
                    Some((i, false, true))
                } else if near(cf, ol) {
                    Some((i, true, false))
                } else if near(cf, of) {
                    Some((i, true, true))
                } else {
                    None
                }
            });
            let Some((i, before, turn)) = found else {
                break;
            };
            let mut other = chains.remove(i);
            if turn {
                other.reverse();
            }
            if before {
                other.extend(chain.into_iter().skip(1));
                chain = other;
            } else {
                chain.extend(other.into_iter().skip(1));
            }
        }
        joined.push(chain);
    }
    Ok(joined
        .into_iter()
        .map(|chain| {
            chain
                .into_iter()
                .map(|p| {
                    let q = along_both(frame, setup, p);
                    [q.x, q.y]
                })
                .collect()
        })
        .collect())
}

/// Points along the anticlockwise arc from `from` to `to`, by halving: only
/// square roots, which are the same on every platform.
fn arc_points(out: &mut Vec<Point2>, from: Point2, to: Point2, center: Point2, spacing: f64) {
    let (ax, ay) = (from.x - center.x, from.y - center.y);
    let (bx, by) = (to.x - center.x, to.y - center.y);
    let radius = ax.hypot(ay);
    if from.distance(to) <= spacing && ax * by - ay * bx >= 0.0 {
        out.push(to);
        return;
    }
    let cross = ax * by - ay * bx;
    let (sx, sy) = (ax + bx, ay + by);
    let length = sx.hypot(sy);
    // Half way round: along the chord's side for a small sweep, the other
    // for a large one, and a quarter turn when the ends are opposite.
    let (mx, my) = if length < 1e-9 * radius.max(1.0) {
        (-ay, ax)
    } else if cross >= 0.0 {
        (sx * radius / length, sy * radius / length)
    } else {
        (-sx * radius / length, -sy * radius / length)
    };
    let middle = Point2::new(center.x + mx, center.y + my);
    arc_points(out, from, middle, center, spacing);
    arc_points(out, middle, to, center, spacing);
}

/// A sketch position in program coordinates.
fn along_both(frame: &cndt_model::Frame, setup: &Setup, p: Point2) -> Point3 {
    let at = |a: usize| frame.x[a] * p.x + frame.y[a] * p.y;
    setup.program_point(Point3::new(
        frame.origin.x + at(0),
        frame.origin.y + at(1),
        frame.origin.z + at(2),
    ))
}

/// Engraving round a cylinder (decision 0076): the sketch read flat, X along
/// the axis and Y round the surface, Z0 on the surface.
pub(super) fn wrapped(
    document: &Document,
    library: &ToolLibrary,
    sketch: u32,
    depth: Option<f64>,
    tool: Option<u32>,
    radius: f64,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let record = document
        .sketch(SketchId(sketch))
        .ok_or_else(|| bad(format!("the sketch {sketch} no longer exists")))?;
    let found: Option<(u32, &Tool)> = match tool {
        Some(n) => library.tools.get(&n).map(|t| (n, t)),
        None => library
            .find(|t| t.kind == ToolKind::ChamferMill)
            .or_else(|| library.find(|t| t.kind == ToolKind::BallMill)),
    };
    let (number, cutter) = found
        .ok_or_else(|| CamError::NoTool(String::from("chamfer or ball mill to engrave with")))?;
    let depth = depth.unwrap_or(DEPTH);
    if !(depth.is_finite() && depth > 0.0 && depth <= cutter.diameter / 2.0 && depth < radius) {
        return Err(bad(format!(
            "an engraving depth must be more than zero and at most half the tool's \
             diameter, not {depth}"
        )));
    }
    let strokes = strokes(&record.sketch);
    if strokes.is_empty() {
        return Err(bad(format!("{} has nothing to engrave", record.name)));
    }
    let (safe, above) = (10.0, 2.0);
    let at = |p: Point2, z: f64| Point3::new(round3(p.x), round3(p.y), z);
    let z = round3(-depth);
    let origin = Point2::new(0.0, 0.0);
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
            to: at(origin, safe),
        }),
        Step::Event(Event::WrapOn { radius }),
    ];
    for stroke in &strokes {
        let mut points = vec![stroke.start];
        let mut from = stroke.start;
        for segment in &stroke.segments {
            match *segment {
                Seg::Line(p) => points.push(p),
                // An arc is not an arc once wrapped: short lines.
                Seg::Arc { to, center } => arc_points(&mut points, from, to, center, 0.2),
            }
            from = match *segment {
                Seg::Line(p) | Seg::Arc { to: p, .. } => p,
            };
        }
        if points
            .iter()
            .any(|p| p.x < -1e-9 || (p.y / radius).abs() > 4.0 * std::f64::consts::PI)
        {
            return Err(bad(format!(
                "{} must lie at X0 or beyond and within two turns of Y0",
                record.name
            )));
        }
        for height in [safe, above] {
            steps.push(Step::Move(Move::Rapid {
                to: at(stroke.start, height),
            }));
        }
        steps.push(Step::Move(Move::Linear {
            to: at(stroke.start, z),
            feed: cutter.feed / 3.0,
        }));
        let mut last = at(stroke.start, z);
        for p in points.into_iter().skip(1) {
            let to = at(p, z);
            if (to.x - last.x).hypot(to.y - last.y) > 1e-6 {
                steps.push(Step::Move(Move::Linear {
                    to,
                    feed: cutter.feed,
                }));
                last = to;
            }
        }
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(last.x, last.y, safe),
        }));
    }
    steps.push(Step::Move(Move::Rapid {
        to: at(origin, safe),
    }));
    steps.push(Step::Event(Event::WrapOff));
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Engrave {} round the cylinder", record.name),
        steps,
    })
}
