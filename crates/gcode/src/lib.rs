// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3: interprets an outside G-code program for backplot (decision 0042).
//!
//! This slice reads Mazak milling EIA/ISO programs, with subprograms and
//! custom macros. It is not used by
//! any safety check: posted programs are checked by `cndt-post`'s strict
//! reader. Nothing is invented here. A block that cannot be followed is
//! listed with its line, the drawing is marked incomplete, and the position
//! is forgotten until the program states it again, so no line is drawn from
//! a guess.
//!
//! Numbers are read as written: `X10` is ten units, as `X10.` is.
//! Variables only the machine knows (system variables, and common variables
//! the program has not set) are unknown: a move that needs one is not drawn,
//! and a condition that needs one ends the drawing.

use cndt_cam_core::{ArcDirection, Event, Move, Operation, Program, Step};
use cndt_geom::Point3;

mod expr;
mod flow;

use expr::{Value, Variables};
pub use flow::Called;

const INCH: f64 = 25.4;
/// How far apart the two radii of an I/J arc may be, in millimetres.
const ARC_TOLERANCE: f64 = 0.02;

/// Something about one line the person looking at the drawing should know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// The line, counting from 1.
    pub line: u32,
    /// What it is.
    pub text: String,
    /// Whether the drawing is missing or may misplace something because of it.
    pub incomplete: bool,
}

/// An interpreted program.
#[derive(Debug, Clone, PartialEq)]
pub struct Backplot {
    /// The toolpath in program coordinates, millimetres, one operation per
    /// tool. [`Event::Home`], [`Event::Index`] and [`Event::WorkOffset`]
    /// mean the position is unknown: nothing joins the moves either side.
    pub program: Program,
    /// The line of the file given for each [`Step::Move`], in program order;
    /// for a move in another file, the line that called it.
    pub lines: Vec<u32>,
    /// What to tell the person, in line order, each text listed once.
    pub notes: Vec<Note>,
}

impl Backplot {
    /// Whether any part of the program is not drawn as the control would run it.
    #[must_use]
    pub fn incomplete(&self) -> bool {
        self.notes.iter().any(|n| n.incomplete)
    }

    /// The path as straight pieces for drawing, and where each tool's pieces
    /// start. Arcs are split into chords. Operations that draw nothing are
    /// left out.
    #[must_use]
    pub fn segments(&self) -> (Vec<Segment>, Vec<(String, usize)>) {
        let mut out = Vec::new();
        let mut starts = Vec::new();
        let mut at: Option<Point3> = None;
        // One source line for every move, in the order the moves stand.
        let mut lines = self.lines.iter().copied();
        for operation in &self.program.operations {
            let first = out.len();
            for step in &operation.steps {
                let motion = match step {
                    Step::Move(motion) => motion,
                    Step::Event(
                        Event::Home
                        | Event::Index { .. }
                        | Event::WorkOffset { .. }
                        | Event::ToolChange { .. },
                    ) => {
                        at = None;
                        continue;
                    }
                    Step::Event(_) => continue,
                };
                let line = lines.next().unwrap_or(0);
                match *motion {
                    Move::Rapid { to } | Move::Linear { to, .. } => {
                        if let Some(from) = at {
                            let rapid = matches!(motion, Move::Rapid { .. });
                            out.push(Segment {
                                rapid,
                                from,
                                to,
                                line,
                            });
                        }
                        at = Some(to);
                    }
                    Move::Arc {
                        to,
                        center,
                        direction,
                        ..
                    } => {
                        if let Some(from) = at {
                            for (from, to) in chords(from, to, center, direction) {
                                out.push(Segment {
                                    rapid: false,
                                    from,
                                    to,
                                    line,
                                });
                            }
                        }
                        at = Some(to);
                    }
                    // The interpreter writes cycles out as plain moves.
                    Move::Dwell { .. } | Move::Cycle(_) => {}
                }
            }
            if out.len() > first {
                starts.push((operation.name.clone(), first));
            }
        }
        (out, starts)
    }
}

/// One straight piece of a drawing, in program coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Segment {
    /// A rapid move rather than a cut.
    pub rapid: bool,
    /// Where it starts.
    pub from: Point3,
    /// Where it ends.
    pub to: Point3,
    /// The program line that moved it, counting from 1.
    pub line: u32,
}

/// An XY arc (or helix) as chords, each from one point to the next.
fn chords(
    from: Point3,
    to: Point3,
    c: Point3,
    direction: ArcDirection,
) -> impl Iterator<Item = (Point3, Point3)> {
    let ends = arc_points(from, to, c, direction);
    std::iter::once(from).chain(ends.clone()).zip(ends)
}

/// The ends of the straight pieces of an XY arc, 96 to the full circle, Z
/// going along evenly; the last is `to` exactly. Equal ends make a full
/// circle.
fn arc_points(from: Point3, to: Point3, c: Point3, direction: ArcDirection) -> Vec<Point3> {
    use std::f64::consts::TAU;
    let radius = (from.x - c.x).hypot(from.y - c.y);
    let a0 = (from.y - c.y).atan2(from.x - c.x);
    let a1 = (to.y - c.y).atan2(to.x - c.x);
    let ccw = direction == ArcDirection::CounterClockwise;
    let mut sweep = if ccw { a1 - a0 } else { a0 - a1 }.rem_euclid(TAU);
    if sweep < 1e-9 {
        sweep = TAU;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let n = (sweep / TAU * 96.0).ceil().max(2.0) as u32;
    (1..=n)
        .map(|k| {
            let f = f64::from(k) / f64::from(n);
            let a = if ccw { a0 + sweep * f } else { a0 - sweep * f };
            if k == n {
                to
            } else {
                Point3::new(
                    c.x + radius * a.cos(),
                    c.y + radius * a.sin(),
                    from.z + (to.z - from.z) * f,
                )
            }
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Rapid,
    Linear,
    Arc(ArcDirection),
    Cycle,
    None,
}

/// The modal values of a drilling cycle, in millimetres.
#[derive(Debug, Clone, Copy, Default)]
struct Cycle {
    /// The height the cycle started from.
    initial: Option<f64>,
    r: Option<f64>,
    z: Option<f64>,
}

struct State {
    at: [Option<f64>; 3],
    mode: Mode,
    cycle: Cycle,
    /// Millimetres per program unit.
    scale: f64,
    units_stated: bool,
    absolute: bool,
    /// G17, G18 or G19.
    plane: u8,
    /// G98 rather than G99.
    initial_return: bool,
    feed: f64,
    next_tool: Option<u32>,
    program: Program,
    lines: Vec<u32>,
    notes: Vec<Note>,
    line: u32,
    /// Where the running block is, when it is not in the file given.
    inside: String,
    variables: Variables,
    /// Set when going on would mean guessing.
    stopped: bool,
}

/// Interprets `text` alone: a call to a program that is not in it is
/// listed. `inch` says how to read a program that moves before it
/// states G20 or G21; that it had to be used is noted.
#[must_use]
pub fn interpret(text: &str, inch: bool) -> Backplot {
    interpret_with(text, inch, &mut |_| None)
}

/// Like [`interpret`], asking `find` for programs `text` calls and does not
/// hold.
#[must_use]
pub fn interpret_with(
    text: &str,
    inch: bool,
    find: &mut dyn FnMut(&Called) -> Option<String>,
) -> Backplot {
    let mut state = State {
        at: [None; 3],
        mode: Mode::None,
        cycle: Cycle::default(),
        scale: if inch { INCH } else { 1.0 },
        units_stated: false,
        absolute: true,
        plane: 17,
        initial_return: true,
        feed: 0.0,
        next_tool: None,
        program: Program {
            name: String::from("backplot"),
            number: 0,
            work_offset: 1,
            operations: vec![Operation {
                name: String::from("Start"),
                steps: Vec::new(),
            }],
        },
        lines: Vec::new(),
        notes: Vec::new(),
        line: 0,
        inside: String::new(),
        variables: Variables::default(),
        stopped: false,
    };
    flow::run(&mut state, text, find);
    Backplot {
        program: state.program,
        lines: state.lines,
        notes: state.notes,
    }
}

/// The code of a line without comments, a Mazak `<name>`, or what follows `;`.
fn code_of(raw: &str) -> String {
    let mut text = raw.trim();
    if text.starts_with('<') {
        text = text.split_once('>').map_or("", |(_, rest)| rest);
    }
    let mut out = String::new();
    let mut depth = 0u32;
    for c in text.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => break,
            _ if depth == 0 && !c.is_whitespace() => out.push(c.to_ascii_uppercase()),
            _ => {}
        }
    }
    out
}

/// A G or M code in tenths, so `G54.1` is 541.
#[allow(clippy::cast_possible_truncation)]
fn tenths(value: f64) -> i64 {
    (value * 10.0).round() as i64
}

impl State {
    fn note(&mut self, text: impl Into<String>, incomplete: bool) {
        let mut text = text.into();
        if !self.inside.is_empty() {
            text = format!("{text} (in {})", self.inside);
        }
        if !self.notes.iter().any(|n| n.text == text) {
            self.notes.push(Note {
                line: self.line,
                text,
                incomplete,
            });
        }
    }

    /// Something past which any drawing would be a guess.
    fn stop(&mut self, text: &str) {
        self.note(format!("{text}: the drawing stops here"), true);
        self.stopped = true;
    }

    /// Something that cannot be followed: say so and forget where the tool is.
    fn lost(&mut self, text: impl Into<String>) {
        self.note(text, true);
        self.at = [None; 3];
        self.mode = Mode::None;
        self.event(Event::Home);
    }

    fn event(&mut self, event: Event) {
        if let Some(operation) = self.program.operations.last_mut() {
            operation.steps.push(Step::Event(event));
        }
    }

    fn emit(&mut self, motion: Move) {
        if let Some(operation) = self.program.operations.last_mut() {
            operation.steps.push(Step::Move(motion));
            self.lines.push(self.line);
        }
    }

    fn point(&self) -> Option<Point3> {
        match self.at {
            [Some(x), Some(y), Some(z)] => Some(Point3::new(x, y, z)),
            _ => None,
        }
    }

    /// Where an axis word sends axis `axis`; `None` when it cannot be known.
    fn target(&self, axis: usize, word: Option<f64>) -> Option<f64> {
        match word {
            None => self.at[axis],
            Some(v) if self.absolute => Some(v * self.scale),
            Some(v) => self.at[axis].map(|a| a + v * self.scale),
        }
    }

    #[allow(clippy::too_many_lines)]
    fn run(&mut self, words: &[(char, f64)], unknown: &[char]) {
        let get = |letter: char| words.iter().rev().find(|w| w.0 == letter).map(|w| w.1);
        let gs: Vec<i64> = words
            .iter()
            .filter(|w| w.0 == 'G')
            .map(|w| tenths(w.1))
            .collect();
        let ms: Vec<i64> = words
            .iter()
            .filter(|w| w.0 == 'M')
            .map(|w| tenths(w.1))
            .collect();
        // Blocks whose axis words are not an ordinary move.
        let mut home = false;
        let mut dwell = false;
        let mut offset = None;
        for &g in &gs {
            match g {
                0 => self.mode = Mode::Rapid,
                10 => self.mode = Mode::Linear,
                20 => self.mode = Mode::Arc(ArcDirection::Clockwise),
                30 => self.mode = Mode::Arc(ArcDirection::CounterClockwise),
                40 => dwell = true,
                170 => self.plane = 17,
                180 => self.plane = 18,
                190 => self.plane = 19,
                200 | 210 => {
                    self.scale = if g == 200 { INCH } else { 1.0 };
                    self.units_stated = true;
                }
                280 | 300 | 530 => home = true,
                // 650 is a call, handled before the block is run.
                400 | 490 | 500 | 610 | 611 | 640 | 650 | 670 | 690 | 940 => {}
                410 | 420 => self.note(
                    "cutter compensation (G41, G42): the programmed path is drawn, not the offset one",
                    false,
                ),
                430 | 440 => {}
                540 | 550 | 560 | 570 | 580 | 590 => offset = Some((g - 530) / 10),
                // G54.1 Pn: the additional offsets, shown after the six.
                541 => {
                    #[allow(clippy::cast_possible_truncation)]
                    let n = get('P').map_or(0, |p| p.round() as i64);
                    offset = Some(6 + n);
                }
                800 => {
                    self.mode = Mode::None;
                    self.cycle = Cycle::default();
                }
                730 | 740 | 760 | 810..=890 => {
                    if self.mode != Mode::Cycle {
                        self.cycle = Cycle {
                            initial: self.at[2],
                            ..Cycle::default()
                        };
                    }
                    self.mode = Mode::Cycle;
                }
                900 => self.absolute = true,
                910 => self.absolute = false,
                950 => self.note("feed per revolution (G95): feeds are not converted", false),
                980 => self.initial_return = true,
                990 => self.initial_return = false,
                _ => {
                    let name = if g % 10 == 0 {
                        format!("G{}", g / 10)
                    } else {
                        format!("G{}.{}", g / 10, g % 10)
                    };
                    self.lost(format!("{name} is not drawn yet"));
                    return;
                }
            }
        }
        // Axis words only the machine knows leave that axis unknown.
        let hidden = ['X', 'Y', 'Z'].map(|a| unknown.contains(&a));
        if hidden.contains(&true) {
            if matches!(self.mode, Mode::Arc(_) | Mode::Cycle) {
                self.lost("an arc or cycle to a position only the machine knows");
                return;
            }
            for (at, hidden) in self.at.iter_mut().zip(hidden) {
                if hidden {
                    *at = None;
                }
            }
            self.event(Event::Home);
            self.note("a position only the machine knows is not drawn", true);
            return;
        }
        if unknown
            .iter()
            .any(|c| matches!(c, 'I' | 'J' | 'K' | 'R' | 'T'))
        {
            self.lost("a value only the machine knows");
            return;
        }
        if let Some(n) = offset {
            self.at = [None; 3];
            match u8::try_from(n) {
                Ok(offset) => self.event(Event::WorkOffset { offset }),
                Err(_) => self.event(Event::Home),
            }
            self.note(
                "work offsets are not known: each offset's moves are drawn from the same zero",
                false,
            );
        }
        if let Some(feed) = get('F') {
            self.feed = feed * self.scale;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        if let Some(t) = get('T') {
            self.next_tool = Some(t.max(0.0).round() as u32);
        }
        if ms.contains(&60) {
            if let Some(number) = self.next_tool {
                self.program.operations.push(Operation {
                    name: format!("T{number}"),
                    steps: Vec::new(),
                });
                self.event(Event::ToolChange {
                    number,
                    description: String::new(),
                });
                // The change moves the machine; the program must say where next.
                self.at = [None; 3];
            } else {
                self.lost("a tool change with no tool number");
            }
        }
        for axis in ['A', 'B', 'C'] {
            if let Some(angle) = get(axis) {
                self.note(
                    "rotary moves are not drawn: each table position is drawn from the same zero",
                    true,
                );
                self.at = [None; 3];
                self.event(Event::Index {
                    axis: axis.to_string(),
                    angle,
                });
            }
        }
        if ['U', 'V', 'W'].iter().any(|a| get(*a).is_some()) {
            self.lost("U, V and W moves are not drawn yet");
            return;
        }
        let axes = [get('X'), get('Y'), get('Z')];
        if home {
            // Machine positions are not known. Only the axes named move.
            for (at, word) in self.at.iter_mut().zip(axes) {
                if word.is_some() {
                    *at = None;
                }
            }
            self.event(Event::Home);
            self.note(
                "moves to machine positions (G28, G30, G53) are not drawn",
                false,
            );
            return;
        }
        // A full circle names only its centre, by the two words of the plane.
        let centre = [get('I'), get('J'), get('K')];
        let [first, second, _] = plane_axes(self.plane);
        let circle = matches!(self.mode, Mode::Arc(_))
            && (centre[first].is_some() || centre[second].is_some());
        if dwell || (axes.iter().all(Option::is_none) && !circle) {
            return;
        }
        if !self.units_stated {
            let units = if self.scale > 1.0 {
                "inch"
            } else {
                "millimetres"
            };
            self.note(
                format!("no G20 or G21 before the first move: read as {units}"),
                false,
            );
        }
        match self.mode {
            Mode::None => self.lost("a move with no motion code before it"),
            Mode::Cycle if self.plane != 17 => {
                self.lost("drilling cycles along X or Y (G18, G19) are not drawn yet");
            }
            Mode::Cycle => self.hole(axes, get('R'), get('L').or_else(|| get('K'))),
            mode => self.motion(mode, axes, centre, get('R')),
        }
    }

    fn motion(
        &mut self,
        mode: Mode,
        axes: [Option<f64>; 3],
        centre_words: [Option<f64>; 3],
        r: Option<f64>,
    ) {
        let from = self.point();
        let next = [0, 1, 2].map(|i| self.target(i, axes[i]));
        self.at = next;
        // Until all three axes are stated there is no position to draw.
        let Some(to) = self.point() else { return };
        match mode {
            Mode::Rapid => self.emit(Move::Rapid { to }),
            Mode::Linear => {
                // The first point after an unknown position only starts the line.
                if from.is_some() {
                    self.emit(Move::Linear {
                        to,
                        feed: self.feed,
                    });
                } else {
                    self.emit(Move::Rapid { to });
                }
            }
            Mode::Arc(direction) => {
                let Some(from) = from else {
                    self.lost("an arc from an unknown position");
                    return;
                };
                // The arc is worked out in its plane, as if it were XY, and
                // the third axis goes along evenly.
                let [u, v, w] = plane_axes(self.plane);
                let flat = |p: Point3| {
                    let p = [p.x, p.y, p.z];
                    Point3::new(p[u], p[v], p[w])
                };
                let (start, end) = (flat(from), flat(to));
                let offset = |i: usize| centre_words[i].unwrap_or(0.0) * self.scale;
                let center = match r {
                    Some(r) => radius_center(start, end, r * self.scale, direction),
                    None if centre_words[u].is_some() || centre_words[v].is_some() => Some(
                        Point3::new(start.x + offset(u), start.y + offset(v), start.z),
                    ),
                    None => None,
                };
                let radius = |c: Point3, p: Point3| (p.x - c.x).hypot(p.y - c.y);
                match center {
                    Some(c)
                        if radius(c, start) > ARC_TOLERANCE
                            && (radius(c, start) - radius(c, end)).abs() <= ARC_TOLERANCE =>
                    {
                        if self.plane == 17 {
                            self.emit(Move::Arc {
                                to,
                                center: c,
                                direction,
                                feed: self.feed,
                            });
                        } else {
                            // The toolpath has arcs in XY only: draw this one
                            // as short straight pieces.
                            for p in arc_points(start, end, c, direction) {
                                let mut xyz = [0.0; 3];
                                (xyz[u], xyz[v], xyz[w]) = (p.x, p.y, p.z);
                                self.emit(Move::Linear {
                                    to: Point3::new(xyz[0], xyz[1], xyz[2]),
                                    feed: self.feed,
                                });
                            }
                        }
                    }
                    _ => self.lost("an arc whose centre or radius does not fit its ends"),
                }
            }
            Mode::Cycle | Mode::None => {}
        }
    }

    /// One block of a drilling cycle: over to the hole, down to R, feed to
    /// the bottom and back out. Pecks and dwells follow the same line.
    fn hole(&mut self, axes: [Option<f64>; 3], r: Option<f64>, repeats: Option<f64>) {
        let initial = self.cycle.initial.or(self.at[2]);
        self.cycle.initial = initial;
        // In G91, R is measured from the starting height and Z from R.
        if let Some(r) = r {
            self.cycle.r = if self.absolute {
                Some(r * self.scale)
            } else {
                initial.map(|i| i + r * self.scale)
            };
        }
        if let Some(z) = axes[2] {
            self.cycle.z = if self.absolute {
                Some(z * self.scale)
            } else {
                self.cycle.r.map(|r| r + z * self.scale)
            };
        }
        if axes[0].is_none() && axes[1].is_none() && r.is_none() && axes[2].is_none() {
            return;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let count = repeats.map_or(1, |n| n.clamp(0.0, 1000.0).round() as u32);
        for _ in 0..count {
            let x = self.target(0, axes[0]);
            let y = self.target(1, axes[1]);
            let (Some(x), Some(y), Some(r), Some(z), Some(initial)) =
                (x, y, self.cycle.r, self.cycle.z, initial)
            else {
                self.lost("a drilling cycle without a known position, starting height, R and Z");
                return;
            };
            let height = self.at[2].unwrap_or(initial);
            let back = if self.initial_return { initial } else { r };
            self.emit(Move::Rapid {
                to: Point3::new(x, y, height),
            });
            self.emit(Move::Rapid {
                to: Point3::new(x, y, r),
            });
            self.emit(Move::Linear {
                to: Point3::new(x, y, z),
                feed: self.feed,
            });
            self.emit(Move::Rapid {
                to: Point3::new(x, y, back),
            });
            self.at = [Some(x), Some(y), Some(back)];
        }
    }
}

/// The plane's first and second axes, in the order that makes `G3` turn
/// from the first to the second, and the one across it: XY for `G17`, ZX for
/// `G18`, YZ for `G19`.
const fn plane_axes(plane: u8) -> [usize; 3] {
    match plane {
        18 => [2, 0, 1],
        19 => [1, 2, 0],
        _ => [0, 1, 2],
    }
}

/// The centre of an arc given by its radius; a negative radius takes the long
/// way round. `None` when the radius cannot reach, or the ends coincide.
fn radius_center(from: Point3, to: Point3, r: f64, direction: ArcDirection) -> Option<Point3> {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    let chord = dx.hypot(dy);
    if chord < 1e-9 || chord > 2.0 * r.abs() + ARC_TOLERANCE {
        return None;
    }
    let rise = (r * r - chord * chord / 4.0).max(0.0).sqrt();
    // The centre is left of the chord for a short counter-clockwise arc.
    let left = (direction == ArcDirection::CounterClockwise) == (r > 0.0);
    let side = if left { rise } else { -rise };
    Some(Point3::new(
        from.x + dx / 2.0 - dy / chord * side,
        from.y + dy / 2.0 + dx / chord * side,
        from.z,
    ))
}

#[cfg(test)]
mod tests;
