// SPDX-License-Identifier: AGPL-3.0-or-later
//! Setups checked their own way, each posted and verified alone: wrapped
//! fourth-axis ones (decision 0076), planned flat and posted with Y as
//! degrees of A, and ones that lean the tool (0077), checked on a stock of
//! cubes. Both are read back.

use std::collections::BTreeMap;

use cndt_cam_core::{Event, Move, Program, Step};
use cndt_geom::Point3;
use cndt_model::cam::{SetupDef, Side, ToolKind};
use serde_json::Value;

use crate::verify::{Verdict, Verification};
use crate::{Api, ApiError, Output, PostRef};

/// The flat path's own safety: rapids above the surface, and no cut deeper
/// than the engravings ask.
fn check_flat(program: &Program, deepest: f64) -> Option<String> {
    let mut wrapped = false;
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        match step {
            Step::Event(Event::WrapOn { .. }) => wrapped = true,
            Step::Event(Event::WrapOff) => wrapped = false,
            Step::Move(Move::Rapid { to }) if to.z <= 0.0 => {
                return Some(format!("a rapid move at Z{:.3} is in the cylinder", to.z));
            }
            Step::Move(Move::Linear { to, .. }) if to.z < -deepest - 1e-6 => {
                return Some(format!("a cut goes {:.3} mm deep", -to.z));
            }
            Step::Move(Move::Arc { .. } | Move::Cycle(_)) if wrapped => {
                return Some(String::from("an arc or cycle cannot be wrapped"));
            }
            _ => {}
        }
    }
    None
}

/// Whether a setup is posted and verified on its own.
pub(crate) fn alone(setup: &SetupDef) -> bool {
    setup.wrap.is_some() || setup.operations.iter().any(|o| o.operation.leans())
}

/// A move as written: kind, then X, Y or A, Z, feed and the tool's axis.
fn written(program: &Program) -> Vec<(bool, [f64; 7])> {
    let mut out: Vec<(bool, [f64; 7])> = Vec::new();
    let mut axis = [0.0, 0.0, 1.0];
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        let [i, j, k] = axis;
        let item = match step {
            Step::Event(Event::ToolAxis { direction }) => {
                axis = *direction;
                continue;
            }
            Step::Event(Event::ToolAxisOff) => {
                axis = [0.0, 0.0, 1.0];
                continue;
            }
            Step::Move(Move::Rapid { to }) => (true, [to.x, to.y, to.z, 0.0, i, j, k]),
            Step::Move(Move::Linear { to, feed }) => (false, [to.x, to.y, to.z, *feed, i, j, k]),
            _ => continue,
        };
        // The split first approach, before Z is set, has no height to compare.
        if item.1[2] >= cndt_post::UNKNOWN_HEIGHT - 1.0 {
            continue;
        }
        // A rapid to where the tool is moves nothing, though it may turn the
        // table: the next move carries the axis.
        let same = out
            .last()
            .is_some_and(|(_, p)| (0..3).all(|i| (p[i] - item.1[i]).abs() < 6e-4));
        if !same {
            out.push(item);
        }
    }
    out
}

impl Api {
    /// The wrapped setup among `ids`, if any; an error if it is not alone.
    pub(crate) fn wrap_among(&self, ids: &[u32]) -> Result<Option<u32>, ApiError> {
        let found = self
            .session
            .document()
            .cam()
            .setups
            .iter()
            .find(|s| ids.contains(&s.id) && alone(&s.setup));
        match found {
            Some(_) if ids.len() > 1 => Err(ApiError::new(
                "cam",
                "a wrapped or five-axis setup is posted and verified on its own",
            )),
            found => Ok(found.map(|s| s.id)),
        }
    }

    /// Posts a wrapped setup after its checks, with what is wrong.
    fn make_wrap(
        &self,
        post: &PostRef,
        id: u32,
    ) -> Result<(String, Vec<String>, Vec<String>), ApiError> {
        if self.session.document().length_units() == cndt_model::LengthUnits::Inch {
            // Their words and checks are metric.
            return Err(ApiError::new(
                "post",
                "wrapped and five-axis programs are written in millimetres only so far",
            ));
        }
        let document = self.session.document();
        let entry = document
            .cam()
            .setups
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| ApiError::new("cam", format!("there is no setup {id}")))?;
        let leaning = entry.setup.wrap.is_none();
        let (planned, mut problems, mut notes) = if leaning {
            self.plan_leaning(id)?
        } else {
            let planned = cndt_process_mill::plan_wrap(document, entry)
                .map_err(crate::simulate::cam_error)?;
            let deepest = planned.program.lowest_z().map_or(0.0, |z| -z);
            let problems = check_flat(&planned.program, deepest).into_iter().collect();
            (planned, problems, Vec::new())
        };
        notes.extend(planned.notes.iter().cloned());
        let (loaded, ..) = post.load()?;
        let gcode = loaded
            .run_noted(&planned.program, env!("CARGO_PKG_VERSION"), &planned.notes)
            .map_err(|e| ApiError::new("post", e.to_string()))?;
        match loaded.read_back(&gcode) {
            Ok(back) => {
                let planned_form = cndt_post::Post::rotary_form(&planned.program);
                let (a, b) = (written(&planned_form), written(&back));
                let same = a.len() == b.len()
                    && a.iter().zip(&b).all(|((r, p), (s, q))| {
                        r == s
                            && (0..3).all(|i| (p[i] - q[i]).abs() <= 0.002)
                            // Angles are written to a thousandth of a degree.
                            && (4..7).all(|i| (p[i] - q[i]).abs() <= 1e-4)
                            // Feeds are rounded to three places.
                            && (p[3] - q[3]).abs() <= 0.002 + p[3] * 1e-3
                    });
                if !same {
                    problems.push(String::from(
                        "the posted G-code moves differently from the plan. Do not run it.",
                    ));
                }
                problems.extend(cndt_post::check_clear(&gcode));
            }
            Err(e) => problems.push(format!("the posted G-code cannot be read back: {e}")),
        }
        Ok((gcode, problems, notes))
    }

    /// Posts a wrapped setup. Problems are never overridden.
    pub(crate) fn post_wrap(
        &self,
        post: &PostRef,
        id: u32,
        output: Output<'_>,
    ) -> Result<Value, ApiError> {
        if output.prove_out.is_some() {
            return Err(ApiError::new(
                "bad_request",
                "prove a wrapped program out by raising the Z work offset",
            ));
        }
        let (gcode, problems, notes) = self.make_wrap(post, id)?;
        if !problems.is_empty() {
            return Err(ApiError::new("verification", problems.join(" ")));
        }
        if let Some(path) = output.path {
            std::fs::write(path, &gcode).map_err(|e| {
                ApiError::new("io", format!("cannot write {}: {e}", path.display()))
            })?;
        }
        Ok(serde_json::json!({ "gcode": gcode, "notes": notes }))
    }

    /// The verification report of a wrapped setup.
    pub(crate) fn verify_wrap(&self, post: &PostRef, id: u32) -> Verification {
        let (problems, review) = match self.make_wrap(post, id) {
            Ok((_, problems, notes)) => (problems, notes),
            Err(e) => (vec![e.message], Vec::new()),
        };
        let verdict = if !problems.is_empty() {
            Verdict::Problems
        } else if !review.is_empty() {
            Verdict::Review
        } else {
            Verdict::Clear
        };
        let mut text = format!(
            "CNDT VERIFICATION REPORT\nPart: {}\nPost: {}\nEverything here is UNVERIFIED until \
             the program has cut a part.\n",
            self.session.document().name(),
            post.id
        );
        for (title, list) in [("PROBLEMS", &problems), ("REVIEW", &review)] {
            if !list.is_empty() {
                text.push_str(&format!("\n{title}\n"));
                for item in list {
                    text.push_str(&format!("  - {item}\n"));
                }
            }
        }
        Verification {
            verdict,
            problems,
            review,
            text,
        }
    }

    /// Plans a setup that leans the tool and runs it on a stock of cubes.
    fn plan_leaning(
        &self,
        id: u32,
    ) -> Result<(cndt_process_mill::Planned, Vec<String>, Vec<String>), ApiError> {
        let fail = |message: String| ApiError::new("cam", message);
        let document = self.session.document();
        let entry = document
            .cam()
            .setups
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| fail(format!("there is no setup {id}")))?;
        let def = &entry.setup;
        if def.side != Side::Top || def.tilt.is_some() || !def.repeat.is_empty() {
            return Err(fail(String::from(
                "five-axis operations go in a plain top setup: no tilt, no repeats",
            )));
        }
        let planned =
            cndt_process_mill::plan_setup(document, &self.rebuilt, self.kernel.as_ref(), Some(id))
                .map_err(crate::simulate::cam_error)?;
        let placed = planned
            .setup
            .ok_or_else(|| fail(String::from("the setup has no placement")))?;
        let rebuilt = cndt_process_mill::setup_body(&self.rebuilt, def.body)
            .map_err(crate::simulate::cam_error)?;
        let body = rebuilt
            .body
            .as_ref()
            .ok_or_else(|| fail(String::from("there is no part")))?;
        let stock = cndt_process_mill::stock_box(document, &rebuilt, &placed)
            .map_err(crate::simulate::cam_error)?;
        let mut mesh = self
            .kernel
            .mesh(body, 0.05)
            .map_err(|e| fail(e.to_string()))?;
        for p in mesh.positions.chunks_mut(3) {
            if let [x, y, z] = p {
                let at =
                    placed.program_point(Point3::new(f64::from(*x), f64::from(*y), f64::from(*z)));
                (*x, *y, *z) = (at.x as f32, at.y as f32, at.z as f32);
            }
        }
        let tools: BTreeMap<u32, cndt_sim::LeanTool> = document
            .cam()
            .tools
            .iter()
            .map(|(&number, tool)| {
                let a = tool.assembly();
                let shape = cndt_sim::LeanTool {
                    radius: tool.diameter / 2.0,
                    ball: tool.kind == ToolKind::BallMill,
                    flute: a.flute_length,
                    stickout: a.stickout,
                    shank: a.shank_diameter / 2.0,
                    holder: a.holder_diameter / 2.0,
                    holder_length: a.holder_length,
                };
                (number, shape)
            })
            .collect();
        let low = [stock.min.x, stock.min.y, stock.min.z];
        let high = [stock.max.x, stock.max.y, stock.max.z];
        let cubes = cndt_sim::Cubes::new(low, high, &mesh, 0.75).map_err(fail)?;
        let report = cndt_sim::simulate_leaning(&planned.program, &tools, cubes).map_err(fail)?;
        let problems = report
            .collisions
            .iter()
            .chain(&report.gouges)
            .cloned()
            .collect();
        let notes = vec![
            format!(
                "Checked with {:.2} mm cubes: a shallower gouge is not seen. The table, head and \
                 vise are not checked against each other.",
                report.cell
            ),
            format!("About {:.0} mm3 of stock is left.", report.left),
            String::from(
                "Set the rotary centre and tool lengths for tool centre point control, and check \
                 which way A and C turn. The table turns with the tool tip held still: check \
                 there is room.",
            ),
        ];
        Ok((planned, problems, notes))
    }
}
