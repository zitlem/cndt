// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lead-ins, lead-outs and helical entries (decision 0059).
//!
//! Both finishing cuts climb with a clockwise spindle, so the side away from
//! the wall is always to the left of travel: outward round a boss, inward
//! round a pocket. Every lead is built on that side and then checked against
//! the wall it leads to.

use cndt_cam_core::{ArcDirection, Move, Step};
use cndt_geom::Point3;

use super::{Piece, round3};

/// How far a lead point may sit on the wrong side of the cutter path before
/// it counts as cutting the wall: the rounding of the path and its arcs.
const GOUGE_TOLERANCE: f64 = 0.05;
/// Spacing of the points at which a lead is checked.
const CHECK_SPACING: f64 = 0.25;

fn rounded(x: f64, y: f64) -> Point3 {
    Point3::new(round3(x), round3(y), 0.0)
}

/// The moves into `s`, where the path is travelled in the unit direction `t`:
/// a straight line of `length` square to the path, or with a `radius` a
/// quarter circle meeting the path along its direction, after a straight
/// line of `length` (none when zero) towards the circle's start.
pub(super) fn lead_in(s: Point3, t: [f64; 2], radius: Option<f64>, length: f64) -> Vec<Piece> {
    let n = [-t[1], t[0]];
    let line = |from: Point3, to: Point3| Piece::Line {
        start: from,
        end: to,
    };
    let Some(radius) = radius else {
        return vec![line(rounded(s.x + n[0] * length, s.y + n[1] * length), s)];
    };
    let center = rounded(s.x + n[0] * radius, s.y + n[1] * radius);
    // A quarter turn of the rounded radius, so both ends are the same
    // distance from the centre to the last digit.
    let (vx, vy) = (s.x - center.x, s.y - center.y);
    let start = rounded(center.x + vy, center.y - vx);
    let arc = Piece::Arc {
        start,
        end: s,
        center,
        ccw: true,
    };
    if length > 0.0 {
        let from = rounded(start.x + n[0] * length, start.y + n[1] * length);
        vec![line(from, start), arc]
    } else {
        vec![arc]
    }
}

/// The moves out of `s`, mirroring [`lead_in`].
pub(super) fn lead_out(s: Point3, t: [f64; 2], radius: Option<f64>, length: f64) -> Vec<Piece> {
    let n = [-t[1], t[0]];
    let line = |from: Point3, to: Point3| Piece::Line {
        start: from,
        end: to,
    };
    let Some(radius) = radius else {
        return vec![line(s, rounded(s.x + n[0] * length, s.y + n[1] * length))];
    };
    let center = rounded(s.x + n[0] * radius, s.y + n[1] * radius);
    let (vx, vy) = (s.x - center.x, s.y - center.y);
    let end = rounded(center.x - vy, center.y + vx);
    let arc = Piece::Arc {
        start: s,
        end,
        center,
        ccw: true,
    };
    if length > 0.0 {
        let to = rounded(end.x + n[0] * length, end.y + n[1] * length);
        vec![arc, line(end, to)]
    } else {
        vec![arc]
    }
}

/// Where a piece starts.
pub(super) fn start_of(piece: &Piece) -> Point3 {
    match *piece {
        Piece::Line { start, .. } | Piece::Arc { start, .. } => start,
    }
}

/// Where a piece ends.
pub(super) fn end_of(piece: &Piece) -> Point3 {
    match *piece {
        Piece::Line { end, .. } | Piece::Arc { end, .. } => end,
    }
}

fn inside(polygon: &[Point3], p: Point3) -> bool {
    let n = polygon.len();
    let mut inside = false;
    for i in 0..n {
        let (Some(a), Some(b)) = (polygon.get(i), polygon.get((i + 1) % n)) else {
            continue;
        };
        if (a.y > p.y) != (b.y > p.y) && p.x < a.x + (p.y - a.y) / (b.y - a.y) * (b.x - a.x) {
            inside = !inside;
        }
    }
    inside
}

/// Whether the tool's centre, running along `lead`, crosses the closed
/// cutter path `wall` into the material: into its inside when `keep_out`
/// (a boss), out of it otherwise (a pocket).
pub(super) fn gouges(lead: &[Piece], wall: &[Piece], keep_out: bool) -> bool {
    let polygon: Vec<Point3> = wall.iter().flat_map(Piece::samples).collect();
    lead.iter().any(|piece| {
        let length = super::piece_length(piece);
        let steps = (length / CHECK_SPACING).ceil().clamp(1.0, 2000.0) as usize;
        (0..=steps).any(|k| {
            let p = piece.point_at(k as f64 / steps as f64);
            inside(&polygon, p) == keep_out
                && wall
                    .iter()
                    .map(|w| w.distance(p))
                    .fold(f64::INFINITY, f64::min)
                    > GOUGE_TOLERANCE
        })
    })
}

/// A helix from `from` down to `to` that starts and ends at `start`, turning
/// anticlockwise (climbing inside a hole) about `center`, at most `degrees`
/// steep, then one flat turn to clear the floor.
pub(super) fn helix(
    start: Point3,
    center: Point3,
    from: f64,
    to: f64,
    degrees: f64,
    feed: f64,
) -> Vec<Step> {
    let radius = (start.x - center.x).hypot(start.y - center.y);
    let per_turn = std::f64::consts::TAU * radius * degrees.to_radians().tan();
    let turns = ((from - to) / per_turn).ceil().max(1.0) as usize;
    let drop = (from - to) / turns as f64;
    let opposite = (2.0 * center.x - start.x, 2.0 * center.y - start.y);
    let half = |x: f64, y: f64, z: f64| {
        Step::Move(Move::Arc {
            to: Point3::new(round3(x), round3(y), round3(z)),
            center: Point3::new(center.x, center.y, round3(z)),
            direction: ArcDirection::CounterClockwise,
            feed,
        })
    };
    let mut steps = Vec::new();
    for turn in 0..=turns {
        let above = from - drop * turn as f64;
        let (mid, low) = if turn < turns {
            (above - drop / 2.0, above - drop)
        } else {
            (to, to)
        };
        steps.push(half(opposite.0, opposite.1, mid));
        steps.push(half(start.x, start.y, low));
    }
    steps
}
