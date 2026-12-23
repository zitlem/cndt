// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where a sketch lies in space.

use super::*;

/// Where a sketch sits in the model: its origin, axes and normal, all in
/// model coordinates. Counter-clockwise in the sketch is counter-clockwise
/// about the normal.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Frame {
    /// Sketch (0, 0).
    pub origin: Point3,
    /// Sketch +X, a unit vector.
    pub x: [f64; 3],
    /// Sketch +Y, a unit vector.
    pub y: [f64; 3],
    /// The sketch's normal: out of the part for a face sketch.
    pub normal: [f64; 3],
}

pub(super) fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(super) fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn unit(a: [f64; 3]) -> Option<[f64; 3]> {
    let length = dot(a, a).sqrt();
    (length > 1e-9).then(|| [a[0] / length, a[1] / length, a[2] / length])
}

impl Frame {
    /// The frame of an origin plane, or `None` for a face.
    #[must_use]
    pub fn of_origin_plane(plane: &Plane) -> Option<Self> {
        let o = Point3::new(0.0, 0.0, 0.0);
        let (x, y) = match plane {
            Plane::Xy => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
            Plane::Xz => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            Plane::Yz => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            Plane::Face(_) | Plane::Work(_) => return None,
        };
        Some(Self {
            origin: o,
            x,
            y,
            normal: cross(x, y),
        })
    }

    /// The frame of a flat face through `point` with outward `normal`. The
    /// origin is the model origin projected onto the face, and X is the
    /// model X axis projected onto it (model Y when X is along the normal),
    /// so a top face's sketch coordinates are the model's X and Y.
    #[must_use]
    pub fn on_face(point: Point3, normal: [f64; 3]) -> Option<Self> {
        let n = unit(normal)?;
        let p = [point.x, point.y, point.z];
        let d = dot(p, n);
        let origin = Point3::new(n[0] * d, n[1] * d, n[2] * d);
        let project = |a: [f64; 3]| {
            let k = dot(a, n);
            unit([a[0] - k * n[0], a[1] - k * n[1], a[2] - k * n[2]])
        };
        let x = project([1.0, 0.0, 0.0]).or_else(|| project([0.0, 1.0, 0.0]))?;
        Some(Self {
            origin,
            x,
            y: cross(n, x),
            normal: n,
        })
    }

    /// A sketch point in model coordinates.
    #[must_use]
    pub fn at(&self, x: f64, y: f64) -> Point3 {
        let o = self.origin;
        Point3::new(
            o.x + x * self.x[0] + y * self.y[0],
            o.y + x * self.x[1] + y * self.y[1],
            o.z + x * self.x[2] + y * self.y[2],
        )
    }
}

/// Where a sketch could be placed, or why not.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FrameStatus {
    /// Placed.
    Ok {
        /// The frame.
        frame: Frame,
    },
    /// Its face could not be found; says why.
    Failed {
        /// The reason.
        reason: String,
    },
}

/// Finds a sketch's frame on the part as it is at this point of the
/// timeline. A face name must match exactly one flat face: none or several
/// is reported, never guessed (decision 0012).
pub(super) fn resolve(
    document: &Document,
    plane: &Plane,
    part: Option<&(Body, Names)>,
    kernel: &dyn Kernel,
) -> Result<Frame, String> {
    if let Some(frame) = Frame::of_origin_plane(plane) {
        return Ok(frame);
    }
    if let Plane::Work(id) = plane {
        let Some(Reference::WorkPlane { base, offset, .. }) = document.reference(*id) else {
            return Err(format!("its work plane ({id}) does not exist"));
        };
        let origin_plane = match base {
            OriginPlane::Xy => Plane::Xy,
            OriginPlane::Xz => Plane::Xz,
            OriginPlane::Yz => Plane::Yz,
        };
        let mut frame =
            Frame::of_origin_plane(&origin_plane).ok_or_else(|| String::from("unknown plane"))?;
        frame.origin = Point3::new(
            frame.normal[0] * offset,
            frame.normal[1] * offset,
            frame.normal[2] * offset,
        );
        return Ok(frame);
    }
    let Plane::Face(token) = plane else {
        return Err(String::from("unknown plane"));
    };
    let Some((body, names)) = part else {
        return Err(format!(
            "its face ({token}) does not exist at this point of the timeline"
        ));
    };
    let matches: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, n)| n.iter().any(|name| name.to_string() == *token))
        .map(|(i, _)| i)
        .collect();
    let face = match matches.as_slice() {
        [one] => u32::try_from(*one).map_err(|_| String::from("too many faces"))?,
        [] => {
            return Err(format!(
                "the face it is on ({token}) no longer exists; edit the sketch and pick a face again"
            ));
        }
        _ => {
            return Err(format!(
                "the face it is on ({token}) is now split into {} faces; edit the sketch and pick one",
                matches.len()
            ));
        }
    };
    let (point, normal) = kernel.face_plane(body, face).map_err(|e| e.to_string())?;
    Frame::on_face(point, normal).ok_or_else(|| String::from("the face has no usable normal"))
}

/// A loop as kernel curves, with the sketch curve of each.
pub(super) fn loop_curves(
    sketch: &Sketch,
    frame: &Frame,
    l: &Loop,
) -> Result<Vec<(Curve, EntityId)>, String> {
    let point = |id: EntityId| {
        sketch
            .point(id)
            .map(|p| frame.at(p.x, p.y))
            .ok_or_else(|| format!("{id} is missing"))
    };
    let mut out = Vec::with_capacity(l.curves.len());
    for c in &l.curves {
        let curve = match sketch.entity(c.entity).map(|e| &e.geometry) {
            Some(Geometry::Line { start, end }) => {
                let (a, b) = if c.reversed {
                    (*end, *start)
                } else {
                    (*start, *end)
                };
                Curve::Line {
                    start: point(a)?,
                    end: point(b)?,
                }
            }
            Some(Geometry::Arc { center, start, end }) => Curve::Arc {
                center: point(*center)?,
                start: point(*start)?,
                end: point(*end)?,
            },
            Some(Geometry::Circle { center, radius }) => Curve::Circle {
                center: point(*center)?,
                radius: *radius,
            },
            Some(Geometry::Ellipse {
                center,
                major,
                minor,
            }) => Curve::Ellipse {
                center: point(*center)?,
                major: point(*major)?,
                minor: *minor,
            },
            Some(Geometry::Spline { through, closed }) => {
                let mut points = through
                    .iter()
                    .map(|p| point(*p))
                    .collect::<Result<Vec<_>, _>>()?;
                // A loop running the other way round is the same curve
                // through the same points reversed.
                if c.reversed {
                    points.reverse();
                }
                Curve::Spline {
                    points,
                    closed: *closed,
                }
            }
            _ => return Err(format!("{} is not a curve", c.entity)),
        };
        out.push((curve, c.entity));
    }
    Ok(out)
}
