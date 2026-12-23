// SPDX-License-Identifier: AGPL-3.0-or-later
//! Lathe setups: planned, simulated, posted and read back (decision 0073).

use std::collections::BTreeMap;

use cndt_model::cam::{SetupEntry, ToolKind};
use cndt_post::LathePost;
use cndt_process_turn::{STATION, Turned};
use cndt_sim::{TurnReport, TurnStock, TurnTool};
use serde_json::Value;

use crate::verify::{Verdict, Verification};
use crate::{Api, ApiError, Output, PostRef};

/// The lathe posts that ship with CNDT.
const LATHE_POSTS: [(&str, &str); 2] = [
    (
        "fanuc-lathe",
        include_str!("../../../posts/fanuc-lathe.toml"),
    ),
    ("haas-lathe", include_str!("../../../posts/haas-lathe.toml")),
];

fn load(post: &PostRef) -> Result<LathePost, ApiError> {
    let text = match &post.definition {
        Some(text) => text.as_str(),
        None => LATHE_POSTS
            .iter()
            .find(|(id, _)| *id == post.id)
            .map(|(_, text)| *text)
            .ok_or_else(|| {
                ApiError::new(
                    "post",
                    format!(
                        "{:?} is not a lathe post; a lathe setup posts through fanuc-lathe or \
                         haas-lathe",
                        post.id
                    ),
                )
            })?,
    };
    LathePost::from_toml(text).map_err(|e| ApiError::new("post", e.to_string()))
}

/// A planned, simulated and posted lathe setup.
struct Made {
    turned: Turned,
    report: TurnReport,
    gcode: String,
    problems: Vec<String>,
    review: Vec<String>,
}

impl Api {
    /// The lathe setup among `ids`, if any; an error if it is not alone.
    pub(crate) fn lathe_among(&self, ids: &[u32]) -> Result<Option<u32>, ApiError> {
        let setups = &self.session.document().cam().setups;
        let lathe = setups
            .iter()
            .find(|s| ids.contains(&s.id) && s.setup.lathe.is_some());
        match lathe {
            Some(_) if ids.len() > 1 => Err(ApiError::new(
                "cam",
                "a lathe setup is posted and verified on its own",
            )),
            found => Ok(found.map(|s| s.id)),
        }
    }

    fn lathe_entry(&self, id: u32) -> Result<&SetupEntry, ApiError> {
        self.session
            .document()
            .cam()
            .setups
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| ApiError::new("cam", format!("there is no setup {id}")))
    }

    /// Plans a lathe setup, for drawing and simulating.
    pub(crate) fn plan_lathe(&self, id: u32) -> Result<Turned, ApiError> {
        let entry = self.lathe_entry(id)?;
        cndt_process_turn::plan(
            self.session.document(),
            &self.rebuilt,
            self.kernel.as_ref(),
            entry,
        )
        .map_err(|e| ApiError::new("cam", e))
    }

    fn simulate_lathe(&self, turned: &Turned) -> Result<TurnReport, ApiError> {
        let tools: BTreeMap<u32, TurnTool> = self
            .session
            .document()
            .cam()
            .tools
            .iter()
            .filter_map(|(n, t)| {
                let shape = match t.kind {
                    ToolKind::TurningInsert => TurnTool::Nose {
                        radius: t.diameter / 2.0,
                    },
                    ToolKind::GroovingInsert => TurnTool::Groove { width: t.diameter },
                    ToolKind::ThreadingInsert => TurnTool::Thread,
                    ToolKind::Drill => TurnTool::Drill {
                        diameter: t.diameter,
                    },
                    _ => return None,
                };
                Some((*n, shape))
            })
            .collect();
        let stock = TurnStock {
            station: STATION,
            part: turned.profile.radius.clone(),
            bar: turned.setup.stock_diameter / 2.0,
            face: turned.setup.face_stock,
            behind: turned.setup.behind,
        };
        cndt_sim::simulate_turning(&turned.program, &tools, &stock)
            .map_err(|e| ApiError::new("simulation", e))
    }

    fn make_lathe(
        &self,
        post: &PostRef,
        machine: Option<&str>,
        id: u32,
        header: &[String],
    ) -> Result<Made, ApiError> {
        let loaded = load(post)?;
        let turned = self.plan_lathe(id)?;
        let report = self.simulate_lathe(&turned)?;
        let mut problems: Vec<String> = report.collisions.clone();
        problems.extend(report.gouges.iter().cloned());
        if let Some(machine) = machine {
            let machine = crate::shipped_machine(machine)?;
            if machine.machine.layout != cndt_cam_core::Layout::Lathe {
                return Err(ApiError::new(
                    "bad_request",
                    "a lathe setup needs a lathe machine",
                ));
            }
            if let Err(limit) = machine.check(&turned.program) {
                problems.push(limit.to_string());
            }
        }
        let mut review = turned.notes.clone();
        if report.left > 0.05 {
            review.push(format!(
                "Up to {:.2} mm is left on the radius above the part, at Z{:.2}.",
                report.left, report.left_at
            ));
        }
        review.push(String::from(
            "The lathe simulation checks the outline only: not the tool holder's sides, the \
             tailstock or live holes.",
        ));
        let gcode = loaded
            .run(&turned.program, env!("CARGO_PKG_VERSION"), header)
            .map_err(|e| ApiError::new("post", e.to_string()))?;
        problems.extend(loaded.differs(&turned.program, &gcode));
        Ok(Made {
            turned,
            report,
            gcode,
            problems,
            review,
        })
    }

    /// Posts a lathe setup; problems refuse it unless overridden.
    pub(crate) fn post_lathe(
        &self,
        post: &PostRef,
        machine: Option<&str>,
        id: u32,
        output: Output<'_>,
        override_problems: bool,
    ) -> Result<Value, ApiError> {
        if output.prove_out.is_some() {
            return Err(ApiError::new(
                "bad_request",
                "a lathe program cannot be proved out by raising Z; run it with the chuck empty \
                 and the offsets shifted instead",
            ));
        }
        if self.session.document().length_units() == cndt_model::LengthUnits::Inch {
            return Err(ApiError::new(
                "post",
                "lathe posts write millimetres only so far",
            ));
        }
        let mut made = self.make_lathe(post, machine, id, &[])?;
        if !made.problems.is_empty() {
            if !override_problems {
                return Err(ApiError::new(
                    "verification",
                    format!(
                        "verification found {} problems; resolve them or post with override: {}",
                        made.problems.len(),
                        made.problems.join(" ")
                    ),
                ));
            }
            let header: Vec<String> = std::iter::once(String::from("POSTED OVER PROBLEMS:"))
                .chain(made.problems.clone())
                .collect();
            made = self.make_lathe(post, machine, id, &header)?;
        }
        if let Some(path) = output.path {
            std::fs::write(path, &made.gcode).map_err(|e| {
                ApiError::new("io", format!("cannot write {}: {e}", path.display()))
            })?;
        }
        Ok(serde_json::json!({
            "gcode": made.gcode,
            "notes": made.turned.notes,
            "cut_minutes": made.report.cut_minutes,
        }))
    }

    /// The verification report of a lathe setup.
    pub(crate) fn verify_lathe(
        &self,
        post: &PostRef,
        machine: Option<&str>,
        id: u32,
    ) -> Result<Verification, ApiError> {
        let name = self.lathe_entry(id)?.setup.name.clone();
        let (problems, review, minutes) = match self.make_lathe(post, machine, id, &[]) {
            Ok(made) => (made.problems, made.review, made.report.cut_minutes),
            Err(e) if e.kind == "cancelled" => return Err(e),
            Err(e) => (vec![e.message], Vec::new(), 0.0),
        };
        let verdict = if !problems.is_empty() {
            Verdict::Problems
        } else if !review.is_empty() {
            Verdict::Review
        } else {
            Verdict::Clear
        };
        let mut text = format!(
            "CNDT VERIFICATION REPORT (LATHE)\nPart: {}\nSetup: {name}\nPost: {}\nCutting \
             about {minutes:.1} min\nEverything here is UNVERIFIED until the program has cut a \
             part.\n",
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
        Ok(Verification {
            verdict,
            problems,
            review,
            text,
        })
    }
}

impl Api {
    /// A lathe setup's toolpath in model coordinates, in the layout of
    /// [`Api::toolpath_preview`]: drawn in the plane through the spindle
    /// axis.
    pub(crate) fn lathe_preview(&self, id: u32) -> Result<Vec<u8>, ApiError> {
        use cndt_cam_core::{Event, Move, Step};
        use cndt_model::drawing::Axis;

        let turned = self.plan_lathe(id)?;
        let model = |x: f64, z: f64| {
            let along = turned.profile.front + z;
            match turned.setup.axis {
                Axis::Z => cndt_geom::Point3::new(x, 0.0, along),
                Axis::X => cndt_geom::Point3::new(along, x, 0.0),
                Axis::Y => cndt_geom::Point3::new(0.0, along, x),
            }
        };
        let mut segments = Vec::new();
        let mut starts = Vec::new();
        let mut at = None;
        for operation in &turned.program.operations {
            starts.push((operation.name.clone(), segments.len()));
            for step in &operation.steps {
                match step {
                    Step::Move(Move::Rapid { to } | Move::Linear { to, .. }) => {
                        let end = model(to.x, to.z);
                        if let Some(from) = at {
                            segments.push(cndt_process_mill::PreviewSegment {
                                rapid: matches!(step, Step::Move(Move::Rapid { .. })),
                                from,
                                to: end,
                            });
                        }
                        at = Some(end);
                    }
                    Step::Event(Event::Home) => at = None,
                    _ => {}
                }
            }
        }
        crate::encode_toolpath(&segments, &starts)
    }

    /// The simulation of a lathe setup, in words and numbers.
    pub(crate) fn simulate_lathe_report(&self, id: u32) -> Result<Value, ApiError> {
        let turned = self.plan_lathe(id)?;
        let report = self.simulate_lathe(&turned)?;
        Ok(serde_json::json!({
            "lathe": true,
            "collisions": report.collisions,
            "gouges": report.gouges,
            "left": report.left,
            "cut_minutes": report.cut_minutes,
        }))
    }

    /// Whether setup `id`, or the first setup, is a lathe's.
    pub(crate) fn is_lathe(&self, id: Option<u32>) -> Option<u32> {
        let setups = &self.session.document().cam().setups;
        match id {
            Some(id) => setups.iter().find(|s| s.id == id),
            None => setups.first(),
        }
        .filter(|s| s.setup.lathe.is_some())
        .map(|s| s.id)
    }
}
