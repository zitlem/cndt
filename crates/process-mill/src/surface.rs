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

    /// For a cutter of radius `r`, the highest sample that can matter near
    /// each block of the grid, so that [`Field::drop`] can stop early.
    #[must_use]
    pub fn tops(&self, r: f64) -> Tops {
        let step = self.step[0].min(self.step[1]);
        let block = (((r + self.margin()) / step).ceil() as usize).max(1);
        let (bx, by) = (self.nx.div_ceil(block), self.ny.div_ceil(block));
        let mut own = vec![f64::MIN; bx * by];
        for (j, row) in self.z.chunks(self.nx.max(1)).enumerate() {
            for (i, &h) in row.iter().enumerate() {
                if let Some(t) = own.get_mut(j / block * bx + i / block) {
                    *t = t.max(h);
                }
            }
        }
        let around = (0..by)
            .flat_map(|j| (0..bx).map(move |i| (i, j)))
            .map(|(i, j)| {
                let mut best = f64::MIN;
                for y in j.saturating_sub(1)..(j + 2).min(by) {
                    for x in i.saturating_sub(1)..(i + 2).min(bx) {
                        best = best.max(own.get(y * bx + x).copied().unwrap_or(f64::MIN));
                    }
                }
                best
            })
            .collect();
        Tops {
            block,
            width: bx,
            around,
        }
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

impl Field {
    /// [`Field::drop`] anywhere, not only at a grid point: `p` is measured
    /// from the grid's first point, and the ball's radius is `r`.
    #[must_use]
    pub fn drop_at(&self, p: [f64; 2], r: f64) -> f64 {
        let m = self.margin();
        let span = |v: f64, s: f64, n: usize| {
            let lo = ((v - r - m) / s).floor().max(0.0) as usize;
            let hi = ((v + r + m) / s).ceil().max(0.0) as usize;
            lo..=hi.min(n.saturating_sub(1))
        };
        let mut best = f64::MIN;
        for j in span(p[1], self.step[1], self.ny) {
            for i in span(p[0], self.step[0], self.nx) {
                let Some(&h) = self.z.get(j * self.nx + i) else {
                    continue;
                };
                if h <= best {
                    continue;
                }
                let d = (i as f64 * self.step[0] - p[0]).hypot(j as f64 * self.step[1] - p[1]) - m;
                let d = d.max(0.0);
                if d <= r {
                    best = best.max(h - (r - (r * r - d * d).sqrt()));
                }
            }
        }
        best
    }

    /// Whether [`Field::drop_at`] at `p` is no higher than `limit`: the same
    /// answer, found without the height itself, so most samples cost one
    /// comparison and the first that stands too high ends it.
    fn drops_to(&self, p: [f64; 2], r: f64, limit: f64) -> bool {
        let m = self.margin();
        let span = |v: f64, s: f64, n: usize| {
            let lo = ((v - r - m) / s).floor().max(0.0) as usize;
            let hi = ((v + r + m) / s).ceil().max(0.0) as usize;
            lo..=hi.min(n.saturating_sub(1))
        };
        // Clearly out of reach, by much more than rounding can move it.
        let out_of_reach = (r + m) * (r + m) * (1.0 + 1e-9);
        for j in span(p[1], self.step[1], self.ny) {
            for i in span(p[0], self.step[0], self.nx) {
                let Some(&h) = self.z.get(j * self.nx + i) else {
                    continue;
                };
                if h <= limit {
                    continue;
                }
                let (dx, dy) = (
                    i as f64 * self.step[0] - p[0],
                    j as f64 * self.step[1] - p[1],
                );
                if dx * dx + dy * dy > out_of_reach {
                    continue;
                }
                let d = (dx.hypot(dy) - m).max(0.0);
                if d <= r && h - (r - (r * r - d * d).sqrt()) > limit {
                    return false;
                }
            }
        }
        true
    }

    /// Whether the straight move from `a` to `b` at height `level` stays on
    /// or above the part.
    fn chord_clears(&self, a: [f64; 2], b: [f64; 2], level: f64, r: f64) -> bool {
        let spacing = self.step[0].min(self.step[1]);
        let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / spacing).ceil().max(1.0) as usize;
        (1..n).all(|k| {
            let t = k as f64 / n as f64;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            self.drops_to(p, r, level + 0.002)
        })
    }

    /// The closed loops a ball of radius `r` can follow at tip height
    /// `level`, the part on the right of travel, with `drops` its heights at
    /// the grid points (row by row). Measured from the first grid point. The
    /// grid's border must be lower than `level`.
    #[must_use]
    pub fn waterline(&self, drops: &[f64], level: f64, r: f64) -> Vec<Vec<[f64; 2]>> {
        let (nx, ny) = (self.nx, self.ny);
        let blocked = |i: usize, j: usize| drops.get(j * nx + i).is_some_and(|&d| d > level);
        // A crossing is named by its two grid points, the free one first.
        type Edge = ((usize, usize), (usize, usize));
        let mut next: std::collections::BTreeMap<Edge, Edge> = std::collections::BTreeMap::new();
        for j in 0..ny.saturating_sub(1) {
            for i in 0..nx.saturating_sub(1) {
                // Anticlockwise round the cell.
                let c = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                let inside = c.map(|(x, y)| blocked(x, y));
                // A run of blocked corners starts after a free one: the
                // segment goes from the crossing where it ends to the one
                // where it starts, which keeps it on the right.
                for k in 0..4 {
                    if inside[k] || !inside[(k + 1) % 4] {
                        continue;
                    }
                    let mut last = (k + 1) % 4;
                    while inside[(last + 1) % 4] {
                        last = (last + 1) % 4;
                    }
                    let enter: Edge = (c[k], c[(k + 1) % 4]);
                    let leave: Edge = (c[(last + 1) % 4], c[last]);
                    next.insert(enter, leave);
                }
            }
        }
        let at = |(i, j): (usize, usize)| [i as f64 * self.step[0], j as f64 * self.step[1]];
        // The point nearest the blocked end where the ball still clears.
        let cross = |(free, full): Edge| {
            let (a, b) = (at(free), at(full));
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..6 {
                let t = f64::midpoint(lo, hi);
                let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                if self.drops_to(p, r, level) {
                    lo = t;
                } else {
                    hi = t;
                }
            }
            [a[0] + (b[0] - a[0]) * lo, a[1] + (b[1] - a[1]) * lo]
        };
        let mut loops = Vec::new();
        while let Some((&first, _)) = next.iter().next() {
            let mut edges = vec![first];
            let mut here = first;
            while let Some(to) = next.remove(&here) {
                edges.push(to);
                here = to;
                if to == first {
                    break;
                }
            }
            let mut points: Vec<[f64; 2]> = Vec::new();
            let mut free: Vec<[f64; 2]> = Vec::new();
            for &e in &edges {
                let p = cross(e);
                // Where a straight move would cut a corner, go round by the
                // free grid points.
                if let (Some(&q), Some(&f)) = (points.last(), free.last())
                    && !self.chord_clears(q, p, level, r)
                {
                    points.push(f);
                    points.push(at(e.0));
                }
                points.push(p);
                free.push(at(e.0));
            }
            loops.push(self.fewer(&points, level, r));
        }
        loops
    }

    /// Drops the points of a level path that a straight move can replace.
    fn fewer(&self, points: &[[f64; 2]], level: f64, r: f64) -> Vec<[f64; 2]> {
        let mut out: Vec<[f64; 2]> = Vec::new();
        let mut from = 0;
        while let Some(&a) = points.get(from) {
            out.push(a);
            let mut to = from + 1;
            while let Some(&b) = points.get(to + 1) {
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let length = dx.hypot(dy);
                let straight = length > 1e-9
                    && points
                        .get(from + 1..=to)
                        .unwrap_or_default()
                        .iter()
                        .all(|p| ((p[0] - a[0]) * dy - (p[1] - a[1]) * dx).abs() / length <= 0.01);
                if !straight || !self.chord_clears(a, b, level, r) {
                    break;
                }
                to += 1;
            }
            from = to;
        }
        out
    }

    /// The inside corners under a ball of radius `r`: lines of grid points
    /// where the tip's height turns sharply upward, over the part (`part`,
    /// row by row). Points are x and y from the first grid point, and the
    /// tip's height.
    #[must_use]
    pub fn pencil(&self, drops: &[f64], part: &[bool], r: f64) -> Vec<Vec<[f64; 3]>> {
        let (nx, ny) = (self.nx, self.ny);
        let d = |i: usize, j: usize| drops.get(j * nx + i).copied().unwrap_or(f64::MIN);
        // The upward turn at a point, along X or Y: a change of 30 degrees or
        // more counts.
        let turn = |i: usize, j: usize, x: bool| {
            let (a, b) = if x {
                if i == 0 || i + 1 >= nx {
                    return 0.0;
                }
                (d(i - 1, j), d(i + 1, j))
            } else {
                if j == 0 || j + 1 >= ny {
                    return 0.0;
                }
                (d(i, j - 1), d(i, j + 1))
            };
            a + b - 2.0 * d(i, j)
        };
        let mut left = std::collections::BTreeSet::new();
        for j in 1..ny.saturating_sub(1) {
            for i in 1..nx.saturating_sub(1) {
                // Far above what is under it, the ball is riding over an edge,
                // not sitting in a corner.
                if part.get(j * nx + i) != Some(&true)
                    || self.z.get(j * nx + i).is_none_or(|h| d(i, j) - h > r / 2.0)
                {
                    continue;
                }
                let sharp = |x: bool| {
                    let t = turn(i, j, x);
                    let (before, after) = if x {
                        (turn(i - 1, j, x), turn(i + 1, j, x))
                    } else {
                        (turn(i, j - 1, x), turn(i, j + 1, x))
                    };
                    t > 0.58 * self.step[usize::from(!x)] && t > before && t >= after
                };
                if sharp(true) || sharp(false) {
                    left.insert((i, j));
                }
            }
        }
        let near = |(i, j): (usize, usize), left: &std::collections::BTreeSet<(usize, usize)>| {
            // Straight neighbours first, then diagonal, then across a gap.
            const AROUND: [(isize, isize); 16] = [
                (1, 0),
                (0, 1),
                (-1, 0),
                (0, -1),
                (1, 1),
                (-1, 1),
                (-1, -1),
                (1, -1),
                (2, 0),
                (0, 2),
                (-2, 0),
                (0, -2),
                (2, 1),
                (1, 2),
                (-2, -1),
                (-1, -2),
            ];
            AROUND.iter().find_map(|&(di, dj)| {
                let to = (i.checked_add_signed(di)?, j.checked_add_signed(dj)?);
                left.contains(&to).then_some(to)
            })
        };
        let mut chains = Vec::new();
        while let Some(&start) = left.iter().next() {
            left.remove(&start);
            let mut chain = std::collections::VecDeque::from([start]);
            for front in [false, true] {
                let mut here = start;
                while let Some(to) = near(here, &left) {
                    left.remove(&to);
                    if front {
                        chain.push_front(to);
                    } else {
                        chain.push_back(to);
                    }
                    here = to;
                }
            }
            // Shorter than a millimetre is noise, not a corner.
            if chain.len() as f64 * self.step[0] < 1.0 {
                continue;
            }
            let mut points: Vec<[f64; 3]> = chain
                .iter()
                .map(|&(i, j)| [i as f64 * self.step[0], j as f64 * self.step[1], d(i, j)])
                .collect();
            // Raise the ends of any move that would dip into the part.
            for k in 1..points.len() {
                let (Some(&a), Some(&b)) = (points.get(k - 1), points.get(k)) else {
                    continue;
                };
                let mut lift: f64 = 0.0;
                for s in 1..4 {
                    let t = f64::from(s) / 4.0;
                    let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
                    lift = lift.max(self.drop_at(p, r) - (a[2] + (b[2] - a[2]) * t));
                }
                if lift > 0.001 {
                    for q in [k - 1, k] {
                        if let Some(p) = points.get_mut(q) {
                            p[2] += lift;
                        }
                    }
                }
            }
            chains.push(straightened(&points));
        }
        chains
    }
}

/// [`Field::tops`].
#[derive(Debug, Clone)]
pub struct Tops {
    block: usize,
    width: usize,
    around: Vec<f64>,
}

impl Tops {
    /// The highest sample within the cutter's reach of `(i, j)`, or higher.
    #[must_use]
    pub fn at(&self, i: usize, j: usize) -> f64 {
        self.around
            .get(j / self.block * self.width + i / self.block)
            .copied()
            .unwrap_or(f64::MAX)
    }
}

/// Drops the points that lie on the line between their neighbours.
pub(super) fn straightened(points: &[[f64; 3]]) -> Vec<[f64; 3]> {
    let mut out: Vec<[f64; 3]> = Vec::new();
    let mut from = 0;
    while let Some(&a) = points.get(from) {
        out.push(a);
        let mut to = from + 1;
        while let Some(&b) = points.get(to + 1) {
            let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let l2 = d.iter().map(|v| v * v).sum::<f64>();
            let straight = l2 > 1e-12
                && points
                    .get(from + 1..=to)
                    .unwrap_or_default()
                    .iter()
                    .all(|p| {
                        let q = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
                        let t = (q[0] * d[0] + q[1] * d[1] + q[2] * d[2]) / l2;
                        let off = [q[0] - d[0] * t, q[1] - d[1] * t, q[2] - d[2] * t];
                        off.iter().map(|v| v * v).sum::<f64>() <= 0.002 * 0.002
                    });
            if !straight {
                break;
            }
            to += 1;
        }
        from = to;
    }
    out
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
    fn drops_to_agrees_with_drop_at() {
        let (nx, ny, step) = (60, 45, [0.15, 0.17]);
        let z = (0..nx * ny)
            .map(|k| ((k * 7919) % 101) as f64 / 40.0 - 1.0)
            .collect();
        let field = Field { nx, ny, step, z };
        for k in 0..400_u32 {
            let p = [
                f64::from(k % 41) * 0.23 - 0.4,
                f64::from(k % 37) * 0.21 - 0.3,
            ];
            let height = field.drop_at(p, 1.5);
            for limit in [height, height - 1e-9, height + 1e-9, -0.3, 0.0, 0.8, 2.0] {
                assert_eq!(
                    field.drops_to(p, 1.5, limit),
                    height <= limit,
                    "{p:?} {limit}"
                );
            }
        }
    }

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
