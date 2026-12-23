// SPDX-License-Identifier: AGPL-3.0-or-later
//! Adaptive clearing of a pocket (decision 0050): a path that keeps the
//! width of material the cutter takes near a target.
//!
//! The stock is a grid of cells a 24th of the cutter's radius apart, and the
//! cutter's centre moves between its points in short steps chosen from a
//! fixed set of whole-cell vectors, so no platform's trigonometry decides
//! the path.

/// Cells in the cutter's radius.
const RADIUS_CELLS: i64 = 24;
/// The squared lengths, in cells, of the steps the cutter can take.
const STEP_MIN2: i64 = 20;
const STEP_MAX2: i64 = 30;
/// How far above the target width a step may go.
pub const ENGAGEMENT_SLACK: f64 = 1.15;
/// The least width, as a share of the target, a run goes on for.
const FOLLOW: f64 = 0.1;
/// Where a new run may start, best first: climbing and long enough to be
/// worth the jump, then shorter, then either way round.
const RESTARTS: [(bool, usize); 4] = [(true, 16), (true, 5), (true, 1), (false, 1)];
/// The most grid points a pocket may take.
const MAX_CELLS: i64 = 4_000_000;

/// A cleared path.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// The entry helix's centre.
    pub center: [f64; 2],
    /// The entry helix's radius.
    pub radius: f64,
    /// Cutting runs, each starting in cleared space. The first starts on the
    /// entry helix's circle, at `center + (radius, 0)`.
    pub runs: Vec<Vec<[f64; 2]>>,
    /// The share of the pocket no run reached, left to the lap round the
    /// wall.
    pub left: f64,
    /// The share not even that lap reaches.
    pub unreached: f64,
    /// For each of the polygon's points, whether a cutter there stands
    /// wholly in cleared space after the runs.
    pub clear: Vec<bool>,
}

struct Grid {
    nx: i64,
    ny: i64,
    /// Material still standing at each point.
    material: Vec<bool>,
    /// Whether the cutter's centre may be at each point.
    allowed: Vec<bool>,
    /// How many material points a cutter at each point covers.
    under: Vec<u32>,
    disk: Vec<(i64, i64)>,
}

impl Grid {
    fn index(&self, x: i64, y: i64) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.nx || y >= self.ny {
            None
        } else {
            usize::try_from(y * self.nx + x).ok()
        }
    }

    fn material(&self, x: i64, y: i64) -> bool {
        self.index(x, y)
            .is_some_and(|i| self.material.get(i) == Some(&true))
    }

    fn allowed(&self, x: i64, y: i64) -> bool {
        self.index(x, y)
            .is_some_and(|i| self.allowed.get(i) == Some(&true))
    }

    fn clear_under(&self, x: i64, y: i64) -> bool {
        self.index(x, y)
            .is_some_and(|i| self.under.get(i) == Some(&0))
    }

    fn remove(&mut self, x: i64, y: i64) {
        let Some(i) = self.index(x, y) else { return };
        if self.material.get(i) != Some(&true) {
            return;
        }
        if let Some(m) = self.material.get_mut(i) {
            *m = false;
        }
        for k in 0..self.disk.len() {
            let Some(&(dx, dy)) = self.disk.get(k) else {
                continue;
            };
            if let Some(j) = self.index(x + dx, y + dy)
                && let Some(u) = self.under.get_mut(j)
            {
                *u = u.saturating_sub(1);
            }
        }
    }
}

/// One step the cutter can take.
struct Step {
    dx: i64,
    dy: i64,
    length: f64,
    /// The points newly covered at its end, relative to its start.
    crescent: Vec<(i64, i64)>,
    /// The crescent again, as distances in the grid's rows, each with the
    /// side of travel it is on: what [`choose`] reads, for speed.
    beside: Vec<(isize, i8)>,
}

/// The steps, anticlockwise from +X, on a grid `nx` points wide.
fn steps(nx: i64) -> Vec<Step> {
    let reach = 6;
    let mut v: Vec<(i64, i64)> = Vec::new();
    for dx in -reach..=reach {
        for dy in -reach..=reach {
            if (STEP_MIN2..=STEP_MAX2).contains(&(dx * dx + dy * dy)) {
                v.push((dx, dy));
            }
        }
    }
    let half = |p: &(i64, i64)| i64::from(p.1 < 0 || (p.1 == 0 && p.0 < 0));
    v.sort_by(|a, b| {
        half(a)
            .cmp(&half(b))
            .then_with(|| (a.1 * b.0).cmp(&(a.0 * b.1)))
    });
    let r2 = RADIUS_CELLS * RADIUS_CELLS;
    v.into_iter()
        .map(|(dx, dy)| {
            let mut crescent = Vec::new();
            for x in -RADIUS_CELLS - reach..=RADIUS_CELLS + reach {
                for y in -RADIUS_CELLS - reach..=RADIUS_CELLS + reach {
                    let new = (x - dx) * (x - dx) + (y - dy) * (y - dy) <= r2;
                    if new && x * x + y * y > r2 {
                        crescent.push((x, y));
                    }
                }
            }
            // Offsets and coordinates are a few dozen cells: they fit.
            let beside = crescent
                .iter()
                .map(|&(x, y)| {
                    let side = (dx * (y - dy) - dy * (x - dx)).signum();
                    ((y * nx + x) as isize, side as i8)
                })
                .collect();
            Step {
                dx,
                dy,
                beside,
                length: ((dx * dx + dy * dy) as f64).sqrt(),
                crescent,
            }
        })
        .collect()
}

/// The best step from `at` heading `from`, if any takes at least `least` and
/// no more than `target` (both widths in cells) with the slack. With `climb`,
/// the material taken must be to the right of travel.
fn choose(
    grid: &Grid,
    steps: &[Step],
    at: (i64, i64),
    from: Option<usize>,
    target: f64,
    (climb, least): (bool, f64),
) -> Option<usize> {
    let n = steps.len();
    // From hard right round to hard left, or all of them after a move.
    let (first, count) = match from {
        Some(h) => ((h + n - n * 3 / 8) % n, n * 3 / 4 + 1),
        None => (0, n),
    };
    let mut best: Option<(f64, usize)> = None;
    for k in 0..count {
        let i = (first + k) % n;
        let step = steps.get(i)?;
        let to = (at.0 + step.dx, at.1 + step.dy);
        let mid = (at.0 + step.dx / 2, at.1 + step.dy / 2);
        if !grid.allowed(to.0, to.1) || !grid.allowed(mid.0, mid.1) {
            continue;
        }
        // `at` is inside the pocket, and the grid reaches further past it
        // than any crescent, so a row's distance never wraps into the next.
        // A point off the grid holds no material.
        let base = (at.1 * grid.nx + at.0) as isize;
        let most = target * ENGAGEMENT_SLACK;
        // The fewest points that make the step too wide; counting stops
        // there, the step being refused whatever else it would take.
        let too_many = (most * step.length).max(0.0) as i64 + 2;
        let (mut taken, mut side) = (0_i64, 0_i64);
        for &(offset, which) in &step.beside {
            let material = base
                .checked_add(offset)
                .and_then(|i| usize::try_from(i).ok())
                .and_then(|i| grid.material.get(i));
            if material == Some(&true) {
                taken += 1;
                side += i64::from(which);
                if taken >= too_many {
                    break;
                }
            }
        }
        let width = taken as f64 / step.length;
        if taken < 2 || width < target * least || width > most || (climb && side > taken / 4) {
            continue;
        }
        let off = (width - target).abs();
        if best.is_none_or(|(b, _)| off < b - 1e-9) {
            best = Some((off, i));
        }
    }
    best.map(|(_, i)| i)
}

/// How many steps, up to `most`, a run from `at` beginning with step `first`
/// would go on for. The stock is left as it was.
fn trial(
    grid: &mut Grid,
    steps: &[Step],
    mut at: (i64, i64),
    first: usize,
    target: f64,
    climb: bool,
    most: usize,
) -> usize {
    let mut taken = Vec::new();
    let mut next = Some(first);
    let mut length = 0;
    while let Some(i) = next {
        let Some(step) = steps.get(i) else { break };
        for &(x, y) in &step.crescent {
            if let Some(c) = grid.index(at.0 + x, at.1 + y)
                && let Some(m) = grid.material.get_mut(c)
                && *m
            {
                *m = false;
                taken.push(c);
            }
        }
        at = (at.0 + step.dx, at.1 + step.dy);
        length += 1;
        if length >= most {
            break;
        }
        next = choose(grid, steps, at, Some(i), target, (climb, FOLLOW));
    }
    for c in taken {
        if let Some(m) = grid.material.get_mut(c) {
            *m = true;
        }
    }
    length
}

/// The nearest cleared point from which a run of at least `length` steps
/// starts.
fn link(
    grid: &mut Grid,
    steps: &[Step],
    near: (i64, i64),
    target: f64,
    (climb, length): (bool, usize),
) -> Option<((i64, i64), usize)> {
    for ring in 0..grid.nx.max(grid.ny) {
        let mut found: Option<(i64, (i64, i64), usize)> = None;
        let mut try_at = |x: i64, y: i64| {
            if (length > 1 && (x % 2 != 0 || y % 2 != 0))
                || !grid.allowed(x, y)
                || !grid.clear_under(x, y)
            {
                return;
            }
            let beside = steps.iter().any(|s| !grid.clear_under(x + s.dx, y + s.dy));
            if !beside {
                return;
            }
            let d = (x - near.0) * (x - near.0) + (y - near.1) * (y - near.1);
            if found.is_some_and(|(best, _, _)| best <= d) {
                return;
            }
            if let Some(i) = choose(grid, steps, (x, y), None, target, (climb, FOLLOW))
                && (length <= 1 || trial(grid, steps, (x, y), i, target, climb, length) >= length)
            {
                found = Some((d, (x, y), i));
            }
        };
        for k in -ring..=ring {
            try_at(near.0 + k, near.1 - ring);
            try_at(near.0 + k, near.1 + ring);
            try_at(near.0 - ring, near.1 + k);
            try_at(near.0 + ring, near.1 + k);
        }
        if let Some((_, at, i)) = found {
            return Some((at, i));
        }
    }
    None
}

fn distance_to_segment(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 1e-12 {
        (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    (p[0] - a[0] - dx * t).hypot(p[1] - a[1] - dy * t)
}

fn inside(p: [f64; 2], polygon: &[[f64; 2]]) -> bool {
    let mut odd = false;
    let mut last = polygon.last().copied().unwrap_or_default();
    for &q in polygon {
        if (q[1] > p[1]) != (last[1] > p[1])
            && p[0] < q[0] + (last[0] - q[0]) * (p[1] - q[1]) / (last[1] - q[1])
        {
            odd = !odd;
        }
        last = q;
    }
    odd
}

/// Clears the pocket whose cutter centre may be anywhere inside `polygon`
/// (the wall less the cutter's radius), for a cutter of radius `radius`
/// taking `engagement` millimetres of width.
///
/// # Errors
///
/// A reason: too large a grid, or no room for the entry helix.
pub fn plan(polygon: &[[f64; 2]], radius: f64, engagement: f64) -> Result<Plan, &'static str> {
    let h = radius / RADIUS_CELLS as f64;
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in polygon {
        lo = [lo[0].min(p[0]), lo[1].min(p[1])];
        hi = [hi[0].max(p[0]), hi[1].max(p[1])];
    }
    if !(h > 0.0 && lo[0] < hi[0] && lo[1] < hi[1]) {
        return Err("the pocket is too narrow for this cutter");
    }
    let margin = RADIUS_CELLS + 8;
    let origin = [lo[0] - margin as f64 * h, lo[1] - margin as f64 * h];
    let count = |a: f64, b: f64| ((b - a) / h).ceil() as i64 + 2 * margin + 1;
    let (nx, ny) = (count(lo[0], hi[0]), count(lo[1], hi[1]));
    let cells = nx.saturating_mul(ny);
    if cells > MAX_CELLS {
        return Err("the pocket is too large for adaptive clearing with this cutter");
    }
    let size = usize::try_from(cells).map_err(|_| "the pocket is too large")?;
    let at = |x: i64, y: i64| [origin[0] + x as f64 * h, origin[1] + y as f64 * h];
    let mut grid = Grid {
        nx,
        ny,
        material: vec![false; size],
        allowed: vec![false; size],
        under: vec![0; size],
        disk: Vec::new(),
    };
    let r2 = RADIUS_CELLS * RADIUS_CELLS;
    for y in -RADIUS_CELLS..=RADIUS_CELLS {
        for x in -RADIUS_CELLS..=RADIUS_CELLS {
            if x * x + y * y <= r2 {
                grid.disk.push((x, y));
            }
        }
    }
    // Inside the polygon the centre may go; material also stands up to a
    // radius outside it, where the cutter's side reaches the wall.
    for y in 0..ny {
        for x in 0..nx {
            if let Some(i) = grid.index(x, y)
                && inside(at(x, y), polygon)
            {
                if let Some(a) = grid.allowed.get_mut(i) {
                    *a = true;
                }
                if let Some(m) = grid.material.get_mut(i) {
                    *m = true;
                }
            }
        }
    }
    // Half a cell short of the wall: a whole cell short left a band the
    // cutter met but the grid did not know of, and it cut wide in corners.
    let reach = radius - h / 2.0;
    let mut last = polygon.last().copied().unwrap_or_default();
    for &q in polygon {
        let cell = |v: f64, o: f64| ((v - o) / h).floor() as i64;
        for y in cell(last[1].min(q[1]) - radius, origin[1])
            ..=cell(last[1].max(q[1]) + radius, origin[1]) + 1
        {
            for x in cell(last[0].min(q[0]) - radius, origin[0])
                ..=cell(last[0].max(q[0]) + radius, origin[0]) + 1
            {
                if let Some(i) = grid.index(x, y)
                    && distance_to_segment(at(x, y), last, q) <= reach
                    && let Some(m) = grid.material.get_mut(i)
                {
                    *m = true;
                }
            }
        }
        last = q;
    }
    // Material under a cutter at each point, by running sums along rows.
    let mut sums = vec![0_u32; size];
    for y in 0..ny {
        let mut run = 0;
        for x in 0..nx {
            run += u32::from(grid.material(x, y));
            if let Some(s) = grid.index(x, y).and_then(|i| sums.get_mut(i)) {
                *s = run;
            }
        }
    }
    let spans: Vec<(i64, i64)> = (-RADIUS_CELLS..=RADIUS_CELLS)
        .map(|dy| {
            let mut w = 0;
            while (w + 1) * (w + 1) + dy * dy <= r2 {
                w += 1;
            }
            (dy, w)
        })
        .collect();
    let sum = |x: i64, y: i64| {
        grid.index(x.min(nx - 1), y)
            .filter(|_| x >= 0)
            .and_then(|i| sums.get(i))
            .copied()
            .unwrap_or(0)
    };
    let under: Vec<u32> = (0..ny)
        .flat_map(|y| (0..nx).map(move |x| (x, y)))
        .map(|(x, y)| {
            spans
                .iter()
                .map(|&(dy, w)| sum(x + w, y + dy) - sum(x - w - 1, y + dy))
                .sum()
        })
        .collect();
    grid.under = under;
    let total = grid.material.iter().filter(|m| **m).count();

    // Enter where there is most room.
    let mut entry: Option<(f64, i64, i64)> = None;
    for y in 0..ny {
        for x in 0..nx {
            if !grid.allowed(x, y) {
                continue;
            }
            let p = at(x, y);
            let mut a = polygon.last().copied().unwrap_or_default();
            let mut clear = f64::MAX;
            for &b in polygon {
                clear = clear.min(distance_to_segment(p, a, b));
                a = b;
                if entry.is_some_and(|(best, _, _)| clear <= best) {
                    break;
                }
            }
            if entry.is_none_or(|(best, _, _)| clear > best) {
                entry = Some((clear, x, y));
            }
        }
    }
    let (clear, cx, cy) = entry.ok_or("the pocket is too narrow for this cutter")?;
    let turn = ((clear / h).floor() as i64).min(RADIUS_CELLS * 4 / 5);
    if turn < RADIUS_CELLS / 5 {
        return Err("there is no room for the entry helix: pocket it the plain way");
    }
    let swept = (turn + RADIUS_CELLS) * (turn + RADIUS_CELLS);
    for y in cy - turn - RADIUS_CELLS..=cy + turn + RADIUS_CELLS {
        for x in cx - turn - RADIUS_CELLS..=cx + turn + RADIUS_CELLS {
            if (x - cx) * (x - cx) + (y - cy) * (y - cy) <= swept {
                grid.remove(x, y);
            }
        }
    }

    let steps = steps(nx);
    let target = engagement / h;
    let mut here = (cx + turn, cy);
    // Heading +Y: anticlockwise round the helix, climbing outwards.
    let mut heading = steps.iter().position(|s| s.dx == 0 && s.dy > 0);
    let mut runs: Vec<Vec<(i64, i64)>> = vec![vec![here]];
    let mut last_step: Option<usize> = None;
    loop {
        let next = choose(&grid, &steps, here, heading, target, (true, FOLLOW));
        let i = match next {
            Some(i) => i,
            None => {
                // Jump to the nearest place to cut from, climbing if any.
                let Some((at, i)) = RESTARTS
                    .iter()
                    .find_map(|&how| link(&mut grid, &steps, here, target, how))
                else {
                    break;
                };
                here = at;
                runs.push(vec![here]);
                last_step = None;
                i
            }
        };
        let Some(step) = steps.get(i) else { break };
        for &(x, y) in &step.crescent {
            grid.remove(here.0 + x, here.1 + y);
        }
        here = (here.0 + step.dx, here.1 + step.dy);
        heading = Some(i);
        if let Some(run) = runs.last_mut() {
            // Lengthen a straight stretch in place of adding a point.
            if last_step == Some(i)
                && let Some(end) = run.last_mut()
            {
                *end = here;
            } else {
                run.push(here);
            }
        }
        last_step = Some(i);
    }
    // Where the lap round the wall may be fed straight down.
    let clear = polygon
        .iter()
        .map(|p| {
            grid.clear_under(
                ((p[0] - origin[0]) / h).round() as i64,
                ((p[1] - origin[1]) / h).round() as i64,
            )
        })
        .collect();
    let count = |g: &Grid| g.material.iter().filter(|m| **m).count() as f64 / total.max(1) as f64;
    let left = count(&grid);
    // What the lap then leaves stands further than a radius from the wall.
    let mut a = polygon.last().copied().unwrap_or_default();
    for &b in polygon {
        let pieces = ((b[0] - a[0]).hypot(b[1] - a[1]) / h).ceil().max(1.0) as i64;
        for k in 0..=pieces {
            let t = k as f64 / pieces as f64;
            let p = [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
            let (x, y) = (
                ((p[0] - origin[0]) / h).round() as i64,
                ((p[1] - origin[1]) / h).round() as i64,
            );
            for k in 0..grid.disk.len() {
                if let Some(&(dx, dy)) = grid.disk.get(k) {
                    grid.remove(x + dx, y + dy);
                }
            }
        }
        a = b;
    }
    let unreached = count(&grid);
    Ok(Plan {
        center: at(cx, cy),
        radius: turn as f64 * h,
        runs: runs
            .into_iter()
            .filter(|r| r.len() > 1)
            .map(|r| r.into_iter().map(|(x, y)| at(x, y)).collect())
            .collect(),
        left,
        unreached,
        clear,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;

    /// Replays a plan on a grid of its own and gives the widest cut, in mm,
    /// averaged over each millimetre of travel, and the share of cutting
    /// moves that took more than the limit.
    fn replay(plan: &Plan, radius: f64, size: [f64; 2], limit: f64) -> (f64, f64) {
        let h = 0.1;
        let (nx, ny) = ((size[0] / h) as i64 + 200, (size[1] / h) as i64 + 200);
        let mut gone = vec![false; usize::try_from(nx * ny).unwrap()];
        let mut cut = |p: [f64; 2], r: f64| {
            let mut area = 0.0;
            let c = |v: f64| (v / h).round() as i64 + 100;
            let k = (r / h).ceil() as i64;
            for y in c(p[1]) - k..=c(p[1]) + k {
                for x in c(p[0]) - k..=c(p[0]) + k {
                    let (dx, dy) = ((x - 100) as f64 * h - p[0], (y - 100) as f64 * h - p[1]);
                    // The pocket itself: the wall is a radius outside.
                    let (wx, wy) = ((x - 100) as f64 * h, (y - 100) as f64 * h);
                    let stock = wx >= -radius
                        && wx <= size[0] + radius
                        && wy >= -radius
                        && wy <= size[1] + radius;
                    let i = usize::try_from(y * nx + x).unwrap();
                    if dx.hypot(dy) <= r && !gone[i] {
                        gone[i] = true;
                        if stock {
                            area += h * h;
                        }
                    }
                }
            }
            area
        };
        cut(plan.center, plan.radius + radius);
        let (mut widest, mut over, mut all) = (0.0_f64, 0, 0);
        for run in &plan.runs {
            cut(run[0], radius);
            let (mut area, mut travel) = (0.0, 0.0);
            for w in run.windows(2) {
                let length = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
                let n = (length / 0.5).ceil().max(1.0) as usize;
                for k in 1..=n {
                    let t = k as f64 / n as f64;
                    let p = [
                        w[0][0] + (w[1][0] - w[0][0]) * t,
                        w[0][1] + (w[1][1] - w[0][1]) * t,
                    ];
                    area += cut(p, radius);
                    travel += length / n as f64;
                    if travel >= 1.0 {
                        let width = area / travel;
                        widest = widest.max(width);
                        all += 1;
                        over += usize::from(width > limit);
                        (area, travel) = (0.0, 0.0);
                    }
                }
            }
        }
        (widest, over as f64 / all.max(1) as f64)
    }

    #[test]
    fn a_rectangle_is_cleared_within_the_width_asked() {
        // Centre limits 30 x 20 for a 10 mm cutter: a 40 x 30 pocket.
        let square = [[0.0, 0.0], [30.0, 0.0], [30.0, 20.0], [0.0, 20.0]];
        let plan = plan(&square, 5.0, 1.5).unwrap();
        assert!(plan.left < 0.01, "left {}", plan.left);
        assert!(plan.unreached < 0.001, "unreached {}", plan.unreached);
        for p in plan.runs.iter().flatten() {
            assert!(
                (-1e-9..=30.0 + 1e-9).contains(&p[0]) && (-1e-9..=20.0 + 1e-9).contains(&p[1]),
                "{p:?}"
            );
        }
        let limit = 1.5 * ENGAGEMENT_SLACK * 1.15;
        let (widest, over) = replay(&plan, 5.0, [30.0, 20.0], limit);
        assert!(widest <= 1.5 * 1.3, "widest {widest}");
        assert!(over < 0.02, "over {over}, widest {widest}");
    }

    #[test]
    fn no_pocket_shape_or_cutter_cuts_much_wider_than_asked() {
        for [w, h] in [[30.0, 20.0], [50.0, 12.0], [25.0, 25.0], [17.0, 9.0]] {
            for (r, e) in [(5.0, 1.5), (3.0, 0.9), (3.0, 1.8), (6.0, 1.2), (4.0, 0.6)] {
                let sides = [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h]];
                let plan = plan(&sides, r, e).unwrap();
                let (widest, _) = replay(&plan, r, [w, h], e * 1.5);
                assert!(widest <= e * 1.45, "{w} x {h}, r {r}, {e}: {widest}");
                assert!(plan.unreached < 0.001, "{w} x {h}, r {r}, {e}");
            }
        }
    }

    #[test]
    fn an_l_shaped_pocket_is_cleared_too() {
        let ell = [
            [0.0, 0.0],
            [30.0, 0.0],
            [30.0, 10.0],
            [12.0, 10.0],
            [12.0, 28.0],
            [0.0, 28.0],
        ];
        let plan = plan(&ell, 3.0, 0.9).unwrap();
        assert!(plan.left < 0.01, "left {}", plan.left);
        assert!(plan.unreached < 0.001, "unreached {}", plan.unreached);
    }

    #[test]
    fn a_pocket_with_no_room_to_enter_says_so() {
        let thin = [[0.0, 0.0], [30.0, 0.0], [30.0, 0.5], [0.0, 0.5]];
        assert!(plan(&thin, 5.0, 1.0).unwrap_err().contains("helix"));
    }
}
