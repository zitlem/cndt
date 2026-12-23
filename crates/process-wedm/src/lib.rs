// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3: wire EDM (decision 0074). The wire runs on a flat face's
//! outline offset by its radius and the spark gap. X and Y are the lower
//! guide's path at the part's bottom; a tapered or four-axis cut also gives
//! the upper path at the part's top.
//!
//! Coordinates: X0 Y0 at the front-left corner of the part's box, as a
//! milling setup on the top has it; Z plays no part.

use cndt_cam_core::{ArcDirection, Event, Move, Operation, Program, Step};
use cndt_geom::Point3;
use cndt_kernel::{Kernel, OutlineSegment};
use cndt_model::cam::{OperationDef, SetupEntry, WireSetup};
use cndt_model::{Document, Rebuilt};

/// The steepest taper offered.
pub const MOST_TAPER: f64 = 30.0;
/// The default length of a lead-in.
const LEAD: f64 = 5.0;
/// How much of the cut is left until the operator has secured the drop-out.
const BRIDGE: f64 = 3.0;
/// How far inside the offset a path point may be before it counts as cutting
/// the part: the offsetter's own tolerance.
const TOLERANCE: f64 = 0.005;

/// A planned wire program.
#[derive(Debug, Clone)]
pub struct Cut {
    /// The toolpath.
    pub program: Program,
    /// Things the user should know.
    pub notes: Vec<String>,
    /// The part's thickness: the height of the upper path's plane.
    pub thickness: f64,
    /// The model point that is program X0 Y0 on the part's bottom.
    pub origin: Point3,
}

fn round4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

/// One piece of a path: a line, or an arc about a centre.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Piece {
    start: [f64; 2],
    end: [f64; 2],
    /// Centre and whether anticlockwise.
    arc: Option<([f64; 2], bool)>,
}

fn pieces(segments: &[OutlineSegment], origin: Point3) -> Vec<Piece> {
    let p = |q: Point3| [q.x - origin.x, q.y - origin.y];
    segments
        .iter()
        .map(|s| match *s {
            OutlineSegment::Line { start, end } => Piece {
                start: p(start),
                end: p(end),
                arc: None,
            },
            OutlineSegment::Arc {
                start,
                end,
                center,
                ccw,
            } => Piece {
                start: p(start),
                end: p(end),
                arc: Some((p(center), ccw)),
            },
        })
        .collect()
}

fn reversed(path: &[Piece]) -> Vec<Piece> {
    path.iter()
        .rev()
        .map(|p| Piece {
            start: p.end,
            end: p.start,
            arc: p.arc.map(|(c, ccw)| (c, !ccw)),
        })
        .collect()
}

fn sweep(p: &Piece, c: [f64; 2], ccw: bool) -> (f64, f64) {
    let tau = std::f64::consts::TAU;
    let a0 = (p.start[1] - c[1]).atan2(p.start[0] - c[0]);
    let a1 = (p.end[1] - c[1]).atan2(p.end[0] - c[0]);
    let mut s = if ccw {
        (a1 - a0).rem_euclid(tau)
    } else {
        -(a0 - a1).rem_euclid(tau)
    };
    if s.abs() < 1e-9 {
        s = if ccw { tau } else { -tau };
    }
    (a0, s)
}

fn length(p: &Piece) -> f64 {
    match p.arc {
        None => (p.end[0] - p.start[0]).hypot(p.end[1] - p.start[1]),
        Some((c, ccw)) => {
            let r = (p.start[0] - c[0]).hypot(p.start[1] - c[1]);
            r * sweep(p, c, ccw).1.abs()
        }
    }
}

fn point(p: &Piece, t: f64) -> [f64; 2] {
    match p.arc {
        None => [
            p.start[0] + (p.end[0] - p.start[0]) * t,
            p.start[1] + (p.end[1] - p.start[1]) * t,
        ],
        Some((c, ccw)) => {
            let r = (p.start[0] - c[0]).hypot(p.start[1] - c[1]);
            let (a0, s) = sweep(p, c, ccw);
            let a = a0 + s * t;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        }
    }
}

/// Splits a piece a fraction `t` along.
fn split(p: &Piece, t: f64) -> (Piece, Piece) {
    let middle = point(p, t);
    (
        Piece { end: middle, ..*p },
        Piece {
            start: middle,
            ..*p
        },
    )
}

/// Points round a path, close enough to judge distances from it.
fn samples(path: &[Piece]) -> Vec<[f64; 2]> {
    path.iter()
        .flat_map(|p| {
            let n = (length(p) / 0.2).ceil().clamp(1.0, 5000.0) as usize;
            (0..n).map(move |k| point(p, k as f64 / n as f64))
        })
        .collect()
}

fn distance(p: [f64; 2], piece: &Piece) -> f64 {
    let to = |q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]);
    match piece.arc {
        None => {
            let d = [piece.end[0] - piece.start[0], piece.end[1] - piece.start[1]];
            let l2 = d[0] * d[0] + d[1] * d[1];
            let t = if l2 > 1e-12 {
                (((p[0] - piece.start[0]) * d[0] + (p[1] - piece.start[1]) * d[1]) / l2)
                    .clamp(0.0, 1.0)
            } else {
                0.0
            };
            to(point(piece, t))
        }
        Some((c, ccw)) => {
            let r = (piece.start[0] - c[0]).hypot(piece.start[1] - c[1]);
            let (a0, s) = sweep(piece, c, ccw);
            let a = (p[1] - c[1]).atan2(p[0] - c[0]);
            let tau = std::f64::consts::TAU;
            let along = if ccw {
                (a - a0).rem_euclid(tau)
            } else {
                (a0 - a).rem_euclid(tau)
            };
            if along <= s.abs() {
                (to(c) - r).abs()
            } else {
                to(piece.start).min(to(piece.end))
            }
        }
    }
}

fn inside(p: [f64; 2], polygon: &[[f64; 2]]) -> bool {
    let n = polygon.len();
    let mut found = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (polygon.get(i), polygon.get((i + 1) % n)) else {
            continue;
        };
        if (a[1] > p[1]) != (b[1] > p[1])
            && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0])
        {
            found = !found;
        }
    }
    found
}

/// Whether the wire, running along `path`, ever comes nearer the outline
/// `edge` than `keep` or crosses to the part's side of it. `part_inside`
/// when the part is inside the outline (an outside cut).
fn cuts_the_part(path: &[Piece], edge: &[Piece], keep: f64, part_inside: bool) -> bool {
    let polygon = samples(edge);
    samples(path)
        .into_iter()
        .chain(path.last().map(|p| p.end))
        .any(|p| {
            let near = edge
                .iter()
                .map(|e| distance(p, e))
                .fold(f64::INFINITY, f64::min);
            near < keep - TOLERANCE || inside(p, &polygon) == part_inside
        })
}

/// The loop running the way the wire cuts it, beginning with its longest
/// straight side.
fn ordered(path: Vec<Piece>, clockwise: bool) -> Vec<Piece> {
    let polygon = samples(&path);
    let n = polygon.len();
    let area: f64 = (0..n)
        .filter_map(|i| Some((polygon.get(i)?, polygon.get((i + 1) % n)?)))
        .map(|(a, b)| a[0] * b[1] - b[0] * a[1])
        .sum();
    let mut path = if (area < 0.0) == clockwise {
        path
    } else {
        reversed(&path)
    };
    // Lengths are compared as written, so sides that are equal stay equal.
    let longest = path
        .iter()
        .enumerate()
        .filter(|(_, p)| p.arc.is_none())
        .max_by(|a, b| {
            round4(length(a.1)).total_cmp(&round4(length(b.1))).then(
                round4(a.1.start[1] + a.1.end[1]).total_cmp(&round4(b.1.start[1] + b.1.end[1])),
            )
        })
        .map(|(i, _)| i);
    path.rotate_left(longest.unwrap_or(0));
    path
}

/// `upper` turned so each of its pieces is the one over the same piece of
/// `lower`: the rotation that brings their corners closest together.
fn aligned(mut upper: Vec<Piece>, lower: &[Piece]) -> Vec<Piece> {
    let n = upper.len();
    let apart = |k: usize| {
        lower
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                let q = upper.get((i + k) % n.max(1))?;
                Some((p.start[0] - q.start[0]).hypot(p.start[1] - q.start[1]))
            })
            .sum::<f64>()
    };
    let best = (0..n)
        .min_by(|&a, &b| apart(a).total_cmp(&apart(b)))
        .unwrap_or(0);
    upper.rotate_left(best);
    upper
}

/// The loop starting and ending half way along its first piece, when that is
/// straight.
fn halved(mut path: Vec<Piece>) -> Vec<Piece> {
    if let Some(first) = path.first().copied()
        && first.arc.is_none()
    {
        let (before, after) = split(&first, 0.5);
        path.remove(0);
        path.insert(0, after);
        path.push(before);
    }
    path
}

/// What one operation cuts: the lower path and, when it leans, the upper.
struct Shape {
    lower: Vec<Piece>,
    upper: Option<Vec<Piece>>,
}

struct Context<'a> {
    kernel: &'a dyn Kernel,
    rebuilt: &'a Rebuilt,
    origin: Point3,
    thickness: f64,
    wire: WireSetup,
}

impl Context<'_> {
    fn face(&self, name: &str) -> Result<u32, String> {
        let found: Vec<usize> = self
            .rebuilt
            .faces
            .iter()
            .enumerate()
            .filter(|(_, names)| names.iter().any(|n| n.to_string() == name))
            .map(|(i, _)| i)
            .collect();
        match found[..] {
            [one] => u32::try_from(one).map_err(|_| String::from("too many faces")),
            [] => Err(format!("the face {name} no longer exists; pick it again")),
            _ => Err(format!("the face {name} is split; pick one part of it")),
        }
    }

    /// The outline loop `hole` of a flat face (0 the outside, 1 onwards its
    /// openings), as it is and offset for the wire with `extra` more.
    fn outline(
        &self,
        face: u32,
        hole: u32,
        extra: f64,
    ) -> Result<(Vec<Piece>, Vec<Piece>), String> {
        let body = self
            .rebuilt
            .body
            .as_ref()
            .ok_or("there is no part to cut")?;
        let (_, normal) = self
            .kernel
            .face_plane(body, face)
            .map_err(|_| String::from("pick a flat face"))?;
        if normal[2].abs() < 1.0 - 1e-9 {
            return Err(String::from(
                "the face must be square to the wire (parallel to XY)",
            ));
        }
        let offset = self.wire.diameter / 2.0 + self.wire.gap;
        // Outside cuts grow the face; openings shrink when it grows.
        let loops = |distance: f64| {
            self.kernel
                .face_loops(body, face, distance)
                .map_err(|e| format!("the outline cannot be offset: {e}"))
        };
        let exact = loops(0.0)?;
        let grown = loops(offset + extra)?;
        if exact.len() != grown.len() {
            return Err(String::from(
                "an opening closes up when offset by the wire: use a thinner wire or less taper",
            ));
        }
        let index = hole as usize;
        let pick = |loops: &[Vec<OutlineSegment>]| {
            loops
                .get(index)
                .map(|l| pieces(l, self.origin))
                .ok_or_else(|| format!("that face has no opening {hole}"))
        };
        Ok((pick(&exact)?, pick(&grown)?))
    }

    fn shape(&self, face: &str, hole: u32, taper: f64, top: Option<&str>) -> Result<Shape, String> {
        let face = self.face(face)?;
        let outside = hole == 0;
        let keep = self.wire.diameter / 2.0 + self.wire.gap;
        let (edge, lower) = self.outline(face, hole, 0.0)?;
        // Climb or not makes no difference to a wire: outside clockwise,
        // openings anticlockwise, so it starts the same way each time.
        let lower = ordered(lower, outside);
        if cuts_the_part(&lower, &edge, keep, outside) {
            return Err(String::from(
                "the wire cannot follow that outline without cutting into the part",
            ));
        }
        let upper = match (top, taper.abs() > 1e-9) {
            (Some(_), true) => {
                return Err(String::from("give a taper or a top outline, not both"));
            }
            (Some(top), false) => {
                let top = self.face(top)?;
                let (top_edge, upper) = self.outline(top, hole, 0.0)?;
                let upper = aligned(ordered(upper, outside), &lower);
                if cuts_the_part(&upper, &top_edge, keep, outside) {
                    return Err(String::from("the top outline cannot be followed"));
                }
                Some(upper)
            }
            (None, true) => {
                // A positive taper makes the top larger than the bottom, for
                // an outline; an opening larger at the top too.
                let lean = self.thickness * taper.to_radians().tan();
                let extra = if outside { lean } else { -lean };
                let (_, upper) = self.outline(face, hole, extra)?;
                let upper = aligned(ordered(upper, outside), &lower);
                if upper.len() != lower.len() {
                    return Err(String::from(
                        "the taper changes the outline's corners over this thickness: use less \\
                         taper",
                    ));
                }
                Some(upper)
            }
            (None, false) => None,
        };
        if let Some(upper) = &upper
            && upper.len() != lower.len()
        {
            return Err(String::from(
                "the two outlines need the same number of sides and arcs to cut between them",
            ));
        }
        // Both are halved at the same place.
        Ok(Shape {
            upper: upper.map(halved),
            lower: halved(lower),
        })
    }

    fn operation(
        &self,
        face: &str,
        hole: u32,
        lead: Option<f64>,
        taper: Option<f64>,
        top: Option<&str>,
    ) -> Result<Operation, String> {
        let taper = taper.unwrap_or(0.0);
        if !(taper.is_finite() && taper.abs() <= MOST_TAPER) {
            return Err(format!(
                "a taper is at most {MOST_TAPER} degrees, not {taper}"
            ));
        }
        let lead = lead.unwrap_or(LEAD);
        if !(lead.is_finite() && lead >= 0.5) {
            return Err(format!("a lead-in is at least 0.5 mm, not {lead}"));
        }
        let shape = self.shape(face, hole, taper, top)?;
        let outside = hole == 0;
        // Two arcs of one cut must turn the same way about their centres;
        // where the outlines differ they are cut as short lines.
        let (lower, upper) = match shape.upper {
            Some(upper) if top.is_some() => chords(&shape.lower, &upper),
            Some(upper) => (shape.lower, Some(upper)),
            None => (shape.lower, None),
        };
        let first = lower.first().ok_or("the outline is empty")?;
        let start = first.start;
        // Square to the wall, away from the part.
        let ahead = point(first, 1e-4);
        let t = [ahead[0] - start[0], ahead[1] - start[1]];
        let l = t[0].hypot(t[1]).max(1e-12);
        // Away from the part is left of travel either way round.
        let n = [-t[1] / l, t[0] / l];
        let from = [start[0] + n[0] * lead, start[1] + n[1] * lead];
        let lead_piece = Piece {
            start: from,
            end: start,
            arc: None,
        };
        let face_index = self.face(face)?;
        let (edge, _) = self.outline(face_index, hole, 0.0)?;
        let keep = self.wire.diameter / 2.0 + self.wire.gap;
        if cuts_the_part(&[lead_piece], &edge, keep, outside) {
            return Err(String::from(
                "the lead-in would cut into the part: make it shorter",
            ));
        }
        let lift = |p: [f64; 2], z: f64| Point3::new(round4(p[0]), round4(p[1]), z);
        let upper_point = |k: Option<&Piece>, at_end: bool| -> Option<[f64; 2]> {
            k.map(|p| if at_end { p.end } else { p.start })
        };
        let first_upper = upper.as_ref().and_then(|u| u.first());
        let mut steps = vec![Step::Move(Move::Rapid {
            to: lift(from, 0.0),
        })];
        steps.push(Step::Event(Event::WireThread));
        let cut = |steps: &mut Vec<Step>, piece: &Piece, above: Option<&Piece>| {
            if let Some(above) = above {
                steps.push(Step::Event(Event::WireUpper {
                    to: lift(above.end, self.thickness),
                    center: above.arc.map(|(c, _)| lift(c, self.thickness)),
                }));
            }
            let to = lift(piece.end, 0.0);
            steps.push(Step::Move(match piece.arc {
                None => Move::Linear { to, feed: 1.0 },
                Some((c, ccw)) => Move::Arc {
                    to,
                    center: lift(c, 0.0),
                    direction: if ccw {
                        ArcDirection::CounterClockwise
                    } else {
                        ArcDirection::Clockwise
                    },
                    feed: 1.0,
                },
            }));
        };
        // In, the upper guide going straight from over the start.
        let lead_upper = upper_point(first_upper, false).map(|end| Piece {
            start: from,
            end,
            arc: None,
        });
        cut(&mut steps, &lead_piece, lead_upper.as_ref());
        // Stop with a bridge left, so the drop-out can be held.
        let total: f64 = lower.iter().map(length).sum();
        let stop_at = (total - BRIDGE).max(total * 0.5);
        let mut travelled = 0.0;
        for (k, piece) in lower.iter().enumerate() {
            let above = upper.as_ref().and_then(|u| u.get(k));
            let l = length(piece);
            if travelled < stop_at && travelled + l >= stop_at {
                let t = ((stop_at - travelled) / l.max(1e-12)).clamp(0.0, 1.0);
                let (a, b) = split(piece, t);
                let split_upper = above.map(|u| split(u, t));
                if length(&a) > 1e-4 {
                    cut(&mut steps, &a, split_upper.as_ref().map(|s| &s.0));
                }
                steps.push(Step::Event(Event::ProgramStop { optional: false }));
                if length(&b) > 1e-4 {
                    cut(&mut steps, &b, split_upper.as_ref().map(|s| &s.1));
                }
            } else {
                cut(&mut steps, piece, above);
            }
            travelled += l;
        }
        // Back out the way it came.
        let out_upper = upper_point(first_upper, false).map(|_| Piece {
            start,
            end: from,
            arc: None,
        });
        cut(
            &mut steps,
            &Piece {
                start,
                end: from,
                arc: None,
            },
            out_upper.as_ref(),
        );
        steps.push(Step::Event(Event::WireCut));
        Ok(Operation {
            name: format!(
                "{}{}",
                if outside {
                    String::from("Cut the outline")
                } else {
                    format!("Cut opening {hole}")
                },
                if taper.abs() > 1e-9 {
                    format!(" with {taper} degrees taper")
                } else if top.is_some() {
                    String::from(" between two outlines")
                } else {
                    String::new()
                }
            ),
            steps,
        })
    }
}

/// Both paths cut into the same number of short lines, piece for piece.
fn chords(lower: &[Piece], upper: &[Piece]) -> (Vec<Piece>, Option<Vec<Piece>>) {
    let mut a = Vec::new();
    let mut b = Vec::new();
    for (p, q) in lower.iter().zip(upper) {
        let n = if p.arc.is_none() && q.arc.is_none() {
            1
        } else {
            (length(p).max(length(q)) / 0.25).ceil().clamp(1.0, 2000.0) as usize
        };
        for k in 0..n {
            let (t0, t1) = (k as f64 / n as f64, (k + 1) as f64 / n as f64);
            for (out, piece) in [(&mut a, p), (&mut b, q)] {
                out.push(Piece {
                    start: point(piece, t0),
                    end: point(piece, t1),
                    arc: None,
                });
            }
        }
    }
    (a, Some(b))
}

/// Plans one wire setup.
///
/// # Errors
///
/// A reason in words when the setup is not a wire's or an outline cannot be
/// cut safely.
pub fn plan(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn Kernel,
    entry: &SetupEntry,
) -> Result<Cut, String> {
    let wire = entry.setup.wire.ok_or("that is not a wire EDM setup")?;
    let properties = rebuilt.properties.ok_or("there is no part to cut")?;
    let bounds = properties.bounds;
    let thickness = bounds.max.z - bounds.min.z;
    if !(thickness > 0.01 && thickness <= 500.0) {
        return Err(String::from(
            "the part's thickness is not one a wire can cut",
        ));
    }
    let origin = Point3::new(bounds.min.x, bounds.min.y, bounds.min.z);
    let context = Context {
        kernel,
        rebuilt,
        origin,
        thickness,
        wire,
    };
    let mut operations = Vec::new();
    let mut leaning = false;
    for op in &entry.setup.operations {
        let OperationDef::Wire {
            ref face,
            hole,
            lead,
            taper,
            ref top,
        } = op.operation
        else {
            return Err(String::from("a wire setup takes wire cuts only"));
        };
        leaning |= top.is_some() || taper.is_some_and(|t| t.abs() > 1e-9);
        operations.push(context.operation(face, hole, lead, taper, top.as_deref())?);
    }
    if operations.is_empty() {
        return Err(String::from("the setup has no cuts yet"));
    }
    let mut notes = vec![String::from(
        "Set the cutting condition and feed on the machine: CNDT writes the path only. An opening \\
         needs a start hole where its lead-in begins.",
    )];
    if leaning {
        notes.push(format!(
            "U and V are the path {} mm above X and Y: set the control's program planes to the \\
             part's bottom and top.",
            round4(thickness)
        ));
    }
    Ok(Cut {
        program: Program {
            name: format!("{} {}", document.name(), entry.setup.name),
            number: 3000 + entry.id,
            work_offset: entry.setup.work_offset,
            operations,
        },
        notes,
        thickness,
        origin,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Vec<Piece> {
        let c = [[0.0, 0.0], [0.0, 10.0], [10.0, 10.0], [10.0, 0.0]];
        (0..4)
            .map(|i| Piece {
                start: c[i],
                end: c[(i + 1) % 4],
                arc: None,
            })
            .collect()
    }

    fn line(a: [f64; 2], b: [f64; 2]) -> Piece {
        Piece {
            start: a,
            end: b,
            arc: None,
        }
    }

    #[test]
    fn a_path_nearer_than_the_wire_allows_cuts_the_part() {
        let edge = square();
        assert!(!cuts_the_part(
            &[line([-0.2, 0.0], [-0.2, 10.0])],
            &edge,
            0.2,
            true
        ));
        assert!(cuts_the_part(
            &[line([-0.1, 0.0], [-0.1, 10.0])],
            &edge,
            0.2,
            true
        ));
        // A lead across the part.
        assert!(cuts_the_part(
            &[line([5.0, 5.0], [5.0, 12.0])],
            &edge,
            0.2,
            true
        ));
    }
}
