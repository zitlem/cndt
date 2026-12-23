// SPDX-License-Identifier: AGPL-3.0-or-later
//! The part as a lathe sees it: the largest radius at every station along
//! the spindle axis. Turning to this can never cut into the part, whatever
//! flats, holes or bosses it has.

use cndt_geom::TriangleMesh;
use cndt_model::drawing::Axis;

/// The spacing of stations along the axis, in millimetres.
pub const STATION: f64 = 0.02;
/// The most stations: about a metre.
const MOST: usize = 60_000;

/// A model point as (along the axis, across, across).
#[must_use]
pub fn turned(axis: Axis, p: [f64; 3]) -> [f64; 3] {
    let [x, y, z] = p;
    match axis {
        Axis::X => [x, y, z],
        Axis::Y => [y, z, x],
        Axis::Z => [z, x, y],
    }
}

/// The part's outline in the lathe's coordinates: program Z is zero at the
/// part's front end and negative towards the chuck.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// The model coordinate along the axis that is program Z0.
    pub front: f64,
    /// The part's length.
    pub length: f64,
    /// The largest radius at each station, from the front back.
    pub radius: Vec<f64>,
}

impl Profile {
    /// From the part's triangles.
    ///
    /// # Errors
    ///
    /// A reason when the part is empty, too long, or does not surround the
    /// axis.
    pub fn from_mesh(mesh: &TriangleMesh, axis: Axis) -> Result<Self, String> {
        let points: Vec<[f64; 3]> = mesh
            .positions
            .chunks(3)
            .filter_map(|p| {
                Some(turned(
                    axis,
                    [
                        f64::from(*p.first()?),
                        f64::from(*p.get(1)?),
                        f64::from(*p.get(2)?),
                    ],
                ))
            })
            .collect();
        let (mut back, mut front) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &points {
            back = back.min(p[0]);
            front = front.max(p[0]);
        }
        let length = front - back;
        if !(length.is_finite() && length > STATION) {
            return Err(String::from("there is no part to turn"));
        }
        let count = (length / STATION).ceil() as usize + 1;
        if count > MOST {
            return Err(String::from("the part is too long to turn"));
        }
        let mut radius = vec![0.0_f64; count];
        for triangle in mesh.indices.chunks(3) {
            let corner = |k: usize| {
                triangle
                    .get(k)
                    .and_then(|&i| points.get(i as usize))
                    .copied()
            };
            let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
                continue;
            };
            // Stations are counted from the front.
            let depth = |p: [f64; 3]| (front - p[0]) / STATION;
            let low = depth(a).min(depth(b)).min(depth(c));
            let high = depth(a).max(depth(b)).max(depth(c));
            let first = (low - 1e-6).ceil().max(0.0) as usize;
            let last = ((high + 1e-6).floor().max(0.0) as usize).min(count - 1);
            for (i, slot) in radius.iter_mut().enumerate().take(last + 1).skip(first) {
                let at = i as f64;
                // The distance from the axis is convex along an edge, so
                // the largest is at the ends of the cut through it.
                for (p, q) in [(a, b), (b, c), (c, a)] {
                    let (dp, dq) = (depth(p), depth(q));
                    let along = if (dq - dp).abs() < 1e-9 {
                        if (dp - at).abs() > 1e-6 {
                            continue;
                        }
                        for end in [p, q] {
                            *slot = slot.max(end[1].hypot(end[2]));
                        }
                        continue;
                    } else {
                        (at - dp) / (dq - dp)
                    };
                    if (-1e-6..=1.0 + 1e-6).contains(&along) {
                        let y = p[1] + (q[1] - p[1]) * along;
                        let z = p[2] + (q[2] - p[2]) * along;
                        *slot = slot.max(y.hypot(z));
                    }
                }
            }
        }
        if radius.iter().all(|&r| r < 0.1) {
            return Err(String::from("the part does not lie round that axis"));
        }
        Ok(Self {
            front,
            length,
            radius,
        })
    }

    /// Program Z of station `i`.
    #[must_use]
    pub fn z(&self, i: usize) -> f64 {
        -(i as f64 * STATION).min(self.length)
    }

    /// The radius a tool moving from the front can follow: it never gets
    /// smaller towards the chuck, so grooves and undercuts are left.
    #[must_use]
    pub fn rising(&self) -> Vec<f64> {
        let mut most = 0.0_f64;
        self.radius
            .iter()
            .map(|&r| {
                most = most.max(r);
                most
            })
            .collect()
    }

    /// The largest radius anywhere.
    #[must_use]
    pub fn widest(&self) -> f64 {
        self.radius.iter().copied().fold(0.0, f64::max)
    }
}
