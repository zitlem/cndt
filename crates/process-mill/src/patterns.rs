// SPDX-License-Identifier: AGPL-3.0-or-later
//! Finishing patterns beside parallel passes (decision 0070): spiral,
//! radial, constant scallop and morph between two curves.
//!
//! Each is only a set of paths seen from the spindle. The caller drops the
//! ball onto the part at every point along them, so none can cut deeper than
//! parallel passes would.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BinaryHeap};

use cndt_geom::trig::sin_cos_degrees;

use super::surface::Field;

/// A path seen from the spindle, measured from the grid's first point.
pub(super) type Path = Vec<[f64; 2]>;

/// The most points a set of paths may hold.
const MOST_POINTS: usize = 2_000_000;

fn too_fine() -> String {
    String::from("this pattern would take too many moves: use a larger stepover or cutter")
}

fn size(field: &Field) -> [f64; 2] {
    [
        field.step[0] * (field.nx - 1) as f64,
        field.step[1] * (field.ny - 1) as f64,
    ]
}

/// `path` with no two neighbours further apart than `spacing`.
pub(super) fn densified(path: &[[f64; 2]], spacing: f64) -> Path {
    let mut out = Vec::new();
    for pair in path.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / spacing).ceil().max(1.0) as usize;
        out.extend((0..n.min(MOST_POINTS)).map(|k| {
            let t = k as f64 / n as f64;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        }));
    }
    out.extend(path.last().copied());
    out
}

/// The stretches of `path` inside the grid.
fn clipped(field: &Field, path: &[[f64; 2]]) -> Vec<Path> {
    let [w, h] = size(field);
    let inside = |p: &[f64; 2]| p[0] >= 0.0 && p[1] >= 0.0 && p[0] <= w && p[1] <= h;
    path.split(|p| !inside(p))
        .filter(|run| run.len() > 1)
        .map(<[_]>::to_vec)
        .collect()
}

/// One unbroken spiral out from the middle, `stepover` between its turns.
pub(super) fn spiral(field: &Field, stepover: f64) -> Result<Vec<Path>, String> {
    let [w, h] = size(field);
    let middle = [w / 2.0, h / 2.0];
    let far = middle[0].hypot(middle[1]);
    let spacing = field.step[0].min(field.step[1]);
    let mut points = Vec::new();
    let mut degrees = 0.0_f64;
    loop {
        let radius = stepover * degrees / 360.0;
        let (s, c) = sin_cos_degrees(degrees);
        points.push([middle[0] + radius * c, middle[1] + radius * s]);
        if radius > far {
            break;
        }
        // About one grid spacing along the spiral, and never a wide angle.
        degrees += (spacing / radius.max(spacing)).to_degrees().min(10.0);
        if points.len() > MOST_POINTS {
            return Err(too_fine());
        }
    }
    Ok(clipped(field, &points))
}

/// Spokes from the middle to the grid's edge, `stepover` apart at their far
/// ends, alternately out and back.
pub(super) fn radial(field: &Field, stepover: f64) -> Result<Vec<Path>, String> {
    let [w, h] = size(field);
    let middle = [w / 2.0, h / 2.0];
    let far = middle[0].hypot(middle[1]);
    let count = (std::f64::consts::TAU * far / stepover).ceil().max(4.0);
    let spacing = field.step[0].min(field.step[1]);
    if count * far / spacing > MOST_POINTS as f64 {
        return Err(too_fine());
    }
    let mut out = Vec::new();
    for k in 0..count as usize {
        let (s, c) = sin_cos_degrees(360.0 * k as f64 / count);
        // How far along the spoke the grid's edge is.
        let reach = |v: f64, half: f64| {
            if v.abs() < 1e-12 {
                f64::INFINITY
            } else {
                half / v.abs()
            }
        };
        let length = reach(c, middle[0]).min(reach(s, middle[1])) * (1.0 - 1e-9);
        let end = [middle[0] + c * length, middle[1] + s * length];
        let mut path = densified(&[middle, end], spacing);
        if k % 2 == 1 {
            path.reverse();
        }
        out.push(path);
    }
    Ok(out)
}

#[derive(PartialEq)]
struct Reached(f64, usize);

impl Eq for Reached {}

impl Ord for Reached {
    // The nearest first out of a max-heap; the node number settles ties.
    fn cmp(&self, other: &Self) -> Ordering {
        other.0.total_cmp(&self.0).then(other.1.cmp(&self.1))
    }
}

impl PartialOrd for Reached {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Passes a constant distance apart measured over the part's surface, ring
/// inside ring from the edge, so steep walls are cut as finely as flats.
pub(super) fn scallop(field: &Field, stepover: f64, r: f64) -> Result<Vec<Path>, String> {
    let [w, h] = size(field);
    // A coarser grid of its own: three points to a stepover.
    let cell = (stepover / 3.0).max(field.step[0]).max(field.step[1]);
    let (nx, ny) = (
        (w / cell).ceil() as usize + 1,
        (h / cell).ceil() as usize + 1,
    );
    if nx.saturating_mul(ny) > 600_000 || nx < 3 || ny < 3 {
        return Err(too_fine());
    }
    let step = [w / (nx - 1) as f64, h / (ny - 1) as f64];
    let at = |i: usize, j: usize| [step[0] * i as f64, step[1] * j as f64];
    let height: Vec<f64> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| field.drop_at(at(i, j), r))
        .collect();
    // Distance over the surface from the grid's edge, stepping to the
    // neighbours and by a knight's move, which keeps rings round.
    const MOVES: [(isize, isize); 16] = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (1, -1),
        (-1, 1),
        (-1, -1),
        (2, 1),
        (2, -1),
        (-2, 1),
        (-2, -1),
        (1, 2),
        (1, -2),
        (-1, 2),
        (-1, -2),
    ];
    let mut distance = vec![f64::INFINITY; nx * ny];
    let mut queue = BinaryHeap::new();
    for j in 0..ny {
        for i in 0..nx {
            if i == 0 || j == 0 || i == nx - 1 || j == ny - 1 {
                distance[j * nx + i] = 0.0;
                queue.push(Reached(0.0, j * nx + i));
            }
        }
    }
    while let Some(Reached(d, node)) = queue.pop() {
        if d > distance[node] {
            continue;
        }
        let (i, j) = (node % nx, node / nx);
        for (di, dj) in MOVES {
            let (Some(x), Some(y)) = (i.checked_add_signed(di), j.checked_add_signed(dj)) else {
                continue;
            };
            if x >= nx || y >= ny {
                continue;
            }
            let next = y * nx + x;
            let flat = (di as f64 * step[0]).hypot(dj as f64 * step[1]);
            let total = d + flat.hypot(height[next] - height[node]);
            if total < distance[next] {
                distance[next] = total;
                queue.push(Reached(total, next));
            }
        }
    }
    let furthest = distance
        .iter()
        .copied()
        .filter(|d| d.is_finite())
        .fold(0.0, f64::max);
    let mut out = Vec::new();
    let mut points = 0;
    let mut k = 0.5;
    while k * stepover < furthest {
        for line in level_lines(&distance, nx, ny, step, k * stepover) {
            let line = densified(&line, field.step[0].min(field.step[1]));
            points += line.len();
            out.push(line);
        }
        if points > MOST_POINTS {
            return Err(too_fine());
        }
        k += 1.0;
    }
    Ok(out)
}

/// The lines where the values at the grid's points cross `level`
/// (marching squares), joined end to end.
fn level_lines(values: &[f64], nx: usize, ny: usize, step: [f64; 2], level: f64) -> Vec<Path> {
    // An edge of the grid, named by its two nodes, and where it is crossed.
    type Edge = (usize, usize);
    let point = |(a, b): Edge| {
        let place = |n: usize| [step[0] * (n % nx) as f64, step[1] * (n / nx) as f64];
        let (p, q) = (place(a), place(b));
        let t = ((level - values[a]) / (values[b] - values[a])).clamp(0.0, 1.0);
        [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t]
    };
    let mut links: BTreeMap<Edge, Vec<Edge>> = BTreeMap::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            let n = j * nx + i;
            let corners = [n, n + 1, n + nx + 1, n + nx];
            let crossed: Vec<Edge> = (0..4)
                .map(|k| (corners[k], corners[(k + 1) % 4]))
                .filter(|&(a, b)| (values[a] < level) != (values[b] < level))
                .map(|(a, b)| (a.min(b), a.max(b)))
                .collect();
            for pair in crossed.chunks(2) {
                if let [a, b] = pair {
                    links.entry(*a).or_default().push(*b);
                    links.entry(*b).or_default().push(*a);
                }
            }
        }
    }
    let mut out = Vec::new();
    // Open lines from their ends first, then the loops.
    let starts: Vec<Edge> = links
        .iter()
        .filter(|(_, v)| v.len() == 1)
        .map(|(k, _)| *k)
        .chain(links.keys().copied())
        .collect();
    for start in starts {
        let mut at = start;
        let mut line = vec![point(at)];
        while let Some(next) = links.get_mut(&at).and_then(Vec::pop) {
            if let Some(back) = links.get_mut(&next)
                && let Some(i) = back.iter().position(|&e| e == at)
            {
                back.remove(i);
            }
            line.push(point(next));
            at = next;
        }
        if line.len() > 2 {
            out.push(line);
        }
    }
    out
}

/// `count` points evenly along `path`.
fn resampled(path: &[[f64; 2]], count: usize) -> Path {
    let lengths: Vec<f64> = path
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .collect();
    let total: f64 = lengths.iter().sum();
    let mut out = Vec::with_capacity(count);
    let (mut segment, mut before) = (0, 0.0);
    for k in 0..count {
        let want = total * k as f64 / (count - 1).max(1) as f64;
        while segment + 1 < lengths.len() && before + lengths[segment] < want {
            before += lengths[segment];
            segment += 1;
        }
        let t = if lengths.get(segment).copied().unwrap_or(0.0) > 0.0 {
            ((want - before) / lengths[segment]).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let a = path.get(segment).copied().unwrap_or([0.0, 0.0]);
        let b = path.get(segment + 1).copied().unwrap_or(a);
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// Passes that change shape gradually from one curve to the other, never
/// more than `stepover` apart. The curves are measured from the grid's first
/// point.
pub(super) fn morph(
    field: &Field,
    first: &[[f64; 2]],
    second: &[[f64; 2]],
    stepover: f64,
) -> Result<Vec<Path>, String> {
    let spacing = field.step[0].min(field.step[1]);
    let length = |p: &[[f64; 2]]| {
        p.windows(2)
            .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
            .sum::<f64>()
    };
    let longest = length(first).max(length(second));
    let count = (longest / spacing).ceil().max(2.0);
    if count > 100_000.0 {
        return Err(too_fine());
    }
    let count = count as usize;
    let a = resampled(first, count);
    let mut b = resampled(second, count);
    // Run both the same way, so the passes do not cross.
    let apart = |b: &[[f64; 2]]| {
        a.iter()
            .zip(b)
            .map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]))
            .sum::<f64>()
    };
    let mut turned = b.clone();
    turned.reverse();
    if apart(&turned) < apart(&b) {
        b = turned;
    }
    let widest = a
        .iter()
        .zip(&b)
        .map(|(p, q)| (p[0] - q[0]).hypot(p[1] - q[1]))
        .fold(0.0, f64::max);
    let passes = (widest / stepover).ceil().max(1.0);
    if passes * count as f64 > MOST_POINTS as f64 {
        return Err(too_fine());
    }
    let mut out = Vec::new();
    for k in 0..=passes as usize {
        let t = k as f64 / passes;
        let mut path: Path = a
            .iter()
            .zip(&b)
            .map(|(p, q)| [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t])
            .collect();
        if k % 2 == 1 {
            path.reverse();
        }
        out.extend(clipped(field, &densified(&path, spacing)));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flat() -> Field {
        Field {
            nx: 201,
            ny: 101,
            step: [0.1, 0.1],
            z: vec![0.0; 201 * 101],
        }
    }

    fn inside(paths: &[Path]) -> bool {
        paths
            .iter()
            .flatten()
            .all(|p| p[0] >= -1e-9 && p[0] <= 20.0 + 1e-9 && p[1] >= -1e-9 && p[1] <= 10.0 + 1e-9)
    }

    #[test]
    fn spiral_and_radial_stay_on_the_grid_and_reach_the_corners() {
        for paths in [spiral(&flat(), 1.0), radial(&flat(), 1.0)] {
            let paths = paths.unwrap_or_default();
            assert!(inside(&paths) && !paths.is_empty());
            let nearest = paths
                .iter()
                .flatten()
                .map(|p| (p[0] - 20.0).hypot(p[1] - 10.0))
                .fold(f64::MAX, f64::min);
            assert!(nearest < 1.0, "{nearest}");
        }
    }

    #[test]
    fn scallop_on_a_flat_is_rings_a_stepover_apart() {
        let paths = scallop(&flat(), 1.0, 2.0).unwrap_or_default();
        assert!(inside(&paths));
        // Half a stepover in from the edge, then every stepover to the
        // middle of the 10 mm width: five rings.
        assert_eq!(paths.len(), 5);
        let first = &paths[0];
        assert!(
            first
                .iter()
                .all(|p| p[0].min(20.0 - p[0]).min(p[1]).min(10.0 - p[1]) < 0.75)
        );
    }

    #[test]
    fn morph_goes_from_one_curve_to_the_other() {
        let a = [[1.0, 1.0], [19.0, 1.0]];
        let b = [[19.0, 9.0], [1.0, 9.0]];
        let paths = morph(&flat(), &a, &b, 2.0).unwrap_or_default();
        assert_eq!(paths.len(), 5);
        let height = |i: usize| paths[i][0][1];
        assert!((height(0) - 1.0).abs() < 1e-9 && (height(4) - 9.0).abs() < 1e-9);
        assert!((height(2) - 5.0).abs() < 1e-9);
    }
}
