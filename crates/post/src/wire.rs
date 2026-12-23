// SPDX-License-Identifier: AGPL-3.0-or-later
//! Wire EDM posts and their read-back (decision 0074). X and Y are the
//! lower path; in a tapered cut U and V are the upper path's end, and an
//! arc's K and L its upper centre from the upper start.

use cndt_cam_core::{ArcDirection, Event, Move, Operation, Program, Step};
use cndt_geom::Point3;
use serde::Deserialize;

use crate::{Format, PostError, PostInfo, number};

/// A wire post, as read from TOML.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireDefinition {
    /// Identity and verification status.
    pub post: PostInfo,
    /// Number and line formatting.
    pub format: Format,
    /// The lines before the work offset.
    pub start: Vec<String>,
    /// The lines at the end.
    pub end: Vec<String>,
    /// The codes.
    pub codes: WireCodes,
}

/// The codes of a wire machine.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireCodes {
    /// Such as `G0`.
    pub rapid: String,
    /// Such as `G1`.
    pub linear: String,
    /// Such as `G2`.
    pub arc_cw: String,
    /// Such as `G3`.
    pub arc_ccw: String,
    /// Threads the wire, such as `M60`.
    pub thread: String,
    /// Cuts it, such as `M50`.
    pub cut: String,
    /// Waits for the operator, such as `M0`.
    pub stop: String,
}

/// A loaded wire post.
#[derive(Debug, Clone)]
pub struct WirePost {
    definition: WireDefinition,
}

/// A move or event, with the numbers that matter.
type Item = (&'static str, Vec<f64>);

fn canonical(program: &Program) -> Vec<Item> {
    let mut out = Vec::new();
    let mut upper: Option<(Point3, Option<Point3>)> = None;
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        let above = |upper: &mut Option<(Point3, Option<Point3>)>| {
            upper
                .take()
                .map(|(to, c)| {
                    let mut v = vec![to.x, to.y];
                    v.extend(c.into_iter().flat_map(|c| [c.x, c.y]));
                    v
                })
                .unwrap_or_default()
        };
        match step {
            Step::Move(Move::Rapid { to }) => out.push(("rapid", vec![to.x, to.y])),
            Step::Move(Move::Linear { to, .. }) => {
                let mut v = vec![to.x, to.y];
                v.extend(above(&mut upper));
                out.push(("line", v));
            }
            Step::Move(Move::Arc {
                to,
                center,
                direction,
                ..
            }) => {
                let mut v = vec![to.x, to.y, center.x, center.y];
                v.extend(above(&mut upper));
                let kind = match direction {
                    ArcDirection::Clockwise => "cw",
                    ArcDirection::CounterClockwise => "ccw",
                };
                out.push((kind, v));
            }
            Step::Move(_) => out.push(("other", Vec::new())),
            Step::Event(Event::WireUpper { to, center }) => upper = Some((*to, *center)),
            Step::Event(Event::WireThread) => out.push(("thread", Vec::new())),
            Step::Event(Event::WireCut) => out.push(("cut", Vec::new())),
            Step::Event(Event::ProgramStop { .. }) => out.push(("stop", Vec::new())),
            Step::Event(Event::Comment { .. }) => {}
            Step::Event(_) => out.push(("foreign", Vec::new())),
        }
    }
    out
}

impl WirePost {
    /// Loads a wire post.
    ///
    /// # Errors
    ///
    /// [`PostError::InvalidDefinition`] for bad TOML.
    pub fn from_toml(text: &str) -> Result<Self, PostError> {
        let definition =
            toml::from_str(text).map_err(|e| PostError::InvalidDefinition(e.to_string()))?;
        Ok(Self { definition })
    }

    /// Writes a wire program.
    ///
    /// # Errors
    ///
    /// An unsafe program, or a step a wire machine has no code for.
    pub fn run(
        &self,
        program: &Program,
        app_version: &str,
        notes: &[String],
    ) -> Result<String, PostError> {
        program.validate().map_err(PostError::Toolpath)?;
        let def = &self.definition;
        let format = &def.format;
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
        let mut lines = Vec::new();
        if format.percent_wrapped {
            lines.push(String::from("%"));
        }
        lines.push(comment(&program.name));
        lines.push(comment(&format!("CNDT {app_version}")));
        lines.push(comment(&format!(
            "POST {} {} {}",
            def.post.id,
            def.post.version,
            if def.post.verified { "" } else { "UNVERIFIED" }
        )));
        if !def.post.verified {
            lines.push(comment("UNVERIFIED POST - DRY RUN WITHOUT POWER FIRST"));
        }
        if app_version.starts_with("0.") {
            lines.push(comment("PREVIEW BUILD - NOT FOR PRODUCTION"));
        }
        for note in notes {
            lines.push(comment(note));
        }
        lines.extend(def.start.iter().cloned());
        lines.push(format!("G{}", 53 + u32::from(program.work_offset)));
        let mut at: Option<Point3> = None;
        let mut upper_at: Option<Point3> = None;
        let mut upper: Option<(Point3, Option<Point3>)> = None;
        for operation in &program.operations {
            lines.push(comment(&operation.name));
            for step in &operation.steps {
                match step {
                    Step::Move(motion) => {
                        let (code, to, centre) = match motion {
                            Move::Rapid { to } => (&def.codes.rapid, *to, None),
                            Move::Linear { to, .. } => (&def.codes.linear, *to, None),
                            Move::Arc {
                                to,
                                center,
                                direction,
                                ..
                            } => (
                                match direction {
                                    ArcDirection::Clockwise => &def.codes.arc_cw,
                                    ArcDirection::CounterClockwise => &def.codes.arc_ccw,
                                },
                                *to,
                                Some(*center),
                            ),
                            _ => {
                                return Err(PostError::Unsupported(String::from(
                                    "a wire machine has no cycles or dwells here",
                                )));
                            }
                        };
                        let mut words = vec![
                            code.clone(),
                            format!("X{}", value(to.x)),
                            format!("Y{}", value(to.y)),
                        ];
                        if let Some(c) = centre {
                            let from = at.ok_or_else(|| {
                                PostError::Unsupported(String::from("an arc from nowhere"))
                            })?;
                            words.push(format!("I{}", value(c.x - from.x)));
                            words.push(format!("J{}", value(c.y - from.y)));
                        }
                        if let Some((top, top_centre)) = upper.take() {
                            words.push(format!("U{}", value(top.x)));
                            words.push(format!("V{}", value(top.y)));
                            if let Some(c) = top_centre {
                                // The upper path starts where it last ended,
                                // or over the start of the cut.
                                let from = upper_at.or(at).ok_or_else(|| {
                                    PostError::Unsupported(String::from("an arc from nowhere"))
                                })?;
                                words.push(format!("K{}", value(c.x - from.x)));
                                words.push(format!("L{}", value(c.y - from.y)));
                            }
                            upper_at = Some(top);
                        }
                        lines.push(words.join(" "));
                        at = Some(to);
                    }
                    Step::Event(Event::WireUpper { to, center }) => upper = Some((*to, *center)),
                    Step::Event(Event::WireThread) => {
                        lines.push(def.codes.thread.clone());
                        upper_at = None;
                    }
                    Step::Event(Event::WireCut) => lines.push(def.codes.cut.clone()),
                    Step::Event(Event::ProgramStop { .. }) => lines.push(def.codes.stop.clone()),
                    Step::Event(Event::Comment { text }) => lines.push(comment(text)),
                    Step::Event(_) => {
                        return Err(PostError::Unsupported(String::from(
                            "a milling or turning step in a wire program",
                        )));
                    }
                }
            }
        }
        lines.extend(def.end.iter().cloned());
        if format.percent_wrapped {
            lines.push(String::from("%"));
        }
        let mut out = lines.join("\n");
        out.push('\n');
        Ok(out)
    }

    /// Reads back G-code this post wrote.
    ///
    /// # Errors
    ///
    /// The first line that cannot be read, with why.
    pub fn read_back(&self, gcode: &str) -> Result<Program, crate::ReadError> {
        let codes = &self.definition.codes;
        let mut steps = Vec::new();
        let mut work_offset = 1;
        let mut at: Option<(f64, f64)> = None;
        let mut upper_at: Option<(f64, f64)> = None;
        for (index, raw) in gcode.lines().enumerate() {
            let line = index + 1;
            let fail = |reason: String| crate::ReadError { line, reason };
            let trimmed = raw.trim();
            if trimmed == codes.thread {
                steps.push(Step::Event(Event::WireThread));
                upper_at = None;
                continue;
            }
            if trimmed == codes.cut {
                steps.push(Step::Event(Event::WireCut));
                continue;
            }
            if trimmed == codes.stop {
                steps.push(Step::Event(Event::ProgramStop { optional: false }));
                continue;
            }
            if self.definition.end.iter().any(|l| l == trimmed) {
                break;
            }
            let words = crate::readback::words(raw).map_err(fail)?;
            let mut motion = None;
            let mut v = [None::<f64>; 8];
            for (letter, text) in &words {
                if *letter == 'G' {
                    let code = format!("G{}", text.trim_start_matches('0'));
                    let code = if code == "G" {
                        String::from("G0")
                    } else {
                        code
                    };
                    if [&codes.rapid, &codes.linear, &codes.arc_cw, &codes.arc_ccw].contains(&&code)
                    {
                        motion = Some(code);
                    } else if let Ok(g @ 54..=59) = text.parse::<u8>() {
                        work_offset = g - 53;
                    } else if !matches!(text.as_str(), "21" | "40" | "90") {
                        return Err(fail(format!("unknown code G{text}")));
                    }
                    continue;
                }
                let slot = "XYIJUVKL"
                    .find(*letter)
                    .ok_or_else(|| fail(format!("unknown word {letter}")))?;
                v[slot] = Some(
                    text.parse()
                        .map_err(|_| fail(format!("{text:?} is not a number")))?,
                );
            }
            let [x, y, i, j, u, w, k, l] = v;
            if x.is_none() && y.is_none() {
                continue;
            }
            let motion = motion.ok_or_else(|| fail(String::from("a move with no motion code")))?;
            let (Some(x), Some(y)) = (x, y) else {
                return Err(fail(String::from("a move needs both X and Y")));
            };
            if let (Some(u), Some(w)) = (u, w) {
                let center = match (k, l) {
                    (Some(k), Some(l)) => {
                        let from = upper_at
                            .or(at)
                            .ok_or_else(|| fail(String::from("an arc from nowhere")))?;
                        Some(Point3::new(from.0 + k, from.1 + l, 0.0))
                    }
                    _ => None,
                };
                steps.push(Step::Event(Event::WireUpper {
                    to: Point3::new(u, w, 0.0),
                    center,
                }));
                upper_at = Some((u, w));
            }
            let to = Point3::new(x, y, 0.0);
            let arc = |direction: ArcDirection| -> Result<Move, crate::ReadError> {
                let from = at.ok_or_else(|| fail(String::from("an arc from nowhere")))?;
                Ok(Move::Arc {
                    to,
                    center: Point3::new(from.0 + i.unwrap_or(0.0), from.1 + j.unwrap_or(0.0), 0.0),
                    direction,
                    feed: 1.0,
                })
            };
            steps.push(Step::Move(if motion == codes.rapid {
                Move::Rapid { to }
            } else if motion == codes.linear {
                Move::Linear { to, feed: 1.0 }
            } else if motion == codes.arc_cw {
                arc(ArcDirection::Clockwise)?
            } else {
                arc(ArcDirection::CounterClockwise)?
            }));
            at = Some((x, y));
        }
        Ok(Program {
            name: String::from("read back"),
            number: 0,
            work_offset,
            operations: vec![Operation {
                name: String::from("read back"),
                steps,
            }],
        })
    }

    /// `None` when `gcode` reads back as `planned`; otherwise what differs.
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
            p.0 == q.0
                && p.1.len() == q.1.len()
                && p.1.iter().zip(&q.1).all(|(x, y)| (x - y).abs() <= 0.002)
        };
        if a.len() == b.len() && a.iter().zip(&b).all(|(p, q)| same(p, q)) {
            None
        } else {
            let at = a.iter().zip(&b).position(|(p, q)| !same(p, q));
            Some(format!(
                "the posted G-code differs from the plan ({} steps against {}, first at {:?}). Do \
                 not run it.",
                a.len(),
                b.len(),
                at.map(|i| i + 1)
            ))
        }
    }
}
