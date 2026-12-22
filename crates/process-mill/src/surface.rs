// SPDX-License-Identifier: AGPL-3.0-or-later
//! 3D surfacing with a ball end mill (decision 0052): parallel passes along
//! X, each point dropped onto a sampled height field of the part.

/// The part seen from the spindle: heights on a grid over its box.
#[derive(Debug, Clone)]
pub struct Field {
    /// Grid points along X and Y.
    pub nx: usize,
    /// As `nx`.
    pub ny: usize,
    /// Spacing along X and Y, in millimetres.
    pub step: [f64; 2],
    /// Row by row. Where there is no part, the lowest height there is.
    pub z: Vec<f64>,
}

impl Field {
    /// How far beyond the true distance a sample is taken to be nearer than
    /// it is, so that nothing between samples is cut into.
    fn margin(&self) -> f64 {
        1.25 * self.step[0].max(self.step[1])
    }

    /// For a ball of radius `r`, the samples it can rest on: their offsets
    /// and how far above its tip its surface then is.
    #[must_use]
    pub fn footprint(&self, r: f64) -> Vec<(isize, isize, f64)> {
        let m = self.margin();
        let reach = |s: f64| ((r + m) / s).ceil() as isize;
        let mut out = Vec::new();
        for dj in -reach(self.step[1])..=reach(self.step[1]) {
            for di in -reach(self.step[0])..=reach(self.step[0]) {
                let d = (di as f64 * self.step[0]).hypot(dj as f64 * self.step[1]) - m;
                let d = d.max(0.0);
                if d <= r {
                    out.push((di, dj, r - (r * r - d * d).sqrt()));
                }
            }
        }
        // Highest reaching first, so most samples cannot matter.
        out.sort_by(|a, b| a.2.total_cmp(&b.2));
        out
    }

    /// As [`Field::footprint`], for a flat end of radius `r`: every sample
    /// under it holds the tip at its own height.
    #[must_use]
    pub fn disc(&self, r: f64) -> Vec<(isize, isize, f64)> {
        let mut out = self.footprint(r);
        out.iter_mut().for_each(|sample| sample.2 = 0.0);
        out
    }

    /// The lowest the ball's tip may go at grid point `(i, j)`.
    #[must_use]
    pub fn drop(&self, i: usize, j: usize, footprint: &[(isize, isize, f64)], top: f64) -> f64 {
        let mut best = f64::MIN;
        for &(di, dj, lift) in footprint {
            if top - lift <= best {
                break;
            }
            let (Some(x), Some(y)) = (i.checked_add_signed(di), j.checked_add_signed(dj)) else {
                continue;
            };
            if x < self.nx
                && y < self.ny
                && let Some(h) = self.z.get(y * self.nx + x)
            {
                best = best.max(h - lift);
            }
        }
        best
    }
}

/// The points of a row worth keeping: a stretch is replaced by a straight
/// line when the line stays on or just above every point of it.
#[must_use]
pub fn simplify(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::new();
    let mut from = 0;
    while let Some(&a) = points.get(from) {
        out.push(a);
        let mut to = from + 1;
        'longer: while let Some(&b) = points.get(to + 1) {
            let slope = (b[1] - a[1]) / (b[0] - a[0]);
            for p in points.get(from + 1..=to).unwrap_or_default() {
                let line = a[1] + slope * (p[0] - a[0]);
                if line < p[1] - 0.0005 || line > p[1] + 0.005 {
                    break 'longer;
                }
            }
            to += 1;
        }
        from = to;
    }
    out
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_ball_rests_on_a_step_without_entering_it() {
        // A wall 10 mm high for x >= 5.
        let (nx, ny, s) = (101, 11, 0.1);
        let z = (0..ny)
            .flat_map(|_| (0..nx).map(move |i| if i >= 50 { 10.0 } else { 0.0 }))
            .collect();
        let field = Field {
            nx,
            ny,
            step: [s, s],
            z,
        };
        let r = 2.0;
        let footprint = field.footprint(r);
        for i in 0..nx {
            let x = i as f64 * s;
            let got = field.drop(i, 5, &footprint, 10.0);
            // The exact height: on the floor, on the wall's corner, or on top.
            let gap = 5.0 - x;
            let exact = if gap <= 0.0 {
                10.0
            } else if gap < r {
                10.0 - (r - (r * r - gap * gap).sqrt())
            } else {
                0.0
            };
            assert!(got >= exact - 1e-9, "into the wall at {x}: {got} < {exact}");
        }
        // Away from the wall it reaches the floor exactly.
        assert!(field.drop(10, 5, &footprint, 10.0).abs() < 1e-9);
    }

    #[test]
    fn a_straight_stretch_is_two_points_and_a_bump_is_kept() {
        let flat: Vec<[f64; 2]> = (0..10).map(|i| [f64::from(i), 1.0]).collect();
        assert_eq!(simplify(&flat), vec![[0.0, 1.0], [9.0, 1.0]]);
        let bump = [[0.0, 0.0], [1.0, 1.0], [2.0, 0.0]];
        assert_eq!(simplify(&bump), bump.to_vec());
    }
}
