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

/// A sketch position in program coordinates.
fn along_both(frame: &cndt_model::Frame, setup: &Setup, p: Point2) -> Point3 {
    let at = |a: usize| frame.x[a] * p.x + frame.y[a] * p.y;
    setup.program_point(Point3::new(
        frame.origin.x + at(0),
        frame.origin.y + at(1),
        frame.origin.z + at(2),
    ))
}
