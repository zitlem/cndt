// SPDX-License-Identifier: AGPL-3.0-or-later
//! Simulating a tool that leans (decision 0077): the stock as cubes, the
//! tool as a cylinder along its own axis with its flutes, shank and holder.
//!
//! The answer is only as fine as the cubes. A gouge is a cube well inside
//! the part (every neighbour part too) being cut away.

use std::collections::BTreeMap;

use cndt_cam_core::{ArcDirection, Event, Move, Program, Step};
use cndt_geom::{Point3, TriangleMesh};

/// The most cubes: enough for a 200 mm part at 1.5 mm.
const MOST: usize = 2_500_000;

/// A tool's cylinders, from its tip along its axis.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LeanTool {
    /// Cutting radius.
    pub radius: f64,
    /// A ball end rather than a flat one.
    pub ball: bool,
    /// How far up it cuts.
    pub flute: f64,
    /// Where the holder starts.
    pub stickout: f64,
    /// The shank's radius.
    pub shank: f64,
    /// The holder's radius.
    pub holder: f64,
    /// The holder's length.
    pub holder_length: f64,
}

/// The stock and the part as cubes.
#[derive(Debug, Clone)]
pub struct Cubes {
    origin: [f64; 3],
    cell: f64,
    count: [usize; 3],
    stock: Vec<bool>,
    /// Cubes well inside the part.
    keep: Vec<bool>,
}

/// What a leaning simulation found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LeanReport {
    /// Rapids, shanks and holders into stock.
    pub collisions: Vec<String>,
    /// Cuts into the part.
    pub gouges: Vec<String>,
    /// Stock left, in cubic millimetres, beyond the part.
    pub left: f64,
    /// The size of the cubes, which is how finely this was checked.
    pub cell: f64,
}

/// For each cell of a grid, whether its centre is inside the closed mesh:
/// crossings of each column's line with the mesh, filled between. X runs
/// fastest, then Y, then Z.
pub(crate) fn inside(
    part: &TriangleMesh,
    low: [f64; 3],
    cell: [f64; 3],
    count: [usize; 3],
) -> Vec<bool> {
    // The line is nudged off the grid so it misses edges and corners.
    let column = |i: usize, j: usize| {
        [
            low[0] + (i as f64 + 0.5) * cell[0] + 1.234e-5,
            low[1] + (j as f64 + 0.5) * cell[1] + 2.345e-5,
        ]
    };
    let mut crossings: Vec<Vec<f64>> = vec![Vec::new(); count[0] * count[1]];
    let vertex = |i: u32| -> Option<[f64; 3]> {
        let p = part.positions.get(3 * i as usize..3 * i as usize + 3)?;
        Some([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])])
    };
    for t in part.indices.chunks(3) {
        let [Some(a), Some(b), Some(c)] = [0, 1, 2].map(|k| t.get(k).and_then(|&i| vertex(i)))
        else {
            continue;
        };
        let span = |axis: usize| {
            let lo = a[axis].min(b[axis]).min(c[axis]);
            let hi = a[axis].max(b[axis]).max(c[axis]);
            let first = ((lo - low[axis]) / cell[axis] - 1.0).floor().max(0.0) as usize;
            let last = ((hi - low[axis]) / cell[axis] + 1.0).ceil().max(0.0) as usize;
            first..last.min(count[axis])
        };
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (c[0] - a[0]) * (b[1] - a[1]);
        if area.abs() < 1e-12 {
            continue;
        }
        for j in span(1) {
            for i in span(0) {
                let p = column(i, j);
                let u = ((b[0] - p[0]) * (c[1] - p[1]) - (c[0] - p[0]) * (b[1] - p[1])) / area;
                let v = ((c[0] - p[0]) * (a[1] - p[1]) - (a[0] - p[0]) * (c[1] - p[1])) / area;
                let w = 1.0 - u - v;
                if u >= 0.0 && v >= 0.0 && w >= 0.0 {
                    crossings[j * count[0] + i].push(u * a[2] + v * b[2] + w * c[2]);
                }
            }
        }
    }
    let mut out = vec![false; count.iter().product()];
    for j in 0..count[1] {
        for i in 0..count[0] {
            let column = &mut crossings[j * count[0] + i];
            column.sort_by(f64::total_cmp);
            for pair in column.chunks(2) {
                let [from, to] = pair else { continue };
                for k in 0..count[2] {
                    let z = low[2] + (k as f64 + 0.5) * cell[2];
                    if z > *from && z < *to {
                        out[(k * count[1] + j) * count[0] + i] = true;
                    }
                }
            }
        }
    }
    out
}

impl Cubes {
    /// The raw stock box, in the coordinates of the program, with the part's
    /// triangles (already in those coordinates) marked inside it.
    ///
    /// # Errors
    ///
    /// A reason when the box is empty or too large for the cube size.
    pub fn new(
        low: [f64; 3],
        high: [f64; 3],
        part: &TriangleMesh,
        cell: f64,
    ) -> Result<Self, String> {
        let mut cell = cell;
        let count = loop {
            let count = [0, 1, 2].map(|a| ((high[a] - low[a]) / cell).ceil().max(1.0) as usize);
            if count.iter().product::<usize>() <= MOST {
                break count;
            }
            cell *= 1.25;
            if cell > 4.0 {
                return Err(String::from(
                    "the part is too large to check a leaning tool on",
                ));
            }
        };
        let total: usize = count.iter().product();
        let inside = inside(part, low, [cell; 3], count);
        let at = |i: usize, j: usize, k: usize| (k * count[1] + j) * count[0] + i;
        let keep = (0..total)
            .map(|n| {
                let i = n % count[0];
                let j = n / count[0] % count[1];
                let k = n / (count[0] * count[1]);
                inside[n]
                    && i > 0
                    && j > 0
                    && k > 0
                    && i + 1 < count[0]
                    && j + 1 < count[1]
                    && k + 1 < count[2]
                    && inside[at(i - 1, j, k)]
                    && inside[at(i + 1, j, k)]
                    && inside[at(i, j - 1, k)]
                    && inside[at(i, j + 1, k)]
                    && inside[at(i, j, k - 1)]
                    && inside[at(i, j, k + 1)]
            })
            .collect();
        Ok(Self {
            origin: low,
            cell,
            count,
            stock: vec![true; total],
            keep,
        })
    }

    /// The highest point any stock can be.
    fn top(&self) -> f64 {
        self.origin[2] + self.count[2] as f64 * self.cell
    }

    /// Calls `f` for each cube holding stock whose centre is in the box.
    fn each(
        &mut self,
        low: [f64; 3],
        high: [f64; 3],
        mut f: impl FnMut(&mut bool, bool, [f64; 3]),
    ) {
        let range = |a: usize| {
            let first = ((low[a] - self.origin[a]) / self.cell - 0.5)
                .ceil()
                .max(0.0) as usize;
            let last = ((high[a] - self.origin[a]) / self.cell - 0.5).floor();
            let end = if last < 0.0 {
                0
            } else {
                (last as usize + 1).min(self.count[a])
            };
            first.min(end)..end
        };
        let (xs, ys, zs) = (range(0), range(1), range(2));
        for k in zs {
            for j in ys.clone() {
                for i in xs.clone() {
                    let n = (k * self.count[1] + j) * self.count[0] + i;
                    let kept = self.keep[n];
                    if let Some(solid) = self.stock.get_mut(n)
                        && *solid
                    {
                        let centre = [i, j, k];
                        let centre = [0, 1, 2]
                            .map(|a| self.origin[a] + (centre[a] as f64 + 0.5) * self.cell);
                        f(solid, kept, centre);
                    }
                }
            }
        }
    }
}

struct Found {
    report: LeanReport,
}

impl Found {
    fn add(list: &mut Vec<String>, at: &str, what: &str, p: [f64; 3]) {
        if list.len() < 20 && !list.iter().any(|m| m.starts_with(at) && m.contains(what)) {
            list.push(format!(
                "{at}: {what} at X{:.2} Y{:.2} Z{:.2}",
                p[0], p[1], p[2]
            ));
        }
    }
}

/// One position of the tool.
fn touch(
    cubes: &mut Cubes,
    tool: &LeanTool,
    tip: [f64; 3],
    axis: [f64; 3],
    rapid: bool,
    at: &str,
    found: &mut Found,
) {
    // A cylinder from `from` to `to` along the axis, within its radius.
    let cylinder = |from: f64, to: f64, r: f64| {
        let end = |h: f64| [0, 1, 2].map(|a| tip[a] + axis[a] * h);
        let (p, q) = (end(from), end(to));
        let low = [0, 1, 2].map(|a| p[a].min(q[a]) - r);
        let high = [0, 1, 2].map(|a| p[a].max(q[a]) + r);
        (low, high)
    };
    let split = |c: [f64; 3]| {
        let d = [0, 1, 2].map(|a| c[a] - tip[a]);
        let h = d[0] * axis[0] + d[1] * axis[1] + d[2] * axis[2];
        let radial = [0, 1, 2]
            .map(|a| d[a] - axis[a] * h)
            .iter()
            .map(|v| v * v)
            .sum::<f64>();
        (h, radial)
    };
    let (r, ball) = (tool.radius, tool.ball);
    let (low, high) = cylinder(0.0, tool.flute, r);
    cubes.each(low, high, |solid, kept, c| {
        let (h, radial) = split(c);
        let within = if ball && h < r {
            (h - r) * (h - r) + radial <= r * r
        } else {
            h >= 0.0 && h <= tool.flute && radial <= r * r
        };
        if within {
            if rapid {
                Found::add(
                    &mut found.report.collisions,
                    at,
                    "a rapid move runs into stock",
                    c,
                );
            } else {
                *solid = false;
                if kept {
                    Found::add(&mut found.report.gouges, at, "cuts into the part", c);
                }
            }
        }
    });
    let top = cubes.top();
    for (from, to, radius, what) in [
        (
            tool.flute,
            tool.stickout,
            tool.shank,
            "the shank rubs stock",
        ),
        (
            tool.stickout,
            tool.stickout + tool.holder_length,
            tool.holder,
            "the holder hits stock",
        ),
    ] {
        if to <= from {
            continue;
        }
        let (low, high) = cylinder(from, to, radius);
        if low[2] > top {
            continue;
        }
        cubes.each(low, high, |_, _, c| {
            let (h, radial) = split(c);
            if h > from && h <= to && radial <= radius * radius {
                Found::add(&mut found.report.collisions, at, what, c);
            }
        });
    }
}

/// Points along an arc, as far apart as `step`.
fn arc_points(
    from: Point3,
    to: Point3,
    center: Point3,
    way: ArcDirection,
    step: f64,
) -> Vec<Point3> {
    let r = (from.x - center.x).hypot(from.y - center.y);
    let a0 = (from.y - center.y).atan2(from.x - center.x);
    let a1 = (to.y - center.y).atan2(to.x - center.x);
    let tau = std::f64::consts::TAU;
    let mut sweep = match way {
        ArcDirection::CounterClockwise => (a1 - a0).rem_euclid(tau),
        ArcDirection::Clockwise => -(a0 - a1).rem_euclid(tau),
    };
    if sweep.abs() < 1e-9 {
        sweep = if way == ArcDirection::Clockwise {
            -tau
        } else {
            tau
        };
    }
    let n = (r * sweep.abs() / step).ceil().clamp(1.0, 20_000.0) as usize;
    (1..=n)
        .map(|k| {
            let t = k as f64 / n as f64;
            let a = a0 + sweep * t;
            Point3::new(
                center.x + r * a.cos(),
                center.y + r * a.sin(),
                from.z + (to.z - from.z) * t,
            )
        })
        .collect()
}

/// Runs a program in which the tool may lean, over the cubes.
///
/// # Errors
///
/// A reason for a tool with no shape, or a drilling cycle (not simulated
/// here).
pub fn simulate_leaning(
    program: &Program,
    tools: &BTreeMap<u32, LeanTool>,
    mut cubes: Cubes,
) -> Result<LeanReport, String> {
    let mut found = Found {
        report: LeanReport {
            cell: cubes.cell,
            ..LeanReport::default()
        },
    };
    let mut tool: Option<LeanTool> = None;
    let mut axis = [0.0, 0.0, 1.0];
    let mut position: Option<Point3> = None;
    let mut work = 0_usize;
    for operation in &program.operations {
        for (index, step) in operation.steps.iter().enumerate() {
            let at = format!("{}, step {}", operation.name, index + 1);
            match step {
                Step::Event(Event::ToolChange { number, .. }) => {
                    tool = Some(
                        *tools
                            .get(number)
                            .ok_or_else(|| format!("tool {number} has no shape"))?,
                    );
                    position = None;
                    axis = [0.0, 0.0, 1.0];
                }
                Step::Event(Event::ToolAxis { direction }) => axis = *direction,
                Step::Event(Event::ToolAxisOff) => axis = [0.0, 0.0, 1.0],
                Step::Event(Event::Home) => position = None,
                Step::Move(motion) => {
                    let shape = tool.ok_or("a move before any tool")?;
                    let (path, rapid, end) = match motion {
                        Move::Rapid { to } => (vec![*to], true, *to),
                        Move::Linear { to, .. } => (vec![*to], false, *to),
                        Move::Arc {
                            to,
                            center,
                            direction,
                            ..
                        } => {
                            let from = position.ok_or("an arc from nowhere")?;
                            let step = cubes.cell;
                            (arc_points(from, *to, *center, *direction, step), false, *to)
                        }
                        Move::Dwell { .. } => continue,
                        Move::Cycle(_) => {
                            return Err(String::from(
                                "drilling cycles are not simulated with a leaning tool",
                            ));
                        }
                    };
                    if let Some(mut from) = position {
                        for to in path {
                            let d = [to.x - from.x, to.y - from.y, to.z - from.z];
                            let length = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
                            let n = (length / cubes.cell).ceil().max(1.0) as usize;
                            work += n;
                            if work > 400_000 {
                                return Err(String::from(
                                    "the program is too long to check with a leaning tool",
                                ));
                            }
                            for k in 1..=n {
                                let t = k as f64 / n as f64;
                                let tip = [from.x + d[0] * t, from.y + d[1] * t, from.z + d[2] * t];
                                touch(&mut cubes, &shape, tip, axis, rapid, &at, &mut found);
                            }
                            from = to;
                        }
                    }
                    position = Some(end);
                }
                Step::Event(_) => {}
            }
        }
    }
    let cube = cubes.cell.powi(3);
    let left = cubes
        .stock
        .iter()
        .zip(&cubes.keep)
        .filter(|(solid, kept)| **solid && !**kept)
        .count();
    found.report.left = left as f64 * cube;
    Ok(found.report)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use cndt_cam_core::Operation;

    use super::*;

    /// A 20 mm cube as triangles, 0 to 20 in X and Y, −20 to 0 in Z.
    fn cube() -> TriangleMesh {
        let p = |i: usize| {
            [
                if i & 1 == 0 { 0.0_f32 } else { 20.0 },
                if i & 2 == 0 { 0.0 } else { 20.0 },
                if i & 4 == 0 { -20.0 } else { 0.0 },
            ]
        };
        let faces: [[u32; 4]; 6] = [
            [0, 1, 3, 2],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 3, 7, 5],
        ];
        TriangleMesh {
            positions: (0..8).flat_map(p).collect(),
            indices: faces
                .iter()
                .flat_map(|f| [f[0], f[1], f[2], f[0], f[2], f[3]])
                .collect(),
            triangle_faces: (0..6).flat_map(|f| [f, f]).collect(),
            face_count: 6,
        }
    }

    fn run(moves: &[(bool, [f64; 3])], axis: [f64; 3]) -> LeanReport {
        let cubes = Cubes::new([-2.0, -2.0, -20.0], [22.0, 22.0, 2.0], &cube(), 0.5).unwrap();
        let mut steps = vec![
            Step::Event(Event::ToolChange {
                number: 1,
                description: String::new(),
            }),
            Step::Event(Event::ToolAxis { direction: axis }),
        ];
        steps.extend(moves.iter().map(|&(rapid, p)| {
            let to = Point3::new(p[0], p[1], p[2]);
            Step::Move(if rapid {
                Move::Rapid { to }
            } else {
                Move::Linear { to, feed: 100.0 }
            })
        }));
        let program = Program {
            name: String::new(),
            number: 1,
            work_offset: 1,
            operations: vec![Operation {
                name: String::from("op"),
                steps,
            }],
        };
        let tool = LeanTool {
            radius: 3.0,
            ball: false,
            flute: 15.0,
            stickout: 30.0,
            shank: 3.0,
            holder: 15.0,
            holder_length: 40.0,
        };
        simulate_leaning(&program, &BTreeMap::from([(1, tool)]), cubes).unwrap()
    }

    #[test]
    fn a_pass_on_the_top_is_clean_and_below_it_a_gouge() {
        let up = [0.0, 0.0, 1.0];
        let clean = run(&[(true, [-8.0, 10.0, 0.0]), (false, [28.0, 10.0, 0.0])], up);
        assert!(
            clean.gouges.is_empty() && clean.collisions.is_empty(),
            "{clean:?}"
        );
        let deep = run(
            &[(true, [-8.0, 10.0, -4.0]), (false, [28.0, 10.0, -4.0])],
            up,
        );
        assert_eq!(deep.gouges.len(), 1, "{deep:?}");
        let rapid = run(
            &[(true, [-8.0, 10.0, -4.0]), (true, [28.0, 10.0, -4.0])],
            up,
        );
        assert!(rapid.collisions.iter().any(|c| c.contains("rapid")));
    }

    #[test]
    fn a_leaning_tool_reaches_where_an_upright_one_would_not() {
        // Leaning 45 degrees towards +X, passing along the top's far edge:
        // the body goes over the part, which an upright tool there misses.
        let lean = [
            -std::f64::consts::FRAC_1_SQRT_2,
            0.0,
            std::f64::consts::FRAC_1_SQRT_2,
        ];
        let into = run(
            &[(true, [20.0, -8.0, -10.0]), (false, [20.0, 28.0, -10.0])],
            lean,
        );
        assert!(!into.gouges.is_empty(), "{into:?}");
    }
}
