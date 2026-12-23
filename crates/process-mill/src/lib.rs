// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3 milling process: plans milling operations and produces neutral
//! toolpaths (cam-core). The post never sees the model.
//!
//! First slice (decision 0013): the holes. From every hole feature of the
//! rebuilt part it plans, in this order, a spot drill for every hole, the
//! drills (pecking deep holes), rigid tapping for threaded holes, and
//! reaming for holes with a fit, using a tool library. Holes it cannot make
//! yet (counterbores, holes not facing the spindle) are reported, never
//! silently skipped.
//!
//! UNVERIFIED: these operations have not cut a real part (docs/safety.md).

mod adaptive;

mod engrave;

mod lead;

mod lean;

mod patterns;

mod probe;

mod repeat;
mod surface;

mod tabs;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use cndt_cam_core::{
    ArcDirection, CompSide, Coolant, Cycle, CycleKind, Event, Move, Operation, Program,
    SpindleDirection, Step,
};
use cndt_geom::Point3;
use cndt_model::cam::{
    EntryStyle, FlipAxis, LeadStyle, OperationDef, SetupDef, Side, SurfacePattern, Tabs,
};
use cndt_model::{Document, Feature, FeatureId, FrameStatus, HoleDepth, Rebuilt, threads};

pub use cndt_model::cam::{Tool, ToolKind};

pub use repeat::repeated;

/// The program of a wrapped fourth-axis setup (decision 0076): planned flat,
/// Y being the distance round the cylinder.
///
/// # Errors
///
/// A reason when an operation is not an engraving or cannot be made.
pub fn plan_wrap(
    document: &Document,
    entry: &cndt_model::cam::SetupEntry,
) -> Result<Planned, CamError> {
    let wrap = entry
        .setup
        .wrap
        .ok_or_else(|| CamError::Contour(String::from("that is not a wrapped setup")))?;
    let library = ToolLibrary {
        tools: document.cam().tools.clone(),
    };
    let mut operations = Vec::new();
    for op in &entry.setup.operations {
        let OperationDef::Engrave {
            sketch,
            depth,
            tool,
        } = op.operation
        else {
            return Err(CamError::Contour(String::from(
                "a wrapped setup takes engravings only",
            )));
        };
        operations.push(engrave::wrapped(
            document,
            &library,
            sketch,
            depth,
            tool,
            wrap.radius,
        )?);
    }
    if operations.is_empty() {
        return Err(CamError::Nothing);
    }
    Ok(Planned {
        program: Program {
            name: format!("{} {}", document.name(), entry.setup.name),
            number: 1000 + entry.id,
            work_offset: entry.setup.work_offset,
            operations,
        },
        notes: vec![format!(
            "Hold the {} mm radius cylinder on the A axis centre line. Set Y0 on the axis, Z0 on \
             the surface and X0 where the sketch's X0 goes; check which way A turns.",
            wrap.radius
        )],
        setup: None,
    })
}

mod detect;
mod holes;
mod plan;
mod pocketing;
mod preview;
mod profile;
mod setup;
mod surfacing;
pub use detect::*;
pub use holes::*;
pub use plan::*;
use pocketing::*;
pub use preview::*;
use profile::*;
pub use setup::*;
use surfacing::*;

/// Why a program could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CamError {
    /// There is no part to machine.
    NoPart,
    /// No tool in the library fits; says which is needed.
    NoTool(String),
    /// Nothing to do.
    Nothing,
    /// No such setup.
    UnknownSetup(u32),
    /// The document has no setups yet.
    NoSetups,
    /// Facing needs the stock to be set.
    NoStock,
    /// A contour cannot be made; says why.
    Contour(String),
    /// Setups cannot be joined into one program; says why.
    Join(String),
    /// The planning was cancelled (decision 0035); nothing was changed.
    Cancelled,
    /// The part has more than one body, and the setup does not say which
    /// it machines (decision 0036).
    SeveralBodies,
    /// The setup names a body the part does not have.
    NoSuchBody(FeatureId),
}

impl fmt::Display for CamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPart => write!(f, "there is no part to machine yet"),
            Self::NoTool(what) => write!(f, "the tool library has no {what}; add one"),
            Self::Nothing => write!(f, "the part has no holes this setup can make"),
            Self::UnknownSetup(id) => write!(f, "there is no setup {id}"),
            Self::Contour(reason) => write!(f, "the contour cannot be made: {reason}"),
            Self::Join(reason) => write!(f, "the setups cannot share one program: {reason}"),
            Self::Cancelled => write!(f, "the planning was cancelled"),
            Self::SeveralBodies => write!(
                f,
                "the part has several bodies; choose the one this setup machines (cam.set_setup_body)"
            ),
            Self::NoSuchBody(id) => write!(
                f,
                "the setup machines the body of feature {id}, which the part does not have"
            ),
            Self::NoStock => write!(f, "facing needs the stock; set it first (cam.set_stock)"),
            Self::NoSetups => write!(
                f,
                "the document has no setups yet; add one (cam.add_setup) and give it operations"
            ),
        }
    }
}

impl std::error::Error for CamError {}

/// A planned program and what it could not do.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// The program.
    pub program: Program,
    /// Where the setup puts the part, for previews.
    pub setup: Option<Setup>,
    /// Things left out, with reasons, for the user to see.
    pub notes: Vec<String>,
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// One tool's operation: change, spindle, coolant, then each cycle from
/// the safe height.
fn operation(
    name: &str,
    (number, tool): (u32, &Tool),
    setup: &Setup,
    cycles: Vec<(CycleKind, Vec<Point3>, f64, f64)>,
) -> Operation {
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if tool.description.is_empty() {
                format!("tool {number}")
            } else {
                tool.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: tool.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for (kind, holes, bottom, feed) in cycles {
        let Some(first) = holes.first().copied() else {
            continue;
        };
        let top = holes.iter().map(|h| h.z).fold(f64::MIN, f64::max);
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(first.x, first.y, setup.safe_z.max(top + setup.clearance)),
        }));
        steps.push(Step::Move(Move::Cycle(Cycle {
            kind,
            holes,
            clearance: round3(top + setup.clearance),
            bottom: round3(bottom),
            feed,
        })));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: name.to_owned(),
        steps,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;
    use cndt_cam_core::Move;
    use cndt_kernel::OpenCascade;
    use cndt_model::cam::CamEdit;
    use cndt_model::sketch::{EntityId, Point2};
    use cndt_model::{HoleSpec, Operation as Join, Plane, default_profiles, rebuild};

    /// A 96 × 56 × 20 block with one Ø5 through hole drilled from below at
    /// model (10, 10).
    fn block_with_bottom_hole() -> Document {
        let mut d = Document::new("Block");
        let s = d.add_sketch("", Plane::Xy).unwrap();
        d.edit_sketch(s, |k| {
            let p: Vec<EntityId> = [(0.0, 0.0), (96.0, 0.0), (96.0, 56.0), (0.0, 56.0)]
                .iter()
                .map(|&(x, y)| k.add_point(Point2::new(x, y)))
                .collect::<Result<_, _>>()?;
            for i in 0..4 {
                k.add_line(p[i], p[(i + 1) % 4])?;
            }
            Ok(())
        })
        .unwrap();
        let profiles = default_profiles(&d.sketch(s).unwrap().sketch);
        d.add_feature(Feature::Extrude {
            name: "Body".into(),
            sketch: s,
            profiles,
            distance: 20.0,
            distance_expression: None,
            operation: Join::Join,
            body: None,
        })
        .unwrap();
        let bottom = rebuild(&d, &OpenCascade)
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f0/start/"))
            .unwrap();
        let under = d.add_sketch("", Plane::Face(bottom)).unwrap();
        // On the bottom face, sketch Y is model −Y.
        let point = d
            .edit_sketch(under, |k| k.add_point(Point2::new(10.0, -10.0)))
            .unwrap();
        d.add_feature(Feature::Hole {
            name: "Under".into(),
            sketch: under,
            points: vec![point],
            spec: HoleSpec {
                diameter: 5.0,
                depth: HoleDepth::Through,
                tip_angle: 118.0,
                counterbore: None,
                thread: None,
                fit: None,
            },
        })
        .unwrap();
        d
    }

    fn first_cycle(planned: &Planned) -> Cycle {
        planned
            .program
            .operations
            .iter()
            .flat_map(|op| &op.steps)
            .find_map(|step| match step {
                Step::Move(Move::Cycle(c)) => Some(c.clone()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn the_bottom_setup_sees_the_part_flipped() {
        let mut d = block_with_bottom_hole();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: OperationDef::Holes,
        })
        .unwrap();
        let under = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Bottom,
                work_offset: 2,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: under,
            operation: OperationDef::Holes,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        // From the top the hole does not face the spindle.
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, Some(top)),
            Err(CamError::Nothing)
        );
        // From below it does: flipped about X, model y = 10 is program
        // y = 56 − 10 = 46, and the bottom face is Z0.
        let planned = plan_setup(&d, &r, &OpenCascade, Some(under)).unwrap();
        assert_eq!(planned.program.work_offset, 2);
        let spot = first_cycle(&planned);
        assert_eq!(spot.holes, vec![Point3::new(10.0, 46.0, 0.0)]);
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, Some(9)),
            Err(CamError::UnknownSetup(9))
        );
    }

    #[test]
    fn turned_about_y_the_right_edge_comes_to_the_left() {
        let mut d = block_with_bottom_hole();
        let under = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Bottom,
                work_offset: 2,
                flip_about: FlipAxis::Y,
                index: Some(180.0),
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: under,
            operation: OperationDef::Holes,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let bounds = r.properties.unwrap().bounds;
        // Model x = 10 is program x = length − 10; y stays.
        let planned = plan_setup(&d, &r, &OpenCascade, Some(under)).unwrap();
        let spot = first_cycle(&planned);
        let x = bounds.max.x - bounds.min.x - 10.0;
        assert_eq!(spot.holes, vec![Point3::new(x, 10.0, 0.0)]);
        // And back again.
        let def = &d.cam().setups[0].setup;
        let setup = Setup::from_def(def, &r).unwrap();
        let p = Point3::new(12.5, -3.0, 7.0);
        let back = setup.model_point(setup.program_point(p));
        assert!((back.x - p.x).abs() < 1e-9 && (back.y - p.y).abs() < 1e-9);
        assert!((back.z - p.z).abs() < 1e-9);
    }

    #[test]
    fn a_cancelled_planning_returns_cancelled_and_changes_nothing() {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        for operation in [
            OperationDef::Face { tool: None },
            OperationDef::Face { tool: None },
        ] {
            d.edit_cam(CamEdit::AddOperation {
                setup: top,
                operation,
            })
            .unwrap();
        }
        let r = rebuild(&d, &OpenCascade);
        let cam_before = d.cam().clone();
        let full = plan_setup(&d, &r, &OpenCascade, Some(top)).unwrap();
        // Cancelled before the first operation.
        assert_eq!(
            plan_setup_with(&d, &r, &OpenCascade, Some(top), &|| true),
            Err(CamError::Cancelled)
        );
        // Cancelled between the two operations.
        let checks = std::cell::Cell::new(0);
        let cancel = || {
            checks.set(checks.get() + 1);
            checks.get() > 1
        };
        assert_eq!(
            plan_setup_with(&d, &r, &OpenCascade, Some(top), &cancel),
            Err(CamError::Cancelled)
        );
        assert_eq!(checks.get(), 2);
        assert_eq!(
            plan_setups_with(&d, &r, &OpenCascade, &[top], &|| true),
            Err(CamError::Cancelled)
        );
        assert_eq!(d.cam(), &cam_before, "the document is unchanged");
        // Never cancelled: identical to the plain call.
        assert_eq!(
            plan_setup_with(&d, &r, &OpenCascade, Some(top), &|| false),
            Ok(full)
        );
    }

    #[test]
    fn facing_covers_the_stock_and_never_plunges_into_it() {
        let mut d = block_with_bottom_hole();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: OperationDef::Face { tool: None },
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, Some(top)),
            Err(CamError::NoStock)
        );
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let planned = plan_setup(&d, &r, &OpenCascade, Some(top)).unwrap();
        planned.program.validate().unwrap();
        let moves: Vec<(Point3, bool)> = planned.program.operations[0]
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Move(Move::Rapid { to }) => Some((*to, false)),
                Step::Move(Move::Linear { to, .. }) => Some((*to, true)),
                _ => None,
            })
            .collect();
        // Two 1 mm levels, ending at Z0.
        let levels: std::collections::BTreeSet<i64> = moves
            .iter()
            .filter(|(_, cut)| *cut)
            .map(|(p, _)| (p.z * 1000.0) as i64)
            .collect();
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), [0, 1000]);
        // The stock is x −2..98, y −2..58. A 50 mm cutter covers it in rows
        // 35 apart, and every plunge (a feed move down) is outside it.
        let rows: std::collections::BTreeSet<i64> = moves
            .iter()
            .filter(|(_, cut)| *cut)
            .map(|(p, _)| (p.y * 1000.0) as i64)
            .collect();
        let rows: Vec<f64> = rows.into_iter().map(|y| y as f64 / 1000.0).collect();
        assert!(
            rows.first().unwrap() - 25.0 <= -2.0 && rows.last().unwrap() + 25.0 >= 58.0,
            "{rows:?}"
        );
        for pair in moves.windows(2) {
            let ((a, _), (b, cut)) = (pair[0], pair[1]);
            if cut && b.z < a.z - 1e-9 {
                assert!(b.x < -2.0 - 25.0 || b.x > 98.0 + 25.0, "plunge at {b:?}");
            }
        }
        // From below there is 3 mm to take off: three passes.
        let under = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Bottom,
                work_offset: 2,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: under,
            operation: OperationDef::Face { tool: None },
        })
        .unwrap();
        let planned = plan_setup(&d, &r, &OpenCascade, Some(under)).unwrap();
        assert_eq!(planned.program.operations[0].name, "Face 3 mm");
    }

    #[test]
    fn the_outside_contour_climbs_one_radius_out() {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let bottom = r
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f0/start/"))
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: OperationDef::Contour {
                tabs: None,
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                compensation: false,
                face: bottom,
                tool: None,
                depth: None,
            },
        })
        .unwrap();
        let planned = plan_setup(&d, &r, &OpenCascade, Some(top)).unwrap();
        planned.program.validate().unwrap();
        let op = &planned.program.operations[0];
        assert_eq!(op.name, "Contour 20 mm deep");
        let cuts: Vec<Point3> = op
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Move(Move::Linear { to, .. } | Move::Arc { to, .. }) => Some(*to),
                _ => None,
            })
            .collect();
        // Two 10 mm levels with the 10 mm end mill.
        let levels: std::collections::BTreeSet<i64> =
            cuts.iter().map(|p| (p.z * 1000.0) as i64).collect();
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), [-20000, -10000]);
        // On the path the cutter's centre is exactly 5 mm outside the
        // 96 × 56 part (a sharp-cornered box here, so corners are R5 arcs).
        let level: Vec<Point3> = cuts
            .iter()
            .copied()
            .filter(|p| (p.z + 10.0).abs() < 1e-9)
            .collect();
        let on_path = &level[1..level.len() - 1];
        for p in on_path {
            let dx = (-p.x).max(p.x - 96.0).max(0.0);
            let dy = (-p.y).max(p.y - 56.0).max(0.0);
            assert!(
                (dx.hypot(dy) - 5.0).abs() < 1e-6,
                "{p:?} is not 5 mm outside the part"
            );
        }
        // Clockwise: the signed area of the path is negative.
        let n = on_path.len();
        let area: f64 = (0..n)
            .map(|i| on_path[i].x * on_path[(i + 1) % n].y - on_path[(i + 1) % n].x * on_path[i].y)
            .sum();
        assert!(area < 0.0, "climb milling runs clockwise");
        // Plunges (feeds downwards) only outside the 2 mm stock allowance.
        let mut last = Point3::new(0.0, 0.0, 100.0);
        for s in &op.steps {
            if let Step::Move(Move::Linear { to, .. }) = s {
                if to.z < last.z - 1e-9 {
                    assert!(
                        to.x < -2.0 - 5.0
                            || to.x > 98.0 + 5.0
                            || to.y < -2.0 - 5.0
                            || to.y > 58.0 + 5.0,
                        "plunge at {to:?}"
                    );
                }
                last = *to;
            } else if let Step::Move(Move::Rapid { to }) = s {
                last = *to;
            }
        }
    }

    #[test]
    fn no_setups_says_so() {
        let d = block_with_bottom_hole();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, None),
            Err(CamError::NoSetups)
        );
    }

    /// The block with a top and a bottom setup, both making holes.
    fn two_sided(
        top_index: Option<f64>,
        bottom_index: Option<f64>,
        offsets: (u8, u8),
    ) -> (Document, u32, u32) {
        let mut d = block_with_bottom_hole();
        let add = |d: &mut Document, side, work_offset, index| {
            let id = d
                .edit_cam(CamEdit::AddSetup {
                    name: String::new(),
                    side,
                    work_offset,
                    flip_about: cndt_model::cam::FlipAxis::X,
                    index,
                    angle: None,
                })
                .unwrap()
                .unwrap();
            d.edit_cam(CamEdit::AddOperation {
                setup: id,
                operation: OperationDef::Holes,
            })
            .unwrap();
            id
        };
        let top = add(&mut d, Side::Top, offsets.0, top_index);
        let under = add(&mut d, Side::Bottom, offsets.1, bottom_index);
        (d, top, under)
    }

    #[test]
    fn a_setup_listed_twice_cannot_share_a_program() {
        let (d, _top, under) = two_sided(None, None, (1, 2));
        let r = rebuild(&d, &OpenCascade);
        let got = plan_setups(&d, &r, &OpenCascade, &[under, under]);
        assert!(matches!(got, Err(CamError::Join(ref why)) if why.contains("listed twice")));
        assert_eq!(
            plan_setups(&d, &r, &OpenCascade, &[]),
            Err(CamError::NoSetups)
        );
        assert_eq!(
            plan_setups(&d, &r, &OpenCascade, &[under, 77]),
            Err(CamError::UnknownSetup(77))
        );
    }

    #[test]
    fn two_table_turned_sides_need_their_own_work_offsets() {
        let (d, top, under) = two_sided(Some(0.0), Some(180.0), (1, 1));
        let r = rebuild(&d, &OpenCascade);
        let got = plan_setups(&d, &r, &OpenCascade, &[top, under]);
        assert!(matches!(got, Err(CamError::Join(ref why)) if why.contains("work offset")));
    }

    #[test]
    fn joining_a_setup_with_nothing_to_make_says_so_every_time() {
        let (d, top, under) = two_sided(None, None, (1, 2));
        let r = rebuild(&d, &OpenCascade);
        // The top has no hole facing the spindle, so only the bottom can be
        // planned alone; joined, the failure must name its cause, not vanish.
        let joined = plan_setups(&d, &r, &OpenCascade, &[under]);
        let again = plan_setups(&d, &r, &OpenCascade, &[under]);
        assert_eq!(joined, again);
        assert!(joined.is_ok());
        // Joined with the top, which has nothing to drill, the failure is the
        // top's cause, said plainly, and the same every time.
        let both = plan_setups(&d, &r, &OpenCascade, &[top, under]);
        assert_eq!(both, Err(CamError::Nothing));
        assert_eq!(both, plan_setups(&d, &r, &OpenCascade, &[top, under]));
        // Order does not change the cause.
        let flipped = plan_setups(&d, &r, &OpenCascade, &[under, top]);
        assert_eq!(flipped, Err(CamError::Nothing));
    }

    /// The block faced on both sides: stock set, a Face operation in each
    /// of a top and a bottom setup.
    fn faced_both_sides(bottom_index: Option<f64>) -> (Document, u32, u32) {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let mut add = |side, work_offset, index| {
            let id = d
                .edit_cam(CamEdit::AddSetup {
                    name: String::new(),
                    side,
                    work_offset,
                    flip_about: cndt_model::cam::FlipAxis::X,
                    index,
                    angle: None,
                })
                .unwrap()
                .unwrap();
            d.edit_cam(CamEdit::AddOperation {
                setup: id,
                operation: OperationDef::Face { tool: None },
            })
            .unwrap();
            id
        };
        let top = add(Side::Top, 1, None);
        let under = add(Side::Bottom, 2, bottom_index);
        (d, top, under)
    }

    /// The events of a planned program, in order.
    fn events(planned: &Planned) -> Vec<Event> {
        planned
            .program
            .operations
            .iter()
            .flat_map(|op| &op.steps)
            .filter_map(|step| match step {
                Step::Event(e) => Some(e.clone()),
                Step::Move(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_hand_turned_side_stops_the_program_and_sets_the_next_offset() {
        let (d, top, under) = faced_both_sides(None);
        let r = rebuild(&d, &OpenCascade);
        let planned = plan_setups(&d, &r, &OpenCascade, &[top, under]).unwrap();
        let names: Vec<&str> = planned
            .program
            .operations
            .iter()
            .map(|o| o.name.as_str())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("Turn the part for")),
            "{names:?}"
        );
        let all = events(&planned);
        // Spindle and coolant off and home, then the operator's stop, then
        // the new offset, in that order.
        let stop = all
            .iter()
            .position(|e| matches!(e, Event::ProgramStop { optional: false }))
            .expect("a program stop");
        let offset = all
            .iter()
            .position(|e| matches!(e, Event::WorkOffset { offset: 2 }))
            .expect("the bottom's work offset");
        let home = all[..stop]
            .iter()
            .rposition(|e| matches!(e, Event::Home))
            .expect("home before the stop");
        assert!(home < stop && stop < offset, "{all:?}");
        assert!(
            all[..stop].iter().any(|e| matches!(e, Event::SpindleOff)),
            "{all:?}"
        );
        // The comment tells the operator which offset to set.
        assert!(
            all.iter().any(|e| matches!(
                e,
                Event::Comment { text } if text.contains("Turn the part over") && text.contains("G55")
            )),
            "{all:?}"
        );
        // Hand-turned: the table is never asked to move.
        assert!(
            !all.iter().any(|e| matches!(e, Event::Index { .. })),
            "{all:?}"
        );
        // And the same program every time.
        assert_eq!(
            Ok(planned),
            plan_setups(&d, &r, &OpenCascade, &[top, under])
        );
    }

    #[test]
    fn a_table_turned_side_indexes_and_does_not_stop() {
        let (d, top, under) = faced_both_sides(Some(180.0));
        let r = rebuild(&d, &OpenCascade);
        let planned = plan_setups(&d, &r, &OpenCascade, &[top, under]).unwrap();
        let all = events(&planned);
        assert!(
            all.iter().any(|e| matches!(
                e,
                Event::Index { axis, angle } if axis == "B" && (*angle - 180.0).abs() < 1e-9
            )),
            "{all:?}"
        );
        assert!(
            !all.iter().any(|e| matches!(e, Event::ProgramStop { .. })),
            "{all:?}"
        );
        assert!(
            planned
                .program
                .operations
                .iter()
                .any(|o| o.name.starts_with("Table to B180")),
            "{:?}",
            planned
                .program
                .operations
                .iter()
                .map(|o| &o.name)
                .collect::<Vec<_>>()
        );
    }

    /// The block with a stock and one top setup holding `operation`, planned.
    fn plan_one(operation: impl FnOnce(&[String]) -> OperationDef) -> Result<Planned, CamError> {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let faces: Vec<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: operation(&faces),
        })
        .unwrap();
        plan_setup(&d, &r, &OpenCascade, Some(top))
    }

    fn bottom_face(faces: &[String]) -> String {
        faces
            .iter()
            .find(|n| n.starts_with("f0/start/"))
            .unwrap()
            .clone()
    }

    fn contour_with(face: String, tool: Option<u32>, depth: Option<f64>) -> OperationDef {
        OperationDef::Contour {
            tabs: None,
            lead: Default::default(),
            lead_size: None,
            entry: Default::default(),
            compensation: false,
            face,
            tool,
            depth,
        }
    }

    fn contour_error(tool: Option<u32>, depth: Option<f64>) -> CamError {
        plan_one(|f| contour_with(bottom_face(f), tool, depth)).unwrap_err()
    }

    #[test]
    fn compensation_wraps_each_contour_level_and_leaves_the_path_alone() {
        let plan = |compensation: bool| {
            plan_one(|faces| OperationDef::Contour {
                tabs: None,
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation,
            })
            .unwrap()
        };
        let (plain, compensated) = (plan(false), plan(true));
        compensated.program.validate().unwrap();
        let moves = |p: &Planned| -> Vec<Step> {
            p.program.operations[0]
                .steps
                .iter()
                .filter(|s| matches!(s, Step::Move(_)))
                .cloned()
                .collect()
        };
        assert_eq!(moves(&plain), moves(&compensated));
        let events = events(&compensated);
        let on = Event::CompensationOn {
            side: CompSide::Left,
            register: 11,
        };
        assert_eq!(events.iter().filter(|e| **e == on).count(), 2, "{events:?}");
        assert_eq!(
            events
                .iter()
                .filter(|e| **e == Event::CompensationOff)
                .count(),
            2
        );
    }

    #[test]
    fn pocket_compensation_needs_a_finishing_lap() {
        let pocket = |finish| {
            plan_one(|faces| OperationDef::Pocket {
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                floor: bottom_face(faces),
                tool: None,
                finish,
                rest: false,
                trochoidal: false,
                adaptive: false,
                step: None,
                compensation: true,
            })
        };
        let error = pocket(None).unwrap_err().to_string();
        assert!(error.contains("finishing allowance"), "{error}");
    }

    #[test]
    fn arc_leads_ramps_and_helices_make_valid_toolpaths() {
        for entry in [
            EntryStyle::Auto,
            EntryStyle::Plunge,
            EntryStyle::Ramp,
            EntryStyle::Helix,
        ] {
            let planned = plan_one(|faces| OperationDef::Contour {
                tabs: None,
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation: true,
                lead: LeadStyle::Arc,
                lead_size: Some(4.0),
                entry,
            })
            .unwrap();
            planned.program.validate().unwrap();
            let steps = &planned.program.operations[0].steps;
            let arcs = steps
                .iter()
                .filter(|s| matches!(s, Step::Move(Move::Arc { center, .. }) if center.z < 0.0))
                .count();
            assert!(arcs >= 4, "{entry:?}: {arcs}");
        }
    }

    #[test]
    fn a_lead_that_starts_inside_the_stock_or_is_too_big_is_refused() {
        let contour = |lead, size| {
            plan_one(|faces| OperationDef::Contour {
                tabs: None,
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation: false,
                lead,
                lead_size: Some(size),
                entry: EntryStyle::Auto,
            })
            .unwrap_err()
            .to_string()
        };
        assert!(contour(LeadStyle::Line, 1.0).contains("outside the stock"));
        assert!(contour(LeadStyle::Arc, 900.0).contains("half the side"));
        assert!(contour(LeadStyle::Arc, -1.0).contains("at least"));
    }

    #[test]
    fn a_lead_across_the_path_is_a_gouge() {
        let square: Vec<Piece> = [(0.0, 0.0), (0.0, 10.0), (10.0, 10.0), (10.0, 0.0)]
            .windows(2)
            .map(|w| Piece::Line {
                start: Point3::new(w[0].0, w[0].1, 0.0),
                end: Point3::new(w[1].0, w[1].1, 0.0),
            })
            .chain([Piece::Line {
                start: Point3::new(10.0, 0.0, 0.0),
                end: Point3::new(0.0, 0.0, 0.0),
            }])
            .collect();
        let into = [Piece::Line {
            start: Point3::new(5.0, 5.0, 0.0),
            end: Point3::new(5.0, 10.0, 0.0),
        }];
        assert!(lead::gouges(&into, &square, true));
        assert!(!lead::gouges(&into, &square, false));
    }

    #[test]
    fn tabs_stop_the_cut_at_their_height_and_only_there() {
        let planned = |entry| {
            plan_one(|faces| OperationDef::Contour {
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation: true,
                lead: LeadStyle::Line,
                lead_size: None,
                entry,
                tabs: Some(Tabs {
                    count: 4,
                    width: 6.0,
                    height: 2.0,
                }),
            })
            .unwrap()
        };
        for entry in [EntryStyle::Auto, EntryStyle::Ramp] {
            let planned = planned(entry);
            planned.program.validate().unwrap();
            let steps = &planned.program.operations[0].steps;
            // The 20 mm contour's last level: four crossings at -18, each
            // entered and left, and the flat -20 everywhere else.
            let tops = steps
                .iter()
                .filter(|s| {
                    matches!(s, Step::Move(Move::Linear { to, .. }) if (to.z + 18.0).abs() < 1e-9)
                })
                .count();
            assert!(tops >= 8, "{entry:?}: {tops}");
        }
        let error = plan_one(|faces| OperationDef::Contour {
            face: bottom_face(faces),
            tool: None,
            depth: None,
            compensation: false,
            lead: LeadStyle::Line,
            lead_size: None,
            entry: EntryStyle::Auto,
            tabs: Some(Tabs {
                count: 60,
                width: 30.0,
                height: 2.0,
            }),
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("no room"), "{error}");
    }

    #[test]
    fn engraving_needs_a_machined_surface_and_something_to_follow() {
        let engrave = |sketch, depth| {
            plan_one(|_| OperationDef::Engrave {
                sketch,
                depth,
                tool: None,
            })
            .unwrap_err()
            .to_string()
        };
        assert!(engrave(9, None).contains("no longer exists"));
        // The block's own sketch is on its bottom, 20 mm below the top.
        assert!(engrave(0, None).contains("machine down to it first"));
        assert!(engrave(0, Some(50.0)).contains("half the tool's diameter"));
    }

    #[test]
    fn a_contour_depth_of_zero_or_less_is_refused() {
        for depth in [0.0, -3.0, f64::NAN] {
            let got = contour_error(None, Some(depth));
            assert!(
                matches!(got, CamError::Contour(ref why) if why.contains("more than zero")),
                "{depth}: {got:?}"
            );
        }
    }

    #[test]
    fn a_contour_with_a_tool_that_is_not_in_the_library_names_it() {
        assert_eq!(
            contour_error(Some(999), None),
            CamError::NoTool(String::from("tool 999"))
        );
    }

    #[test]
    fn a_contour_of_a_face_that_is_gone_says_to_pick_it_again() {
        let got = plan_one(|_| contour_with(String::from("f9/nothing/0"), None, None)).unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("no longer exists")),
            "{got:?}"
        );
    }

    #[test]
    fn a_contour_of_a_wall_is_refused_as_not_square_to_the_spindle() {
        // Any named face that is not the bottom or the top is a side wall.
        let got = plan_one(|faces| {
            let wall = faces
                .iter()
                .find(|n| !n.starts_with("f0/start/") && !n.starts_with("f0/end/"))
                .unwrap()
                .clone();
            contour_with(wall, None, None)
        })
        .unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("not square")),
            "{got:?}"
        );
    }

    #[test]
    fn a_chamfer_of_no_width_or_a_width_beyond_the_tool_is_refused() {
        let chamfer = |width: f64, tool: Option<u32>| {
            plan_one(move |f| OperationDef::Chamfer {
                face: bottom_face(f),
                width,
                tool,
            })
            .unwrap_err()
        };
        for width in [0.0, -1.0, f64::INFINITY] {
            let got = chamfer(width, None);
            assert!(
                matches!(got, CamError::Contour(ref why) if why.contains("more than zero")),
                "{width}: {got:?}"
            );
        }
        let got = chamfer(1000.0, None);
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("too wide")),
            "{got:?}"
        );
        assert_eq!(
            chamfer(1.0, Some(999)),
            CamError::NoTool(String::from("tool 999"))
        );
    }

    #[test]
    fn a_chamfer_of_a_face_that_looks_away_from_the_spindle_is_refused() {
        // In a top setup the bottom face looks down, away from the spindle.
        let got = plan_one(|f| OperationDef::Chamfer {
            face: bottom_face(f),
            width: 0.5,
            tool: None,
        })
        .unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("does not face the spindle")),
            "{got:?}"
        );
    }

    /// The block with a square pocket `side` mm wide cut 5 mm into its top,
    /// planned as one top-setup pocket with `tool`.
    fn plan_square_pocket(side: f64, tool: Option<u32>) -> Result<Planned, CamError> {
        let mut d = block_with_bottom_hole();
        let top = rebuild(&d, &OpenCascade)
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f0/end/"))
            .unwrap();
        let s = d.add_sketch("", Plane::Face(top)).unwrap();
        d.edit_sketch(s, |k| {
            let corners = [
                (30.0, 20.0),
                (30.0 + side, 20.0),
                (30.0 + side, 20.0 + side),
                (30.0, 20.0 + side),
            ];
            let p: Vec<EntityId> = corners
                .iter()
                .map(|&(x, y)| k.add_point(Point2::new(x, y)))
                .collect::<Result<_, _>>()?;
            for i in 0..4 {
                k.add_line(p[i], p[(i + 1) % 4])?;
            }
            Ok(())
        })
        .unwrap();
        let profiles = default_profiles(&d.sketch(s).unwrap().sketch);
        d.add_feature(Feature::Extrude {
            name: "Pocket".into(),
            sketch: s,
            profiles,
            distance: -5.0,
            distance_expression: None,
            operation: Join::Cut,
            body: None,
        })
        .unwrap();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let setup = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let floor = r
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f2/") && n.contains("/start/") || n.starts_with("f2/end/"))
            .unwrap_or_else(|| panic!("no pocket floor in {:?}", r.faces));
        d.edit_cam(CamEdit::AddOperation {
            setup,
            operation: OperationDef::Pocket {
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                compensation: false,
                floor,
                tool,
                finish: None,
                rest: false,
                trochoidal: false,
                adaptive: false,
                step: None,
            },
        })
        .unwrap();
        plan_setup(&d, &r, &OpenCascade, Some(setup))
    }

    #[test]
    fn a_tool_wider_than_the_pocket_is_refused_and_a_narrow_one_is_used() {
        // A 6 mm pocket takes the largest end mill that fits: 4 mm, tool 13.
        let planned = plan_square_pocket(6.0, None).unwrap();
        let used = planned
            .program
            .operations
            .iter()
            .flat_map(|op| &op.steps)
            .find_map(|step| match step {
                Step::Event(Event::ToolChange { number, .. }) => Some(*number),
                _ => None,
            });
        assert_eq!(used, Some(13));
        // Asked for by number, the same tool does not fit a 3 mm pocket,
        // and the message names the tool and its size.
        let got = plan_square_pocket(3.0, Some(13)).unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why)
                if why.contains("tool 13") && why.contains("does not fit")),
            "{got:?}"
        );
        // Left to choose, a pocket smaller than every end mill says so.
        let got = plan_square_pocket(0.5, None).unwrap_err();
        assert_eq!(
            got,
            CamError::NoTool(String::from("end mill small enough for the pocket"))
        );
    }

    #[test]
    fn rest_stretches_are_the_parts_far_from_the_cleared_path() {
        let p = |x, y| Point3::new(x, y, 0.0);
        let line = |a, b| Piece::Line { start: a, end: b };
        // A 20 mm square path starting at a corner, with the cleared path a
        // short piece in its middle: everything further than 12 mm from it
        // is the four corners, and the one at the start stays in one piece.
        let square = [
            line(p(0.0, 0.0), p(20.0, 0.0)),
            line(p(20.0, 0.0), p(20.0, 20.0)),
            line(p(20.0, 20.0), p(0.0, 20.0)),
            line(p(0.0, 20.0), p(0.0, 0.0)),
        ];
        let core = [line(p(9.9, 10.0), p(10.1, 10.0))];
        let chains = rest_chains(&square, &core, 12.0).unwrap();
        assert_eq!(chains.len(), 4, "{chains:?}");
        assert!(chains.iter().all(|c| c.len() == 2), "{chains:?}");
        // Nothing far enough: no stretches. Everything far: no safe start.
        assert!(rest_chains(&square, &core, 30.0).unwrap().is_empty());
        assert!(rest_chains(&square, &core, 1.0).is_none());
        // An arc is split into arcs about the same centre.
        let circle = [Piece::Arc {
            start: p(5.0, 0.0),
            end: p(5.0, 0.0),
            center: p(0.0, 0.0),
            ccw: true,
        }];
        let chains = rest_chains(&circle, &[line(p(-5.0, 0.0), p(-5.0, 0.0))], 5.0).unwrap();
        let [chain] = &chains[..] else {
            panic!("{chains:?}");
        };
        let Some(Piece::Arc { start, end, .. }) = chain.first() else {
            panic!("{chain:?}");
        };
        // Further than 5 mm from (-5, 0): the 240 degrees opposite it.
        assert!((start.x + 2.5).abs() < 1e-2 && start.y < 0.0, "{start:?}");
        let last = chain.last().map(|c| c.point_at(1.0)).unwrap();
        assert!(
            (last.x + 2.5).abs() < 1e-2 && last.y > 0.0,
            "{last:?} {end:?}"
        );
    }

    #[test]
    fn rings_cover_the_whole_hole_and_end_on_the_wall() {
        for tool in [4.0, 6.0, 10.0] {
            for tenths in 0..2000 {
                let diameter = tool + 0.3 + f64::from(tenths) / 10.0;
                let radii = ring_radii(diameter, tool);
                let r = tool / 2.0;
                assert!(radii[0] <= r + 1e-3, "{diameter}/{tool}: middle left");
                for pair in radii.windows(2) {
                    let step = pair[1] - pair[0];
                    assert!(step > 0.0, "{diameter}/{tool}: {radii:?}");
                    assert!(step <= tool * POCKET_STEPOVER + 2e-3, "{diameter}/{tool}");
                }
                let wall = radii.last().copied().unwrap() + r;
                assert!((wall - diameter / 2.0).abs() < 1e-3, "{diameter}/{tool}");
                // One circle exactly when the tool is half the hole or more.
                assert_eq!(radii.len() == 1, diameter <= 2.0 * tool + 1e-9);
            }
        }
    }

    #[test]
    fn a_boring_mill_is_the_largest_that_fits_and_its_lack_is_said() {
        let mut library = ToolLibrary::default_aluminium();
        assert_eq!(boring_mill(&library, 18.0).unwrap().0, 11);
        assert_eq!(boring_mill(&library, 60.0).unwrap().0, 11);
        // The 10 mm mill would leave no wall stock: the 6 mm one rings it.
        assert_eq!(boring_mill(&library, 10.1).unwrap().0, 12);
        library.tools.retain(|_, t| t.kind != ToolKind::EndMill);
        let error = boring_mill(&library, 30.0).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("end mill under 29.8 mm to bore the 30 mm holes"),
            "{error}"
        );
    }

    #[test]
    fn a_pocket_of_a_face_that_is_gone_or_has_no_walls_is_refused_with_words() {
        let got = plan_one(|_| OperationDef::Pocket {
            lead: Default::default(),
            lead_size: None,
            entry: Default::default(),
            compensation: false,
            floor: String::from("f9/nothing/0"),
            tool: None,
            finish: None,
            rest: false,
            trochoidal: false,
            adaptive: false,
            step: None,
        })
        .unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("no longer exists")),
            "{got:?}"
        );
        // The block's bottom is the outside of the part, not a pocket floor.
        let got = plan_one(|f| OperationDef::Pocket {
            lead: Default::default(),
            lead_size: None,
            entry: Default::default(),
            compensation: false,
            floor: bottom_face(f),
            tool: None,
            finish: None,
            rest: false,
            trochoidal: false,
            adaptive: false,
            step: None,
        })
        .unwrap_err();
        assert!(got.to_string().len() > 10, "{got:?}");
    }

    #[test]
    fn every_error_says_what_to_do_or_what_is_wrong() {
        for e in [
            CamError::NoPart,
            CamError::NoTool("drill".into()),
            CamError::Nothing,
            CamError::UnknownSetup(3),
            CamError::NoSetups,
            CamError::NoStock,
            CamError::Contour("open".into()),
            CamError::Join("x".into()),
        ] {
            assert!(e.to_string().len() > 10, "{e:?}");
        }
    }
}
