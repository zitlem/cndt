// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3 post-processor engine: turns a neutral [`Program`] into G-code for
//! one controller.
//!
//! A post is a plain-text TOML file (see `posts/` at the repository root)
//! that a shop can read, edit, version and share. This is the declarative
//! layer; a post may add a sandboxed `script` (decision 0037) for what the
//! templates cannot say.
//!
//! Safety (docs/safety.md):
//! - Programs are validated before posting; an unsafe program is refused.
//! - Every program carries a header naming the app version, the post, its
//!   version and whether it has been verified on a real machine, plus a
//!   not-for-production notice for preview builds. A post cannot leave the
//!   header out: its `start` lines must contain `{header}`.
//! - Templates are checked when the post loads, so a typo in a post fails
//!   at once instead of producing wrong G-code.
//! - Output is deterministic: the same program and post give the same bytes.

mod lathe;
mod readback;
mod script;
mod wire;
pub use lathe::{LatheCodes, LatheDefinition, LathePost, LathePrograms, LiveCodes};
pub use readback::{ReadError, UNKNOWN_HEIGHT, check_clear, read_back};
pub use wire::{WireCodes, WireDefinition, WirePost};

use std::fmt;

use cndt_cam_core::{
    ArcDirection, CompSide, Coolant, Cycle, CycleKind, Event, Move, ProbeAction, ProbeFeature,
    Program, SpindleDirection, Step, ToolpathError,
};
use cndt_geom::Point3;
use serde::Deserialize;

/// A post definition, as read from TOML.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostDefinition {
    /// Identity and verification status.
    pub post: PostInfo,
    /// Number and line formatting.
    pub format: Format,
    /// The words that tell the control which units follow. A post without
    /// them can only write millimetres.
    #[serde(default)]
    pub units: Option<UnitCodes>,
    /// Lines at the start and end of every program.
    pub program: ProgramLines,
    /// The codes for each kind of step.
    pub codes: Codes,
    /// Canned drilling cycles. A post without them gets cycles expanded
    /// into rapid and feed moves, and cannot tap.
    #[serde(default)]
    pub cycles: Option<Cycles>,
    /// Touch probe cycles (decision 0071). A post without them refuses a
    /// program that probes.
    #[serde(default)]
    pub probe: Option<ProbeCodes>,
    /// A Rhai script that rewrites blocks and adds header comments
    /// (decision 0037).
    #[serde(default)]
    pub script: Option<String>,
}

/// Templates for touch probing. `{x}`, `{y}`, `{z}` are positions, `{at}` a
/// nominal face, `{diameter}` a bore, `{action}` the `set` or `check` words.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProbeCodes {
    /// Switches the probe on.
    pub on: Vec<String>,
    /// Switches it off.
    pub off: Vec<String>,
    /// A protected positioning move: `{x}`, `{y}`, `{z}`, `{feed}`.
    pub travel: String,
    /// A face square to X: `{at}`, `{action}`.
    pub surface_x: String,
    /// A face square to Y.
    pub surface_y: String,
    /// A face square to Z.
    pub surface_z: String,
    /// A hole from its axis: `{diameter}`, `{action}`.
    pub bore: String,
    /// Writes a work offset: `{offset}`, 1 being G54.
    pub set: String,
    /// Checks a size: `{tolerance}`.
    pub check: String,
}

/// The words for each unit system (decision 0055). `{units}` in a start line
/// writes the one in use.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UnitCodes {
    /// Such as `G21`.
    pub metric: String,
    /// Such as `G20`. It must make feed rates inches per minute too.
    pub inch: String,
}

/// Written in the header of a program that uses cutter compensation.
const COMPENSATION_NOTE: &str = "Cutter compensation: the control's D value for each \
     compensated tool must hold wear only, 0 for a new tool";

/// Written in the header of a program that probes.
const PROBE_NOTE: &str = "Probing: macros O9810 to O9833 must be installed and the probe \
     calibrated. Watch the first run with the feed override low";

/// Millimetres in an inch, exactly.
const INCH: f64 = 25.4;

/// Canned-cycle templates. Placeholders: `{x}`, `{y}`, `{z}` (bottom),
/// `{r}` (clearance plane), `{feed}`, `{peck}` (peck only), `{rpm}`
/// (`tap_prefix` only), and with `tap_each_hole`, `{pitch}` and `{rpm}` in
/// `tap`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cycles {
    /// The return mode written before a cycle's first hole, such as `G98`
    /// (back to the starting height between holes).
    pub retract: String,
    /// Straight drilling, such as `G81 X{x} Y{y} Z{z} R{r} F{feed}`.
    pub drill: String,
    /// Peck drilling, such as `G83 X{x} Y{y} Z{z} R{r} Q{peck} F{feed}`.
    pub peck: String,
    /// Rigid tapping, such as `G84 X{x} Y{y} Z{z} R{r} F{feed}`. Leave out
    /// for a control that cannot tap rigidly: tapping is then refused.
    #[serde(default)]
    pub tap: Option<String>,
    /// A line before a tapping cycle, such as Fanuc's `M29 S{rpm}`.
    #[serde(default)]
    pub tap_prefix: Option<String>,
    /// Tapping is not a canned cycle but one synchronised move per hole,
    /// such as LinuxCNC's `G33.1 Z{z} K{pitch}`, which taps from where the
    /// tool is and comes back. Each hole is then written as: rapid over it,
    /// rapid to the clearance plane, the `tap` line, rapid back up.
    #[serde(default)]
    pub tap_each_hole: bool,
    /// Feed in, feed out, such as `G85 X{x} Y{y} Z{z} R{r} F{feed}`.
    pub ream: String,
    /// Each further hole, such as `X{x} Y{y}`.
    pub repeat: String,
    /// Ends the cycle, such as `G80`.
    pub cancel: String,
}

/// Identity and verification status.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostInfo {
    /// A short stable identifier, such as `fanuc-mill`.
    pub id: String,
    /// A readable name.
    pub name: String,
    /// The post's own version.
    pub version: String,
    /// `true` only after its output has run on a real controller.
    pub verified: bool,
}

/// Number and line formatting.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Format {
    /// Decimal places for coordinates in millimetres; inch programs get one
    /// more.
    pub decimals: usize,
    /// Decimal places for feed rates in mm/min; inch programs get two more.
    pub feed_decimals: usize,
    /// Drop trailing zeros after the decimal point.
    pub trim_zeros: bool,
    /// Keep the decimal point on whole numbers (`10.` rather than `10`).
    /// Many controllers read `X10` as 10 thousandths.
    pub keep_decimal_point: bool,
    /// Block numbering, if the controller wants it.
    pub line_numbers: Option<LineNumbers>,
    /// How comments are written.
    pub comment: CommentStyle,
    /// Wrap the program in `%` lines.
    pub percent_wrapped: bool,
    /// Zero-padded width of `{program_number}`.
    pub program_number_digits: usize,
}

/// Block numbering.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LineNumbers {
    /// The first block number.
    pub start: u32,
    /// The increment.
    pub step: u32,
}

/// How comments are written.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentStyle {
    /// Text before the comment, such as `(`.
    pub open: String,
    /// Text after the comment, such as `)`.
    pub close: String,
    /// Convert comment text to upper case.
    pub uppercase: bool,
}

/// Lines at the start and end of every program.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProgramLines {
    /// An optional first line, written without a block number, such as
    /// Fanuc's `O1001 (NAME)`. Same placeholders as `start`.
    #[serde(default)]
    pub first_line: Option<String>,
    /// Lines at the start. One must be exactly `{header}`. May use
    /// `{program_number}`, `{program_name}` and `{work_offset}`.
    pub start: Vec<String>,
    /// Lines at the end.
    pub end: Vec<String>,
    /// The highest work offset this control takes as `G54` onwards, 1
    /// (G54) to 6 (G59); a program using a higher one is refused. By
    /// default all six.
    #[serde(default)]
    pub highest_work_offset: Option<u8>,
}

/// The codes for each kind of step.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Codes {
    /// Rapid motion, such as `G0`.
    pub rapid: String,
    /// Linear cutting, such as `G1`.
    pub linear: String,
    /// Clockwise arc, such as `G2`.
    pub arc_cw: String,
    /// Counter-clockwise arc, such as `G3`.
    pub arc_ccw: String,
    /// Spindle on clockwise. Uses `{rpm}`.
    pub spindle_cw: String,
    /// Spindle on counter-clockwise. Uses `{rpm}`.
    pub spindle_ccw: String,
    /// Spindle off.
    pub spindle_off: String,
    /// Flood coolant on.
    pub coolant_flood: String,
    /// Mist coolant on.
    pub coolant_mist: String,
    /// Coolant off.
    pub coolant_off: String,
    /// Program stop.
    pub stop: String,
    /// Optional stop.
    pub optional_stop: String,
    /// Dwell. Uses `{seconds}` or `{milliseconds}`.
    pub dwell: String,
    /// Lines for a tool change. Use `{tool}`.
    pub tool_change: Vec<String>,
    /// Tool length compensation, such as `G43 H{tool}`. When set, the first
    /// move after every tool change must be a rapid; it is split into an XY
    /// move, then this code with the Z move, so Z only moves with the
    /// tool's length applied. Leave out for controllers without it.
    #[serde(default)]
    pub tool_length_compensation: Option<String>,
    /// Cutter compensation, tool shifted left of travel, written on the
    /// lead-in block, such as `G41 D{tool}` (`{tool}` is the register).
    /// Leave out and programs that use compensation are refused.
    #[serde(default)]
    pub comp_left: Option<String>,
    /// As `comp_left`, shifted right of travel, such as `G42 D{tool}`.
    #[serde(default)]
    pub comp_right: Option<String>,
    /// Cancels cutter compensation on the lead-out block, such as `G40`.
    #[serde(default)]
    pub comp_off: Option<String>,
    /// Lines that move the tool to its safe position clear of the part,
    /// before an operator turns it over or the table indexes. Leave out and
    /// programs that need it are refused.
    #[serde(default)]
    pub home: Vec<String>,
    /// Tool centre point control on, such as `G43.4 H{tool}`: moves are
    /// then of the tool's tip in part coordinates with A and C. A post
    /// without it refuses leaning programs.
    #[serde(default)]
    pub tcp_on: Option<String>,
    /// Off again, such as `G49`.
    #[serde(default)]
    pub tcp_off: Option<String>,
    /// Starts inverse-time feed for wrapping round the A axis, such as
    /// `G93`. A post without it refuses wrapped programs.
    #[serde(default)]
    pub wrap_on: Option<String>,
    /// Back to feed per minute, such as `G94`.
    #[serde(default)]
    pub wrap_off: Option<String>,
    /// Turns a rotary axis, such as `G0 {axis}{angle}`. Uses `{axis}` and
    /// `{angle}` (degrees). Leave out for machines without one.
    #[serde(default)]
    pub index: Option<String>,
}

/// Why posting failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PostError {
    /// The post definition is malformed.
    InvalidDefinition(String),
    /// The program is not safe to post.
    Toolpath(ToolpathError),
    /// The program is valid, but this post cannot output it safely.
    Unsupported(String),
}

impl fmt::Display for PostError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidDefinition(reason) => write!(f, "invalid post definition: {reason}"),
            Self::Toolpath(error) => write!(f, "the program cannot be posted: {error}"),
            Self::Unsupported(reason) => write!(f, "this post cannot output the program: {reason}"),
        }
    }
}

impl std::error::Error for PostError {}

/// A loaded, checked post.
#[derive(Debug, Clone)]
pub struct Post {
    definition: PostDefinition,
}

impl Post {
    /// Loads a post from TOML and checks every template in it.
    ///
    /// # Errors
    ///
    /// Returns [`PostError::InvalidDefinition`] if the TOML is malformed, has
    /// unknown or missing fields, a template uses an unknown placeholder, or
    /// the start lines leave out `{header}`.
    pub fn from_toml(text: &str) -> Result<Self, PostError> {
        let table: toml::Table = toml::from_str(text)
            .map_err(|error| PostError::InvalidDefinition(error.to_string()))?;
        let table = resolve_extends(table, 0)?;
        let definition: PostDefinition = toml::Value::Table(table)
            .try_into()
            .map_err(|error: toml::de::Error| PostError::InvalidDefinition(error.to_string()))?;
        check_definition(&definition)?;
        compile_script(&definition)?;
        Ok(Self { definition })
    }

    /// The definition this post was loaded from.
    #[must_use]
    pub const fn definition(&self) -> &PostDefinition {
        &self.definition
    }

    /// Reads back G-code this post wrote (docs/safety.md, "Known gap"). A
    /// post that writes no `T` word but asks the operator for the tool in a
    /// comment followed by `M0` (as the GRBL post does) has each such pair
    /// read as a tool change.
    ///
    /// # Errors
    ///
    /// As [`read_back`].
    pub fn read_back(&self, gcode: &str) -> Result<Program, ReadError> {
        readback::read(gcode, self.tool_prompt())
    }

    /// The text before and after the tool number in this post's request to
    /// load a tool by hand: the line before `M0` in a tool change that has
    /// no `M6`.
    fn tool_prompt(&self) -> Option<(String, String)> {
        let lines = &self.definition.codes.tool_change;
        if lines.iter().any(|l| l.contains("M6")) {
            return None;
        }
        lines.windows(2).find_map(|pair| {
            let [ask, stop] = pair else { return None };
            let comment = ask.starts_with(&self.definition.format.comment.open);
            let (before, after) = ask.split_once("{tool}")?;
            // A digit written against the number would be read as text
            // around it while the operator reads it as part of the number.
            let touching = before.ends_with(|c: char| c.is_ascii_digit())
                || after.starts_with(|c: char| c.is_ascii_digit());
            (comment && !touching && stop.trim() == "M0")
                .then(|| (before.to_owned(), after.to_owned()))
        })
    }

    /// The program as this post writes its motion: unchanged for a post with
    /// canned cycles, and with every cycle as plain moves for one without.
    /// What is read back is compared against this.
    #[must_use]
    pub fn as_posted(&self, program: &Program) -> Program {
        let mut program = program.clone();
        if self.definition.cycles.is_some() {
            return program;
        }
        for operation in &mut program.operations {
            let mut height = None;
            let mut steps = Vec::with_capacity(operation.steps.len());
            for step in operation.steps.drain(..) {
                match step {
                    Step::Move(Move::Cycle(cycle))
                        if !matches!(cycle.kind, CycleKind::Tap { .. }) =>
                    {
                        let start = height.unwrap_or(cycle.clearance);
                        steps.extend(cycle_moves(&cycle, start).into_iter().map(
                            |(to, cutting)| {
                                Step::Move(if cutting {
                                    Move::Linear {
                                        to,
                                        feed: cycle.feed,
                                    }
                                } else {
                                    Move::Rapid { to }
                                })
                            },
                        ));
                        height = Some(start);
                    }
                    step => {
                        if let Step::Move(
                            Move::Rapid { to } | Move::Linear { to, .. } | Move::Arc { to, .. },
                        ) = &step
                        {
                            height = Some(to.z);
                        }
                        steps.push(step);
                    }
                }
            }
            operation.steps = steps;
        }
        program
    }

    /// The program as a wrapped one is written: between `WrapOn` and
    /// `WrapOff`, Y is degrees of A and each cutting feed is in inverse time
    /// (moves per minute). Other programs are unchanged.
    #[must_use]
    pub fn rotary_form(program: &Program) -> Program {
        let mut out = program.clone();
        for operation in &mut out.operations {
            let mut radius: Option<f64> = None;
            // Where the tool is, unrolled.
            let mut at: Option<Point3> = None;
            for step in &mut operation.steps {
                match step {
                    Step::Event(Event::WrapOn { radius: r }) => radius = Some(*r),
                    Step::Event(Event::WrapOff) => radius = None,
                    Step::Move(motion) => {
                        let Some(r) = radius else {
                            if let Move::Rapid { to } | Move::Linear { to, .. } = motion {
                                at = Some(*to);
                            }
                            continue;
                        };
                        let degrees = |mm: f64| (mm / r).to_degrees();
                        match motion {
                            Move::Rapid { to } => {
                                at = Some(*to);
                                to.y = degrees(to.y);
                            }
                            Move::Linear { to, feed } => {
                                let length = at.map_or(0.0, |from| {
                                    let (x, y, z) = (to.x - from.x, to.y - from.y, to.z - from.z);
                                    (x * x + y * y + z * z).sqrt()
                                });
                                *feed /= length.max(0.001);
                                at = Some(*to);
                                to.y = degrees(to.y);
                            }
                            _ => {}
                        }
                    }
                    Step::Event(_) => {}
                }
            }
        }
        out
    }

    /// Posts a program.
    ///
    /// # Errors
    ///
    /// Returns [`PostError::Toolpath`] if the program fails validation. No
    /// G-code is produced for an unsafe program.
    pub fn run(&self, program: &Program, app_version: &str) -> Result<String, PostError> {
        self.run_noted(program, app_version, &[])
    }

    /// Posts a program with extra lines in its header comment, such as the
    /// verification problems a user chose to override (docs/safety.md,
    /// gate 4).
    ///
    /// # Errors
    ///
    /// As [`Post::run`].
    pub fn run_noted(
        &self,
        program: &Program,
        app_version: &str,
        notes: &[String],
    ) -> Result<String, PostError> {
        self.write(program, app_version, notes, false)
    }

    /// As [`Post::run_noted`], with every length and feed written in inches.
    /// The program given stays in millimetres.
    ///
    /// # Errors
    ///
    /// As [`Post::run`], and [`PostError::Unsupported`] if the post does not
    /// declare its unit words.
    pub fn run_inch(
        &self,
        program: &Program,
        app_version: &str,
        notes: &[String],
    ) -> Result<String, PostError> {
        if let Some(reason) = inch_problem(&self.definition) {
            return Err(PostError::Unsupported(format!(
                "{reason}, so it can only write millimetres"
            )));
        }
        self.write(program, app_version, notes, true)
    }

    fn write(
        &self,
        program: &Program,
        app_version: &str,
        notes: &[String],
        inch: bool,
    ) -> Result<String, PostError> {
        program.validate().map_err(PostError::Toolpath)?;
        let rotary = Self::rotary_form(program);
        let program = &rotary;
        if let Some(highest) = self.definition.program.highest_work_offset {
            let used = program
                .operations
                .iter()
                .flat_map(|o| &o.steps)
                .filter_map(|step| match step {
                    Step::Event(Event::WorkOffset { offset }) => Some(*offset),
                    _ => None,
                })
                .chain([program.work_offset])
                .find(|offset| *offset > highest);
            if let Some(offset) = used {
                return Err(PostError::Unsupported(format!(
                    "G{} is not a work offset on this control; use G54 to G{}",
                    53 + u32::from(offset),
                    53 + u32::from(highest)
                )));
            }
        }
        let def = &self.definition;
        let compensated = program
            .operations
            .iter()
            .flat_map(|o| &o.steps)
            .any(|s| matches!(s, Step::Event(Event::CompensationOn { .. })));
        let script = compile_script(def)?;
        let added = match &script {
            Some(script) => script.header().map_err(script_failed)?,
            None => Vec::new(),
        };
        let mut out = Output::new(def, script);
        out.inch = inch;
        let units = def
            .units
            .as_ref()
            .map_or("", |codes| if inch { &codes.inch } else { &codes.metric });

        if def.format.percent_wrapped {
            out.raw("%");
        }
        let program_number = format!(
            "{:0width$}",
            program.number,
            width = def.format.program_number_digits
        );
        let program_name = out.comment_text(&program.name);
        let work_offset = format!("G{}", 53 + u32::from(program.work_offset));
        let values = [
            ("program_number", program_number.as_str()),
            ("program_name", program_name.as_str()),
            ("work_offset", work_offset.as_str()),
            ("units", units),
        ];
        if let Some(line) = &def.program.first_line {
            out.raw(&fill(line, &values));
        }
        for line in &def.program.start {
            if line == "{header}" {
                for text in header(def, app_version).iter().chain(&added).chain(notes) {
                    out.comment(text);
                }
                if compensated {
                    out.comment(COMPENSATION_NOTE);
                }
                let probes = program
                    .operations
                    .iter()
                    .flat_map(|o| &o.steps)
                    .any(|s| matches!(s, Step::Event(Event::ProbeOn)));
                if probes {
                    out.comment(PROBE_NOTE);
                }
            } else {
                let line = out.lengths(&fill(line, &values));
                out.block(&line);
            }
        }

        for operation in &program.operations {
            out.comment(&operation.name);
            for (index, step) in operation.steps.iter().enumerate() {
                match step {
                    Step::Move(motion) => out.motion(motion).map_err(|reason| {
                        PostError::Unsupported(format!(
                            "{}, step {}: {reason}",
                            operation.name,
                            index + 1
                        ))
                    })?,
                    Step::Event(event) => out.event(event).map_err(|reason| {
                        PostError::Unsupported(format!(
                            "{}, step {}: {reason}",
                            operation.name,
                            index + 1
                        ))
                    })?,
                }
            }
        }

        for line in &def.program.end {
            let line = out.lengths(line);
            out.block(&line);
        }
        if def.format.percent_wrapped {
            out.raw("%");
        }
        // A script that failed part way gives no program, not part of one.
        if let Some(reason) = out.script_error.take() {
            return Err(script_failed(reason));
        }
        Ok(out.finish())
    }
}

fn compile_script(def: &PostDefinition) -> Result<Option<script::Script>, PostError> {
    def.script
        .as_deref()
        .map(script::Script::compile)
        .transpose()
        .map_err(|reason| PostError::InvalidDefinition(format!("script: {reason}")))
}

fn script_failed(reason: String) -> PostError {
    PostError::Unsupported(format!("post script: {reason}"))
}

/// The safety header (docs/safety.md, gates 5 and 6).
fn header(def: &PostDefinition, app_version: &str) -> Vec<String> {
    let status = if def.post.verified {
        "VERIFIED"
    } else {
        "UNVERIFIED"
    };
    let mut lines = vec![
        format!("CNDT {app_version}"),
        format!("POST {} {} {status}", def.post.id, def.post.version),
    ];
    if !def.post.verified {
        lines.push(String::from(
            "UNVERIFIED POST - PROVE OUT CAREFULLY BEFORE RUNNING",
        ));
    }
    if def.script.is_some() {
        lines.push(String::from("POST HAS A SCRIPT THAT REWRITES BLOCKS"));
    }
    if app_version.starts_with("0.") {
        lines.push(String::from("PREVIEW BUILD - NOT FOR PRODUCTION"));
    }
    lines
}

/// Placeholders each template may use.
/// The shipped posts a post may extend, by id.
const SHIPPED: &[(&str, &str)] = &[
    ("fanuc-mill", include_str!("../../../posts/fanuc-mill.toml")),
    ("grbl", include_str!("../../../posts/grbl.toml")),
    ("haas-mill", include_str!("../../../posts/haas-mill.toml")),
    (
        "siemens-mill",
        include_str!("../../../posts/siemens-mill.toml"),
    ),
    (
        "linuxcnc-mill",
        include_str!("../../../posts/linuxcnc-mill.toml"),
    ),
    (
        "mazak-smoothg",
        include_str!("../../../posts/mazak-smoothg.toml"),
    ),
];

/// The longest chain of `extends` followed.
const MAX_EXTENDS_DEPTH: usize = 4;

/// Merges `over` into `base`: tables merge key by key, every other value
/// (numbers, strings, lists) in `over` replaces the one in `base`.
fn merge(base: &mut toml::Table, over: toml::Table) {
    for (key, value) in over {
        match (base.get_mut(&key), value) {
            (Some(toml::Value::Table(into)), toml::Value::Table(from)) => merge(into, from),
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

/// If the post says `extends = "<shipped id>"` under `[post]`, returns the
/// base post with this one's settings laid over it. An extending post names
/// itself (`id`, `name`, `version`) and is never verified: the base's
/// verification says nothing about different output (docs/safety.md, gate 2).
fn resolve_extends(mut table: toml::Table, depth: usize) -> Result<toml::Table, PostError> {
    let invalid = |reason: String| PostError::InvalidDefinition(reason);
    let Some(toml::Value::Table(info)) = table.get_mut("post") else {
        return Ok(table);
    };
    let Some(extends) = info.remove("extends") else {
        return Ok(table);
    };
    let toml::Value::String(base_id) = extends else {
        return Err(invalid(String::from("post.extends must be a post id")));
    };
    if depth >= MAX_EXTENDS_DEPTH {
        return Err(invalid(format!(
            "post.extends goes more than {MAX_EXTENDS_DEPTH} posts deep, at \"{base_id}\""
        )));
    }
    for key in ["id", "name", "version"] {
        if !info.contains_key(key) {
            return Err(invalid(format!(
                "a post that extends \"{base_id}\" must set post.{key} itself"
            )));
        }
    }
    if info
        .get("verified")
        .is_some_and(|v| v != &toml::Value::Boolean(false))
    {
        return Err(invalid(String::from(
            "a post that extends another cannot be verified: its own output has not run on a controller",
        )));
    }
    info.insert(String::from("verified"), toml::Value::Boolean(false));
    if info.get("id").and_then(toml::Value::as_str) == Some(base_id.as_str()) {
        return Err(invalid(format!(
            "post.id must differ from the post it extends (\"{base_id}\")"
        )));
    }
    let Some((_, base_text)) = SHIPPED.iter().find(|(id, _)| *id == base_id) else {
        let known: Vec<&str> = SHIPPED.iter().map(|(id, _)| *id).collect();
        return Err(invalid(format!(
            "post.extends names \"{base_id}\", which is not a shipped post (shipped: {})",
            known.join(", ")
        )));
    };
    let base: toml::Table = toml::from_str(base_text)
        .map_err(|error| invalid(format!("shipped post \"{base_id}\": {error}")))?;
    let mut merged = resolve_extends(base, depth + 1)?;
    merge(&mut merged, table);
    Ok(merged)
}

fn check_definition(def: &PostDefinition) -> Result<(), PostError> {
    let invalid = |reason: String| PostError::InvalidDefinition(reason);
    if !def.program.start.iter().any(|line| line == "{header}") {
        return Err(invalid(String::from(
            "program.start must contain a line \"{header}\" for the safety header",
        )));
    }
    if def.format.decimals > 6 || def.format.feed_decimals > 6 {
        return Err(invalid(String::from("at most 6 decimals are supported")));
    }
    let mut start_keys = vec!["program_number", "program_name", "work_offset"];
    if def.units.is_some() {
        start_keys.push("units");
    }
    let checks: Vec<(&str, &str, &[&str])> = def
        .program
        .start
        .iter()
        .filter(|line| *line != "{header}")
        .map(|line| ("program.start", line.as_str(), &start_keys[..]))
        .chain(
            def.program
                .first_line
                .iter()
                .map(|line| ("program.first_line", line.as_str(), &start_keys[..])),
        )
        .chain(def.codes.tool_length_compensation.iter().map(|line| {
            (
                "codes.tool_length_compensation",
                line.as_str(),
                &["tool"][..],
            )
        }))
        .chain(
            def.codes
                .comp_left
                .iter()
                .map(|line| ("codes.comp_left", line.as_str(), &["tool"][..])),
        )
        .chain(
            def.codes
                .comp_right
                .iter()
                .map(|line| ("codes.comp_right", line.as_str(), &["tool"][..])),
        )
        .chain(
            def.codes
                .comp_off
                .iter()
                .map(|line| ("codes.comp_off", line.as_str(), &[][..])),
        )
        .chain(
            def.codes
                .tcp_on
                .iter()
                .map(|line| ("codes.tcp_on", line.as_str(), &["tool"][..])),
        )
        .chain(
            def.program
                .end
                .iter()
                .map(|line| ("program.end", line.as_str(), &[][..])),
        )
        .chain(
            def.codes
                .tool_change
                .iter()
                .map(|line| ("codes.tool_change", line.as_str(), &["tool"][..])),
        )
        .chain(
            def.codes
                .home
                .iter()
                .map(|line| ("codes.home", line.as_str(), &[][..])),
        )
        .chain(
            def.codes
                .index
                .iter()
                .map(|line| ("codes.index", line.as_str(), &["axis", "angle"][..])),
        )
        .chain([
            ("codes.rapid", def.codes.rapid.as_str(), &[][..]),
            ("codes.linear", def.codes.linear.as_str(), &[][..]),
            ("codes.arc_cw", def.codes.arc_cw.as_str(), &[][..]),
            ("codes.arc_ccw", def.codes.arc_ccw.as_str(), &[][..]),
            (
                "codes.spindle_cw",
                def.codes.spindle_cw.as_str(),
                &["rpm"][..],
            ),
            (
                "codes.spindle_ccw",
                def.codes.spindle_ccw.as_str(),
                &["rpm"][..],
            ),
            ("codes.spindle_off", def.codes.spindle_off.as_str(), &[][..]),
            (
                "codes.coolant_flood",
                def.codes.coolant_flood.as_str(),
                &[][..],
            ),
            (
                "codes.coolant_mist",
                def.codes.coolant_mist.as_str(),
                &[][..],
            ),
            ("codes.coolant_off", def.codes.coolant_off.as_str(), &[][..]),
            ("codes.stop", def.codes.stop.as_str(), &[][..]),
            (
                "codes.optional_stop",
                def.codes.optional_stop.as_str(),
                &[][..],
            ),
            (
                "codes.dwell",
                def.codes.dwell.as_str(),
                &["seconds", "milliseconds"][..],
            ),
        ])
        .collect();
    let mut checks = checks;
    if let Some(probe) = &def.probe {
        checks.extend(
            probe
                .on
                .iter()
                .chain(&probe.off)
                .map(|line| ("probe.on", line.as_str(), &[][..])),
        );
        checks.extend([
            (
                "probe.travel",
                probe.travel.as_str(),
                &["x", "y", "z", "feed"][..],
            ),
            (
                "probe.surface_x",
                probe.surface_x.as_str(),
                &["at", "action"][..],
            ),
            (
                "probe.surface_y",
                probe.surface_y.as_str(),
                &["at", "action"][..],
            ),
            (
                "probe.surface_z",
                probe.surface_z.as_str(),
                &["at", "action"][..],
            ),
            (
                "probe.bore",
                probe.bore.as_str(),
                &["diameter", "action"][..],
            ),
            ("probe.set", probe.set.as_str(), &["offset"][..]),
            ("probe.check", probe.check.as_str(), &["tolerance"][..]),
        ]);
    }
    let hole = &["x", "y", "z", "r", "feed"][..];
    let peck = &["x", "y", "z", "r", "feed", "peck"][..];
    if let Some(cycles) = &def.cycles {
        checks.extend([
            ("cycles.retract", cycles.retract.as_str(), &[][..]),
            ("cycles.drill", cycles.drill.as_str(), hole),
            ("cycles.peck", cycles.peck.as_str(), peck),
            ("cycles.ream", cycles.ream.as_str(), hole),
            ("cycles.repeat", cycles.repeat.as_str(), &["x", "y"][..]),
            ("cycles.cancel", cycles.cancel.as_str(), &[][..]),
        ]);
        if let Some(tap) = &cycles.tap {
            checks.push((
                "cycles.tap",
                tap.as_str(),
                if cycles.tap_each_hole {
                    &["x", "y", "z", "r", "feed", "pitch", "rpm"][..]
                } else {
                    hole
                },
            ));
        }
        if let Some(prefix) = &cycles.tap_prefix {
            checks.push(("cycles.tap_prefix", prefix.as_str(), &["rpm"][..]));
        }
    }
    for (field, template, allowed) in checks {
        for key in placeholders(template).map_err(|reason| invalid(format!("{field}: {reason}")))? {
            // A length of the post's own, written in the units in use.
            if let Some(value) = key.strip_prefix("mm:")
                && matches!(field, "program.start" | "program.end")
                && value.parse::<f64>().is_ok_and(f64::is_finite)
            {
                continue;
            }
            if !allowed.contains(&key.as_str()) {
                return Err(invalid(format!(
                    "{field} uses {{{key}}}, which is not available there (allowed: {})",
                    if allowed.is_empty() {
                        String::from("none")
                    } else {
                        allowed.join(", ")
                    }
                )));
            }
        }
    }
    Ok(())
}

/// Why a post cannot write inches, if it cannot: it must say the unit words,
/// use `{units}`, and hold no length or unit word of its own that would stay
/// metric.
fn inch_problem(def: &PostDefinition) -> Option<String> {
    if def.units.is_none() {
        return Some(String::from(
            "it does not say how to select inches (no [units] table)",
        ));
    }
    if !def.program.start.iter().any(|l| l.contains("{units}")) {
        return Some(String::from("no line of program.start uses {units}"));
    }
    let cycles = def.cycles.iter().flat_map(|c| {
        [
            &c.retract,
            &c.drill,
            &c.peck,
            c.tap.as_ref().unwrap_or(&c.cancel),
            &c.ream,
            &c.repeat,
            &c.cancel,
        ]
        .into_iter()
        .chain(c.tap_prefix.iter())
    });
    let lines = def
        .program
        .start
        .iter()
        .chain(def.program.first_line.iter())
        .chain(&def.program.end)
        .chain(&def.codes.tool_change)
        .chain(&def.codes.home)
        .chain(def.codes.tool_length_compensation.iter())
        .chain(def.codes.index.iter())
        .chain(cycles);
    for line in lines {
        // Comments hold no words the control reads.
        let code = line.split('(').next().unwrap_or_default();
        for word in code.split_whitespace() {
            let unit = ["G20", "G21", "G70", "G71", "G700", "G710"].contains(&word);
            let mut letters = word.chars();
            let length = letters.next().is_some_and(|c| "XYZIJKRQF".contains(c))
                && letters.as_str().parse::<f64>().is_ok_and(|v| v != 0.0);
            if unit || length {
                return Some(format!("its line {line:?} has {word} written into it"));
            }
        }
    }
    None
}

/// The placeholder names in a template, such as `rpm` in `M3 S{rpm}`.
fn placeholders(template: &str) -> Result<Vec<String>, String> {
    let mut keys = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let close = after
            .find('}')
            .ok_or_else(|| format!("unclosed {{ in {template:?}"))?;
        keys.push(after[..close].to_owned());
        rest = &after[close + 1..];
    }
    if rest.contains('}') {
        return Err(format!("stray }} in {template:?}"));
    }
    Ok(keys)
}

/// Replaces each `{key}` in a template. Keys were checked at load time.
fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut text = template.to_owned();
    for (key, value) in values {
        text = text.replace(&format!("{{{key}}}"), value);
    }
    text
}

/// Formats a number deterministically, never as `-0`.
fn number(value: f64, decimals: usize, trim_zeros: bool, keep_point: bool) -> String {
    let mut text = format!("{value:.decimals$}");
    if text.starts_with('-') && text[1..].chars().all(|c| c == '0' || c == '.') {
        text.remove(0);
    }
    if trim_zeros && text.contains('.') {
        while text.ends_with('0') {
            text.pop();
        }
        if text.ends_with('.') && !keep_point {
            text.pop();
        }
    } else if keep_point && !text.contains('.') {
        text.push('.');
    }
    text
}

/// Builds the program text and tracks modal state.
struct Output<'a> {
    def: &'a PostDefinition,
    lines: Vec<String>,
    next_number: Option<u32>,
    position: Option<Point3>,
    motion: Option<String>,
    axes: [Option<String>; 3],
    feed: Option<String>,
    /// Set by a tool change when the post uses tool length compensation:
    /// the tool number still waiting for its compensation code.
    pending_length_compensation: Option<u32>,
    /// The spindle speed last set, for rigid tapping.
    rpm: f64,
    /// The table angles while the tool leans, and whether the next move
    /// must say them.
    lean: Option<(f64, f64, bool)>,
    /// Whether Y is being written as the A axis.
    wrapped: bool,
    /// Whether the probe is on: moves are then written as protected ones.
    probing: bool,
    /// The cutter compensation word waiting for its lead-in or lead-out.
    pending_comp: Option<String>,
    /// The tool in the spindle, to compensate again after going home.
    tool: Option<u32>,
    /// Write inches.
    inch: bool,
    script: Option<script::Script>,
    /// The first failure of the script.
    script_error: Option<String>,
}

impl<'a> Output<'a> {
    fn new(def: &'a PostDefinition, script: Option<script::Script>) -> Self {
        Self {
            def,
            lines: Vec::new(),
            next_number: def.format.line_numbers.map(|numbers| numbers.start),
            position: None,
            motion: None,
            axes: [None, None, None],
            feed: None,
            pending_length_compensation: None,
            rpm: 0.0,
            lean: None,
            wrapped: false,
            probing: false,
            pending_comp: None,
            tool: None,
            inch: false,
            script,
            script_error: None,
        }
    }

    fn raw(&mut self, text: &str) {
        self.lines.push(text.to_owned());
    }

    fn block(&mut self, text: &str) {
        if text.is_empty() || self.script_error.is_some() {
            return;
        }
        let rewritten = match &self.script {
            Some(script) => match script.block(text) {
                Ok(line) => Some(line),
                Err(reason) => {
                    self.script_error = Some(reason);
                    return;
                }
            },
            None => None,
        };
        let text = rewritten.as_deref().unwrap_or(text);
        match (self.next_number, self.def.format.line_numbers) {
            (Some(current), Some(numbers)) => {
                self.lines.push(format!("N{current} {text}"));
                self.next_number = Some(current.saturating_add(numbers.step));
            }
            _ => self.lines.push(text.to_owned()),
        }
    }

    /// Text made safe to sit inside a comment.
    fn comment_text(&self, text: &str) -> String {
        let style = &self.def.format.comment;
        let cleaned: String = text
            .chars()
            .map(|c| {
                let delimiter = style.open.contains(c) || style.close.contains(c);
                if delimiter || !(c.is_ascii_graphic() || c == ' ') {
                    ' '
                } else {
                    c
                }
            })
            .collect();
        let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
        if style.uppercase {
            cleaned.to_ascii_uppercase()
        } else {
            cleaned
        }
    }

    fn comment(&mut self, text: &str) {
        let style = &self.def.format.comment;
        let line = format!("{}{}{}", style.open, self.comment_text(text), style.close);
        self.lines.push(line);
    }

    /// A length in the units being written.
    fn coordinate(&self, value: f64) -> String {
        let format = &self.def.format;
        let (value, decimals) = if self.inch {
            (value / INCH, format.decimals + 1)
        } else {
            (value, format.decimals)
        };
        number(
            value,
            decimals,
            format.trim_zeros,
            format.keep_decimal_point,
        )
    }

    /// A feed rate in the units being written, per minute.
    fn feed_rate(&self, feed: f64) -> String {
        let format = &self.def.format;
        let (feed, decimals) = if self.inch {
            (feed / INCH, format.feed_decimals + 2)
        } else {
            (feed, format.feed_decimals)
        };
        number(feed, decimals, format.trim_zeros, format.keep_decimal_point)
    }

    /// A post's own line with each `{mm:0.01}` written in the units in use.
    fn lengths(&self, line: &str) -> String {
        let mut out = String::new();
        let mut rest = line;
        while let Some((before, after)) = rest.split_once("{mm:") {
            let Some((value, tail)) = after.split_once('}') else {
                break;
            };
            out.push_str(before);
            // Checked when the post was loaded.
            let value = value.parse::<f64>().unwrap_or_default();
            let (value, decimals) = if self.inch {
                (value / INCH, self.def.format.decimals + 2)
            } else {
                (value, self.def.format.decimals)
            };
            out.push_str(&number(value, decimals, true, false));
            rest = tail;
        }
        out.push_str(rest);
        out
    }

    /// Forgets modal state, after anything that may change it behind our back.
    fn reset_modal(&mut self) {
        self.motion = None;
        self.axes = [None, None, None];
        self.feed = None;
    }

    fn motion(&mut self, motion: &Move) -> Result<(), String> {
        if let Some(tool) = self.pending_length_compensation {
            match motion {
                Move::Rapid { to } => {
                    self.compensated_approach(tool, *to);
                    return Ok(());
                }
                Move::Dwell { .. } => {}
                Move::Linear { .. } | Move::Arc { .. } | Move::Cycle(_) => {
                    return Err(String::from(
                        "the first move after a tool change must be a rapid, so tool length \
                         compensation is applied before cutting",
                    ));
                }
            }
        }
        if let (true, Move::Linear { to, feed }) = (self.probing, motion) {
            let Some(probe) = self.def.probe.clone() else {
                return Err(String::from("it has no probing cycles"));
            };
            let line = fill(
                &probe.travel,
                &[
                    ("x", &self.coordinate(to.x)),
                    ("y", &self.coordinate(to.y)),
                    ("z", &self.coordinate(to.z)),
                    ("feed", &self.feed_rate(*feed)),
                ],
            );
            self.block(&line);
            self.position = Some(*to);
            return Ok(());
        }
        let codes = &self.def.codes;
        match motion {
            Move::Rapid { to } => self.linear_block(&codes.rapid.clone(), *to, None),
            Move::Linear { to, feed } => self.linear_block(&codes.linear.clone(), *to, Some(*feed)),
            Move::Arc {
                to,
                center,
                direction,
                feed,
            } => {
                let code = match direction {
                    ArcDirection::Clockwise => codes.arc_cw.clone(),
                    ArcDirection::CounterClockwise => codes.arc_ccw.clone(),
                };
                // Validation guarantees a known start before any arc.
                let start = self.position.unwrap_or(*to);
                let mut words = self.motion_words(&code, *to, true);
                words.push(format!("I{}", self.coordinate(center.x - start.x)));
                words.push(format!("J{}", self.coordinate(center.y - start.y)));
                words.extend(self.feed_word(*feed));
                self.block(&words.join(" "));
                self.position = Some(*to);
            }
            Move::Cycle(cycle) => self.cycle(cycle)?,
            Move::Dwell { seconds } => {
                let line = fill(
                    &codes.dwell,
                    &[
                        ("seconds", &number(*seconds, 3, true, false)),
                        ("milliseconds", &number(seconds * 1000.0, 0, true, false)),
                    ],
                );
                self.block(&line);
            }
        }
        Ok(())
    }

    /// The first rapid after a tool change: X and Y first, then Z together
    /// with the tool length compensation code, so Z never moves without it.
    fn compensated_approach(&mut self, tool: u32, to: Point3) {
        let rapid = self.def.codes.rapid.clone();
        let mut words = vec![rapid.clone()];
        for (axis, (letter, value)) in [("X", to.x), ("Y", to.y)].into_iter().enumerate() {
            let text = self.coordinate(value);
            words.push(format!("{letter}{text}"));
            self.axes[axis] = Some(text);
        }
        self.block(&words.join(" "));
        self.motion = Some(rapid);

        let compensation = self
            .def
            .codes
            .tool_length_compensation
            .clone()
            .unwrap_or_default();
        let z = self.coordinate(to.z);
        self.block(&format!(
            "{} Z{z}",
            fill(&compensation, &[("tool", &tool.to_string())])
        ));
        self.axes[2] = Some(z);
        self.position = Some(to);
        self.pending_length_compensation = None;
    }

    fn linear_block(&mut self, code: &str, to: Point3, feed: Option<f64>) {
        let turning = self.lean.is_some_and(|l| l.2);
        if self.axes_unchanged(to) && !turning {
            // A move to where the tool already is. Output nothing, and leave
            // the modal state alone, so the next move still prints any code
            // that changed.
            self.position = Some(to);
            return;
        }
        let mut words = self.motion_words(code, to, false);
        if let Some((a, c, say)) = &mut self.lean
            && std::mem::take(say)
        {
            let (a, c) = (*a, *c);
            words.push(format!("A{}", number(a, 3, true, true)));
            words.push(format!("C{}", number(c, 3, true, true)));
        }
        if let Some(word) = self.pending_comp.take() {
            // After the motion code, which a modal control already holds.
            let at = usize::from(words.first().is_some_and(|w| w == code));
            words.insert(at, word);
        }
        if let Some(feed) = feed {
            words.extend(self.feed_word(feed));
        }
        self.block(&words.join(" "));
        self.position = Some(to);
    }

    fn axes_unchanged(&self, to: Point3) -> bool {
        let values = [to.x, to.y, to.z];
        (0..3).all(|axis| {
            let text = if self.wrapped && axis == 1 {
                number(values[axis], 3, true, true)
            } else {
                self.coordinate(values[axis])
            };
            self.axes[axis].as_deref() == Some(text.as_str())
        })
    }

    /// The motion code (if it changed) and every axis word that changed.
    /// Arcs always repeat their code and their X and Y.
    fn motion_words(&mut self, code: &str, to: Point3, arc: bool) -> Vec<String> {
        let mut words = Vec::new();
        if arc || self.motion.as_deref() != Some(code) {
            words.push(code.to_owned());
            self.motion = Some(code.to_owned());
        }
        let values = [to.x, to.y, to.z];
        let second = if self.wrapped { "A" } else { "Y" };
        for (axis, letter) in ["X", second, "Z"].iter().enumerate() {
            // Degrees are the same in any units.
            let text = if self.wrapped && axis == 1 {
                number(values[axis], 3, true, true)
            } else {
                self.coordinate(values[axis])
            };
            let force = arc && axis < 2;
            if force || self.axes[axis].as_deref() != Some(text.as_str()) {
                words.push(format!("{letter}{text}"));
                self.axes[axis] = Some(text);
            }
        }
        words
    }

    fn feed_word(&mut self, feed: f64) -> Option<String> {
        // Inverse time is a count per minute, written on every block.
        if self.wrapped {
            return Some(format!("F{}", number(feed, 3, true, true)));
        }
        let text = self.feed_rate(feed);
        if self.feed.as_deref() == Some(text.as_str()) {
            None
        } else {
            self.feed = Some(text.clone());
            Some(format!("F{text}"))
        }
    }

    /// A drilling cycle: the post's canned cycle, or expanded into moves.
    fn cycle(&mut self, cycle: &Cycle) -> Result<(), String> {
        // Validation guarantees a known start at or above the clearance.
        let start = self
            .position
            .unwrap_or(Point3::new(0.0, 0.0, cycle.clearance));
        let Some(cycles) = self.def.cycles.clone() else {
            return self.expanded_cycle(cycle, start);
        };
        if matches!(cycle.kind, CycleKind::Tap { .. }) && cycles.tap.is_none() {
            return Err(String::from(
                "this post has no rigid tapping cycle; tap these holes by hand or use a post that has one",
            ));
        }
        let tap = cycles.tap.clone().unwrap_or_default();
        if let (CycleKind::Tap { pitch }, true) = (cycle.kind, cycles.tap_each_hole) {
            return self.tap_each_hole(cycle, start, pitch, &tap);
        }
        let (template, peck) = match cycle.kind {
            CycleKind::Drill => (&cycles.drill, None),
            CycleKind::Peck { step } => (&cycles.peck, Some(step)),
            CycleKind::Tap { .. } => (&tap, None),
            CycleKind::Ream => (&cycles.ream, None),
        };
        if let (CycleKind::Tap { .. }, Some(prefix)) = (cycle.kind, &cycles.tap_prefix) {
            self.block(&fill(prefix, &[("rpm", &number(self.rpm, 0, true, false))]));
        }
        let feed = self.feed_rate(cycle.feed);
        for (index, hole) in cycle.holes.iter().enumerate() {
            let (x, y) = (self.coordinate(hole.x), self.coordinate(hole.y));
            if index == 0 {
                let z = self.coordinate(cycle.bottom);
                let r = self.coordinate(cycle.clearance);
                let peck = peck.map(|p| self.coordinate(p)).unwrap_or_default();
                let line = fill(
                    template,
                    &[
                        ("x", &x),
                        ("y", &y),
                        ("z", &z),
                        ("r", &r),
                        ("feed", &feed),
                        ("peck", &peck),
                    ],
                );
                self.block(format!("{} {line}", cycles.retract).trim());
            } else {
                self.block(&fill(&cycles.repeat, &[("x", &x), ("y", &y)]));
            }
        }
        self.block(&cycles.cancel);
        // The cycle leaves modal codes behind; start afresh.
        self.reset_modal();
        let end = cycle
            .holes
            .last()
            .map_or(start, |h| Point3::new(h.x, h.y, start.z));
        self.position = Some(end);
        Ok(())
    }

    /// Tapping as one synchronised move per hole (`tap_each_hole`).
    fn tap_each_hole(
        &mut self,
        cycle: &Cycle,
        start: Point3,
        pitch: f64,
        template: &str,
    ) -> Result<(), String> {
        let rapid = self.def.codes.rapid.clone();
        let feed = self.feed_rate(cycle.feed);
        let rpm = number(self.rpm, 0, true, false);
        for hole in &cycle.holes {
            let at = |z: f64| Point3::new(hole.x, hole.y, z);
            self.linear_block(&rapid, at(start.z), None);
            self.linear_block(&rapid, at(cycle.clearance), None);
            let line = fill(
                template,
                &[
                    ("x", &self.coordinate(hole.x)),
                    ("y", &self.coordinate(hole.y)),
                    ("z", &self.coordinate(cycle.bottom)),
                    ("r", &self.coordinate(cycle.clearance)),
                    ("feed", &feed),
                    ("pitch", &self.coordinate(pitch)),
                    ("rpm", &rpm),
                ],
            );
            self.block(&line);
            // The tap line changes the modal motion and comes back to where
            // it started; state nothing about what the control now holds.
            self.reset_modal();
            self.position = Some(at(cycle.clearance));
            self.linear_block(&rapid, at(start.z), None);
        }
        Ok(())
    }

    /// A cycle written as plain moves, for posts without canned cycles.
    fn expanded_cycle(&mut self, cycle: &Cycle, start: Point3) -> Result<(), String> {
        let rapid = self.def.codes.rapid.clone();
        let linear = self.def.codes.linear.clone();
        let feed = cycle.feed;
        if let CycleKind::Tap { .. } = cycle.kind {
            return Err(String::from(
                "this post has no rigid tapping cycle; tap these holes by hand or use a post that has one",
            ));
        }
        for (to, cutting) in cycle_moves(cycle, start.z) {
            if cutting {
                self.linear_block(&linear, to, Some(feed));
            } else {
                self.linear_block(&rapid, to, None);
            }
        }
        Ok(())
    }

    fn event(&mut self, event: &Event) -> Result<(), String> {
        let codes = self.def.codes.clone();
        match event {
            Event::ToolChange {
                number: tool,
                description,
            } => {
                self.comment(&format!("T{tool} {description}"));
                for line in &codes.tool_change {
                    self.block(&fill(line, &[("tool", &tool.to_string())]));
                }
                self.reset_modal();
                self.tool = Some(*tool);
                if codes.tool_length_compensation.is_some() {
                    self.pending_length_compensation = Some(*tool);
                }
            }
            Event::Home => {
                if codes.home.is_empty() {
                    return Err(String::from(
                        "it has no home lines to move the tool clear of the part",
                    ));
                }
                for line in &codes.home {
                    self.block(line);
                }
                self.reset_modal();
                self.position = None;
                // The way home may cancel or change the length offset: apply
                // it again with the first Z move.
                if codes.tool_length_compensation.is_some() {
                    self.pending_length_compensation = self.tool;
                }
            }
            Event::Index { axis, angle } => {
                let Some(template) = &codes.index else {
                    return Err(format!("it cannot turn a rotary axis ({axis})"));
                };
                let angle = number(*angle, self.def.format.decimals, true, true);
                self.block(&fill(template, &[("axis", axis), ("angle", &angle)]));
            }
            Event::WorkOffset { offset } => {
                self.block(&format!("G{}", 53 + u32::from(*offset)));
                self.reset_modal();
                self.position = None;
            }
            Event::SpindleOn { rpm, direction } => {
                let template = match direction {
                    SpindleDirection::Clockwise => &codes.spindle_cw,
                    SpindleDirection::CounterClockwise => &codes.spindle_ccw,
                };
                self.block(&fill(template, &[("rpm", &number(*rpm, 0, true, false))]));
                self.rpm = *rpm;
            }
            Event::SpindleOff => self.block(&codes.spindle_off),
            Event::CompensationOn { side, register } => {
                let template = match side {
                    CompSide::Left => &codes.comp_left,
                    CompSide::Right => &codes.comp_right,
                };
                let (Some(template), Some(_)) = (template, &codes.comp_off) else {
                    return Err(String::from(
                        "it has no cutter compensation codes; turn compensation off in the \
                         operation or use a post that has them",
                    ));
                };
                self.pending_comp = Some(fill(template, &[("tool", &register.to_string())]));
            }
            Event::CompensationOff => self.pending_comp.clone_from(&codes.comp_off),
            Event::Coolant { mode } => self.block(match mode {
                Coolant::Flood => &codes.coolant_flood,
                Coolant::Mist => &codes.coolant_mist,
                Coolant::Off => &codes.coolant_off,
            }),
            Event::ProgramStop { optional } => self.block(if *optional {
                &codes.optional_stop
            } else {
                &codes.stop
            }),
            Event::Comment { text } => self.comment(text),
            Event::ToolAxis { direction } => {
                let (Some(on), Some(_)) = (&codes.tcp_on, &codes.tcp_off) else {
                    return Err(String::from(
                        "it cannot lean the tool; use a five-axis post with tool centre point \
                         control",
                    ));
                };
                let upright = direction[2] > 1.0 - 1e-9;
                let (a, mut c) = if upright {
                    (0.0, 0.0)
                } else {
                    cndt_geom::trig::table_angles(*direction)
                };
                if let Some((_, before, _)) = self.lean {
                    // The short way round from where C is.
                    if !upright {
                        c += ((before - c) / 360.0).round() * 360.0;
                    }
                } else {
                    let tool = self.tool.ok_or("the tool leans before any tool")?;
                    if self.pending_length_compensation.is_some() {
                        return Err(String::from(
                            "the tool must be brought over the part upright before it leans",
                        ));
                    }
                    self.block(&fill(on, &[("tool", &tool.to_string())]));
                }
                self.lean = Some((a, c, true));
            }
            Event::ToolAxisOff => {
                if let Some(off) = &codes.tcp_off {
                    self.block(off);
                }
                self.lean = None;
                self.reset_modal();
                // Cancelling the control cancels the length offset too.
                if codes.tool_length_compensation.is_some() {
                    self.pending_length_compensation = self.tool;
                }
            }
            Event::WrapOn { .. } => {
                let Some(line) = &codes.wrap_on else {
                    return Err(String::from(
                        "it cannot wrap round a fourth axis; use a post that can",
                    ));
                };
                self.block(line);
                self.wrapped = true;
                self.axes[1] = None;
                self.feed = None;
                self.motion = None;
            }
            Event::WrapOff => {
                if let Some(line) = &codes.wrap_off {
                    self.block(line);
                }
                self.wrapped = false;
                self.axes[1] = None;
                self.feed = None;
                self.motion = None;
            }
            Event::WireThread | Event::WireCut | Event::WireUpper { .. } => {
                return Err(String::from(
                    "it is a milling post; a wire EDM program needs a wire post",
                ));
            }
            Event::ThreadOn { .. }
            | Event::ThreadOff
            | Event::CAxis { .. }
            | Event::LiveSpindle { .. } => {
                return Err(String::from(
                    "it is a milling post; a lathe program needs a lathe post",
                ));
            }
            Event::ProbeOn | Event::ProbeOff => {
                let Some(probe) = self.def.probe.clone() else {
                    return Err(String::from(
                        "it has no probing cycles; use a post that has them or remove the probing",
                    ));
                };
                let on = matches!(event, Event::ProbeOn);
                for line in if on { &probe.on } else { &probe.off } {
                    self.block(line);
                }
                self.probing = on;
                // The macros move the tool and change modal codes.
                self.reset_modal();
            }
            Event::Probe {
                feature, action, ..
            } => {
                let Some(probe) = self.def.probe.clone() else {
                    return Err(String::from("it has no probing cycles"));
                };
                let action = match *action {
                    ProbeAction::SetOffset { offset } => {
                        fill(&probe.set, &[("offset", &offset.to_string())])
                    }
                    ProbeAction::Check { tolerance } => {
                        fill(&probe.check, &[("tolerance", &self.coordinate(tolerance))])
                    }
                };
                let (template, key, value) = match *feature {
                    ProbeFeature::SurfaceX { at } => (&probe.surface_x, "at", at),
                    ProbeFeature::SurfaceY { at } => (&probe.surface_y, "at", at),
                    ProbeFeature::SurfaceZ { at } => (&probe.surface_z, "at", at),
                    ProbeFeature::Bore { diameter } => (&probe.bore, "diameter", diameter),
                };
                let line = fill(
                    template,
                    &[(key, &self.coordinate(value)), ("action", &action)],
                );
                self.block(&line);
                self.reset_modal();
            }
        }
        Ok(())
    }

    fn finish(self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }
}

/// A drilling, pecking or reaming cycle as plain moves from height `start`:
/// where each goes, and whether it cuts (at the cycle's feed) or is a rapid.
/// A tapping cycle has none: it cannot be written as plain moves.
fn cycle_moves(cycle: &Cycle, start: f64) -> Vec<(Point3, bool)> {
    let (r, bottom) = (cycle.clearance, cycle.bottom);
    let mut out = Vec::new();
    for hole in &cycle.holes {
        let at = |z: f64, cutting: bool| (Point3::new(hole.x, hole.y, z), cutting);
        if let CycleKind::Tap { .. } = cycle.kind {
            continue;
        }
        out.extend([at(start, false), at(r, false)]);
        match cycle.kind {
            CycleKind::Drill => out.push(at(bottom, true)),
            CycleKind::Ream => out.extend([at(bottom, true), at(r, true)]),
            CycleKind::Peck { step } => {
                // Peck down, rapid out to clear chips, rapid back to just
                // above the last depth, and carry on.
                let mut depth = r;
                loop {
                    let next = (depth - step).max(bottom);
                    out.push(at(next, true));
                    depth = next;
                    if depth <= bottom + 1e-9 {
                        break;
                    }
                    out.extend([at(r, false), at((depth + 0.5).min(r), false)]);
                }
            }
            CycleKind::Tap { .. } => {}
        }
        out.push(at(start, false));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_formatted_safely() {
        assert_eq!(number(10.0, 3, true, true), "10.");
        assert_eq!(number(10.0, 3, true, false), "10");
        assert_eq!(number(10.25, 3, true, true), "10.25");
        assert_eq!(number(-0.0001, 3, true, true), "0.");
        assert_eq!(number(-0.0001, 3, false, false), "0.000");
        assert_eq!(number(-2.5, 3, false, false), "-2.500");
        assert_eq!(number(12000.0, 0, true, false), "12000");
    }

    #[test]
    fn placeholders_are_found_and_checked() {
        assert_eq!(placeholders("M3 S{rpm}").unwrap(), vec!["rpm"]);
        assert!(placeholders("M3 S{rpm").is_err());
        assert!(placeholders("M3 S}").is_err());
    }
}
