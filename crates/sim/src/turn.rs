// SPDX-License-Identifier: AGPL-3.0-or-later
//! Turning simulation (decision 0073): the bar as a radius at each station
//! along the spindle axis, cut by lathe tools moving in X (the radius) and Z.
//!
//! A tool is its nose (or its flat edge) with everything radially outward of
//! it taken as reaching the same stock, as an insert on its holder does in
//! straight turning. Positions are the programmed corner of the tool: for a
//! turning tool the imaginary tip, one nose radius below and behind its
//! centre; for a grooving tool its chuck-side corner.

use std::collections::BTreeMap;

use cndt_cam_core::{Event, Move, Program, Step};

/// A lathe tool's shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TurnTool {
    /// A round nose of this radius.
    Nose {
        /// Millimetres.
        radius: f64,
    },
    /// A flat grooving or parting tool this wide.
    Groove {
        /// Millimetres.
        width: f64,
    },
    /// A threading point.
    Thread,
    /// A drill on the axis, or a live one off it.
    Drill {
        /// Millimetres.
        diameter: f64,
    },
}

/// The bar and the part to compare with.
#[derive(Debug, Clone)]
pub struct TurnStock {
    /// The spacing of the stations.
    pub station: f64,
    /// The part's largest radius at each station back from program Z0.
    pub part: Vec<f64>,
    /// The bar's radius.
    pub bar: f64,
    /// Stock ahead of Z0.
    pub face: f64,
    /// Bar between the part's far end and the chuck's jaws.
    pub behind: f64,
}

/// What a turning simulation found.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TurnReport {
    /// Rapids into the bar and moves into the chuck, in words.
    pub collisions: Vec<String>,
    /// Cuts below the part's outline, in words.
    pub gouges: Vec<String>,
    /// The most radius left above the part.
    pub left: f64,
    /// Where along Z that is.
    pub left_at: f64,
    /// Minutes at feed.
    pub cut_minutes: f64,
    /// The bar's radius at each station from the front stock back.
    pub stock: Vec<f64>,
}

/// How near a shoulder a leftover is the nose's own corner radius.
const CORNER: f64 = 1.0;

/// How far below the outline a cut may go before it is a gouge: the
/// toolpath's own straightening and the posts' rounding.
const TOLERANCE: f64 = 0.02;

struct Sim<'a> {
    stock: &'a TurnStock,
    /// The bar's radius, station 0 being at Z = the face stock.
    radius: Vec<f64>,
    /// Stations ahead of Z0.
    ahead: usize,
    /// The chuck's face.
    chuck: f64,
    report: TurnReport,
}

impl Sim<'_> {
    fn z_of(&self, i: usize) -> f64 {
        (self.ahead as f64 - i as f64) * self.stock.station
    }

    /// The stations between two Z values.
    fn span(&self, low: f64, high: f64) -> std::ops::Range<usize> {
        let index = |z: f64| self.ahead as f64 - z / self.stock.station;
        let first = (index(high) - 1e-6).ceil().max(0.0) as usize;
        let last = (index(low) + 1e-6).floor().max(-1.0);
        let end = if last < 0.0 {
            0
        } else {
            (last as usize + 1).min(self.radius.len())
        };
        first.min(end)..end
    }

    /// For each station the tool at `(x, z)` covers, how deep it reaches.
    fn footprint(&self, tool: TurnTool, x: f64, z: f64) -> Vec<(usize, f64)> {
        match tool {
            TurnTool::Nose { radius } => {
                let (cx, cz) = (x + radius, z + radius);
                self.span(cz - radius, cz + radius)
                    .map(|i| {
                        let dz = self.z_of(i) - cz;
                        (i, cx - (radius * radius - dz * dz).max(0.0).sqrt())
                    })
                    .collect()
            }
            TurnTool::Groove { width } => self.span(z, z + width).map(|i| (i, x)).collect(),
            // A sharp point, as wide as a station.
            TurnTool::Thread => self
                .span(z - self.stock.station / 2.0, z + self.stock.station / 2.0)
                .map(|i| (i, x))
                .collect(),
            TurnTool::Drill { .. } => Vec::new(),
        }
    }

    /// One finding of each kind for each step.
    fn collide(&mut self, at: &str, what: &str, x: f64, z: f64) {
        let kind = format!(
            "{at}: {}",
            what.split_whitespace().next().unwrap_or_default()
        );
        let seen = &self.report.collisions;
        if seen.len() < 40 && !seen.iter().any(|c| c.starts_with(&kind)) {
            self.report
                .collisions
                .push(format!("{at}: {what} at X{x:.2} Z{z:.2}"));
        }
    }

    fn point(
        &mut self,
        tool: TurnTool,
        (x, z): (f64, f64),
        rapid: bool,
        threading: bool,
        at: &str,
    ) {
        // Into the chuck: nothing of a tool belongs behind its jaws.
        if z < self.chuck - 1e-6 && x < self.stock.bar + 0.5 {
            self.collide(at, "the tool hits the chuck", x, z);
        }
        for (i, reach) in self.footprint(tool, x, z) {
            let Some(&old) = self.radius.get(i) else {
                continue;
            };
            let reach = reach.max(0.0);
            if old <= reach + TOLERANCE {
                if !rapid {
                    self.radius[i] = old.min(reach);
                }
                continue;
            }
            if rapid {
                let what = format!("a rapid move runs {:.2} mm into the bar", old - reach);
                self.collide(at, &what, x, z);
                return;
            }
            self.radius[i] = reach;
            // Threads are meant to cut below the diameter they stand on.
            let station = self.z_of(i);
            if !threading
                && station < -self.stock.station * 1.5
                && i >= self.ahead
                && let Some(&part) = self.stock.part.get(i - self.ahead)
                && reach < part - TOLERANCE
                && self.report.gouges.len() < 20
                && !self.report.gouges.iter().any(|g| g.starts_with(at))
            {
                self.report.gouges.push(format!(
                    "{at}: cuts {:.2} mm into the part at Z{station:.2}",
                    part - reach
                ));
            }
        }
    }
}

/// Runs a turning program over the bar.
///
/// # Errors
///
/// A reason when the program uses a tool whose shape is not known.
pub fn simulate_turning(
    program: &Program,
    tools: &BTreeMap<u32, TurnTool>,
    stock: &TurnStock,
) -> Result<TurnReport, String> {
    let ahead = (stock.face / stock.station).ceil() as usize;
    let behind = (stock.behind / stock.station).ceil() as usize;
    let count = ahead + stock.part.len() + behind;
    if count > 200_000 {
        return Err(String::from("the bar is too long to simulate"));
    }
    let length = stock.part.len().saturating_sub(1) as f64 * stock.station;
    let mut sim = Sim {
        stock,
        radius: vec![stock.bar; count],
        ahead,
        chuck: -(length + stock.behind),
        report: TurnReport::default(),
    };
    let mut tool: Option<TurnTool> = None;
    let mut position: Option<(f64, f64)> = None;
    let (mut threading, mut live) = (false, false);
    for operation in &program.operations {
        for (index, step) in operation.steps.iter().enumerate() {
            let at = format!("{}, step {}", operation.name, index + 1);
            match step {
                Step::Event(Event::ToolChange { number, .. }) => {
                    tool =
                        Some(*tools.get(number).ok_or_else(|| {
                            format!("tool {number} has no lathe shape to simulate")
                        })?);
                    position = None;
                }
                Step::Event(Event::Home) => position = None,
                Step::Event(Event::ThreadOn { .. }) => threading = true,
                Step::Event(Event::ThreadOff) => threading = false,
                Step::Event(Event::LiveSpindle { rpm }) => live = *rpm > 0.0,
                Step::Move(Move::Rapid { to } | Move::Linear { to, .. }) => {
                    let rapid = matches!(step, Step::Move(Move::Rapid { .. }));
                    let end = (to.x, to.z);
                    let shape = tool.ok_or("a move before any tool")?;
                    if let Some(from) = position {
                        let length = (end.0 - from.0).hypot(end.1 - from.1);
                        if let Step::Move(Move::Linear { feed, .. }) = step {
                            sim.report.cut_minutes += length / feed.max(1e-9);
                        }
                        let n = (length / (stock.station / 2.0)).ceil().max(1.0) as usize;
                        // Off the axis, a live drill works inside its own
                        // hole, which this outline cannot show.
                        let drilling_live = live;
                        for k in 0..=n.min(2_000_000) {
                            let t = k as f64 / n as f64;
                            let p = (from.0 + (end.0 - from.0) * t, from.1 + (end.1 - from.1) * t);
                            if !drilling_live {
                                sim.point(shape, p, rapid, threading, &at);
                            }
                        }
                    }
                    position = Some(end);
                }
                Step::Move(Move::Arc { .. } | Move::Cycle(_)) => {
                    return Err(String::from("arcs and cycles are not simulated on a lathe"));
                }
                _ => {}
            }
        }
    }
    // Beside a shoulder a round nose always leaves its own radius, which
    // measured outward looks deep: those stations are not counted.
    let corner = (CORNER / stock.station).ceil() as usize;
    for i in 2..stock.part.len() {
        let here = stock.part.get(i).copied().unwrap_or(0.0);
        let around = stock
            .part
            .get(i.saturating_sub(corner)..(i + corner).min(stock.part.len()))
            .unwrap_or_default();
        if around.iter().any(|r| r - here > 0.2) {
            continue;
        }
        if let (Some(r), Some(part)) = (sim.radius.get(i + ahead), stock.part.get(i))
            && r - part > sim.report.left
        {
            sim.report.left = r - part;
            sim.report.left_at = -(i as f64) * stock.station;
        }
    }
    sim.report.stock = sim.radius;
    Ok(sim.report)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use cndt_cam_core::Operation;
    use cndt_geom::Point3;

    use super::*;

    fn run(moves: &[(bool, f64, f64)]) -> TurnReport {
        let mut steps = vec![Step::Event(Event::ToolChange {
            number: 1,
            description: String::new(),
        })];
        steps.extend(moves.iter().map(|&(rapid, x, z)| {
            let to = Point3::new(x, 0.0, z);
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
        let tools = BTreeMap::from([(1, TurnTool::Nose { radius: 0.4 })]);
        let stock = TurnStock {
            station: 0.1,
            part: vec![8.0; 101],
            bar: 10.0,
            face: 1.0,
            behind: 5.0,
        };
        simulate_turning(&program, &tools, &stock).unwrap()
    }

    #[test]
    fn a_pass_at_the_part_diameter_leaves_nothing_and_gouges_nothing() {
        let report = run(&[(true, 12.0, 3.0), (true, 8.0, 3.0), (false, 8.0, -11.0)]);
        assert!(report.collisions.is_empty(), "{:?}", report.collisions);
        assert!(report.gouges.is_empty(), "{:?}", report.gouges);
        assert!(report.left < 1e-6, "{}", report.left);
    }

    #[test]
    fn too_deep_is_a_gouge_and_a_rapid_in_the_bar_a_collision() {
        let deep = run(&[(true, 12.0, 3.0), (true, 7.0, 3.0), (false, 7.0, -5.0)]);
        assert_eq!(deep.gouges.len(), 1);
        let rapid = run(&[(true, 12.0, -5.0), (true, 9.0, -5.0)]);
        assert!(rapid.collisions[0].contains("rapid"));
        let chuck = run(&[(true, 12.0, 3.0), (true, 9.0, -20.0)]);
        assert!(chuck.collisions.iter().any(|c| c.contains("chuck")));
    }
}
