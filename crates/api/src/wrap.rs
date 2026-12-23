// SPDX-License-Identifier: AGPL-3.0-or-later
//! Wrapped fourth-axis setups (decision 0076): planned flat, checked,
//! posted with Y as degrees of A, and read back.

use cndt_cam_core::{Event, Move, Program, Step};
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

/// A move as written: kind, X, Y or A, Z and feed.
fn written(program: &Program) -> Vec<(bool, [f64; 4])> {
    let mut out: Vec<(bool, [f64; 4])> = Vec::new();
    for step in program.operations.iter().flat_map(|o| &o.steps) {
        let item = match step {
            Step::Move(Move::Rapid { to }) => (true, [to.x, to.y, to.z, 0.0]),
            Step::Move(Move::Linear { to, feed }) => (false, [to.x, to.y, to.z, *feed]),
            _ => continue,
        };
        // The split first approach, before Z is set, has no height to compare.
        if item.1[2] >= cndt_post::UNKNOWN_HEIGHT - 1.0 {
            continue;
        }
        // A rapid to where the tool is writes nothing.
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
            .find(|s| ids.contains(&s.id) && s.setup.wrap.is_some());
        match found {
            Some(_) if ids.len() > 1 => Err(ApiError::new(
                "cam",
                "a wrapped setup is posted and verified on its own",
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
            return Err(ApiError::new(
                "post",
                "wrapped programs are written in millimetres only so far",
            ));
        }
        let document = self.session.document();
        let entry = document
            .cam()
            .setups
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| ApiError::new("cam", format!("there is no setup {id}")))?;
        let planned =
            cndt_process_mill::plan_wrap(document, entry).map_err(crate::simulate::cam_error)?;
        let (loaded, ..) = post.load()?;
        let gcode = loaded
            .run_noted(&planned.program, env!("CARGO_PKG_VERSION"), &planned.notes)
            .map_err(|e| ApiError::new("post", e.to_string()))?;
        let deepest = planned.program.lowest_z().map_or(0.0, |z| -z);
        let mut problems: Vec<String> = check_flat(&planned.program, deepest).into_iter().collect();
        match loaded.read_back(&gcode) {
            Ok(back) => {
                let planned_form = cndt_post::Post::rotary_form(&planned.program);
                let (a, b) = (written(&planned_form), written(&back));
                let same = a.len() == b.len()
                    && a.iter().zip(&b).all(|((r, p), (s, q))| {
                        r == s
                            && (0..3).all(|i| (p[i] - q[i]).abs() <= 0.002)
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
        Ok((gcode, problems, planned.notes))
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
            "CNDT VERIFICATION REPORT (WRAPPED)\nPart: {}\nPost: {}\nThe flat path was checked \
             against a plain cylinder; the part itself is not simulated.\nEverything here is \
             UNVERIFIED until the program has cut a part.\n",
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
}
