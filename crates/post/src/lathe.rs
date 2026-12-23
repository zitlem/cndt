// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lathe posts and their read-back (decision 0073). X is written as a
//! diameter. Feeds are per minute at a fixed spindle speed (`G97 G98`),
//! except threads, which are geared to the spindle.

use cndt_cam_core::{Coolant, Event, Move, Operation, Program, SpindleDirection, Step};
use cndt_geom::Point3;
use serde::Deserialize;

use crate::{Format, PostError, PostInfo, fill, number, placeholders};

/// A lathe post, as read from TOML.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatheDefinition {
    /// Identity and verification status.
    pub post: PostInfo,
    /// Number and line formatting.
    pub format: Format,
    /// The frame of every program.
    pub program: LathePrograms,
    /// The codes.
    pub codes: LatheCodes,
    /// Live tooling. A post without it refuses programs that need it.
    #[serde(default)]
    pub live: Option<LiveCodes>,
}

/// Lines at the start and end.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LathePrograms {
    /// An optional first line, without a block number.
    #[serde(default)]
    pub first_line: Option<String>,
    /// One must be exactly `{header}`; may use `{work_offset}`.
    pub start: Vec<String>,
    /// Lines at the end.
    pub end: Vec<String>,
}

/// The codes for each kind of step.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatheCodes {
    /// Such as `G0`.
    pub rapid: String,
    /// Such as `G1`.
    pub linear: String,
    /// A threading move, such as `G32`.
    pub thread: String,
    /// `{rpm}`.
    pub spindle_cw: String,
    /// Stops it.
    pub spindle_off: String,
    /// Coolant.
    pub coolant_flood: String,
    /// Coolant off.
    pub coolant_off: String,
    /// `{turret}` is the station and offset, such as `0101`.
    pub tool_change: Vec<String>,
    /// Takes the tool clear, such as `G28 U0. W0.`.
    pub home: Vec<String>,
}

/// Codes for a C axis and a live tool.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LiveCodes {
    /// Engages the C axis.
    pub engage: Vec<String>,
    /// `{angle}`.
    pub angle: String,
    /// Releases it.
    pub release: Vec<String>,
    /// Starts the live tool: `{rpm}`.
    pub on: String,
    /// Stops it.
    pub off: String,
}

/// A loaded lathe post.
#[derive(Debug, Clone)]
pub struct LathePost {
    definition: LatheDefinition,
}

impl LathePost {
    /// Loads and checks a lathe post.
    ///
    /// # Errors
    ///
    /// [`PostError::InvalidDefinition`] for bad TOML, a template with an
    /// unknown placeholder, or no `{header}` line.
    pub fn from_toml(text: &str) -> Result<Self, PostError> {
        let bad = PostError::InvalidDefinition;
        let definition: LatheDefinition = toml::from_str(text).map_err(|e| bad(e.to_string()))?;
        if !definition.program.start.iter().any(|l| l == "{header}") {
            return Err(bad(String::from(
                "program.start must contain a line \"{header}\"",
            )));
        }
        let c = &definition.codes;
        let mut checks: Vec<(&str, &[&str])> = vec![(&c.spindle_cw, &["rpm"])];
        checks.extend(c.tool_change.iter().map(|l| (l.as_str(), &["turret"][..])));
        if let Some(live) = &definition.live {
            checks.push((&live.angle, &["angle"]));
            checks.push((&live.on, &["rpm"]));
        }
        for (template, allowed) in checks {
            for key in placeholders(template).map_err(bad)? {
                if !allowed.contains(&key.as_str()) {
                    return Err(bad(format!("{template:?} may not use {{{key}}}")));
                }
            }
        }
        Ok(Self { definition })
    }

    /// The definition.
    #[must_use]
    pub const fn definition(&self) -> &LatheDefinition {
        &self.definition
    }

    /// Writes a lathe program. Its X is the radius; the G-code's is the
    /// diameter.
    ///
    /// # Errors
    ///
    /// An unsafe program, or a step this post cannot write.
    pub fn run(
        &self,
        program: &Program,
        app_version: &str,
        notes: &[String],
    ) -> Result<String, PostError> {
        program.validate().map_err(PostError::Toolpath)?;
        let def = &self.definition;
        let format = &def.format;
        let unsupported = |why: &str| PostError::Unsupported(why.to_owned());
        let value = |v: f64| {
            number(
                v,
                format.decimals,
                format.trim_zeros,
                format.keep_decimal_point,
            )
        };
        let comment = |text: &str| {
            let style = &format.comment;
            let clean: String = text
                .chars()
                .filter(|c| !style.open.contains(*c) && !style.close.contains(*c))
                .map(|c| {
                    if c.is_ascii() && !c.is_ascii_control() {
                        c
                    } else {
                        ' '
                    }
                })
                .collect();
            let clean = if style.uppercase {
                clean.to_uppercase()
            } else {
                clean
            };
            format!("{}{clean}{}", style.open, style.close)
        };
        let mut lines: Vec<String> = Vec::new();
        let mut next = format.line_numbers.map(|n| n.start);
        let mut block = |lines: &mut Vec<String>, text: &str| match (next, format.line_numbers) {
            (Some(n), Some(numbering)) => {
                lines.push(format!("N{n} {text}"));
                next = Some(n + numbering.step);
            }
            _ => lines.push(text.to_owned()),
        };
        if format.percent_wrapped {
            lines.push(String::from("%"));
        }
        let program_number = format!(
            "{:0width$}",
            program.number,
            width = format.program_number_digits
        );
        let work_offset = format!("G{}", 53 + u32::from(program.work_offset));
        let start_values = [
            ("program_number", program_number.as_str()),
            ("work_offset", work_offset.as_str()),
        ];
        if let Some(line) = &def.program.first_line {
            lines.push(fill(line, &start_values));
        }
        for line in &def.program.start {
            if line == "{header}" {
                lines.push(comment(&program.name));
                lines.push(comment(&format!("CNDT {app_version}")));
                lines.push(comment(&format!(
                    "POST {} {}{}",
                    def.post.id,
                    def.post.version,
                    if def.post.verified { "" } else { " UNVERIFIED" }
                )));
                if !def.post.verified {
                    lines.push(comment(
                        "UNVERIFIED POST - PROVE OUT CAREFULLY BEFORE RUNNING",
                    ));
                }
                if app_version.starts_with("0.") {
                    lines.push(comment("PREVIEW BUILD - NOT FOR PRODUCTION"));
                }
                lines.push(comment(
                    "X IS A DIAMETER. CHECK TOOL OFFSETS, NOSE SIDES AND THE CHUCK",
                ));
                for note in notes {
                    lines.push(comment(note));
                }
            } else {
                block(&mut lines, &fill(line, &start_values));
            }
        }
        // The modal state: motion code, X, Z and feed as last written.
        let mut motion: Option<String> = None;
        let mut axes: [Option<String>; 2] = [None, None];
        let mut feed: Option<String> = None;
        let mut thread: Option<f64> = None;
        let mut engaged = false;
        for operation in &program.operations {
            lines.push(comment(&operation.name));
            for step in &operation.steps {
                match step {
                    Step::Move(Move::Rapid { to } | Move::Linear { to, .. }) => {
                        let rapid = matches!(step, Step::Move(Move::Rapid { .. }));
                        let (code, rate) = match (step, thread) {
                            (_, Some(pitch)) if !rapid => (&def.codes.thread, Some(pitch)),
                            (Step::Move(Move::Linear { feed, .. }), _) => {
                                (&def.codes.linear, Some(*feed))
                            }
                            _ => (&def.codes.rapid, None),
                        };
                        let new = [value(to.x * 2.0), value(to.z)];
                        let mut words = Vec::new();
                        for (i, letter) in ["X", "Z"].iter().enumerate() {
                            if axes[i].as_ref() != Some(&new[i]) {
                                words.push(format!("{letter}{}", new[i]));
                                axes[i] = Some(new[i].clone());
                            }
                        }
                        if words.is_empty() {
                            continue;
                        }
                        if motion.as_ref() != Some(code) || thread.is_some() {
                            words.insert(0, code.clone());
                            motion = Some(code.clone());
                        }
                        if let Some(rate) = rate {
                            let text = if thread.is_some() {
                                number(rate, 4, true, format.keep_decimal_point)
                            } else {
                                number(
                                    rate,
                                    format.feed_decimals,
                                    format.trim_zeros,
                                    format.keep_decimal_point,
                                )
                            };
                            if feed.as_ref() != Some(&text) || thread.is_some() {
                                words.push(format!("F{text}"));
                                // A thread's F is a pitch: the next feed
                                // must be written again.
                                feed = thread.is_none().then_some(text);
                            }
                        }
                        block(&mut lines, &words.join(" "));
                    }
                    Step::Move(_) => {
                        return Err(unsupported("arcs and cycles are not written for a lathe"));
                    }
                    Step::Event(event) => {
                        let live = || {
                            def.live
                                .as_ref()
                                .ok_or_else(|| unsupported("this lathe post has no live tooling"))
                        };
                        match event {
                            Event::Home => {
                                if engaged {
                                    for line in &live()?.release {
                                        block(&mut lines, line);
                                    }
                                    engaged = false;
                                }
                                for line in &def.codes.home {
                                    block(&mut lines, line);
                                }
                                (motion, axes, feed) = (None, [None, None], None);
                            }
                            Event::ToolChange {
                                number: tool,
                                description,
                            } => {
                                if *tool == 0 || *tool > 99 {
                                    return Err(unsupported("turret stations are 1 to 99"));
                                }
                                lines.push(comment(&format!("T{tool} {description}")));
                                let turret = format!("{tool:02}{tool:02}");
                                for line in &def.codes.tool_change {
                                    block(&mut lines, &fill(line, &[("turret", &turret)]));
                                }
                                (motion, axes, feed) = (None, [None, None], None);
                            }
                            Event::SpindleOn { rpm, direction } => {
                                if *direction != SpindleDirection::Clockwise {
                                    return Err(unsupported("only M3 turning is written"));
                                }
                                let rpm = number(*rpm, 0, true, false);
                                block(&mut lines, &fill(&def.codes.spindle_cw, &[("rpm", &rpm)]));
                            }
                            Event::SpindleOff => block(&mut lines, &def.codes.spindle_off),
                            Event::Coolant { mode } => block(
                                &mut lines,
                                if *mode == Coolant::Off {
                                    &def.codes.coolant_off
                                } else {
                                    &def.codes.coolant_flood
                                },
                            ),
                            Event::ThreadOn { pitch } => thread = Some(*pitch),
                            Event::ThreadOff => {
                                thread = None;
                                motion = None;
                            }
                            Event::CAxis { angle } => {
                                let live = live()?;
                                if !engaged {
                                    for line in &live.engage {
                                        block(&mut lines, line);
                                    }
                                    engaged = true;
                                }
                                let angle = number(*angle, 3, true, true);
                                block(&mut lines, &fill(&live.angle, &[("angle", &angle)]));
                                motion = None;
                            }
                            Event::LiveSpindle { rpm } => {
                                let live = live()?;
                                if *rpm > 0.0 {
                                    let rpm = number(*rpm, 0, true, false);
                                    block(&mut lines, &fill(&live.on, &[("rpm", &rpm)]));
                                } else {
                                    block(&mut lines, &live.off);
                                }
                            }
                            Event::Comment { text } => lines.push(comment(text)),
                            _ => return Err(unsupported("a milling step in a lathe program")),
                        }
                    }
                }
            }
        }
        if let Some(live) = def.live.as_ref().filter(|_| engaged) {
            for line in &live.release {
                block(&mut lines, line);
            }
        }
        for line in &def.program.end {
            block(&mut lines, line);
        }
        if format.percent_wrapped {
            lines.push(String::from("%"));
        }
        let mut out = lines.join("\n");
        out.push('\n');
        Ok(out)
    }

    /// Reads back G-code this post wrote, X halved to the radius again.
    ///
    /// # Errors
    ///
    /// The first line that cannot be read, with why.
    pub fn read_back(&self, gcode: &str) -> Result<Program, crate::ReadError> {
        let mut steps = Vec::new();
        let mut work_offset = None;
        let mut at: [Option<f64>; 2] = [None, None];
        let mut mode: Option<&'static str> = None;
        let (mut feed, mut rpm) = (None, None);
        let mut ended = false;
        for (index, raw) in gcode.lines().enumerate() {
            if ended {
                break;
            }
            let line = index + 1;
            let fail = |reason: String| crate::ReadError { line, reason };
            let words = crate::readback::words(raw).map_err(fail)?;
            if words.is_empty() {
                continue;
            }
            let mut gs = Vec::new();
            let mut ms = Vec::new();
            let (mut x, mut z, mut c, mut p, mut f) = (None, None, None, None, None);
            let (mut u, mut w) = (None, None);
            for (letter, text) in &words {
                let value = || {
                    text.parse::<f64>()
                        .map_err(|_| fail(format!("{text:?} is not a number")))
                };
                match letter {
                    'G' => gs.push(text.trim_start_matches('0').to_owned()),
                    'M' => ms.push(value()?.round() as u32),
                    'X' => x = Some(value()? / 2.0),
                    'Z' => z = Some(value()?),
                    'U' => u = Some(value()?),
                    'W' => w = Some(value()?),
                    'C' => c = Some(value()?),
                    'P' => p = Some(value()?),
                    'F' => f = Some(value()?),
                    'S' => rpm = Some(value()?),
                    'T' => {
                        let station = text
                            .get(..text.len().saturating_sub(2))
                            .and_then(|s| s.parse::<u32>().ok())
                            .ok_or_else(|| fail(format!("T{text} is not a turret word")))?;
                        steps.push(Step::Event(Event::ToolChange {
                            number: station,
                            description: String::new(),
                        }));
                    }
                    other => return Err(fail(format!("unknown word {other}"))),
                }
            }
            let mut home = false;
            for g in &gs {
                match g.as_str() {
                    "" => mode = Some("rapid"),
                    "1" => mode = Some("linear"),
                    "32" => mode = Some("thread"),
                    "28" => home = true,
                    "18" | "21" | "40" | "97" | "98" => {}
                    "54" | "55" | "56" | "57" | "58" | "59" => {
                        let offset = g.parse::<u8>().unwrap_or(54) - 53;
                        if work_offset.replace(offset).is_some() {
                            return Err(fail(String::from("a second work offset")));
                        }
                    }
                    other => return Err(fail(format!("unknown code G{other}"))),
                }
            }
            if home {
                if u != Some(0.0) || w != Some(0.0) {
                    return Err(fail(String::from("G28 must be incremental: U0 W0")));
                }
                steps.push(Step::Event(Event::Home));
                at = [None, None];
                mode = None;
                continue;
            }
            if u.is_some() || w.is_some() {
                return Err(fail(String::from("incremental moves are not read back")));
            }
            for m in ms {
                let event = match m {
                    3 => Some(Event::SpindleOn {
                        rpm: rpm.ok_or_else(|| fail(String::from("M3 with no speed")))?,
                        direction: SpindleDirection::Clockwise,
                    }),
                    5 => Some(Event::SpindleOff),
                    8 => Some(Event::Coolant {
                        mode: Coolant::Flood,
                    }),
                    9 => Some(Event::Coolant { mode: Coolant::Off }),
                    133 => Some(Event::LiveSpindle {
                        rpm: p.ok_or_else(|| fail(String::from("M133 with no speed")))?,
                    }),
                    135 => Some(Event::LiveSpindle { rpm: 0.0 }),
                    154 | 155 => None,
                    30 => {
                        ended = true;
                        None
                    }
                    other => return Err(fail(format!("unknown code M{other}"))),
                };
                steps.extend(event.map(Step::Event));
            }
            if let Some(angle) = c {
                steps.push(Step::Event(Event::CAxis { angle }));
                mode = None;
            }
            if let Some(f) = f {
                feed = Some(f);
            }
            if x.is_none() && z.is_none() {
                continue;
            }
            let target = [x.or(at[0]), z.or(at[1])];
            let [Some(tx), Some(tz)] = target else {
                return Err(fail(String::from("the position is not fully known")));
            };
            at = target;
            let to = Point3::new(tx, 0.0, tz);
            let rate = || feed.ok_or_else(|| fail(String::from("a feed move with no feed")));
            match mode {
                Some("rapid") => steps.push(Step::Move(Move::Rapid { to })),
                Some("linear") => steps.push(Step::Move(Move::Linear { to, feed: rate()? })),
                Some("thread") => {
                    let pitch = f.ok_or_else(|| fail(String::from("a thread with no pitch")))?;
                    let speed = rpm.ok_or_else(|| fail(String::from("a thread with no speed")))?;
                    steps.push(Step::Event(Event::ThreadOn { pitch }));
                    steps.push(Step::Move(Move::Linear {
                        to,
                        feed: pitch * speed,
                    }));
                    steps.push(Step::Event(Event::ThreadOff));
                    // The F was a pitch, not a feed.
                    feed = None;
                }
                _ => return Err(fail(String::from("a move with no motion code"))),
            }
        }
        Ok(Program {
            name: String::from("read back"),
            number: 0,
            work_offset: work_offset.unwrap_or(1),
            operations: vec![Operation {
                name: String::from("read back"),
                steps,
            }],
        })
    }

    /// `None` when `gcode` reads back as `planned`: the same moves to the
    /// same places at the same feeds, with the same tools, speeds and events
    /// between them. Otherwise what differs first.
    #[must_use]
    pub fn differs(&self, planned: &Program, gcode: &str) -> Option<String> {
        let back = match self.read_back(gcode) {
            Ok(back) => back,
            Err(e) => return Some(format!("the posted G-code cannot be read back: {e}")),
        };
        if planned.work_offset != back.work_offset {
            return Some(String::from("the posted G-code uses another work offset"));
        }
        let (a, b) = (canonical(planned), canonical(&back));
        let same = |p: &Item, q: &Item| {
            p.0 == q.0 && p.1.iter().zip(&q.1).all(|(x, y)| (x - y).abs() <= 0.002)
        };
        let first = a.iter().zip(&b).position(|(p, q)| !same(p, q));
        match first {
            Some(i) => Some(format!(
                "the posted G-code differs from the plan at item {}: {:?} became {:?}. Do not \
                 run it.",
                i + 1,
                a.get(i),
                b.get(i)
            )),
            None if a.len() != b.len() => Some(format!(
                "the plan has {} steps and the posted G-code {}. Do not run it.",
                a.len(),
                b.len()
            )),
            None => None,
        }
    }
}

/// A step as its kind and numbers.
type Item = (&'static str, [f64; 3]);

/// What matters of a program: moves that move, and the events that change the
/// machine.
fn canonical(program: &Program) -> Vec<Item> {
    let mut out = Vec::new();
    let mut at: Option<(f64, f64)> = None;
    let mut engaged_thread: Option<f64> = None;
    // Saying again what is already so changes nothing: only changes count.
    let (mut spindle, mut coolant) = (0.0_f64, false);
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        match step {
            Step::Move(Move::Rapid { to } | Move::Linear { to, .. }) => {
                let here = ((to.x * 2000.0).round() / 2000.0, to.z);
                let still =
                    at.is_some_and(|p| (p.0 - here.0).abs() < 4e-4 && (p.1 - here.1).abs() < 4e-4);
                if still {
                    continue;
                }
                at = Some(here);
                match step {
                    Step::Move(Move::Linear { feed, .. }) => {
                        let rate = engaged_thread.unwrap_or_else(|| feed.round());
                        let kind = if engaged_thread.is_some() {
                            "thread"
                        } else {
                            "feed"
                        };
                        out.push((kind, [to.x, to.z, rate]));
                    }
                    _ => out.push(("rapid", [to.x, to.z, 0.0])),
                }
            }
            Step::Move(_) => out.push(("other", [0.0; 3])),
            Step::Event(event) => {
                let item = match *event {
                    Event::Home => {
                        at = None;
                        Some(("home", [0.0; 3]))
                    }
                    Event::ToolChange { number, .. } => {
                        // The turret stops the spindle.
                        spindle = 0.0;
                        at = None;
                        Some(("tool", [f64::from(number), 0.0, 0.0]))
                    }
                    Event::SpindleOn { rpm, .. } => {
                        let changed = (spindle - rpm.round()).abs() > 0.5;
                        spindle = rpm.round();
                        changed.then_some(("spindle", [spindle, 0.0, 0.0]))
                    }
                    Event::SpindleOff => {
                        let changed = spindle > 0.0;
                        spindle = 0.0;
                        changed.then_some(("stop", [0.0; 3]))
                    }
                    Event::Coolant { mode } => {
                        let on = mode != Coolant::Off;
                        let changed = on != coolant;
                        coolant = on;
                        changed.then_some(("coolant", [f64::from(u8::from(on)), 0.0, 0.0]))
                    }
                    Event::ThreadOn { pitch } => {
                        engaged_thread = Some(pitch);
                        None
                    }
                    Event::ThreadOff => {
                        engaged_thread = None;
                        None
                    }
                    Event::CAxis { angle } => Some(("c", [angle, 0.0, 0.0])),
                    Event::LiveSpindle { rpm } => Some(("live", [rpm.round(), 0.0, 0.0])),
                    Event::Comment { .. } => None,
                    _ => Some(("milling", [0.0; 3])),
                };
                out.extend(item);
            }
        }
    }
    out
}
