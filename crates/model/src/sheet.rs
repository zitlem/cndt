// SPDX-License-Identifier: AGPL-3.0-or-later
//! Sheet metal (decision 0079): a flat blank drawn as straight lines and
//! round holes, with flanges added on its edges and bends along lines
//! across it. The flat pattern and the folded solid come from one plan.
//!
//! A bend takes `angle × (radius + k × thickness)` of flat material, the
//! neutral-axis bend allowance of the standard textbooks.

use cndt_sketch::{EntityId, Geometry, Sketch};
use serde::{Deserialize, Serialize};

/// One fold.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fold {
    /// Adds a wall on an edge of the blank.
    Flange {
        /// The line of the outline.
        edge: EntityId,
        /// The flat wall beyond the bend, mm.
        length: f64,
        /// Degrees turned: positive up (along the sketch normal), negative
        /// down.
        angle: f64,
    },
    /// Folds what is beyond a line of the sketch.
    Bend {
        /// A construction line across the blank: the middle of the bend.
        line: EntityId,
        /// As for a flange. The smaller side is the one that moves.
        angle: f64,
    },
}

/// What a sheet-metal feature holds besides its sketch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetSpec {
    /// Millimetres.
    pub thickness: f64,
    /// Inside radius of the bends, mm.
    pub radius: f64,
    /// Where the neutral axis lies through the thickness, 0 to 1.
    pub k_factor: f64,
    /// In the order made.
    #[serde(default)]
    pub folds: Vec<Fold>,
}

/// The most a fold turns, degrees: more can run into the blank.
const MOST_ANGLE: f64 = 135.0;

impl SheetSpec {
    /// Flat material a bend of `angle` degrees takes.
    #[must_use]
    pub fn allowance(&self, angle: f64) -> f64 {
        angle.abs().to_radians() * (self.radius + self.k_factor * self.thickness)
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        let within = |v: f64, low: f64, high: f64| v.is_finite() && v >= low && v <= high;
        if !within(self.thickness, 0.05, 25.0) {
            return Err(String::from("sheet is from 0.05 to 25 mm thick"));
        }
        if !within(self.radius, 0.05, 100.0) {
            return Err(String::from(
                "a bend's inside radius is from 0.05 to 100 mm",
            ));
        }
        if !within(self.k_factor, 0.0, 1.0) {
            return Err(String::from("the K-factor is from 0 to 1"));
        }
        for fold in &self.folds {
            let angle = match *fold {
                Fold::Flange { length, angle, .. } => {
                    if !within(length, 0.1, 10_000.0) {
                        return Err(format!(
                            "a flange's length must be more than 0, not {length}"
                        ));
                    }
                    angle
                }
                Fold::Bend { angle, .. } => angle,
            };
            if !within(angle.abs(), 1.0, MOST_ANGLE) {
                return Err(format!(
                    "a bend turns 1 to {MOST_ANGLE} degrees either way, not {angle}"
                ));
            }
        }
        Ok(())
    }
}

/// A point of the sketch plane.
pub type P = [f64; 2];

/// What turns up out of the blank at one bend.
#[derive(Debug, Clone, PartialEq)]
pub struct Leg {
    /// Where the bend starts: a point of the hinge line.
    pub origin: P,
    /// Along the hinge: the sketch normal crossed with `out`.
    pub along: P,
    /// Away from the blank, square to the hinge.
    pub out: P,
    /// Where the bend runs along the hinge.
    pub span: [f64; 2],
    /// The flat wall beyond the bend, as (along, out) with `out` measured
    /// from the hinge line, so it starts at the allowance.
    pub wall: Vec<P>,
    /// Degrees, signed.
    pub angle: f64,
}

/// A sheet laid out flat and ready to fold.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    /// The part of the blank that stays flat, anticlockwise.
    pub base: Vec<P>,
    /// Round holes, all in the part that stays flat.
    pub holes: Vec<(P, f64)>,
    /// The folded walls.
    pub legs: Vec<Leg>,
    /// The outline to cut, anticlockwise.
    pub flat: Vec<P>,
    /// The middle of each bend, with its angle.
    pub bend_lines: Vec<(P, P, f64)>,
}

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1]]
}
fn add(a: P, b: P, s: f64) -> P {
    [a[0] + b[0] * s, a[1] + b[1] * s]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn cross(a: P, b: P) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn area(points: &[P]) -> f64 {
    points
        .iter()
        .zip(points.iter().cycle().skip(1))
        .map(|(a, b)| cross(*a, *b))
        .sum::<f64>()
        / 2.0
}

/// The part of a polygon where `side(point) <= 0`, which must be one piece.
fn clip(points: &[P], side: impl Fn(P) -> f64) -> Result<Vec<P>, String> {
    let mut out = Vec::new();
    let mut crossings = 0;
    for (a, b) in points.iter().zip(points.iter().cycle().skip(1)) {
        let (da, db) = (side(*a), side(*b));
        if da <= 1e-9 {
            out.push(*a);
        }
        if (da > 1e-9 && db < -1e-9) || (da < -1e-9 && db > 1e-9) {
            out.push(add(*a, sub(*b, *a), da / (da - db)));
        }
        if (da > 1e-9) != (db > 1e-9) {
            crossings += 1;
        }
    }
    if crossings != 2 || out.len() < 3 {
        return Err(String::from(
            "a bend line must cross the blank once, from one side to the other",
        ));
    }
    Ok(out)
}

/// The outline, ready to fold.
struct Blank {
    points: Vec<P>,
    edges: Vec<EntityId>,
    holes: Vec<(P, f64)>,
}

/// The outline as points, anticlockwise, with the line each edge came from,
/// and the round holes.
fn blank(sketch: &Sketch) -> Result<Blank, String> {
    let profiles = sketch.profiles();
    let mut found = profiles.profiles.iter().filter(|p| p.depth == 0);
    let (Some(profile), None) = (found.next(), found.next()) else {
        return Err(String::from("the blank needs exactly one closed outline"));
    };
    let at = |id: EntityId| -> Result<P, String> {
        sketch
            .point(id)
            .map(|p| [p.x, p.y])
            .ok_or_else(|| String::from("a point of the outline is missing"))
    };
    let mut points = Vec::new();
    let mut edges = Vec::new();
    for curve in &profile.outer.curves {
        let Some(Geometry::Line { start, end }) = sketch.entity(curve.entity).map(|e| &e.geometry)
        else {
            return Err(String::from("a blank's outline is straight lines only"));
        };
        points.push(at(if curve.reversed { *end } else { *start })?);
        edges.push(curve.entity);
    }
    if area(&points) < 0.0 {
        points.reverse();
        // Edge i now runs between the reversed points i and i + 1.
        edges.reverse();
        edges.rotate_left(1);
    }
    let mut holes = Vec::new();
    for hole in &profile.holes {
        let round = match hole.curves.as_slice() {
            [one] => match sketch.entity(one.entity).map(|e| &e.geometry) {
                Some(Geometry::Circle { center, radius }) => Some((at(*center)?, *radius)),
                _ => None,
            },
            _ => None,
        };
        holes.push(round.ok_or_else(|| String::from("openings in a blank are round holes only"))?);
    }
    Ok(Blank {
        points,
        edges,
        holes,
    })
}

/// Lays a sheet out.
///
/// # Errors
///
/// A reason when the blank or a fold cannot be made.
pub fn layout(sketch: &Sketch, spec: &SheetSpec) -> Result<Layout, String> {
    let Blank {
        points: outline,
        edges,
        holes,
    } = blank(sketch)?;
    let n = outline.len();
    let point = |i: usize| outline.get(i % n).copied().unwrap_or_default();
    let mut base = outline.clone();
    let mut legs = Vec::new();
    let mut bend_lines = Vec::new();
    // Walls added on each edge, so the flat outline can take them in order.
    let mut added: Vec<Option<(P, f64)>> = vec![None; n];
    for fold in &spec.folds {
        let Fold::Bend { line, angle } = *fold else {
            continue;
        };
        let ends = match sketch.entity(line) {
            Some(e) if e.construction => match e.geometry {
                Geometry::Line { start, end } => sketch.point(start).zip(sketch.point(end)),
                _ => None,
            },
            _ => None,
        };
        let (a, b) = ends.ok_or_else(|| {
            String::from("a bend line is a construction line of the blank's sketch")
        })?;
        let (a, b) = ([a.x, a.y], [b.x, b.y]);
        let d = sub(b, a);
        let length = d[0].hypot(d[1]);
        if length < 1e-6 {
            return Err(String::from("the bend line has no length"));
        }
        let mut out = [d[1] / length, -d[0] / length];
        let one = clip(&base, |p| dot(sub(p, a), out))?;
        if area(&one) < area(&base) / 2.0 {
            out = [-out[0], -out[1]];
        }
        let allowance = spec.allowance(angle);
        let origin = add(a, out, -allowance / 2.0);
        let beyond = |p: P| dot(sub(p, origin), out);
        // The sketch normal crossed with `out`.
        let along = [-out[1], out[0]];
        let kept = clip(&base, beyond)?;
        let wall = clip(&base, |p| allowance - beyond(p))?;
        let span = |points: &[P], at: f64| {
            let on: Vec<f64> = points
                .iter()
                .filter(|p| (beyond(**p) - at).abs() < 1e-6)
                .map(|p| dot(sub(*p, origin), along))
                .collect();
            [
                on.iter().copied().fold(f64::INFINITY, f64::min),
                on.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            ]
        };
        let (near, far) = (span(&kept, 0.0), span(&wall, allowance));
        if (near[0] - far[0]).abs() > 1e-6 || (near[1] - far[1]).abs() > 1e-6 {
            return Err(String::from(
                "the blank's sides must cross a bend square to its line",
            ));
        }
        if holes.iter().any(|(c, r)| beyond(*c) + r > 0.0) {
            return Err(String::from(
                "holes must lie on the side of a bend that stays flat",
            ));
        }
        let middle = add(origin, out, allowance / 2.0);
        bend_lines.push((
            add(middle, along, near[0]),
            add(middle, along, near[1]),
            angle,
        ));
        legs.push(Leg {
            origin,
            along,
            out,
            span: near,
            wall: wall
                .iter()
                .map(|p| [dot(sub(*p, origin), along), beyond(*p)])
                .collect(),
            angle,
        });
        base = kept;
    }
    for fold in &spec.folds {
        let Fold::Flange {
            edge,
            length,
            angle,
        } = *fold
        else {
            continue;
        };
        let i = edges
            .iter()
            .position(|e| *e == edge)
            .ok_or_else(|| String::from("a flange goes on a line of the blank's outline"))?;
        let (a, b) = (point(i), point(i + 1));
        let on_base = |p: P| base.iter().any(|q| (q[0] - p[0]).hypot(q[1] - p[1]) < 1e-6);
        if !on_base(a) || !on_base(b) {
            return Err(String::from(
                "a bend has moved that edge; flange a flat one",
            ));
        }
        let convex =
            |i: usize| cross(sub(point(i), point(i + n - 1)), sub(point(i + 1), point(i))) > 0.0;
        if !convex(i) || !convex(i + 1) {
            return Err(String::from("a flange cannot go beside an inside corner"));
        }
        let d = sub(b, a);
        let span = d[0].hypot(d[1]);
        let along = [d[0] / span, d[1] / span];
        let out = [along[1], -along[0]];
        let allowance = spec.allowance(angle);
        let reach = allowance + length;
        let slot = added
            .get_mut(i)
            .ok_or_else(|| String::from("there is no such edge"))?;
        if slot.replace((out, reach)).is_some() {
            return Err(String::from("that edge already has a flange"));
        }
        let middle = add(a, out, allowance / 2.0);
        bend_lines.push((middle, add(middle, along, span), angle));
        legs.push(Leg {
            origin: a,
            along,
            out,
            span: [0.0, span],
            wall: vec![
                [0.0, allowance],
                [0.0, reach],
                [span, reach],
                [span, allowance],
            ],
            angle,
        });
    }
    let mut flat = Vec::new();
    for (i, wall) in added.iter().enumerate() {
        flat.push(point(i));
        if let Some((out, reach)) = wall {
            flat.push(add(point(i), *out, *reach));
            flat.push(add(point(i + 1), *out, *reach));
            // The next edge starts at the corner again.
            flat.push(point(i + 1));
        }
    }
    flat.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-9);
    Ok(Layout {
        base,
        holes,
        legs,
        flat,
        bend_lines,
    })
}
