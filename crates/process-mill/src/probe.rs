// SPDX-License-Identifier: AGPL-3.0-or-later
//! Measuring a face with a touch probe (decision 0071).

use cndt_cam_core::{Event, Move, Operation, ProbeAction, ProbeFeature, Step};
use cndt_geom::Point3;
use cndt_model::cam::{Tool, ToolKind};
use cndt_model::{Document, Rebuilt};

use super::{CamError, Setup, ToolLibrary, round3, unique_face};

/// How far from a face a measurement starts.
const STAND_OFF: f64 = 5.0;
/// The protected positioning feed.
const TRAVEL: f64 = 2000.0;
/// The tolerance of a check that names none.
const TOLERANCE: f64 = 0.05;

/// The probe operation measuring `face`.
#[allow(clippy::too_many_arguments)]
pub(super) fn probe(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    face: &str,
    set_offset: bool,
    tolerance: Option<f64>,
    tool: Option<u32>,
    raw_top: Option<f64>,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let found: Option<(u32, &Tool)> = match tool {
        Some(n) => library.tools.get(&n).map(|t| (n, t)),
        None => library.find(|t| t.kind == ToolKind::Probe),
    };
    let Some((number, stylus)) = found.filter(|(_, t)| t.kind == ToolKind::Probe) else {
        return Err(CamError::NoTool(String::from(
            "touch probe: add one to the tools",
        )));
    };
    let r = stylus.diameter / 2.0;
    if set_offset && tolerance.is_some() {
        return Err(bad(String::from(
            "a measurement either sets the work offset or checks a tolerance",
        )));
    }
    let tolerance = tolerance.unwrap_or(TOLERANCE);
    if !(tolerance.is_finite() && tolerance > 0.0 && tolerance <= 5.0) {
        return Err(bad(format!(
            "a probing tolerance is more than 0 and at most 5 mm, not {tolerance}"
        )));
    }
    let action = if set_offset {
        ProbeAction::SetOffset {
            offset: setup.work_offset,
        }
    } else {
        ProbeAction::Check { tolerance }
    };
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let index = unique_face(rebuilt, face)?;
    // The middle of the face's largest triangle is surely on the face.
    let mesh = kernel.mesh(body, 0.05).map_err(|e| bad(e.to_string()))?;
    let mut on_face: Option<(f64, Point3, [f64; 2])> = None;
    for (t, f) in mesh.triangle_faces.iter().enumerate() {
        if *f != index {
            continue;
        }
        let corner = |k: usize| -> Option<Point3> {
            let v = *mesh.indices.get(3 * t + k)? as usize;
            let p = mesh.positions.get(3 * v..3 * v + 3)?;
            Some(setup.program_point(Point3::new(
                f64::from(p[0]),
                f64::from(p[1]),
                f64::from(p[2]),
            )))
        };
        let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
            continue;
        };
        let u = [b.x - a.x, b.y - a.y, b.z - a.z];
        let v = [c.x - a.x, c.y - a.y, c.z - a.z];
        let n = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        let area = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if on_face.as_ref().is_none_or(|(best, ..)| area > *best) {
            let middle = Point3::new(
                (a.x + b.x + c.x) / 3.0,
                (a.y + b.y + c.y) / 3.0,
                (a.z + b.z + c.z) / 3.0,
            );
            let heights = [a.z.min(b.z).min(c.z), a.z.max(b.z).max(c.z)];
            on_face = Some((area, middle, heights));
        }
    }
    let (_, middle, heights) = on_face.ok_or_else(|| bad(format!("{face} has no surface")))?;
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let at = |x: f64, y: f64, z: f64| Point3::new(round3(x), round3(y), round3(z));

    // Where the measurement starts, what it is, and where the tip touches.
    let (start, feature, touch, wanted) = if let Ok(round) = kernel.face_cylinder(body, index) {
        let along = setup.program_point(Point3::new(
            round.point.x + round.axis[0],
            round.point.y + round.axis[1],
            round.point.z + round.axis[2],
        ));
        let centre = setup.program_point(round.point);
        if (along.z - centre.z).abs() < 1.0 - 1e-9 {
            return Err(bad(String::from("the hole does not run along the spindle")));
        }
        // Inside a hole the face looks towards its axis; on a boss, away.
        let outward = [middle.x - centre.x, middle.y - centre.y];
        let normal = kernel_outward(&mesh, index, setup);
        if normal[0] * outward[0] + normal[1] * outward[1] > 0.0 {
            return Err(bad(String::from(
                "only holes are probed, not bosses, so far",
            )));
        }
        let reach = round.radius - r;
        if reach < 0.5 {
            return Err(bad(format!(
                "the {} mm stylus is too large for the {} mm hole",
                round3(stylus.diameter),
                round3(2.0 * round.radius)
            )));
        }
        let z = (heights[0] + heights[1]) / 2.0 - r;
        let start = at(centre.x, centre.y, z);
        let touch = [(reach, 0.0), (-reach, 0.0), (0.0, reach), (0.0, -reach)]
            .map(|(dx, dy)| at(centre.x + dx, centre.y + dy, z))
            .to_vec();
        (
            start,
            ProbeFeature::Bore {
                diameter: round3(2.0 * round.radius),
            },
            touch,
            "bore",
        )
    } else {
        let (_, model_normal) = kernel
            .face_plane(body, index)
            .map_err(|_| bad(String::from("only flat faces and holes are probed")))?;
        let origin = setup.program_point(Point3::new(0.0, 0.0, 0.0));
        let tip = setup.program_point(Point3::new(
            model_normal[0],
            model_normal[1],
            model_normal[2],
        ));
        let n = [tip.x - origin.x, tip.y - origin.y, tip.z - origin.z];
        let square = |v: f64| v.abs() > 1.0 - 1e-9;
        if n[2] > 1.0 - 1e-9 {
            let start = at(middle.x, middle.y, middle.z + STAND_OFF);
            (
                start,
                ProbeFeature::SurfaceZ {
                    at: round3(middle.z),
                },
                vec![at(middle.x, middle.y, middle.z)],
                "face",
            )
        } else if square(n[0]) || square(n[1]) {
            // The stylus's equator at the face's middle height.
            let z = middle.z - r;
            let out = r + STAND_OFF;
            let start = at(middle.x + n[0] * out, middle.y + n[1] * out, z);
            let touch = vec![at(middle.x + n[0] * r, middle.y + n[1] * r, z)];
            let feature = if square(n[0]) {
                ProbeFeature::SurfaceX {
                    at: round3(middle.x),
                }
            } else {
                ProbeFeature::SurfaceY {
                    at: round3(middle.y),
                }
            };
            (start, feature, touch, "wall")
        } else {
            return Err(bad(String::from(
                "the face is not square to X, Y or Z, or faces away from the spindle",
            )));
        }
    };
    let travel = |to: Point3| Step::Move(Move::Linear { to, feed: TRAVEL });
    let above = at(start.x, start.y, safe);
    let steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if stylus.description.is_empty() {
                format!("tool {number}")
            } else {
                stylus.description.clone()
            },
        }),
        Step::Move(Move::Rapid { to: above }),
        Step::Event(Event::ProbeOn),
        travel(start),
        Step::Event(Event::Probe {
            feature,
            action,
            touch,
        }),
        travel(above),
        Step::Event(Event::ProbeOff),
    ];
    let _ = document;
    Ok(Operation {
        name: match action {
            ProbeAction::SetOffset { offset } => {
                format!("Probe {wanted} to set G{}", 53 + u32::from(offset))
            }
            ProbeAction::Check { tolerance } => {
                format!("Probe {wanted} within {} mm", round3(tolerance))
            }
        },
        steps,
    })
}

/// The mean outward direction of a face's first triangle, in program X, Y.
fn kernel_outward(mesh: &cndt_geom::TriangleMesh, face: u32, setup: &Setup) -> [f64; 2] {
    let first = mesh.triangle_faces.iter().position(|f| *f == face);
    let corner = |k: usize| -> Option<Point3> {
        let v = *mesh.indices.get(3 * first? + k)? as usize;
        let p = mesh.positions.get(3 * v..3 * v + 3)?;
        Some(setup.program_point(Point3::new(
            f64::from(p[0]),
            f64::from(p[1]),
            f64::from(p[2]),
        )))
    };
    let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
        return [0.0, 0.0];
    };
    let u = [b.x - a.x, b.y - a.y, b.z - a.z];
    let v = [c.x - a.x, c.y - a.y, c.z - a.z];
    // Turning the part over mirrors the triangle's winding.
    let flip = if setup.facing() > 0.0 { 1.0 } else { -1.0 };
    [
        flip * (u[1] * v[2] - u[2] * v[1]),
        flip * (u[2] * v[0] - u[0] * v[2]),
    ]
}
