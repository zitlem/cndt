// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 2 CAM core: the neutral toolpath format.
//!
//! Every machining process (milling, turning, wire EDM) produces a
//! [`Program`] in this one format. Simulation, the post-processor and the
//! viewport all consume it, and a post never sees model geometry
//! (architecture rules 6 and 7). Nothing in here is specific to one process.
//!
//! Lengths are millimetres, feeds millimetres per minute, spindle speeds
//! revolutions per minute.

use std::fmt;

mod machine;

pub use machine::{Identity, Layout, Machine, MachineError, Magazine, Rotary, Spindle, Travel};

use cndt_geom::Point3;
use serde::{Deserialize, Serialize};

/// Which way an arc turns, seen from +Z looking down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArcDirection {
    /// Clockwise.
    Clockwise,
    /// Counter-clockwise.
    CounterClockwise,
}

/// A tool motion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Move {
    /// Move at full speed. Never used for cutting.
    Rapid {
        /// The end point.
        to: Point3,
    },
    /// Cut in a straight line.
    Linear {
        /// The end point.
        to: Point3,
        /// Feed rate in mm/min.
        feed: f64,
    },
    /// Cut along an arc in the XY plane. Z may change, giving a helix.
    Arc {
        /// The end point.
        to: Point3,
        /// The arc's centre. Only X and Y are used.
        center: Point3,
        /// Which way it turns.
        direction: ArcDirection,
        /// Feed rate in mm/min.
        feed: f64,
    },
    /// Stay put.
    Dwell {
        /// How long, in seconds.
        seconds: f64,
    },
    /// A drilling cycle over one or more holes along Z: for each hole, rapid
    /// to its X and Y at the current height, rapid down to `clearance`, cut
    /// to `bottom` as `kind` says, and return to the starting height (G98).
    /// The tool ends over the last hole at the starting height.
    Cycle(Cycle),
}

/// How a drilling cycle cuts.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum CycleKind {
    /// Feed straight to the bottom, rapid out (G81).
    Drill,
    /// Feed down `step` at a time, rapid fully out between pecks (G83).
    Peck {
        /// Millimetres per peck.
        step: f64,
    },
    /// Rigid tapping (G84): feed in and reverse out at the spindle speed
    /// times `pitch`.
    Tap {
        /// Thread pitch in millimetres.
        pitch: f64,
    },
    /// Feed in and feed out (G85), as a reamer or boring bar does.
    Ream,
}

/// A drilling cycle. Hole positions are X and Y; Z values are absolute.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cycle {
    /// How it cuts.
    pub kind: CycleKind,
    /// Hole centres; only X and Y are used.
    pub holes: Vec<Point3>,
    /// The R plane: where feeding starts, a little above the hole.
    pub clearance: f64,
    /// The depth reached.
    pub bottom: f64,
    /// Feed in millimetres per minute.
    pub feed: f64,
}

/// Which way the spindle turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SpindleDirection {
    /// Clockwise, for right-hand tools.
    Clockwise,
    /// Counter-clockwise.
    CounterClockwise,
}

/// Coolant modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Coolant {
    /// Flood coolant.
    Flood,
    /// Mist coolant.
    Mist,
    /// Coolant off.
    Off,
}

/// Which side of the programmed path the tool is shifted to, seen along the
/// direction of travel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CompSide {
    /// Left of travel (G41): climb milling with a clockwise spindle.
    Left,
    /// Right of travel (G42).
    Right,
}

/// What a touch probe measures (decision 0071). Values are nominal and
/// absolute, in program coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProbeFeature {
    /// A face square to X, at this X.
    SurfaceX {
        /// Millimetres.
        at: f64,
    },
    /// A face square to Y, at this Y.
    SurfaceY {
        /// Millimetres.
        at: f64,
    },
    /// A face square to Z, at this height.
    SurfaceZ {
        /// Millimetres.
        at: f64,
    },
    /// A round hole, probed from where the tool stands on its axis.
    Bore {
        /// Millimetres.
        diameter: f64,
    },
}

/// What the control does with a measurement.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ProbeAction {
    /// Writes it into a work offset: 1 is G54.
    SetOffset {
        /// The offset.
        offset: u8,
    },
    /// Stops the program if it is further than this from nominal.
    Check {
        /// Millimetres.
        tolerance: f64,
    },
}

/// Anything in a toolpath that is not a motion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Event {
    /// Load a tool.
    ToolChange {
        /// The tool's number in the machine's magazine.
        number: u32,
        /// A short description for the program listing.
        description: String,
    },
    /// Start the spindle.
    SpindleOn {
        /// Speed in rpm.
        rpm: f64,
        /// Direction of rotation.
        direction: SpindleDirection,
    },
    /// Stop the spindle.
    SpindleOff,
    /// Change coolant.
    Coolant {
        /// The new mode.
        mode: Coolant,
    },
    /// Stop the program until the operator restarts it.
    ProgramStop {
        /// `true` for an optional stop the operator can switch off.
        optional: bool,
    },
    /// A note for the operator in the program listing.
    Comment {
        /// The text.
        text: String,
    },
    /// Move the tool to its safe position clear of the part, such as the
    /// tool change position. The spindle must be stopped. The position is
    /// unknown afterwards, so the next motion must be a rapid.
    Home,
    /// Turn a rotary axis, such as an HMC's B table, to an angle in
    /// degrees. The tool must be home, with no motion since.
    Index {
        /// The axis letter, such as `B`.
        axis: String,
        /// The angle in degrees.
        angle: f64,
    },
    /// The straight moves that follow cut a thread of this pitch, geared to
    /// the spindle.
    ThreadOn {
        /// Millimetres per turn.
        pitch: f64,
    },
    /// Threading moves are over.
    ThreadOff,
    /// Turn a lathe's main spindle as a positioning axis, for a live tool.
    CAxis {
        /// Degrees.
        angle: f64,
    },
    /// A live tool's own spindle: its speed, or 0 to stop it.
    LiveSpindle {
        /// Revolutions per minute.
        rpm: f64,
    },
    /// Lean the tool: the moves that follow are of its tip, with its axis
    /// along this unit vector from the tip towards the spindle.
    ToolAxis {
        /// In program coordinates.
        direction: [f64; 3],
    },
    /// The tool stands along Z again.
    ToolAxisOff,
    /// The moves that follow wrap round a cylinder of this radius about the
    /// A axis: their Y is the distance round its surface.
    WrapOn {
        /// Millimetres.
        radius: f64,
    },
    /// Y is Y again.
    WrapOff,
    /// Thread the wire and start cutting.
    WireThread,
    /// Cut the wire at the end of a cut.
    WireCut,
    /// Where the upper guide goes during the next move of a tapered cut.
    WireUpper {
        /// Its end.
        to: Point3,
        /// The centre of its arc, when it is one.
        center: Option<Point3>,
    },
    /// Switch the touch probe on. Until it is off, cutting moves are
    /// protected positioning moves that stop if the probe touches, and the
    /// spindle stays still.
    ProbeOn,
    /// Measure from where the tool stands, coming back to it.
    Probe {
        /// What is measured.
        feature: ProbeFeature,
        /// What is done with it.
        action: ProbeAction,
        /// Where the tool's tip goes to touch, for checking the approach;
        /// not posted.
        touch: Vec<Point3>,
    },
    /// Switch the touch probe off.
    ProbeOff,
    /// Turn cutter compensation on (decision 0058). The next move is a
    /// straight lead-in across which the control shifts the tool by the
    /// value in its compensation register. The path stays the tool's centre
    /// path, so the register holds only wear: 0 cuts the path as written.
    CompensationOn {
        /// Which way the tool is shifted.
        side: CompSide,
        /// The compensation register, such as the tool's number.
        register: u32,
    },
    /// Turn cutter compensation off. The next move is a straight lead-out.
    CompensationOff,
    /// Change the work offset: 1 is G54 through 6 for G59. The position is
    /// unknown afterwards, so the next motion must be a rapid.
    WorkOffset {
        /// The new offset.
        offset: u8,
    },
}

/// One entry in a toolpath.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// A motion.
    Move(Move),
    /// Anything else.
    Event(Event),
}

/// One machining operation's toolpath, such as a pocket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Operation {
    /// The operation's name, used in comments and error messages.
    pub name: String,
    /// What it does, in order.
    pub steps: Vec<Step>,
}

/// A complete program for one setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Program {
    /// A name for the listing.
    pub name: String,
    /// The program number, where the controller uses one.
    pub number: u32,
    /// The work offset: 1 is G54 through 6 for G59.
    pub work_offset: u8,
    /// The operations, in machining order.
    pub operations: Vec<Operation>,
}

/// Where in a program a problem was found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Location {
    /// The operation's name.
    pub operation: String,
    /// The step's position in the operation, counting from 1.
    pub step: usize,
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, step {}", self.operation, self.step)
    }
}

/// Why a program is not safe to post.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolpathError {
    /// The work offset is outside 1 to 6.
    BadWorkOffset(u8),
    /// A number is infinite or not a number.
    NotFinite(Location),
    /// A feed rate is zero or negative.
    BadFeed(Location),
    /// A spindle speed is zero or negative.
    BadSpindleSpeed(Location),
    /// A dwell time is negative.
    BadDwell(Location),
    /// A motion comes before the first rapid, so the start point is unknown.
    UnknownStart(Location),
    /// A cutting move comes before any tool is loaded.
    NoTool(Location),
    /// A cutting move comes while the spindle is off.
    SpindleOff(Location),
    /// An arc's start and end are not the same distance from its centre, or
    /// its radius is zero.
    BadArc(Location),
    /// A cycle is malformed; says how.
    BadCycle(Location, &'static str),
    /// The tool goes home or a rotary axis turns with the spindle running.
    SpindleRunning(Location),
    /// A rotary axis turns while the tool is not home.
    NotHome(Location),
    /// Cutter compensation is used where a control cannot; says how.
    BadCompensation(Location, &'static str),
    /// A probing step is out of place; says how.
    BadProbe(Location, &'static str),
}

impl fmt::Display for ToolpathError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadWorkOffset(offset) => {
                write!(f, "work offset {offset} is not between 1 (G54) and 6 (G59)")
            }
            Self::NotFinite(at) => write!(f, "{at}: a value is not a finite number"),
            Self::BadFeed(at) => write!(f, "{at}: the feed rate must be above zero"),
            Self::BadSpindleSpeed(at) => write!(f, "{at}: the spindle speed must be above zero"),
            Self::BadDwell(at) => write!(f, "{at}: a dwell cannot be negative"),
            Self::UnknownStart(at) => {
                write!(
                    f,
                    "{at}: the tool moves before its position is known; start with a rapid"
                )
            }
            Self::NoTool(at) => write!(f, "{at}: cutting before any tool is loaded"),
            Self::SpindleOff(at) => write!(f, "{at}: cutting with the spindle off"),
            Self::BadCycle(at, reason)
            | Self::BadCompensation(at, reason)
            | Self::BadProbe(at, reason) => {
                write!(f, "{at}: {reason}")
            }
            Self::SpindleRunning(at) => write!(
                f,
                "{at}: the spindle must be stopped before the tool goes home or the table turns"
            ),
            Self::NotHome(at) => write!(
                f,
                "{at}: the table turns while the tool is near the part; send it home first"
            ),
            Self::BadArc(at) => write!(
                f,
                "{at}: the arc's start and end are not the same distance from its centre"
            ),
        }
    }
}

impl std::error::Error for ToolpathError {}

/// How far an arc's start and end radius may differ, in millimetres.
pub const ARC_TOLERANCE: f64 = 0.001;

/// The most a prove-out may lift a program, in millimetres.
pub const MAX_PROVE_OUT: f64 = 500.0;

impl Program {
    /// The lowest Z any move or cycle reaches, or `None` with no motion.
    #[must_use]
    pub fn lowest_z(&self) -> Option<f64> {
        self.operations
            .iter()
            .flat_map(|o| &o.steps)
            .filter_map(|step| match step {
                Step::Move(Move::Rapid { to } | Move::Linear { to, .. } | Move::Arc { to, .. }) => {
                    Some(to.z)
                }
                Step::Move(Move::Cycle(cycle)) => Some(cycle.bottom),
                _ => None,
            })
            .reduce(f64::min)
    }

    /// The same program with every Z raised by `lift` millimetres, for a
    /// prove-out: the machine runs every move, tool change and cycle in the
    /// air above the part, so the operator can watch the motion before
    /// cutting. Moves in machine coordinates (homing, tool change positions)
    /// are events, not moves, so they are not lifted. Peck and tap values
    /// are relative and stay as they are.
    ///
    /// # Errors
    ///
    /// A reason when `lift` is not a number above zero and at most
    /// [`MAX_PROVE_OUT`].
    pub fn lifted(&self, lift: f64) -> Result<Self, String> {
        if !(lift.is_finite() && lift > 0.0 && lift <= MAX_PROVE_OUT) {
            return Err(format!(
                "a prove-out lift must be above 0 and at most {MAX_PROVE_OUT} mm, not {lift}"
            ));
        }
        let probes = self
            .operations
            .iter()
            .flat_map(|o| &o.steps)
            .any(|s| matches!(s, Step::Event(Event::ProbeOn)));
        if probes {
            return Err(String::from(
                "a program that probes cannot be proved out in the air: the probe would find \
                 nothing to touch",
            ));
        }
        let up = |p: &Point3| Point3::new(p.x, p.y, p.z + lift);
        let mut lifted = self.clone();
        for operation in &mut lifted.operations {
            for step in &mut operation.steps {
                let Step::Move(motion) = step else { continue };
                match motion {
                    Move::Rapid { to } | Move::Linear { to, .. } => *to = up(to),
                    Move::Arc { to, center, .. } => {
                        *to = up(to);
                        *center = up(center);
                    }
                    Move::Cycle(cycle) => {
                        cycle.clearance += lift;
                        cycle.bottom += lift;
                        for hole in &mut cycle.holes {
                            *hole = up(hole);
                        }
                    }
                    Move::Dwell { .. } => {}
                }
            }
        }
        Ok(lifted)
    }

    /// Checks that the program is safe to post: every number finite, feeds
    /// and speeds positive, no motion before the position is known, no cutting
    /// without a tool or with the spindle off, and every arc consistent.
    ///
    /// # Errors
    ///
    /// Returns the first problem found, with its location.
    pub fn validate(&self) -> Result<(), ToolpathError> {
        if !(1..=6).contains(&self.work_offset) {
            return Err(ToolpathError::BadWorkOffset(self.work_offset));
        }
        let mut position: Option<Point3> = None;
        let mut tool_loaded = false;
        let mut spindle_on = false;
        let mut rpm_now = 0.0_f64;
        let mut home = false;

        let mut compensation = Compensation::Off;
        let mut probing = false;
        let mut wire = false;
        let mut live = false;

        for operation in &self.operations {
            for (index, step) in operation.steps.iter().enumerate() {
                let at = || Location {
                    operation: operation.name.clone(),
                    step: index + 1,
                };
                compensation = compensation
                    .step(step, position, spindle_on)
                    .map_err(|reason| ToolpathError::BadCompensation(at(), reason))?;
                if matches!(step, Step::Move(_)) {
                    home = false;
                }
                let misplaced = |why| Err(ToolpathError::BadProbe(at(), why));
                match step {
                    Step::Event(Event::ProbeOn) => {
                        if probing || spindle_on || !tool_loaded {
                            return misplaced(
                                "the probe is switched on only once, with its tool loaded and \
                                 the spindle stopped",
                            );
                        }
                        probing = true;
                        continue;
                    }
                    Step::Event(Event::ProbeOff) => {
                        if !probing {
                            return misplaced("the probe is switched off without being on");
                        }
                        probing = false;
                        continue;
                    }
                    Step::Event(Event::Probe { touch, .. }) => {
                        if !probing || position.is_none() {
                            return misplaced("a measurement needs the probe on and in place");
                        }
                        for point in touch {
                            check_point(point, &at)?;
                        }
                        continue;
                    }
                    Step::Event(
                        Event::SpindleOn { .. } | Event::ToolChange { .. } | Event::Home,
                    ) if probing => {
                        return misplaced("switch the probe off first");
                    }
                    Step::Move(Move::Linear { to, feed }) if probing => {
                        if !(feed.is_finite() && *feed > 0.0) {
                            return Err(ToolpathError::BadFeed(at()));
                        }
                        if position.is_none() {
                            return Err(ToolpathError::UnknownStart(at()));
                        }
                        check_point(to, &at)?;
                        position = Some(*to);
                        continue;
                    }
                    Step::Move(_) if probing => {
                        return misplaced(
                            "with the probe on, only protected straight moves are made",
                        );
                    }
                    _ => {}
                }
                match step {
                    Step::Event(Event::Home) => {
                        if spindle_on {
                            return Err(ToolpathError::SpindleRunning(at()));
                        }
                        home = true;
                        position = None;
                    }
                    Step::Event(Event::Index { angle, .. }) => {
                        if !angle.is_finite() {
                            return Err(ToolpathError::NotFinite(at()));
                        }
                        if spindle_on {
                            return Err(ToolpathError::SpindleRunning(at()));
                        }
                        if !home {
                            return Err(ToolpathError::NotHome(at()));
                        }
                    }
                    Step::Event(Event::WorkOffset { offset }) => {
                        if !(1..=6).contains(offset) {
                            return Err(ToolpathError::BadWorkOffset(*offset));
                        }
                        position = None;
                    }
                    Step::Event(Event::ToolChange { .. }) => {
                        tool_loaded = true;
                        // Machines stop the spindle for a tool change.
                        spindle_on = false;
                    }
                    Step::Event(Event::SpindleOn { rpm, .. }) => {
                        if !rpm.is_finite() {
                            return Err(ToolpathError::NotFinite(at()));
                        }
                        if *rpm <= 0.0 {
                            return Err(ToolpathError::BadSpindleSpeed(at()));
                        }
                        spindle_on = true;
                        rpm_now = *rpm;
                    }
                    Step::Event(Event::SpindleOff) => spindle_on = false,
                    Step::Event(Event::ToolAxis { direction }) => {
                        let [x, y, z] = *direction;
                        let length = (x * x + y * y + z * z).sqrt();
                        if !((length - 1.0).abs() < 1e-6 && z > 0.0) {
                            return Err(ToolpathError::NotFinite(at()));
                        }
                    }
                    // A wire cuts with no tool and no spindle.
                    Step::Event(Event::WireThread) => wire = true,
                    Step::Event(Event::WireCut) => wire = false,
                    Step::Event(Event::WireUpper { to, center }) => {
                        check_point(to, &at)?;
                        if let Some(center) = center {
                            check_point(center, &at)?;
                        }
                    }
                    Step::Event(Event::LiveSpindle { rpm }) => {
                        if !(rpm.is_finite() && *rpm >= 0.0) {
                            return Err(ToolpathError::BadSpindleSpeed(at()));
                        }
                        if *rpm > 0.0 && spindle_on {
                            return Err(ToolpathError::BadSpindleSpeed(at()));
                        }
                        live = *rpm > 0.0;
                    }
                    Step::Event(Event::CAxis { angle }) => {
                        if !angle.is_finite() {
                            return Err(ToolpathError::NotFinite(at()));
                        }
                        if spindle_on {
                            return Err(ToolpathError::SpindleRunning(at()));
                        }
                    }
                    Step::Event(_) => {}
                    Step::Move(Move::Dwell { seconds }) => {
                        if !seconds.is_finite() {
                            return Err(ToolpathError::NotFinite(at()));
                        }
                        if *seconds < 0.0 {
                            return Err(ToolpathError::BadDwell(at()));
                        }
                    }
                    Step::Move(Move::Rapid { to }) => {
                        check_point(to, &at)?;
                        position = Some(*to);
                    }
                    Step::Move(Move::Cycle(cycle)) => {
                        let start =
                            check_cut(cycle.feed, position, tool_loaded, spindle_on || live, &at)?;
                        position = Some(check_cycle(cycle, start, rpm_now, &at)?);
                    }
                    Step::Move(Move::Linear { to, feed }) => {
                        check_cut(
                            *feed,
                            position,
                            tool_loaded || wire,
                            spindle_on || live || wire,
                            &at,
                        )?;
                        check_point(to, &at)?;
                        position = Some(*to);
                    }
                    Step::Move(Move::Arc {
                        to, center, feed, ..
                    }) => {
                        let start = check_cut(
                            *feed,
                            position,
                            tool_loaded || wire,
                            spindle_on || live || wire,
                            &at,
                        )?;
                        check_point(to, &at)?;
                        check_point(center, &at)?;
                        let start_radius = (start.x - center.x).hypot(start.y - center.y);
                        let end_radius = (to.x - center.x).hypot(to.y - center.y);
                        if start_radius < ARC_TOLERANCE
                            || (start_radius - end_radius).abs() > ARC_TOLERANCE
                        {
                            return Err(ToolpathError::BadArc(at()));
                        }
                        position = Some(*to);
                    }
                }
            }
            if probing {
                return Err(ToolpathError::BadProbe(
                    Location {
                        operation: operation.name.clone(),
                        step: operation.steps.len(),
                    },
                    "the operation ends with the probe on",
                ));
            }
            if compensation != Compensation::Off {
                return Err(ToolpathError::BadCompensation(
                    Location {
                        operation: operation.name.clone(),
                        step: operation.steps.len(),
                    },
                    "the operation ends with cutter compensation on",
                ));
            }
        }
        Ok(())
    }
}

/// Where a program is in switching cutter compensation (decision 0058).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Compensation {
    Off,
    /// Switched on; the lead-in has not moved yet.
    Entering,
    On,
    /// Switched off; the lead-out has not moved yet.
    Leaving,
}

impl Compensation {
    /// The state after `step`, taken from `position` with the spindle as
    /// given, or why a control could not follow it.
    fn step(
        self,
        step: &Step,
        position: Option<Point3>,
        spindle_on: bool,
    ) -> Result<Self, &'static str> {
        let moves_in_plane = |to: &Point3| {
            position.is_some_and(|from| (to.x - from.x).hypot(to.y - from.y) > ARC_TOLERANCE)
        };
        match (self, step) {
            (Self::Off, Step::Event(Event::CompensationOn { register, .. })) => {
                if *register == 0 {
                    Err("cutter compensation needs a register above 0")
                } else if spindle_on {
                    Ok(Self::Entering)
                } else {
                    Err("cutter compensation is switched on with the spindle off")
                }
            }
            (_, Step::Event(Event::CompensationOn { .. })) => {
                Err("cutter compensation is switched on twice")
            }
            (Self::On, Step::Event(Event::CompensationOff)) => Ok(Self::Leaving),
            (_, Step::Event(Event::CompensationOff)) => {
                Err("cutter compensation is switched off without being on")
            }
            (Self::Off, _) | (_, Step::Event(Event::Comment { .. } | Event::Coolant { .. })) => {
                Ok(self)
            }
            (Self::Entering, Step::Move(Move::Linear { to, .. })) if moves_in_plane(to) => {
                Ok(Self::On)
            }
            (Self::Leaving, Step::Move(Move::Linear { to, .. })) if moves_in_plane(to) => {
                Ok(Self::Off)
            }
            (Self::Entering, _) => {
                Err("cutter compensation must start over a straight cutting move in X and Y")
            }
            (Self::Leaving, _) => {
                Err("cutter compensation must end over a straight cutting move in X and Y")
            }
            (Self::On, Step::Move(Move::Linear { to, .. })) if moves_in_plane(to) => Ok(self),
            (Self::On, Step::Move(Move::Arc { .. })) => Ok(self),
            (Self::On, _) => {
                Err("with cutter compensation on, only cutting moves in X and Y are possible")
            }
        }
    }
}

/// Checks a cycle and returns where the tool ends.
fn check_cycle(
    cycle: &Cycle,
    start: Point3,
    rpm: f64,
    at: &impl Fn() -> Location,
) -> Result<Point3, ToolpathError> {
    let bad = |reason| Err(ToolpathError::BadCycle(at(), reason));
    if !(cycle.clearance.is_finite() && cycle.bottom.is_finite()) {
        return Err(ToolpathError::NotFinite(at()));
    }
    for hole in &cycle.holes {
        check_point(hole, at)?;
    }
    let Some(last) = cycle.holes.last() else {
        return bad("the cycle has no holes");
    };
    if cycle.bottom >= cycle.clearance {
        return bad("the cycle's bottom is not below its clearance plane");
    }
    if start.z < cycle.clearance {
        return bad("the cycle starts below its clearance plane");
    }
    match cycle.kind {
        CycleKind::Peck { step } if !(step.is_finite() && step > 0.0) => {
            return bad("a peck step must be more than zero");
        }
        CycleKind::Tap { pitch } => {
            if !(pitch.is_finite() && pitch > 0.0) {
                return bad("a tap pitch must be more than zero");
            }
            // Rigid tapping feeds exactly one pitch per turn.
            if (cycle.feed - rpm * pitch).abs() > 1e-6 * cycle.feed.max(1.0) {
                return bad("a tapping feed must be the spindle speed times the pitch");
            }
        }
        _ => {}
    }
    Ok(Point3::new(last.x, last.y, start.z))
}

fn check_point(point: &Point3, at: &impl Fn() -> Location) -> Result<(), ToolpathError> {
    if point.x.is_finite() && point.y.is_finite() && point.z.is_finite() {
        Ok(())
    } else {
        Err(ToolpathError::NotFinite(at()))
    }
}

/// Checks the preconditions of any cutting move and returns its start point.
fn check_cut(
    feed: f64,
    position: Option<Point3>,
    tool_loaded: bool,
    spindle_on: bool,
    at: &impl Fn() -> Location,
) -> Result<Point3, ToolpathError> {
    if !feed.is_finite() {
        return Err(ToolpathError::NotFinite(at()));
    }
    if feed <= 0.0 {
        return Err(ToolpathError::BadFeed(at()));
    }
    let start = position.ok_or_else(|| ToolpathError::UnknownStart(at()))?;
    if !tool_loaded {
        return Err(ToolpathError::NoTool(at()));
    }
    if !spindle_on {
        return Err(ToolpathError::SpindleOff(at()));
    }
    Ok(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(x: f64, y: f64, z: f64) -> Point3 {
        Point3::new(x, y, z)
    }

    fn program(steps: Vec<Step>) -> Program {
        Program {
            name: String::from("test"),
            number: 1,
            work_offset: 1,
            operations: vec![Operation {
                name: String::from("op"),
                steps,
            }],
        }
    }

    fn ready() -> Vec<Step> {
        vec![
            Step::Event(Event::ToolChange {
                number: 1,
                description: String::from("6 mm end mill"),
            }),
            Step::Event(Event::SpindleOn {
                rpm: 10_000.0,
                direction: SpindleDirection::Clockwise,
            }),
            Step::Move(Move::Rapid {
                to: p(10.0, 0.0, 5.0),
            }),
        ]
    }

    fn with(extra: Step) -> Program {
        let mut steps = ready();
        steps.push(extra);
        program(steps)
    }

    fn cycle(kind: CycleKind, feed: f64) -> Step {
        Step::Move(Move::Cycle(Cycle {
            kind,
            holes: vec![p(10.0, 10.0, 0.0), p(20.0, 10.0, 0.0)],
            clearance: 2.0,
            bottom: -10.0,
            feed,
        }))
    }

    #[test]
    fn compensation_needs_a_lead_in_and_a_lead_out() {
        let cut = |x: f64, y: f64| {
            Step::Move(Move::Linear {
                to: p(x, y, -1.0),
                feed: 100.0,
            })
        };
        let on = Step::Event(Event::CompensationOn {
            side: CompSide::Left,
            register: 3,
        });
        let off = Step::Event(Event::CompensationOff);
        let start = vec![
            Step::Event(Event::ToolChange {
                number: 3,
                description: String::new(),
            }),
            Step::Event(Event::SpindleOn {
                rpm: 1000.0,
                direction: SpindleDirection::Clockwise,
            }),
            Step::Move(Move::Rapid {
                to: p(0.0, 0.0, 5.0),
            }),
        ];
        let check = |tail: Vec<Step>| {
            let mut steps = start.clone();
            steps.extend(tail);
            program(steps).validate()
        };
        let why = |tail| match check(tail) {
            Err(ToolpathError::BadCompensation(_, why)) => why,
            other => format!("{other:?}").leak(),
        };
        assert_eq!(
            check(vec![
                on.clone(),
                cut(5.0, 0.0),
                cut(5.0, 5.0),
                off.clone(),
                cut(0.0, 5.0)
            ]),
            Ok(())
        );
        assert!(why(vec![on.clone(), cut(0.0, 0.0)]).contains("start over"));
        assert!(why(vec![on.clone(), cut(5.0, 0.0)]).contains("ends with"));
        assert!(why(vec![on.clone(), cut(5.0, 0.0), cut(5.0, 0.0)]).contains("only cutting"));
        assert!(why(vec![off]).contains("without being on"));
        assert!(why(vec![on.clone(), cut(5.0, 0.0), on.clone()]).contains("twice"));
        let rapid = Step::Move(Move::Rapid {
            to: p(9.0, 0.0, 5.0),
        });
        assert!(why(vec![on, cut(5.0, 0.0), rapid]).contains("only cutting"));
    }

    #[test]
    fn a_prove_out_lifts_every_z_and_nothing_else() {
        let mut steps = ready();
        steps.push(Step::Move(Move::Linear {
            to: p(10.0, 0.0, -3.0),
            feed: 500.0,
        }));
        steps.push(Step::Move(Move::Arc {
            to: p(20.0, 0.0, -3.5),
            center: p(15.0, 0.0, -3.0),
            direction: ArcDirection::Clockwise,
            feed: 500.0,
        }));
        steps.push(Step::Move(Move::Rapid {
            to: p(20.0, 0.0, 5.0),
        }));
        steps.push(cycle(CycleKind::Drill, 200.0));
        let real = program(steps);
        real.validate().unwrap();
        assert_eq!(real.lowest_z(), Some(-10.0));
        let air = real.lifted(50.0).unwrap();
        assert_eq!(air.lowest_z(), Some(40.0));
        let moves = |prog: &Program| -> Vec<Move> {
            prog.operations[0]
                .steps
                .iter()
                .filter_map(|s| match s {
                    Step::Move(m) => Some(m.clone()),
                    Step::Event(_) => None,
                })
                .collect()
        };
        let (r, a) = (moves(&real), moves(&air));
        assert_eq!(
            a[0],
            Move::Rapid {
                to: p(10.0, 0.0, 55.0)
            }
        );
        assert_eq!(
            a[1],
            Move::Linear {
                to: p(10.0, 0.0, 47.0),
                feed: 500.0
            }
        );
        let Move::Cycle(cycle) = &a[4] else { panic!() };
        assert_eq!((cycle.clearance, cycle.bottom), (52.0, 40.0));
        assert_eq!(cycle.holes[0], p(10.0, 10.0, 50.0));
        assert_eq!(r.len(), a.len());
        // Events (tool change, spindle) are untouched.
        assert_eq!(real.operations[0].steps[0], air.operations[0].steps[0]);
        assert!(air.validate().is_ok());
        for bad in [0.0, -1.0, f64::NAN, MAX_PROVE_OUT + 1.0] {
            assert!(real.lifted(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn drilling_cycles_are_checked() {
        let mut steps = ready();
        steps.push(Step::Move(Move::Rapid {
            to: p(10.0, 10.0, 25.0),
        }));
        steps.push(cycle(CycleKind::Peck { step: 3.0 }, 200.0));
        assert_eq!(program(steps.clone()).validate(), Ok(()));
        for (bad, expected) in [
            (cycle(CycleKind::Peck { step: 0.0 }, 200.0), "peck step"),
            (
                cycle(CycleKind::Tap { pitch: 1.0 }, 200.0),
                "spindle speed times the pitch",
            ),
            (
                Step::Move(Move::Cycle(Cycle {
                    kind: CycleKind::Drill,
                    holes: vec![],
                    clearance: 2.0,
                    bottom: -1.0,
                    feed: 1.0,
                })),
                "no holes",
            ),
            (
                Step::Move(Move::Cycle(Cycle {
                    kind: CycleKind::Drill,
                    holes: vec![p(0.0, 0.0, 0.0)],
                    clearance: 30.0,
                    bottom: -1.0,
                    feed: 1.0,
                })),
                "starts below",
            ),
        ] {
            let mut s = steps.clone();
            s.pop();
            s.push(bad);
            let error = program(s).validate().unwrap_err().to_string();
            assert!(error.contains(expected), "{error}");
        }
    }

    #[test]
    fn a_sound_program_passes() {
        let mut steps = ready();
        steps.push(Step::Move(Move::Linear {
            to: p(10.0, 0.0, -1.0),
            feed: 300.0,
        }));
        steps.push(Step::Move(Move::Arc {
            to: p(-10.0, 0.0, -1.0),
            center: p(0.0, 0.0, -1.0),
            direction: ArcDirection::CounterClockwise,
            feed: 600.0,
        }));
        assert_eq!(program(steps).validate(), Ok(()));
    }

    #[test]
    fn unsafe_programs_are_refused_with_a_location() {
        let cut = |feed| {
            Step::Move(Move::Linear {
                to: p(0.0, 0.0, 0.0),
                feed,
            })
        };
        assert!(matches!(
            with(cut(0.0)).validate(),
            Err(ToolpathError::BadFeed(_))
        ));
        assert!(matches!(
            with(cut(f64::NAN)).validate(),
            Err(ToolpathError::NotFinite(_))
        ));

        let no_start = program(vec![ready()[0].clone(), ready()[1].clone(), cut(100.0)]);
        assert!(matches!(
            no_start.validate(),
            Err(ToolpathError::UnknownStart(_))
        ));

        let no_tool = program(vec![
            Step::Move(Move::Rapid {
                to: p(0.0, 0.0, 5.0),
            }),
            cut(100.0),
        ]);
        assert!(matches!(no_tool.validate(), Err(ToolpathError::NoTool(_))));

        let mut stopped = ready();
        stopped.push(Step::Event(Event::SpindleOff));
        stopped.push(cut(100.0));
        let error = program(stopped).validate().unwrap_err();
        assert!(matches!(error, ToolpathError::SpindleOff(_)));
        assert_eq!(
            error.to_string(),
            "op, step 5: cutting with the spindle off"
        );

        let bad_arc = with(Step::Move(Move::Arc {
            to: p(0.0, 20.0, 5.0),
            center: p(0.0, 0.0, 5.0),
            direction: ArcDirection::Clockwise,
            feed: 100.0,
        }));
        assert!(matches!(bad_arc.validate(), Err(ToolpathError::BadArc(_))));

        let mut offset = with(cut(100.0));
        offset.work_offset = 7;
        assert_eq!(offset.validate(), Err(ToolpathError::BadWorkOffset(7)));
    }

    #[test]
    fn a_tool_change_stops_the_spindle() {
        let mut steps = ready();
        steps.push(Step::Event(Event::ToolChange {
            number: 2,
            description: String::from("drill"),
        }));
        steps.push(Step::Move(Move::Linear {
            to: p(0.0, 0.0, 0.0),
            feed: 100.0,
        }));
        assert!(matches!(
            program(steps).validate(),
            Err(ToolpathError::SpindleOff(_))
        ));
    }

    #[test]
    fn the_table_turns_only_with_the_tool_home_and_the_spindle_stopped() {
        let index = || {
            Step::Event(Event::Index {
                axis: String::from("B"),
                angle: 180.0,
            })
        };
        let off = Step::Event(Event::SpindleOff);
        // Home, turn, new offset, then a rapid: fine.
        let mut steps = ready();
        steps.extend([
            off.clone(),
            Step::Event(Event::Home),
            index(),
            Step::Event(Event::WorkOffset { offset: 2 }),
            Step::Move(Move::Rapid {
                to: p(0.0, 0.0, 10.0),
            }),
        ]);
        program(steps).validate().unwrap();

        // Not home.
        let mut steps = ready();
        steps.extend([off.clone(), index()]);
        assert!(matches!(
            program(steps).validate(),
            Err(ToolpathError::NotHome(_))
        ));
        // A move after going home.
        let mut steps = ready();
        steps.extend([
            off.clone(),
            Step::Event(Event::Home),
            Step::Move(Move::Rapid {
                to: p(0.0, 0.0, 10.0),
            }),
            index(),
        ]);
        assert!(matches!(
            program(steps).validate(),
            Err(ToolpathError::NotHome(_))
        ));
        // Spindle running.
        let mut steps = ready();
        steps.push(Step::Event(Event::Home));
        assert!(matches!(
            program(steps).validate(),
            Err(ToolpathError::SpindleRunning(_))
        ));
        // After going home the position is unknown: no cutting before a rapid.
        let mut steps = ready();
        steps.extend([
            off,
            Step::Event(Event::Home),
            Step::Event(Event::SpindleOn {
                rpm: 1000.0,
                direction: SpindleDirection::Clockwise,
            }),
            Step::Move(Move::Linear {
                to: p(0.0, 0.0, 0.0),
                feed: 100.0,
            }),
        ]);
        assert!(matches!(
            program(steps).validate(),
            Err(ToolpathError::UnknownStart(_))
        ));
        // A bad offset.
        let mut steps = ready();
        steps.push(Step::Event(Event::WorkOffset { offset: 7 }));
        assert!(matches!(
            program(steps).validate(),
            Err(ToolpathError::BadWorkOffset(7))
        ));
    }

    #[test]
    fn the_lowest_z_counts_moves_and_cycle_bottoms() {
        assert_eq!(program(vec![]).lowest_z(), None);
        let mut steps = ready();
        steps.push(Step::Move(Move::Linear {
            to: p(0.0, 0.0, -3.0),
            feed: 100.0,
        }));
        assert_eq!(program(steps.clone()).lowest_z(), Some(-3.0));
        steps.push(cycle(CycleKind::Drill, 100.0));
        assert_eq!(program(steps).lowest_z(), Some(-10.0));
    }

    #[test]
    fn a_prove_out_lift_outside_its_range_is_refused() {
        let program = program(ready());
        for lift in [0.0, -5.0, f64::NAN, f64::INFINITY, MAX_PROVE_OUT + 1.0] {
            let reason = program.lifted(lift).unwrap_err();
            assert!(reason.contains("prove-out"), "{lift}: {reason}");
        }
        assert!(program.lifted(MAX_PROVE_OUT).is_ok());
    }

    #[test]
    fn speeds_dwells_arcs_and_points_that_make_no_sense_are_refused() {
        let mut steps = ready();
        steps[1] = Step::Event(Event::SpindleOn {
            rpm: 0.0,
            direction: SpindleDirection::Clockwise,
        });
        assert!(matches!(
            program(steps).validate(),
            Err(ToolpathError::BadSpindleSpeed(_))
        ));
        assert!(matches!(
            with(Step::Move(Move::Dwell { seconds: -1.0 })).validate(),
            Err(ToolpathError::BadDwell(_))
        ));
        let zero_radius = with(Step::Move(Move::Arc {
            to: p(10.0, 0.0, 5.0),
            center: p(10.0, 0.0, 5.0),
            direction: ArcDirection::Clockwise,
            feed: 100.0,
        }));
        assert!(matches!(
            zero_radius.validate(),
            Err(ToolpathError::BadArc(_))
        ));
        let infinite = with(Step::Move(Move::Rapid {
            to: p(f64::INFINITY, 0.0, 5.0),
        }));
        assert!(matches!(
            infinite.validate(),
            Err(ToolpathError::NotFinite(_))
        ));
    }
}
