// SPDX-License-Identifier: AGPL-3.0-or-later
//! Comparing two toolpaths (decision 0016, docs/safety.md "Known gap"): the
//! planned one and the posted G-code read back. Material removed is compared
//! by the simulation; this catches what removes no material: a wrong `F`, a
//! cutting move posted as a rapid, a move that ends elsewhere, or a spindle
//! or coolant left running.

use cndt_cam_core::{
    ArcDirection, CompSide, Coolant, CycleKind, Event, Move, ProbeAction, ProbeFeature, Program,
    SpindleDirection, Step,
};
use cndt_geom::Point3;

/// The posts write feed rates with at most whole mm/min, so a difference up
/// to half of that is rounding, not an error.
const FEED_TOLERANCE: f64 = 0.5 + 1e-9;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Item {
    Rapid,
    Cut(f64),
    Cycle(u8, Option<f64>, usize),
}

impl Item {
    fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::Rapid, Self::Rapid) => true,
            (Self::Cut(a), Self::Cut(b)) => (a - b).abs() <= FEED_TOLERANCE,
            (Self::Cycle(k, f, n), Self::Cycle(k2, f2, n2)) => {
                k == k2
                    && n == n2
                    && match (f, f2) {
                        (Some(a), Some(b)) => (a - b).abs() <= FEED_TOLERANCE,
                        _ => true,
                    }
            }
            _ => false,
        }
    }

    fn describe(self) -> String {
        match self {
            Self::Rapid => String::from("a rapid move"),
            Self::Cut(f) => format!("a cutting move at F{f:.0}"),
            Self::Cycle(kind, feed, holes) => {
                let kind = ["drilling", "peck drilling", "tapping", "reaming"]
                    .get(usize::from(kind))
                    .copied()
                    .unwrap_or("drilling");
                let feed = feed.map_or(String::new(), |f| format!(" at F{f:.0}"));
                format!(
                    "a {kind} cycle{feed} over {holes} hole{}",
                    if holes == 1 { "" } else { "s" }
                )
            }
        }
    }
}

/// The moves of a program as runs: consecutive moves of the same kind and
/// feed are one run, because a post may split an arc or join two rapids.
fn runs(program: &Program) -> Vec<Item> {
    let mut out: Vec<Item> = Vec::new();
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        let Step::Move(m) = step else { continue };
        let item = match m {
            Move::Rapid { .. } => Item::Rapid,
            Move::Linear { feed, .. } | Move::Arc { feed, .. } => Item::Cut(*feed),
            Move::Cycle(c) => {
                let (kind, feed) = match c.kind {
                    CycleKind::Drill => (0, Some(c.feed)),
                    CycleKind::Peck { .. } => (1, Some(c.feed)),
                    CycleKind::Tap { .. } => (2, None),
                    CycleKind::Ream => (3, Some(c.feed)),
                };
                Item::Cycle(kind, feed, c.holes.len())
            }
            _ => continue,
        };
        // A cycle returns by rapid, and a post that taps hole by hole
        // positions by rapid too: a rapid right after a cycle is part of it.
        if matches!((out.last(), item), (Some(Item::Cycle(..)), Item::Rapid)) {
            continue;
        }
        match (out.last_mut(), item) {
            // Cycles of one kind and feed in a row are one run over all
            // their holes: a post may tap each hole by itself.
            (Some(Item::Cycle(k, f, n)), Item::Cycle(k2, f2, n2))
                if *k == k2 && Item::Cycle(*k, *f, 0).same(Item::Cycle(k2, f2, 0)) =>
            {
                *n += n2;
            }
            (Some(last), item) if !matches!(item, Item::Cycle(..)) && last.same(item) => {}
            _ => out.push(item),
        }
    }
    out
}

/// A program that repeats at several work offsets, split into one program
/// for each of `offsets`: every step that is not a motion, and the motions
/// made while that offset is active (decision 0062). Moves at an offset not
/// listed go to the first, where they will not match the plan.
#[must_use]
pub(crate) fn per_offset(back: &Program, offsets: &[u8]) -> Vec<Program> {
    let mut parts: Vec<Vec<Step>> = offsets.iter().map(|_| Vec::new()).collect();
    let part_of = |offset: u8| offsets.iter().position(|o| *o == offset).unwrap_or(0);
    let mut active = part_of(back.work_offset);
    for step in back.operations.iter().flat_map(|o| &o.steps) {
        match step {
            Step::Event(Event::WorkOffset { offset }) => active = part_of(*offset),
            Step::Move(_) => {
                if let Some(part) = parts.get_mut(active) {
                    part.push(step.clone());
                }
            }
            Step::Event(_) => {
                for part in &mut parts {
                    part.push(step.clone());
                }
            }
        }
    }
    parts
        .into_iter()
        .zip(offsets)
        .map(|(steps, &work_offset)| Program {
            name: back.name.clone(),
            number: back.number,
            work_offset,
            operations: vec![cndt_cam_core::Operation {
                name: String::from("read back"),
                steps,
            }],
        })
        .collect()
}

/// `None` when the posted program probes what the plan does, the same way
/// and in the same order.
#[must_use]
pub(crate) fn compare_probes(planned: &Program, back: &Program) -> Option<String> {
    let probes = |program: &Program| {
        program
            .operations
            .iter()
            .flat_map(|o| &o.steps)
            .filter_map(|s| match s {
                Step::Event(Event::Probe {
                    feature, action, ..
                }) => Some((*feature, *action)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let (a, b) = (probes(planned), probes(back));
    // Within the posts' rounding.
    let value = |f: ProbeFeature| match f {
        ProbeFeature::SurfaceX { at } => (0, at),
        ProbeFeature::SurfaceY { at } => (1, at),
        ProbeFeature::SurfaceZ { at } => (2, at),
        ProbeFeature::Bore { diameter } => (3, diameter),
    };
    let action = |a: ProbeAction| match a {
        ProbeAction::SetOffset { offset } => (0, f64::from(offset)),
        ProbeAction::Check { tolerance } => (1, tolerance),
    };
    let same = a.len() == b.len()
        && a.iter().zip(&b).all(|(p, q)| {
            let (k, v) = value(p.0);
            let (l, w) = value(q.0);
            let (m, x) = action(p.1);
            let (n, y) = action(q.1);
            k == l && m == n && near(v, w) && near(x, y)
        });
    (!same).then(|| {
        String::from(
            "the posted G-code does not probe what was planned. The post may be wrong; do not \
             run it.",
        )
    })
}

/// `None` when the posted program's moves are, in order, the planned ones'
/// kinds and feed rates; otherwise what differs first.
#[must_use]
pub(crate) fn compare(planned: &Program, back: &Program) -> Option<String> {
    let (a, b) = (runs(planned), runs(back));
    for (i, (p, q)) in a.iter().zip(&b).enumerate() {
        if !p.same(*q) {
            return Some(format!(
                "the posted G-code moves differently from the plan: motion {} should be {} \
                 but is {}. The post may be wrong; do not run it.",
                i + 1,
                p.describe(),
                q.describe()
            ));
        }
    }
    let n = a.len().min(b.len());
    match (a.get(n), b.get(n)) {
        (Some(p), None) => Some(format!(
            "the plan has {} (motion {}) that the posted G-code lacks, or posts as part of \
             another move. The post may be wrong; do not run it.",
            p.describe(),
            n + 1
        )),
        (None, Some(q)) => Some(format!(
            "the posted G-code has {} (motion {}) that the plan does not. \
             The post may be wrong; do not run it.",
            q.describe(),
            n + 1
        )),
        _ => None,
    }
}

/// How far apart, in millimetres, two move ends may be and still be the
/// same place: the posts round to 0.001 mm.
const END_TOLERANCE: f64 = 0.01;

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() <= END_TOLERANCE
}

/// Where a move ends and, for an arc, which way round it gets there.
#[derive(Debug, Clone, Copy)]
struct End {
    to: Point3,
    /// An arc's direction and centre (X and Y).
    arc: Option<(ArcDirection, Point3)>,
}

impl End {
    fn same_place(self, other: Self) -> bool {
        near(self.to.x, other.to.x) && near(self.to.y, other.to.y) && near(self.to.z, other.to.z)
    }

    fn same(self, other: Self) -> bool {
        self.same_place(other)
            && match (self.arc, other.arc) {
                (None, None) => true,
                (Some((d, c)), Some((e, k))) => d == e && near(c.x, k.x) && near(c.y, k.y),
                _ => false,
            }
    }

    fn describe(self) -> String {
        let place = format!("X{:.3} Y{:.3} Z{:.3}", self.to.x, self.to.y, self.to.z);
        match self.arc {
            None => place,
            Some((direction, c)) => {
                let way = match direction {
                    ArcDirection::Clockwise => "a clockwise",
                    ArcDirection::CounterClockwise => "a counter-clockwise",
                };
                format!("{place} by {way} arc about X{:.3} Y{:.3}", c.x, c.y)
            }
        }
    }
}

/// The places the moves of a program end, in order. Left out: a straight
/// move to the place just visited, a height the reader could not know (after
/// homing, before Z is set), and a straight move on the axis of one of
/// `holes`, where posts position differently around a cycle. Arcs are never
/// cycle positioning, and a full circle ends where it started, so every arc
/// counts.
fn ends(program: &Program, holes: &[Point3]) -> Vec<End> {
    let mut out: Vec<End> = Vec::new();
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        let end = match step {
            Step::Move(Move::Rapid { to } | Move::Linear { to, .. }) => End { to: *to, arc: None },
            Step::Move(Move::Arc {
                to,
                center,
                direction,
                ..
            }) => End {
                to: *to,
                arc: Some((*direction, *center)),
            },
            _ => continue,
        };
        let unknown = end.to.z >= cndt_post::UNKNOWN_HEIGHT - 1.0;
        let over_hole = holes
            .iter()
            .any(|h| near(h.x, end.to.x) && near(h.y, end.to.y));
        let repeated = out.last().is_some_and(|last| last.same_place(end));
        if !(unknown || end.arc.is_none() && (over_hole || repeated)) {
            out.push(end);
        }
    }
    out
}

/// `None` when the posted program's moves end, in order, where the planned
/// ones end, and its arcs turn the same way about the same centres;
/// otherwise what differs first. This catches a move that removes no
/// material going to the wrong place or by the wrong way.
#[must_use]
pub(crate) fn compare_ends(planned: &Program, back: &Program) -> Option<String> {
    let holes: Vec<Point3> = planned
        .operations
        .iter()
        .flat_map(|o| &o.steps)
        .filter_map(|s| match s {
            Step::Move(Move::Cycle(c)) => Some(c.holes.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    let (a, b) = (ends(planned, &holes), ends(back, &holes));
    let at = |p: Option<&End>| p.map_or(String::from("nowhere"), |p| p.describe());
    (0..a.len().max(b.len())).find_map(|i| {
        let (p, q) = (a.get(i), b.get(i));
        let same = matches!((p, q), (Some(p), Some(q)) if p.same(*q));
        (!same).then(|| {
            format!(
                "the posted G-code goes somewhere else than the plan: move end {} should be \
                 {} but is {}. The post may be wrong; do not run it.",
                i + 1,
                at(p),
                at(q)
            )
        })
    })
}

/// `None` when the posted program has the spindle stopped and the coolant
/// off at every tool change, table turn and program stop, and at its end;
/// otherwise the first place it does not. The plan is not consulted: nothing
/// may be left running there, whatever was planned.
#[must_use]
pub(crate) fn check_stopped(back: &Program) -> Option<String> {
    let (mut spindle, mut coolant, mut compensated) = (false, false, false);
    let running = |spindle: bool, coolant: bool, place: &str| {
        let what = match (spindle, coolant) {
            (true, true) => "the spindle and the coolant",
            (true, false) => "the spindle",
            (false, true) => "the coolant",
            (false, false) => return None,
        };
        Some(format!(
            "the posted G-code leaves {what} running {place}. The post may be wrong; do not run it."
        ))
    };
    for step in back.operations.iter().flat_map(|o| &o.steps) {
        match step {
            Step::Event(Event::CompensationOn { .. }) => compensated = true,
            Step::Event(Event::CompensationOff) => compensated = false,
            Step::Event(Event::ToolChange { .. }) if compensated => {
                return Some(left_compensated("at a tool change"));
            }
            _ => {}
        }
        let found = match step {
            Step::Event(Event::SpindleOn { .. }) => {
                spindle = true;
                None
            }
            Step::Event(Event::SpindleOff) => {
                spindle = false;
                None
            }
            Step::Event(Event::Coolant { mode }) => {
                coolant = *mode != Coolant::Off;
                None
            }
            Step::Event(Event::ToolChange { number, .. }) => {
                running(spindle, coolant, &format!("at the change to T{number}"))
            }
            Step::Event(Event::Index { axis, angle }) => running(
                spindle,
                coolant,
                &format!("at the table turn to {axis}{angle}"),
            ),
            Step::Event(Event::ProgramStop { .. }) => {
                running(spindle, coolant, "at a program stop")
            }
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    if compensated {
        return Some(left_compensated("at the end of the program"));
    }
    running(spindle, coolant, "at the end of the program")
}

fn left_compensated(place: &str) -> String {
    format!(
        "the posted G-code leaves cutter compensation on {place}. The post may be wrong; \
         do not run it."
    )
}

/// The machine state a cutting move runs in.
#[derive(Debug, Clone, Copy, PartialEq)]
struct State {
    tool: Option<u32>,
    /// Speed and direction; `None` while the spindle is stopped.
    spindle: Option<(f64, SpindleDirection)>,
    coolant: Coolant,
    /// Cutter compensation's side and register, while on.
    compensation: Option<(CompSide, u32)>,
}

impl State {
    fn same(self, other: Self) -> bool {
        self.tool == other.tool
            && self.coolant == other.coolant
            && self.compensation == other.compensation
            && match (self.spindle, other.spindle) {
                (None, None) => true,
                (Some((a, d)), Some((b, e))) => d == e && (a - b).abs() <= FEED_TOLERANCE,
                _ => false,
            }
    }

    fn describe(self) -> String {
        let tool = self
            .tool
            .map_or(String::from("no tool"), |t| format!("T{t}"));
        let spindle = match self.spindle {
            None => String::from("the spindle stopped"),
            Some((rpm, SpindleDirection::Clockwise)) => format!("S{rpm:.0} clockwise"),
            Some((rpm, SpindleDirection::CounterClockwise)) => {
                format!("S{rpm:.0} counter-clockwise")
            }
        };
        let coolant = match self.coolant {
            Coolant::Off => "no coolant",
            Coolant::Flood => "flood coolant",
            Coolant::Mist => "mist coolant",
        };
        let compensation = match self.compensation {
            None => String::new(),
            Some((CompSide::Left, d)) => format!(", compensated left (D{d})"),
            Some((CompSide::Right, d)) => format!(", compensated right (D{d})"),
        };
        format!("{tool}, {spindle}, {coolant}{compensation}")
    }
}

/// The distinct states the cutting moves of a program run in, in order.
fn states(program: &Program) -> Vec<State> {
    let mut now = State {
        tool: None,
        spindle: None,
        coolant: Coolant::Off,
        compensation: None,
    };
    let mut out: Vec<State> = Vec::new();
    // A probe's protected moves cut nothing.
    let mut probing = false;
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        match step {
            Step::Event(Event::ProbeOn) => probing = true,
            Step::Event(Event::ProbeOff) => probing = false,
            Step::Move(_) if probing => {}
            Step::Event(Event::ToolChange { number, .. }) => now.tool = Some(*number),
            Step::Event(Event::SpindleOn { rpm, direction }) => {
                now.spindle = Some((*rpm, *direction));
            }
            Step::Event(Event::SpindleOff) => now.spindle = None,
            Step::Event(Event::Coolant { mode }) => now.coolant = *mode,
            Step::Event(Event::CompensationOn { side, register }) => {
                now.compensation = Some((*side, *register));
            }
            Step::Event(Event::CompensationOff) => now.compensation = None,
            Step::Move(Move::Linear { .. } | Move::Arc { .. } | Move::Cycle(_))
                if !out.last().is_some_and(|last| last.same(now)) =>
            {
                out.push(now);
            }
            _ => {}
        }
    }
    out
}

/// `None` when the cutting moves of the posted program run with the
/// planned tool, spindle speed and direction and coolant, in order;
/// otherwise what differs first.
#[must_use]
pub(crate) fn compare_state(planned: &Program, back: &Program) -> Option<String> {
    let (a, b) = (states(planned), states(back));
    let hint = "The post may be wrong; do not run it.";
    for (i, (p, q)) in a.iter().zip(&b).enumerate() {
        if !p.same(*q) {
            return Some(format!(
                "the posted G-code cuts in a different machine state from the plan: cutting \
                 stretch {} should run with {} but runs with {}. {hint}",
                i + 1,
                p.describe(),
                q.describe()
            ));
        }
    }
    if a.len() == b.len() {
        None
    } else {
        Some(format!(
            "the plan cuts in {} machine states and the posted G-code in {}. {hint}",
            a.len(),
            b.len()
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cndt_cam_core::Operation;

    fn program(moves: Vec<Move>) -> Program {
        Program {
            name: String::new(),
            number: 1,
            work_offset: 1,
            operations: vec![Operation {
                name: String::new(),
                steps: moves.into_iter().map(Step::Move).collect(),
            }],
        }
    }

    fn rapid(x: f64) -> Move {
        Move::Rapid {
            to: Point3::new(x, 0.0, 5.0),
        }
    }

    fn cut(x: f64, feed: f64) -> Move {
        Move::Linear {
            to: Point3::new(x, 0.0, -1.0),
            feed,
        }
    }

    #[test]
    fn identical_motion_agrees() {
        let a = program(vec![
            rapid(0.0),
            cut(1.0, 500.0),
            cut(2.0, 500.0),
            rapid(3.0),
        ]);
        // Split or joined moves of one kind are the same run.
        let b = program(vec![rapid(0.0), cut(1.5, 500.2), rapid(3.0)]);
        assert_eq!(compare(&a, &b), None);
    }

    #[test]
    fn a_wrong_feed_is_found() {
        let a = program(vec![rapid(0.0), cut(1.0, 500.0), rapid(3.0)]);
        let b = program(vec![rapid(0.0), cut(1.0, 5000.0), rapid(3.0)]);
        let found = compare(&a, &b).expect("differs");
        assert!(found.contains("F500") && found.contains("F5000"), "{found}");
    }

    #[test]
    fn a_cut_posted_as_a_rapid_is_found() {
        let a = program(vec![rapid(0.0), cut(1.0, 500.0), rapid(3.0)]);
        let b = program(vec![rapid(0.0), rapid(1.0), rapid(3.0)]);
        let found = compare(&a, &b).expect("differs");
        assert!(found.contains("a cutting move at F500"), "{found}");
        // A rapid posted as a cut is found too.
        assert!(compare(&b, &a).is_some());
    }

    fn with_state(tool: u32, rpm: f64, coolant: Coolant) -> Program {
        Program {
            name: String::new(),
            number: 1,
            work_offset: 1,
            operations: vec![Operation {
                name: String::new(),
                steps: vec![
                    Step::Event(Event::ToolChange {
                        number: tool,
                        description: String::new(),
                    }),
                    Step::Event(Event::SpindleOn {
                        rpm,
                        direction: SpindleDirection::Clockwise,
                    }),
                    Step::Event(Event::Coolant { mode: coolant }),
                    Step::Move(rapid(0.0)),
                    Step::Move(cut(1.0, 500.0)),
                ],
            }],
        }
    }

    #[test]
    fn same_state_agrees_and_rounding_is_tolerated() {
        let a = with_state(3, 8000.0, Coolant::Flood);
        assert_eq!(
            compare_state(&a, &with_state(3, 8000.4, Coolant::Flood)),
            None
        );
    }

    #[test]
    fn a_wrong_spindle_speed_is_found() {
        let a = with_state(3, 8000.0, Coolant::Off);
        let found = compare_state(&a, &with_state(3, 800.0, Coolant::Off)).expect("differs");
        assert!(
            found.contains("S8000") && found.contains("S800 "),
            "{found}"
        );
    }

    #[test]
    fn a_missing_coolant_is_found() {
        let a = with_state(3, 8000.0, Coolant::Flood);
        let found = compare_state(&a, &with_state(3, 8000.0, Coolant::Off)).expect("differs");
        assert!(
            found.contains("flood coolant") && found.contains("no coolant"),
            "{found}"
        );
    }

    #[test]
    fn a_wrong_tool_is_found() {
        let a = with_state(3, 8000.0, Coolant::Off);
        let found = compare_state(&a, &with_state(4, 8000.0, Coolant::Off)).expect("differs");
        assert!(found.contains("T3") && found.contains("T4"), "{found}");
    }

    #[test]
    fn a_wrong_direction_or_a_stopped_spindle_is_found() {
        let a = with_state(3, 8000.0, Coolant::Off);
        let mut b = a.clone();
        b.operations[0].steps[1] = Step::Event(Event::SpindleOn {
            rpm: 8000.0,
            direction: SpindleDirection::CounterClockwise,
        });
        assert!(compare_state(&a, &b).is_some());
        b.operations[0].steps[1] = Step::Event(Event::SpindleOff);
        assert!(compare_state(&a, &b).is_some());
    }

    #[test]
    fn a_rapid_that_ends_elsewhere_is_found() {
        let a = program(vec![rapid(0.0), cut(1.0, 500.0), rapid(3.0)]);
        let b = program(vec![rapid(0.0), cut(1.0, 500.0), rapid(30.0)]);
        let found = compare_ends(&a, &b).expect("differs");
        assert!(
            found.contains("X3.000") && found.contains("X30.000"),
            "{found}"
        );
        // An extra place visited, or one left out, is found too.
        let c = program(vec![rapid(0.0), cut(1.0, 500.0), rapid(9.0), rapid(3.0)]);
        assert!(compare_ends(&a, &c).is_some());
        assert!(compare_ends(&c, &a).is_some());
    }

    #[test]
    fn rounding_repeats_and_an_unknown_height_do_not_count() {
        let a = program(vec![rapid(0.0), cut(1.0, 500.0)]);
        let high = Move::Rapid {
            to: Point3::new(0.0, 0.0, cndt_post::UNKNOWN_HEIGHT),
        };
        let b = program(vec![high, rapid(0.0), rapid(0.0), cut(1.0005, 500.0)]);
        assert_eq!(compare_ends(&a, &b), None);
    }

    fn events(events: Vec<Event>) -> Program {
        let mut p = program(Vec::new());
        p.operations[0].steps = events.into_iter().map(Step::Event).collect();
        p
    }

    #[test]
    fn a_spindle_or_coolant_left_running_is_found() {
        let on = Event::SpindleOn {
            rpm: 8000.0,
            direction: SpindleDirection::Clockwise,
        };
        let flood = Event::Coolant {
            mode: Coolant::Flood,
        };
        let off = Event::Coolant { mode: Coolant::Off };
        let clean = events(vec![
            on.clone(),
            flood.clone(),
            off.clone(),
            Event::SpindleOff,
        ]);
        assert_eq!(check_stopped(&clean), None);

        let end = check_stopped(&events(vec![on.clone()])).expect("running");
        assert!(end.contains("the spindle running at the end"), "{end}");
        let end = check_stopped(&events(vec![flood.clone()])).expect("running");
        assert!(end.contains("the coolant running at the end"), "{end}");
        for (place, words) in [
            (
                Event::ToolChange {
                    number: 2,
                    description: String::new(),
                },
                "change to T2",
            ),
            (
                Event::Index {
                    axis: String::from("B"),
                    angle: 90.0,
                },
                "turn to B90",
            ),
            (Event::ProgramStop { optional: false }, "program stop"),
        ] {
            // Stopped afterwards, so only the place itself is at fault.
            let p = events(vec![
                on.clone(),
                flood.clone(),
                place,
                off.clone(),
                Event::SpindleOff,
            ]);
            let found = check_stopped(&p).expect("running");
            assert!(
                found.contains("spindle and the coolant") && found.contains(words),
                "{found}"
            );
        }
    }

    fn circle(center_x: f64, direction: ArcDirection) -> Program {
        program(vec![
            rapid(0.0),
            Move::Arc {
                to: Point3::new(0.0, 0.0, 5.0),
                center: Point3::new(center_x, 0.0, 5.0),
                direction,
                feed: 500.0,
            },
        ])
    }

    #[test]
    fn an_arc_in_air_by_the_wrong_way_is_found() {
        let a = circle(4.0, ArcDirection::Clockwise);
        assert_eq!(
            compare_ends(&a, &circle(4.0005, ArcDirection::Clockwise)),
            None
        );
        // A full circle ends where it started, and is still compared.
        let found = compare_ends(&a, &circle(40.0, ArcDirection::Clockwise)).expect("differs");
        assert!(
            found.contains("about X4.000") && found.contains("about X40.000"),
            "{found}"
        );
        let found =
            compare_ends(&a, &circle(4.0, ArcDirection::CounterClockwise)).expect("differs");
        assert!(found.contains("counter-clockwise"), "{found}");
        assert!(compare_ends(&a, &program(vec![rapid(0.0)])).is_some());
    }

    #[test]
    fn a_repeated_program_splits_into_its_parts() {
        let step = |x: f64| Step::Move(rapid(x));
        let whole = program(vec![rapid(1.0)]);
        let mut back = whole.clone();
        back.operations[0].steps = vec![
            step(1.0),
            Step::Event(Event::WorkOffset { offset: 2 }),
            step(2.0),
        ];
        let parts = per_offset(&back, &[1, 2]);
        assert_eq!(parts[0].operations[0].steps, [step(1.0)]);
        assert_eq!(parts[1].operations[0].steps, [step(2.0)]);
        assert_eq!(parts[1].work_offset, 2);
    }

    #[test]
    fn a_missing_move_is_found() {
        let a = program(vec![rapid(0.0), cut(1.0, 500.0), rapid(3.0)]);
        let b = program(vec![rapid(0.0), cut(1.0, 500.0)]);
        assert!(compare(&a, &b).is_some());
    }
}
