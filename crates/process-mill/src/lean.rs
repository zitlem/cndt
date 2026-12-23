// SPDX-License-Identifier: AGPL-3.0-or-later
//! Operations that lean the tool (decision 0077).

use cndt_cam_core::{Coolant, Event, Move, Operation, SpindleDirection, Step};
use cndt_geom::Point3;
use cndt_geom::trig::sin_cos_degrees;
use cndt_model::Rebuilt;
use cndt_model::cam::{Tool, ToolKind};

use super::{CamError, Setup, ToolLibrary, round3, unique_face};

/// The most a ball end mill leans.
const MOST_TILT: f64 = 30.0;

fn bad(reason: impl Into<String>) -> CamError {
    CamError::Contour(reason.into())
}

/// An upright ball-end operation with the tool leaned `degrees` towards +Y:
/// each tip is moved so the ball's centre stays where it was, so the same
/// surface is cut.
pub(super) fn tilted(
    operation: Operation,
    library: &ToolLibrary,
    degrees: f64,
) -> Result<Operation, CamError> {
    if !(degrees.is_finite() && degrees > 0.0 && degrees <= MOST_TILT) {
        return Err(bad(format!(
            "a tool leans more than 0 and at most {MOST_TILT} degrees, not {degrees}"
        )));
    }
    let radius = operation
        .steps
        .iter()
        .find_map(|s| match s {
            Step::Event(Event::ToolChange { number, .. }) => library.tools.get(number),
            _ => None,
        })
        .filter(|t| t.kind == ToolKind::BallMill)
        .map(|t| t.diameter / 2.0)
        .ok_or_else(|| bad("only a ball end mill is leaned"))?;
    let (s, c) = sin_cos_degrees(degrees);
    let axis = [0.0, s, c];
    let moved = |p: Point3| {
        Point3::new(
            p.x,
            round3(p.y - radius * s),
            // Rounded up, never into the part.
            (((p.z + radius * (1.0 - c)) * 1000.0) - 1e-6).ceil() / 1000.0,
        )
    };
    let mut steps = Vec::new();
    let mut leaning = false;
    let mut approached = false;
    let mut last = None;
    for step in operation.steps {
        match step {
            Step::Move(motion) => {
                if !approached {
                    // The first move brings the tool over, upright.
                    approached = true;
                    steps.push(Step::Move(motion));
                    continue;
                }
                if !leaning {
                    leaning = true;
                    steps.push(Step::Event(Event::ToolAxis { direction: axis }));
                }
                let motion = match motion {
                    Move::Rapid { to } => {
                        last = Some(moved(to));
                        Move::Rapid { to: moved(to) }
                    }
                    Move::Linear { to, feed } => {
                        last = Some(moved(to));
                        Move::Linear {
                            to: moved(to),
                            feed,
                        }
                    }
                    _ => return Err(bad("this pattern cannot be leaned")),
                };
                steps.push(Step::Move(motion));
            }
            other => steps.push(other),
        }
    }
    if let Some(to) = last {
        // Upright again, well above, before the control is cancelled.
        steps.push(Step::Event(Event::ToolAxis {
            direction: [0.0, 0.0, 1.0],
        }));
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(to.x, to.y, to.z + 0.001),
        }));
        steps.push(Step::Event(Event::ToolAxisOff));
    }
    Ok(Operation {
        name: format!("{}, tool leaned {degrees} degrees", operation.name),
        steps,
    })
}

/// One full-depth pass with the side of a flat end mill along a flat wall
/// that leans back from vertical.
pub(super) fn swarf(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    face: &str,
    tool: Option<u32>,
) -> Result<Operation, CamError> {
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let index = unique_face(rebuilt, face)?;
    let (_, normal) = kernel
        .face_plane(body, index)
        .map_err(|_| bad("swarf milling is along a flat wall"))?;
    // A top setup only moves the origin, so directions are the model's.
    if setup.side != cndt_model::cam::Side::Top {
        return Err(bad("swarf milling is in a top setup"));
    }
    let n = normal;
    if !(n[2] > 0.01 && n[2] < 0.9) {
        return Err(bad(
            "the wall must lean back from upright, by 1 to 60 degrees, facing up and out",
        ));
    }
    // Up the wall as steeply as it goes: the tool's axis.
    let raw = [-n[2] * n[0], -n[2] * n[1], 1.0 - n[2] * n[2]];
    let length = (raw[0] * raw[0] + raw[1] * raw[1] + raw[2] * raw[2]).sqrt();
    let up = raw.map(|v| v / length);
    // Level along the wall, so that cutting is climbing.
    let flat = n[0].hypot(n[1]);
    let along = [n[1] / flat, -n[0] / flat];

    let mesh = kernel.mesh(body, 0.01).map_err(|e| bad(e.to_string()))?;
    let points: Vec<Point3> = mesh
        .triangle_faces
        .iter()
        .enumerate()
        .filter(|(_, f)| **f == index)
        .flat_map(|(t, _)| (0..3).map(move |k| 3 * t + k))
        .filter_map(|i| {
            let v = *mesh.indices.get(i)? as usize;
            let p = mesh.positions.get(3 * v..3 * v + 3)?;
            Some(setup.program_point(Point3::new(
                f64::from(p[0]),
                f64::from(p[1]),
                f64::from(p[2]),
            )))
        })
        .collect();
    let low = points.iter().map(|p| p.z).fold(f64::INFINITY, f64::min);
    let high = points.iter().map(|p| p.z).fold(f64::NEG_INFINITY, f64::max);
    if !(low.is_finite() && high > low + 1e-3) {
        return Err(bad("the wall has no height"));
    }
    let slant = (high - low) / up[2];
    let found: Option<(u32, &Tool)> = match tool {
        Some(k) => library.tools.get(&k).map(|t| (k, t)),
        None => library
            .tools
            .iter()
            .filter(|(_, t)| t.kind == ToolKind::EndMill)
            .max_by(|a, b| {
                a.1.assembly()
                    .flute_length
                    .total_cmp(&b.1.assembly().flute_length)
                    .then(b.0.cmp(a.0))
            })
            .map(|(k, t)| (*k, t)),
    };
    let Some((number, cutter)) = found.filter(|(_, t)| t.kind == ToolKind::EndMill) else {
        return Err(CamError::NoTool(String::from("flat end mill")));
    };
    let flute = cutter.assembly().flute_length;
    if flute < slant + 0.5 {
        return Err(bad(format!(
            "the wall is {} mm up its slope and the tool cuts {} mm",
            round3(slant),
            round3(flute)
        )));
    }
    let r = cutter.diameter / 2.0;
    // The line along the bottom of the wall: every point's distance along
    // and, from one of the lowest, the rest of the way.
    let base = points
        .iter()
        .find(|p| p.z < low + 1e-6)
        .copied()
        .ok_or_else(|| bad("the wall has no bottom edge"))?;
    let distance = |p: &Point3| (p.x - base.x) * along[0] + (p.y - base.y) * along[1];
    let from = points.iter().map(&distance).fold(f64::INFINITY, f64::min) - r - 1.0;
    let to = points
        .iter()
        .map(&distance)
        .fold(f64::NEG_INFINITY, f64::max)
        + r
        + 1.0;
    // The tool's axis stands one radius off the wall.
    let tip_at = |s: f64, lift: f64| {
        Point3::new(
            round3(base.x + along[0] * s + n[0] * r + up[0] * lift),
            round3(base.y + along[1] * s + n[1] * r + up[1] * lift),
            round3(low + n[2] * r + up[2] * lift),
        )
    };
    let top = setup.clearance.max(2.0);
    let safe = round3(setup.safe_z.max(high + top));
    // Up the tool's own axis until the tip is at the safe height.
    let lift = (safe - (low + n[2] * r)) / up[2];
    let start_up = tip_at(from, lift);
    let end_up = tip_at(to, lift);
    let steps = vec![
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
            to: Point3::new(start_up.x, start_up.y, safe),
        }),
        Step::Event(Event::ToolAxis { direction: up }),
        Step::Move(Move::Rapid { to: start_up }),
        Step::Move(Move::Linear {
            to: tip_at(from, 0.0),
            feed: cutter.feed / 3.0,
        }),
        Step::Move(Move::Linear {
            to: tip_at(to, 0.0),
            feed: cutter.feed,
        }),
        Step::Move(Move::Linear {
            to: end_up,
            feed: cutter.feed,
        }),
        Step::Event(Event::ToolAxis {
            direction: [0.0, 0.0, 1.0],
        }),
        Step::Move(Move::Rapid {
            to: Point3::new(end_up.x, end_up.y, round3(safe + 1.0)),
        }),
        Step::Event(Event::ToolAxisOff),
        Step::Event(Event::Coolant { mode: Coolant::Off }),
    ];
    Ok(Operation {
        name: format!("Swarf a {} mm wall", round3(slant)),
        steps,
    })
}
