// SPDX-License-Identifier: AGPL-3.0-or-later
//! Wire EDM setups: planned, posted and read back (decision 0074).

use cndt_post::WirePost;
use cndt_process_wedm::Cut;
use serde_json::Value;

use crate::verify::{Verdict, Verification};
use crate::{Api, ApiError, Output, PostRef};

/// The wire post that ships with CNDT.
const GENERIC: &str = include_str!("../../../posts/generic-wire.toml");

fn load(post: &PostRef) -> Result<WirePost, ApiError> {
    let text = match &post.definition {
        Some(text) => text.as_str(),
        None if post.id == "generic-wire" => GENERIC,
        None => {
            return Err(ApiError::new(
                "post",
                format!(
                    "{:?} is not a wire post; a wire setup posts through generic-wire",
                    post.id
                ),
            ));
        }
    };
    WirePost::from_toml(text).map_err(|e| ApiError::new("post", e.to_string()))
}

impl Api {
    /// The wire setup among `ids`, if any; an error if it is not alone.
    pub(crate) fn wire_among(&self, ids: &[u32]) -> Result<Option<u32>, ApiError> {
        let found = self
            .session
            .document()
            .cam()
            .setups
            .iter()
            .find(|s| ids.contains(&s.id) && s.setup.wire.is_some());
        match found {
            Some(_) if ids.len() > 1 => Err(ApiError::new(
                "cam",
                "a wire setup is posted and verified on its own",
            )),
            found => Ok(found.map(|s| s.id)),
        }
    }

    /// Whether setup `id`, or the first setup, is a wire machine's.
    pub(crate) fn is_wire(&self, id: Option<u32>) -> Option<u32> {
        let setups = &self.session.document().cam().setups;
        match id {
            Some(id) => setups.iter().find(|s| s.id == id),
            None => setups.first(),
        }
        .filter(|s| s.setup.wire.is_some())
        .map(|s| s.id)
    }

    fn plan_wire(&self, id: u32) -> Result<Cut, ApiError> {
        let entry = self
            .session
            .document()
            .cam()
            .setups
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| ApiError::new("cam", format!("there is no setup {id}")))?;
        cndt_process_wedm::plan(
            self.session.document(),
            &self.rebuilt,
            self.kernel.as_ref(),
            entry,
        )
        .map_err(|e| ApiError::new("cam", e))
    }

    /// The cut, its G-code and anything wrong with the G-code.
    fn make_wire(&self, post: &PostRef, id: u32) -> Result<(Cut, String, Vec<String>), ApiError> {
        if self.session.document().length_units() == cndt_model::LengthUnits::Inch {
            return Err(ApiError::new(
                "post",
                "wire posts write millimetres only so far",
            ));
        }
        let loaded = load(post)?;
        let cut = self.plan_wire(id)?;
        let gcode = loaded
            .run(&cut.program, env!("CARGO_PKG_VERSION"), &cut.notes)
            .map_err(|e| ApiError::new("post", e.to_string()))?;
        let problems = loaded.differs(&cut.program, &gcode).into_iter().collect();
        Ok((cut, gcode, problems))
    }

    /// Posts a wire setup. A read-back problem is never overridden.
    pub(crate) fn post_wire(
        &self,
        post: &PostRef,
        id: u32,
        output: Output<'_>,
    ) -> Result<Value, ApiError> {
        if output.prove_out.is_some() {
            return Err(ApiError::new(
                "bad_request",
                "prove a wire program out on the machine with the power off",
            ));
        }
        let (cut, gcode, problems) = self.make_wire(post, id)?;
        if !problems.is_empty() {
            return Err(ApiError::new("verification", problems.join(" ")));
        }
        if let Some(path) = output.path {
            std::fs::write(path, &gcode).map_err(|e| {
                ApiError::new("io", format!("cannot write {}: {e}", path.display()))
            })?;
        }
        Ok(serde_json::json!({ "gcode": gcode, "notes": cut.notes }))
    }

    /// The verification report of a wire setup.
    pub(crate) fn verify_wire(&self, post: &PostRef, id: u32) -> Verification {
        let (problems, review) = match self.make_wire(post, id) {
            Ok((cut, _, problems)) => (problems, cut.notes),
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
            "CNDT VERIFICATION REPORT (WIRE EDM)\nPart: {}\nPost: {}\nThe path was checked \
             against the outline; there is no cutting simulation.\nEverything here is UNVERIFIED \
             until the program has cut a part.\n",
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

    /// A wire setup's lower and upper paths in model coordinates, in the
    /// layout of [`Api::toolpath_preview`].
    pub(crate) fn wire_preview(&self, id: u32) -> Result<Vec<u8>, ApiError> {
        use cndt_cam_core::{Event, Move, Step};

        let cut = self.plan_wire(id)?;
        let at = |p: cndt_geom::Point3, z: f64| {
            cndt_geom::Point3::new(p.x + cut.origin.x, p.y + cut.origin.y, cut.origin.z + z)
        };
        let mut segments = Vec::new();
        let mut starts = Vec::new();
        for operation in &cut.program.operations {
            starts.push((operation.name.clone(), segments.len()));
            let (mut low, mut high) = (None, None);
            let mut upper = None;
            for step in &operation.steps {
                match step {
                    Step::Event(Event::WireUpper { to, .. }) => upper = Some(*to),
                    Step::Move(
                        Move::Rapid { to } | Move::Linear { to, .. } | Move::Arc { to, .. },
                    ) => {
                        let rapid = matches!(step, Step::Move(Move::Rapid { .. }));
                        let end = at(*to, 0.0);
                        if let Some(from) = low {
                            segments.push(cndt_process_mill::PreviewSegment {
                                rapid,
                                from,
                                to: end,
                            });
                        }
                        low = Some(end);
                        if let Some(top) = upper.take() {
                            let top = at(top, cut.thickness);
                            if let Some(from) = high {
                                segments.push(cndt_process_mill::PreviewSegment {
                                    rapid: false,
                                    from,
                                    to: top,
                                });
                            }
                            high = Some(top);
                        }
                    }
                    _ => {}
                }
            }
        }
        crate::encode_toolpath(&segments, &starts)
    }
}
