// SPDX-License-Identifier: AGPL-3.0-or-later
//! Reading posted G-code back into a toolpath, so the program a post wrote
//! can be simulated like the toolpath it came from (docs/safety.md, "Known
//! gap"). It reads the words the shipped posts write, Fanuc-style (and, for
//! a post that asks for tools in a comment, that request), and
//! refuses anything else with the line and the reason. It never guesses:
//! a program it cannot read is reported as not read back.

use cndt_cam_core::{
    ArcDirection, CompSide, Coolant, Cycle, CycleKind, Event, Move, Operation, ProbeAction,
    ProbeFeature, Program, SpindleDirection, Step,
};
use cndt_geom::Point3;

/// Where an axis is unknown after homing, the tool is taken to be this far
/// above program zero: out of reach of any stock, so the first rapid down
/// is through air, as it is on the machine.
pub const UNKNOWN_HEIGHT: f64 = 1000.0;

/// Why a program could not be read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError {
    /// The line, counting from 1.
    pub line: usize,
    /// What could not be read.
    pub reason: String,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

impl std::error::Error for ReadError {}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Mode {
    None,
    Rapid,
    Linear,
    Arc(ArcDirection),
    Cycle,
}

struct Reader {
    steps: Vec<Step>,
    work_offset: Option<u8>,
    /// Known axes; `None` after homing until set again.
    at: [Option<f64>; 3],
    mode: Mode,
    metric: bool,
    feed: Option<f64>,
    rpm: Option<f64>,
    /// The cycle being collected: its kind code, clearance, bottom, feed
    /// and holes so far.
    cycle: Option<(String, Cycle)>,
    peck: Option<f64>,
    /// Whether a tool number has been read: a cut before one cannot be
    /// simulated with the right tool.
    tool: bool,
    /// The last tool number read, the compensation register of a control
    /// that takes it from the tool (Siemens writes no D).
    tool_number: u32,
    /// Whether cutter compensation is on.
    compensated: bool,
    /// The table angles while tool centre point control is on.
    lean: Option<(f64, f64)>,
    /// Whether feed is in inverse time, so A is a coordinate (wrapping).
    wrapped: bool,
    /// Whether the program end (M2 or M30) has been read.
    ended: bool,
    /// The text around the tool number in a post's request to load a tool.
    prompt: Option<(String, String)>,
    /// The tool asked for, until the `M0` that waits for it.
    asked: Option<u32>,
}

/// Reads a posted program back into a toolpath: its moves, cycles, tool
/// changes, spindle and coolant, homing, table turns and work offsets, in
/// program coordinates and millimetres.
///
/// # Errors
///
/// A [`ReadError`] naming the first line it cannot read: incremental
/// moves, arcs given by radius, `G99` returns, or any word it does not
/// know.
pub fn read_back(gcode: &str) -> Result<Program, ReadError> {
    read(gcode, None)
}

/// [`read_back`], reading a comment that matches `prompt` (the text around a
/// tool number) and the `M0` after it as a change to that tool.
pub(crate) fn read(gcode: &str, prompt: Option<(String, String)>) -> Result<Program, ReadError> {
    let mut reader = Reader {
        steps: Vec::new(),
        work_offset: None,
        at: [None; 3],
        mode: Mode::None,
        metric: true,
        feed: None,
        rpm: None,
        cycle: None,
        peck: None,
        tool: false,
        tool_number: 0,
        compensated: false,
        lean: None,
        wrapped: false,
        ended: false,
        prompt,
        asked: None,
    };
    for (number, raw) in gcode.lines().enumerate() {
        reader.line(raw).map_err(|reason| ReadError {
            line: number + 1,
            reason,
        })?;
    }
    if reader.asked.is_some() && !reader.ended {
        return Err(ReadError {
            line: gcode.lines().count(),
            reason: String::from("a request to load a tool with no M0 after it"),
        });
    }
    reader.finish_cycle();
    Ok(Program {
        name: String::from("read back"),
        number: 0,
        work_offset: reader.work_offset.unwrap_or(1),
        operations: vec![Operation {
            name: String::from("read back"),
            steps: reader.steps,
        }],
    })
}

/// `None` when the program's own way home keeps the tool clear of the
/// part; otherwise the first line that does not. Checked, on the words
/// alone and up to `M2` or `M30`:
///
/// - `G28` and `G30` are incremental (`G91`) and to zero: in absolute mode
///   they first go to the point given, in program coordinates.
/// - `G53` is absolute (`G90`) and to machine zero.
/// - Z goes home before X or Y do, and not in the same block.
/// - Z has gone home since the last programmed move at every tool change
///   and table turn.
///
/// A line that cannot be split into words is left to [`read_back`] to
/// report.
#[must_use]
pub fn check_clear(gcode: &str) -> Option<String> {
    let mut incremental = false;
    // Under inverse-time feed (G93) A is a coordinate of the cut, wrapped
    // round a cylinder, not a table turning (decision 0076).
    let mut wrapping = false;
    // Under tool centre point control A and C move with the cut (0077).
    let mut leaning = false;
    // Whether Z has gone home and nothing has moved it since.
    let mut clear = false;
    for (number, raw) in gcode.lines().enumerate() {
        let Ok(words) = words(raw) else { continue };
        let g = |code: &str| words.iter().any(|(l, v)| *l == 'G' && trim_code(v) == code);
        let m = |code: f64| words.iter().any(|(l, v)| *l == 'M' && number_is(v, code));
        let has = |letters: &[char]| words.iter().any(|(l, _)| letters.contains(l));
        let wrong = |what: &str| {
            Some(format!(
                "line {} of the posted G-code {what}. The post may be wrong; do not run it.",
                number + 1
            ))
        };
        if g("90") {
            incremental = false;
        }
        if g("91") {
            incremental = true;
        }
        let returns = g("28") || g("30");
        if returns || g("53") {
            if returns && !incremental {
                return wrong(
                    "returns home with G28 or G30 in absolute mode, which first moves to \
                     that point on the part",
                );
            }
            if !returns && incremental {
                return wrong("uses G53 in incremental mode");
            }
            if words
                .iter()
                .any(|(l, v)| matches!(l, 'X' | 'Y' | 'Z') && !number_is(v, 0.0))
            {
                return wrong("moves in machine coordinates to somewhere other than zero");
            }
            if has(&['X', 'Y']) && !clear {
                return wrong("sends X or Y home before Z has gone home by itself");
            }
            clear = clear || has(&['Z']);
        } else if has(&['X', 'Y', 'Z']) {
            clear = false;
        }
        if m(6.0) && !clear {
            return wrong("changes the tool before Z has gone home");
        }
        if g("93") {
            wrapping = true;
        }
        if g("94") {
            wrapping = false;
        }
        if g("43.4") || g("234") {
            leaning = true;
        }
        if g("49") {
            leaning = false;
        }
        if has(&['A', 'B', 'C'])
            && !clear
            && !(wrapping && !has(&['B', 'C']))
            && !(leaning && !has(&['B']))
        {
            return wrong("turns the table before Z has gone home");
        }
        if m(2.0) || m(30.0) {
            break;
        }
    }
    None
}

/// Whether a word's value is the number given.
fn number_is(value: &str, expected: f64) -> bool {
    number(value).is_ok_and(|v| (v - expected).abs() < 1e-9)
}

/// The words of a line, comments, line numbers and blocks such as `%`
/// left out.
pub(crate) fn words(raw: &str) -> Result<Vec<(char, String)>, String> {
    let mut text = String::new();
    let mut depth = 0_u32;
    for c in raw.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ';' if depth == 0 => break,
            _ if depth == 0 => text.push(c),
            _ => {}
        }
    }
    let text = text.trim();
    if text.is_empty() || text == "%" || text.starts_with('O') {
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut chars = text.chars().filter(|c| !c.is_whitespace()).peekable();
    while let Some(letter) = chars.next() {
        if !letter.is_ascii_alphabetic() {
            return Err(format!("unexpected {letter:?}"));
        }
        let mut value = String::new();
        while let Some(c) = chars.peek() {
            if c.is_ascii_digit() || *c == '.' || *c == '-' || *c == '+' {
                value.push(*c);
                chars.next();
            } else {
                break;
            }
        }
        if value.is_empty() {
            return Err(format!("{letter} has no value"));
        }
        out.push((letter.to_ascii_uppercase(), value));
    }
    Ok(out.into_iter().filter(|(l, _)| *l != 'N').collect())
}

fn number(value: &str) -> Result<f64, String> {
    value
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| format!("{value:?} is not a number"))
}

impl Reader {
    fn scale(&self) -> f64 {
        if self.metric { 1.0 } else { 25.4 }
    }

    fn line(&mut self, raw: &str) -> Result<(), String> {
        // Nothing after the program end runs.
        if self.ended {
            return Ok(());
        }
        if let Some((before, after)) = &self.prompt
            && let Some(tool) = raw
                .trim()
                .strip_prefix(before.as_str())
                .and_then(|rest| rest.strip_suffix(after.as_str()))
                .and_then(|n| n.parse::<u32>().ok())
        {
            if self.asked.replace(tool).is_some() {
                return Err(String::from(
                    "a request to load a tool with no M0 after the one before",
                ));
            }
            return Ok(());
        }
        let words = words(raw)?;
        if words.is_empty() {
            return Ok(());
        }
        if let Some(number) = self.asked.take() {
            // Only an M0 by itself waits for the operator before anything
            // else happens.
            if !matches!(words.as_slice(), [('M', value)] if number_is(value, 0.0)) {
                return Err(String::from("a request to load a tool with no M0 after it"));
            }
            self.finish_cycle();
            self.tool = true;
            self.tool_number = number;
            self.steps.push(Step::Event(Event::ToolChange {
                number,
                description: String::new(),
            }));
            return Ok(());
        }
        let tcp_on = words
            .iter()
            .any(|(l, v)| *l == 'G' && matches!(trim_code(v), "43.4" | "234"));
        if tcp_on {
            self.finish_cycle();
            self.lean = Some((0.0, 0.0));
            return Ok(());
        }
        if self.lean.is_some() && words.iter().any(|(l, v)| *l == 'G' && trim_code(v) == "49") {
            self.lean = None;
            self.steps.push(Step::Event(Event::ToolAxisOff));
            self.at = [None; 3];
            self.mode = Mode::None;
            return Ok(());
        }
        // Under tool centre point control A and C are coordinates.
        let mut words = words;
        if let Some((mut a, mut c)) = self.lean
            && words.iter().any(|(l, _)| matches!(l, 'A' | 'C'))
        {
            for (letter, value) in &words {
                match letter {
                    'A' => a = number(value)?,
                    'C' => c = number(value)?,
                    _ => {}
                }
            }
            words.retain(|(l, _)| !matches!(l, 'A' | 'C'));
            self.lean = Some((a, c));
            self.steps.push(Step::Event(Event::ToolAxis {
                direction: cndt_geom::trig::table_direction(a, c),
            }));
        }
        if words
            .iter()
            .any(|(letter, value)| *letter == 'G' && trim_code(value) == "65")
        {
            return self.macro_call(&words);
        }
        let mut axes: [Option<f64>; 3] = [None; 3];
        let (mut i, mut j) = (None, None);
        let (mut r, mut q, mut k, mut d) = (None, None, None, None);
        let mut f = None;
        let mut s = None;
        let mut t = None;
        let mut rotary = None;
        let mut gs = Vec::new();
        let mut ms = Vec::new();
        for (letter, value) in &words {
            let v = || number(value);
            match letter {
                'G' => gs.push(value.clone()),
                'M' => ms.push(v()?),
                'X' => axes[0] = Some(v()? * self.scale()),
                'Y' => axes[1] = Some(v()? * self.scale()),
                'Z' => axes[2] = Some(v()? * self.scale()),
                'I' => i = Some(v()? * self.scale()),
                'J' => j = Some(v()? * self.scale()),
                'R' => r = Some(v()? * self.scale()),
                'Q' => q = Some(v()? * self.scale()),
                'K' => k = Some(v()? * self.scale()),
                'F' => f = Some(v()? * self.scale()),
                'S' => s = Some(v()?),
                'T' => t = Some(v()?),
                // H (length offset) and P (dwell) change no position.
                'H' | 'P' => {
                    v()?;
                }
                'D' => d = Some(v()?),
                'A' if self.wrapped => axes[1] = Some(v()?),
                'A' | 'B' | 'C' => rotary = Some((*letter, v()?)),
                other => return Err(format!("unknown word {other}")),
            }
        }
        let g = |code: &str| gs.iter().any(|x| trim_code(x) == code);
        // Machine coordinates, homing and incremental returns: the tool
        // goes to a safe place and its position is unknown.
        if g("53") || g("28") || g("30") {
            self.finish_cycle();
            if !matches!(self.steps.last(), Some(Step::Event(Event::Home))) {
                self.steps.push(Step::Event(Event::Home));
            }
            self.at = [None; 3];
            self.mode = Mode::None;
            return self.spindle_and_coolant(&ms, s);
        }
        for code in &gs {
            match trim_code(code) {
                // Plane, cutter and length compensation, feed mode, path
                // blending (LinuxCNC G64 P), cancel, return and absolute:
                // none moves the tool.
                "93" => {
                    self.wrapped = true;
                    self.steps.push(Step::Event(Event::WrapOn { radius: 1.0 }));
                }
                "94" if self.wrapped => {
                    self.wrapped = false;
                    self.steps.push(Step::Event(Event::WrapOff));
                }
                // G91.1 sets arc centres relative to the start, which is
                // how they are written and read.
                "17" | "49" | "94" | "43" | "80" | "98" | "90" | "91.1" | "64" | "61" => {}
                "40" => {
                    if std::mem::take(&mut self.compensated) {
                        self.finish_cycle();
                        self.steps.push(Step::Event(Event::CompensationOff));
                    }
                }
                // Switched on below, once any tool change of this line is read.
                "41" | "42" => {}
                code @ ("0" | "1" | "2" | "3") => {
                    self.finish_cycle();
                    self.mode = match code {
                        "0" => Mode::Rapid,
                        "1" => Mode::Linear,
                        "2" => Mode::Arc(ArcDirection::Clockwise),
                        _ => Mode::Arc(ArcDirection::CounterClockwise),
                    };
                }
                // G70 and G71 are the Siemens words for G20 and G21; G700
                // and G710 are theirs for feeds as well.
                "20" | "70" | "700" => self.metric = false,
                "21" | "71" | "710" => self.metric = true,
                "91" => {
                    // Only a bare G91 before a G90 is harmless; any move in
                    // it is refused below.
                    if axes.iter().any(Option::is_some) {
                        return Err(String::from("incremental moves are not read back"));
                    }
                }
                "99" => return Err(String::from("G99 returns are not read back")),
                "4" => {}
                code @ ("54" | "55" | "56" | "57" | "58" | "59") => {
                    self.finish_cycle();
                    let offset = code.parse::<u8>().map_err(|e| e.to_string())? - 53;
                    if self.work_offset.is_none() {
                        self.work_offset = Some(offset);
                    } else {
                        self.steps.push(Step::Event(Event::WorkOffset { offset }));
                    }
                    self.at = [None; 3];
                }
                code @ ("81" | "82" | "83" | "84" | "84.2" | "85" | "74" | "73") => {
                    self.finish_cycle();
                    self.mode = Mode::Cycle;
                    self.cycle = Some((
                        code.to_owned(),
                        Cycle {
                            kind: CycleKind::Drill,
                            holes: Vec::new(),
                            clearance: 0.0,
                            bottom: 0.0,
                            feed: 0.0,
                        },
                    ));
                }
                "33.1" => {}
                other => return Err(format!("unknown code G{other}")),
            }
        }
        if g("80") {
            self.finish_cycle();
            self.mode = Mode::None;
        }
        if let Some(t) = t {
            if !ms.iter().any(|m| (*m - 6.0).abs() < 1e-9) {
                return Err(String::from("a tool number without M6 is not read back"));
            }
            self.finish_cycle();
            self.tool = true;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            {
                self.tool_number = t as u32;
            }
            self.steps.push(Step::Event(Event::ToolChange {
                number: self.tool_number,
                description: String::new(),
            }));
        }
        // With G4 alone, F is a Siemens dwell time, not a feed.
        if let Some(feed) = f
            && !(g("4") && axes.iter().all(Option::is_none))
        {
            // Inverse time counts moves a minute: no length to scale.
            self.feed = Some(if self.wrapped {
                feed / self.scale()
            } else {
                feed
            });
        }
        if let Some(rpm) = s {
            self.rpm = Some(rpm);
        }
        if let Some((axis, angle)) = rotary {
            self.finish_cycle();
            if axes.iter().any(Option::is_some) {
                return Err(String::from("a table turn with a move is not read back"));
            }
            self.steps.push(Step::Event(Event::Index {
                axis: axis.to_string(),
                angle,
            }));
            return self.spindle_and_coolant(&ms, None);
        }
        // M codes before the motion of the same line: spindle and coolant
        // start before a move written with them.
        self.spindle_and_coolant(&ms, s)?;

        let side = match (g("41"), g("42")) {
            (true, true) => return Err(String::from("G41 and G42 in one block")),
            (true, false) => Some(CompSide::Left),
            (false, true) => Some(CompSide::Right),
            (false, false) => None,
        };
        if let Some(side) = side {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let register = d.map_or(self.tool_number, |d| d as u32);
            self.finish_cycle();
            self.compensated = true;
            self.steps
                .push(Step::Event(Event::CompensationOn { side, register }));
        }
        let cuts = g("33.1")
            || (axes.iter().any(Option::is_some)
                && matches!(self.mode, Mode::Linear | Mode::Arc(_) | Mode::Cycle));
        if cuts && !self.tool {
            return Err(String::from(
                "a cut before any tool number; this post's tool changes cannot be read back",
            ));
        }
        if g("33.1") {
            return self.tap_move(axes, k);
        }
        if axes.iter().any(Option::is_some) {
            match self.mode {
                Mode::None => return Err(String::from("a move with no motion mode")),
                Mode::Rapid => {
                    let to = self.target(axes, true)?;
                    self.steps.push(Step::Move(Move::Rapid { to }));
                }
                Mode::Linear => {
                    let to = self.target(axes, false)?;
                    let feed = self.feed.ok_or("a feed move with no feed rate")?;
                    self.steps.push(Step::Move(Move::Linear { to, feed }));
                }
                Mode::Arc(direction) => {
                    if r.is_some() {
                        return Err(String::from("arcs given by radius are not read back"));
                    }
                    let from = self.known()?;
                    let to = self.target(axes, false)?;
                    let center =
                        Point3::new(from.x + i.unwrap_or(0.0), from.y + j.unwrap_or(0.0), from.z);
                    let feed = self.feed.ok_or("an arc with no feed rate")?;
                    self.steps.push(Step::Move(Move::Arc {
                        to,
                        center,
                        direction,
                        feed,
                    }));
                }
                Mode::Cycle => self.hole(axes, r, q)?,
            }
        }
        Ok(())
    }

    /// A probing macro call (decision 0071); any other macro is not read.
    fn macro_call(&mut self, words: &[(char, String)]) -> Result<(), String> {
        let find = |letter: char| -> Result<Option<f64>, String> {
            words
                .iter()
                .find(|(l, _)| *l == letter)
                .map(|(_, v)| number(v))
                .transpose()
        };
        let unknown = words
            .iter()
            .any(|(l, _)| !matches!(l, 'G' | 'P' | 'X' | 'Y' | 'Z' | 'D' | 'S' | 'H' | 'F'));
        if unknown {
            return Err(String::from(
                "a macro call with words that are not read back",
            ));
        }
        let scale = self.scale();
        let length =
            |letter: char| -> Result<Option<f64>, String> { Ok(find(letter)?.map(|v| v * scale)) };
        let program = find('P')?.ok_or("a macro call with no program number")?;
        self.finish_cycle();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        match program.round() as u32 {
            9832 => self.steps.push(Step::Event(Event::ProbeOn)),
            9833 => self.steps.push(Step::Event(Event::ProbeOff)),
            9810 => {
                let axes = [length('X')?, length('Y')?, length('Z')?];
                let to = self.target(axes, false)?;
                let feed = length('F')?.ok_or("a protected move with no feed rate")?;
                self.steps.push(Step::Move(Move::Linear { to, feed }));
            }
            code @ (9811 | 9814) => {
                let feature = if code == 9814 {
                    ProbeFeature::Bore {
                        diameter: length('D')?.ok_or("a bore with no diameter")?,
                    }
                } else {
                    match (length('X')?, length('Y')?, length('Z')?) {
                        (Some(at), None, None) => ProbeFeature::SurfaceX { at },
                        (None, Some(at), None) => ProbeFeature::SurfaceY { at },
                        (None, None, Some(at)) => ProbeFeature::SurfaceZ { at },
                        _ => return Err(String::from("a surface is measured along one axis")),
                    }
                };
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let action = match (find('S')?, length('H')?) {
                    (Some(offset), None) => ProbeAction::SetOffset {
                        offset: offset as u8,
                    },
                    (None, Some(tolerance)) => ProbeAction::Check { tolerance },
                    _ => {
                        return Err(String::from(
                            "a measurement must set an offset or check a tolerance",
                        ));
                    }
                };
                self.steps.push(Step::Event(Event::Probe {
                    feature,
                    action,
                    touch: Vec::new(),
                }));
            }
            other => return Err(format!("unknown macro P{other}")),
        }
        // The control's motion mode after a macro is not assumed.
        self.mode = Mode::None;
        Ok(())
    }

    fn spindle_and_coolant(&mut self, ms: &[f64], s: Option<f64>) -> Result<(), String> {
        for m in ms {
            #[allow(clippy::cast_possible_truncation)]
            let code = (m * 10.0).round() as i64;
            let event = match code {
                30 | 40 => {
                    let rpm = s.or(self.rpm).ok_or("the spindle starts with no speed")?;
                    self.rpm = Some(rpm);
                    Some(Event::SpindleOn {
                        rpm,
                        direction: if code == 30 {
                            SpindleDirection::Clockwise
                        } else {
                            SpindleDirection::CounterClockwise
                        },
                    })
                }
                50 => Some(Event::SpindleOff),
                70 => Some(Event::Coolant {
                    mode: Coolant::Mist,
                }),
                80 => Some(Event::Coolant {
                    mode: Coolant::Flood,
                }),
                90 => Some(Event::Coolant { mode: Coolant::Off }),
                0 => Some(Event::ProgramStop { optional: false }),
                10 => Some(Event::ProgramStop { optional: true }),
                // Tool change (with its T word) and rigid tap mode.
                60 | 290 => None,
                // Program end.
                20 | 300 => {
                    self.ended = true;
                    None
                }
                other => return Err(format!("unknown code M{}", other as f64 / 10.0)),
            };
            if let Some(event) = event {
                self.finish_cycle();
                self.steps.push(Step::Event(event));
            }
        }
        Ok(())
    }

    /// The point a move goes to; a rapid may start from an unknown height,
    /// which is then taken as far above everything.
    fn target(&mut self, axes: [Option<f64>; 3], rapid: bool) -> Result<Point3, String> {
        let mut out = [0.0; 3];
        for axis in 0..3 {
            out[axis] = match (axes[axis], self.at[axis]) {
                (Some(v), _) | (None, Some(v)) => v,
                (None, None) if rapid && axis == 2 => UNKNOWN_HEIGHT,
                (None, None) => {
                    return Err(format!(
                        "{} is unknown here; a move must set it first",
                        ["X", "Y", "Z"][axis]
                    ));
                }
            };
        }
        // Once moved, an axis given is known; an unknown Z stays unknown
        // until set, so the next rapid down starts from above.
        for axis in 0..3 {
            if axes[axis].is_some() || self.at[axis].is_some() {
                self.at[axis] = Some(out[axis]);
            }
        }
        Ok(Point3::new(out[0], out[1], out[2]))
    }

    fn known(&self) -> Result<Point3, String> {
        match self.at {
            [Some(x), Some(y), Some(z)] => Ok(Point3::new(x, y, z)),
            _ => Err(String::from("the position is unknown here")),
        }
    }

    fn hole(
        &mut self,
        axes: [Option<f64>; 3],
        r: Option<f64>,
        q: Option<f64>,
    ) -> Result<(), String> {
        let start = self.known()?;
        let Some((code, cycle)) = self.cycle.as_mut() else {
            return Err(String::from("a hole with no cycle"));
        };
        if cycle.holes.is_empty() {
            cycle.bottom = axes[2].ok_or("a cycle with no depth")?;
            cycle.clearance = r.ok_or("a cycle with no R plane")?;
            cycle.feed = self.feed.ok_or("a cycle with no feed rate")?;
            if let Some(q) = q {
                self.peck = Some(q);
            }
            cycle.kind = match code.as_str() {
                "81" | "82" => CycleKind::Drill,
                "83" | "73" => CycleKind::Peck {
                    step: self.peck.ok_or("a peck cycle with no Q")?,
                },
                "84" | "84.2" | "74" => CycleKind::Tap {
                    pitch: cycle.feed / self.rpm.ok_or("a tap cycle with no spindle speed")?,
                },
                _ => CycleKind::Ream,
            };
        } else if axes[2].is_some() || r.is_some() {
            return Err(String::from("a cycle that changes depth between holes"));
        }
        let x = axes[0].unwrap_or(start.x);
        let y = axes[1].unwrap_or(start.y);
        cycle.holes.push(Point3::new(x, y, 0.0));
        // The tool ends over the hole, back at the starting height (G98).
        self.at = [Some(x), Some(y), Some(start.z)];
        Ok(())
    }

    /// A spindle-synchronised tap (G33.1): in to the depth and back out to
    /// where it started, which is a one-hole tapping cycle from there.
    fn tap_move(&mut self, axes: [Option<f64>; 3], k: Option<f64>) -> Result<(), String> {
        let from = self.known()?;
        if axes[0].is_some() || axes[1].is_some() {
            return Err(String::from("a synchronised tap that moves sideways"));
        }
        let bottom = axes[2].ok_or("a synchronised tap with no depth")?;
        let pitch = k.ok_or("a synchronised tap with no pitch")?;
        let rpm = self.rpm.ok_or("a synchronised tap with no spindle speed")?;
        self.finish_cycle();
        self.steps.push(Step::Move(Move::Cycle(Cycle {
            kind: CycleKind::Tap { pitch },
            holes: vec![Point3::new(from.x, from.y, 0.0)],
            clearance: from.z,
            bottom,
            feed: pitch * rpm,
        })));
        Ok(())
    }

    /// Ends the cycle being collected, keeping it if it has holes.
    fn finish_cycle(&mut self) {
        if let Some((_, cycle)) = self.cycle.take()
            && !cycle.holes.is_empty()
        {
            self.steps.push(Step::Move(Move::Cycle(cycle)));
        }
    }
}

/// `G0` and `G00` are the same code.
fn trim_code(code: &str) -> &str {
    let trimmed = code.trim_start_matches('0');
    if trimmed.is_empty() || trimmed.starts_with('.') {
        "0"
    } else {
        trimmed
    }
}
