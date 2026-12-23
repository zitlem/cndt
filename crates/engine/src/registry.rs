// SPDX-License-Identifier: AGPL-3.0-or-later
//! Builds commands by name from JSON arguments, and describes each command's
//! arguments so front ends can generate forms and validate input.

use std::collections::BTreeMap;

use cndt_model::sketch::{Constraint, ConstraintId, EntityId, Point2};
use cndt_model::{
    BodyChoice, CombineOperation, LengthUnits, Parameter, Plane, ProjectedShape, SketchId, Unit,
};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::{
    AddBlend, AddCombine, AddExtrude, AddHole, AddImport, AddLoft, AddRevolve, AddShell, AddSweep,
    BlendKind, Command, CommandError, CreateSketch, DeleteFeature, DeleteSketch, EditBlend,
    EditCam, EditExtrude, EditHole, EditRevolve, EditShell, EditSketch, Grid, MoveFeature,
    PointRef, RemoveParameter, RenameDocument, SetCircularPattern, SetMirror, SetParameter,
    SetPattern, SetUnits, SketchEdit, SuppressFeature,
};
use crate::{AddDeleteFaces, AddDraft, AddPressPull, AddRib, EditDraft, EditPressPull, EditRib};
use crate::{AddWorkGeometry, DeleteWorkGeometry, ProjectEdge};
use crate::{AssemblyChange, EditAnnotation, EditAssembly, SetDrawing};
use cndt_model::sketch::ProfileKey;
use cndt_model::{Counterbore, EdgeTarget, HoleDepth, HoleSpec, MirrorPlane, Thread};
use cndt_model::{FeatureId, Operation, RevolveAxis};
use cndt_model::{OriginPlane, Reference, ReferenceId};

/// The type of a command argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ArgKind {
    /// A string.
    Text,
    /// A finite number.
    Number,
    /// A unit symbol: `mm`, `deg` or `none`.
    Unit,
    /// A whole number id, such as a sketch, entity or constraint id.
    Id,
    /// `true` or `false`.
    Boolean,
    /// A sketch position `{"x": 1, "y": 2}` in millimetres, or where noted,
    /// the id of an existing sketch point instead.
    Point,
    /// A sketch plane: `xy`, `xz` or `yz`.
    Plane,
    /// A sketch constraint object, such as
    /// `{"type": "length", "line": 4, "value": 96}`.
    Constraint,
    /// `join` or `cut`.
    Operation,
    /// A list of profiles, each the list of its outer boundary's curve ids,
    /// such as `[[4, 5, 6, 7]]`.
    Profiles,
    /// A list of ids, such as `[3, 8]`.
    Ids,
    /// A depth in millimetres, or `"through"`.
    Depth,
    /// A list of face names, such as `["f0/end/4-5-6-7"]`.
    Faces,
    /// A list of edges, each the names of its two faces, such as
    /// `[["f0/side/e4", "f0/side/e5"]]`.
    Edges,
    /// A list of CAM operations as the document stores them, such as
    /// `[{"type": "face"}, {"type": "pocket", "floor": "f1/end/e0"}]`.
    Operations,
    /// One CAM operation as the document stores it, such as
    /// `{"type": "pocket", "floor": "f1/end/e0"}`.
    Definition,
    /// A list of curves in sketch coordinates, such as
    /// `[{"type": "line", "start": [0, 0], "end": [10, 0]}]`; arcs have
    /// `center`, `start` and `end` (counter-clockwise), circles `center`
    /// and `radius`.
    Curves,
    /// A list of sketch points, each a position `{"x": 1, "y": 2}` or the id
    /// of an existing point, such as `[{"x": 0, "y": 0}, 4, {"x": 9, "y": 2}]`.
    Points,
    /// What a projected edge looks like in the sketch plane, as the API
    /// computes it: `{"type": "line", "start": {"x": 0, "y": 0}, "end": ...}`.
    /// Not typed by hand.
    Shape,
}

/// One argument a command accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ArgSpec {
    /// The argument's key in the JSON object.
    pub name: &'static str,
    /// Its type.
    pub kind: ArgKind,
    /// Whether it must be given.
    pub required: bool,
    /// What it means, for help text and forms.
    pub description: &'static str,
}

type Builder = fn(&Map<String, Value>) -> Result<Box<dyn Command>, String>;

/// A registered command: its name, description, arguments and builder.
#[derive(Debug, Clone, Serialize)]
pub struct CommandSpec {
    /// The name commands are built by, such as `parameter.set`.
    pub name: &'static str,
    /// What the command does.
    pub description: &'static str,
    /// The arguments it accepts.
    pub args: &'static [ArgSpec],
    #[serde(skip)]
    build: Builder,
}

/// Every command that can be built by name.
#[derive(Debug, Clone)]
pub struct Registry {
    commands: BTreeMap<&'static str, CommandSpec>,
}

impl Default for Registry {
    fn default() -> Self {
        Self::standard()
    }
}

impl Registry {
    /// The registry of built-in commands.
    #[must_use]
    pub fn standard() -> Self {
        let specs = [
            CommandSpec {
                name: "document.rename",
                description: "Rename the document.",
                args: &[ArgSpec {
                    name: "name",
                    kind: ArgKind::Text,
                    required: true,
                    description: "The new name.",
                }],
                build: |args| Ok(Box::new(RenameDocument::new(&text(args, "name")?))),
            },
            CommandSpec {
                name: "document.set_units",
                description: "Show, type and post lengths in millimetres or inches.",
                args: &[ArgSpec {
                    name: "units",
                    kind: ArgKind::Text,
                    required: true,
                    description: "mm or inch.",
                }],
                build: |args| {
                    let units = match text(args, "units")?.as_str() {
                        "mm" => LengthUnits::Millimetre,
                        "inch" => LengthUnits::Inch,
                        other => return Err(format!("unknown units {other:?}: use mm or inch")),
                    };
                    Ok(Box::new(SetUnits::new(units)))
                },
            },
            CommandSpec {
                name: "parameter.set",
                description: "Create a parameter, or change an existing one.",
                args: &[
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: true,
                        description: "Letters, digits and underscores, starting with a letter.",
                    },
                    ArgSpec {
                        name: "value",
                        kind: ArgKind::Number,
                        required: true,
                        description: "The value. Lengths are millimetres.",
                    },
                    ArgSpec {
                        name: "unit",
                        kind: ArgKind::Unit,
                        required: true,
                        description: "mm, deg or none.",
                    },
                    ArgSpec {
                        name: "comment",
                        kind: ArgKind::Text,
                        required: false,
                        description: "An optional note.",
                    },
                ],
                build: |args| {
                    let unit_symbol = text(args, "unit")?;
                    let unit = Unit::from_symbol(&unit_symbol).ok_or_else(|| {
                        format!("unknown unit {unit_symbol:?}; use mm, deg or none")
                    })?;
                    let mut parameter = Parameter::new(number(args, "value")?, unit);
                    if args.contains_key("comment") {
                        parameter.comment = text(args, "comment")?;
                    }
                    Ok(Box::new(SetParameter::new(&text(args, "name")?, parameter)))
                },
            },
            CommandSpec {
                name: "parameter.remove",
                description: "Delete a parameter.",
                args: &[ArgSpec {
                    name: "name",
                    kind: ArgKind::Text,
                    required: true,
                    description: "The parameter to delete.",
                }],
                build: |args| Ok(Box::new(RemoveParameter::new(&text(args, "name")?))),
            },
            CommandSpec {
                name: "feature.extrude",
                description: "Extrude sketch profiles into a solid, or cut them from it.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "distance",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres along the sketch plane's normal; negative goes the other way.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Operation,
                        required: false,
                        description: "join (default) or cut.",
                    },
                    ArgSpec {
                        name: "profiles",
                        kind: ArgKind::Profiles,
                        required: false,
                        description: "Which regions; by default every region that is material, so a circle inside an outline is a hole.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next ExtrudeN.",
                    },
                    ArgSpec {
                        name: "body",
                        kind: ArgKind::Text,
                        required: false,
                        description: "\"new\" to start a body, or the number of the feature that made the body to join or cut; by default the first body.",
                    },
                ],
                build: |args| {
                    let operation = if args.contains_key("operation") {
                        operation(args)?
                    } else {
                        Operation::Join
                    };
                    let profiles = if args.contains_key("profiles") {
                        Some(profiles(args)?)
                    } else {
                        None
                    };
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    let (distance, expression) = number_or_expression(args, "distance")?;
                    let body = if args.contains_key("body") {
                        Some(body_choice(&text(args, "body")?)?)
                    } else {
                        None
                    };
                    Ok(Box::new(
                        AddExtrude::new(sketch_id(args)?, profiles, distance, operation, name)
                            .with_expression(expression)
                            .with_body(body),
                    ))
                },
            },
            CommandSpec {
                name: "feature.edit_extrude",
                description: "Change an extrusion's distance, operation or profiles.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "distance",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Operation,
                        required: false,
                        description: "join or cut.",
                    },
                    ArgSpec {
                        name: "profiles",
                        kind: ArgKind::Profiles,
                        required: false,
                        description: "Which regions.",
                    },
                ],
                build: |args| {
                    let (distance, expression) = if args.contains_key("distance") {
                        let (d, e) = number_or_expression(args, "distance")?;
                        (Some(d), e)
                    } else {
                        (None, None)
                    };
                    let op = if args.contains_key("operation") {
                        Some(operation(args)?)
                    } else {
                        None
                    };
                    let profiles = if args.contains_key("profiles") {
                        Some(profiles(args)?)
                    } else {
                        None
                    };
                    Ok(Box::new(
                        EditExtrude::new(FeatureId(id(args, "feature")?), distance, op, profiles)
                            .with_expression(expression),
                    ))
                },
            },
            CommandSpec {
                name: "feature.revolve",
                description: "Turn sketch profiles about an axis in their plane into a solid, or cut them from it. The profile may touch the axis but not cross it.",
                args: REVOLVE_ARGS,
                build: |args| {
                    let operation = if args.contains_key("operation") {
                        operation(args)?
                    } else {
                        Operation::Join
                    };
                    let profiles = if args.contains_key("profiles") {
                        Some(profiles(args)?)
                    } else {
                        None
                    };
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    let (angle, expression) = if args.contains_key("angle") {
                        number_or_expression(args, "angle")?
                    } else {
                        (360.0, None)
                    };
                    Ok(Box::new(
                        AddRevolve::new(
                            sketch_id(args)?,
                            profiles,
                            revolve_axis(args)?.unwrap_or(RevolveAxis::SketchY),
                            angle,
                            operation,
                            name,
                        )
                        .with_expression(expression),
                    ))
                },
            },
            CommandSpec {
                name: "feature.edit_revolve",
                description: "Change a revolve's angle, axis, operation or profiles.",
                args: EDIT_REVOLVE_ARGS,
                build: |args| {
                    let (angle, expression) = if args.contains_key("angle") {
                        let (a, e) = number_or_expression(args, "angle")?;
                        (Some(a), e)
                    } else {
                        (None, None)
                    };
                    let op = if args.contains_key("operation") {
                        Some(operation(args)?)
                    } else {
                        None
                    };
                    let profiles = if args.contains_key("profiles") {
                        Some(profiles(args)?)
                    } else {
                        None
                    };
                    Ok(Box::new(
                        EditRevolve::new(
                            FeatureId(id(args, "feature")?),
                            angle,
                            revolve_axis(args)?,
                            op,
                            profiles,
                        )
                        .with_expression(expression),
                    ))
                },
            },
            CommandSpec {
                name: "feature.hole",
                description: "Drill holes at sketch points: simple, counterbored or tapped.",
                args: ADD_HOLE_ARGS,
                build: |args| {
                    let points = if args.contains_key("points") {
                        Some(ids(args, "points")?)
                    } else {
                        None
                    };
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(AddHole::new(
                        sketch_id(args)?,
                        points,
                        hole_spec(args)?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_hole",
                description: "Change a hole's size and type. Give its full specification.",
                args: EDIT_HOLE_ARGS,
                build: |args| {
                    Ok(Box::new(EditHole::new(
                        FeatureId(id(args, "feature")?),
                        hole_spec(args)?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.chamfer",
                description: "Bevel edges at 45°: every edge of the given faces, and single edges.",
                args: &[
                    BLEND_TARGETS[0],
                    BLEND_TARGETS[1],
                    ArgSpec {
                        name: "distance",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres back from the edge on each face.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next ChamferN.",
                    },
                ],
                build: |args| blend(args, BlendKind::Chamfer, "distance"),
            },
            CommandSpec {
                name: "feature.fillet",
                description: "Round edges: every edge of the given faces, and single edges.",
                args: &[
                    BLEND_TARGETS[0],
                    BLEND_TARGETS[1],
                    ArgSpec {
                        name: "radius",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next FilletN.",
                    },
                ],
                build: |args| blend(args, BlendKind::Fillet, "radius"),
            },
            CommandSpec {
                name: "feature.import",
                description: "Add a solid from a STEP or IGES file, kept in the project.",
                args: &[
                    ArgSpec {
                        name: "source",
                        kind: ArgKind::Text,
                        required: true,
                        description: "The file's name, shown in the timeline.",
                    },
                    ArgSpec {
                        name: "content",
                        kind: ArgKind::Text,
                        required: true,
                        description: "The STEP or IGES file's text.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Operation,
                        required: false,
                        description: "join (the default) or cut.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next ImportN.",
                    },
                ],
                build: |args| {
                    let operation = if args.contains_key("operation") {
                        operation(args)?
                    } else {
                        Operation::Join
                    };
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(AddImport::new(
                        text(args, "source")?,
                        text(args, "content")?,
                        operation,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_blend",
                description: "Change a chamfer's distance or a fillet's radius.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "size",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres.",
                    },
                ],
                build: |args| {
                    Ok(Box::new(EditBlend::new(
                        FeatureId(id(args, "feature")?),
                        number(args, "size")?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.shell",
                description: "Hollow the part inward, leaving the given faces open.",
                args: &[
                    ArgSpec {
                        name: "faces",
                        kind: ArgKind::Faces,
                        required: true,
                        description: "The faces left open, by name.",
                    },
                    ArgSpec {
                        name: "thickness",
                        kind: ArgKind::Number,
                        required: true,
                        description: "The wall's thickness in millimetres.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next ShellN.",
                    },
                ],
                build: |args| {
                    let faces: Vec<String> =
                        serde_json::from_value(args.get("faces").cloned().unwrap_or_default())
                            .map_err(|_| String::from("\"faces\" must be a list of face names"))?;
                    if faces.is_empty() {
                        return Err(String::from("give the \"faces\" to leave open"));
                    }
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(AddShell::new(
                        faces,
                        number(args, "thickness")?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.press_pull",
                description: "Move a flat face out of the part, or into it.",
                args: &[
                    ArgSpec {
                        name: "face",
                        kind: ArgKind::Text,
                        required: true,
                        description: "The flat face, by name.",
                    },
                    ArgSpec {
                        name: "distance",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres along the face's outward normal; negative is inward.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next PressPullN.",
                    },
                ],
                build: |args| {
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(AddPressPull::new(
                        text(args, "face")?,
                        number(args, "distance")?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_press_pull",
                description: "Change a press/pull's distance.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "distance",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres; negative is inward.",
                    },
                ],
                build: |args| {
                    Ok(Box::new(EditPressPull::new(
                        FeatureId(id(args, "feature")?),
                        number(args, "distance")?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.rib",
                description: "Add a web from a sketch's open chain of lines and arcs to the part, half its thickness each side of the sketch plane.",
                args: &[
                    ArgSpec {
                        name: "sketch",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The sketch holding the chain.",
                    },
                    ArgSpec {
                        name: "thickness",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "flip",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "Fill to the other side, when both sides could.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next RibN.",
                    },
                ],
                build: |args| {
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(AddRib::new(
                        sketch_id(args)?,
                        number(args, "thickness")?,
                        args.contains_key("flip") && boolean(args, "flip")?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_rib",
                description: "Change a rib's thickness and side.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "thickness",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "flip",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "Fill to the other side.",
                    },
                ],
                build: |args| {
                    Ok(Box::new(EditRib::new(
                        FeatureId(id(args, "feature")?),
                        number(args, "thickness")?,
                        args.contains_key("flip") && boolean(args, "flip")?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.draft",
                description: "Slope faces about a flat neutral face, so a moulded or cast part comes free. A positive angle narrows the part going away from the neutral face.",
                args: &[
                    ArgSpec {
                        name: "faces",
                        kind: ArgKind::Faces,
                        required: true,
                        description: "The faces sloped, by name.",
                    },
                    ArgSpec {
                        name: "neutral",
                        kind: ArgKind::Text,
                        required: true,
                        description: "The flat face whose plane stays as it is.",
                    },
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Degrees, 0.01 to 45 either way.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next DraftN.",
                    },
                ],
                build: |args| {
                    let faces: Vec<String> =
                        serde_json::from_value(args.get("faces").cloned().unwrap_or_default())
                            .map_err(|_| String::from("\"faces\" must be a list of face names"))?;
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(AddDraft::new(
                        faces,
                        text(args, "neutral")?,
                        number(args, "angle")?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_draft",
                description: "Change a draft's angle.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Degrees.",
                    },
                ],
                build: |args| {
                    Ok(Box::new(EditDraft::new(
                        FeatureId(id(args, "feature")?),
                        number(args, "angle")?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.delete_faces",
                description: "Delete faces and let their neighbours close the gap, such as to remove a hole or a fillet.",
                args: &[
                    ArgSpec {
                        name: "faces",
                        kind: ArgKind::Faces,
                        required: true,
                        description: "The faces deleted, by name.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next DeleteFacesN.",
                    },
                ],
                build: |args| {
                    let faces: Vec<String> =
                        serde_json::from_value(args.get("faces").cloned().unwrap_or_default())
                            .map_err(|_| String::from("\"faces\" must be a list of face names"))?;
                    if faces.is_empty() {
                        return Err(String::from("give the \"faces\" to delete"));
                    }
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(AddDeleteFaces::new(faces, name)))
                },
            },
            CommandSpec {
                name: "feature.edit_shell",
                description: "Change a shell's wall thickness.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "thickness",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres.",
                    },
                ],
                build: |args| {
                    Ok(Box::new(EditShell::new(
                        FeatureId(id(args, "feature")?),
                        number(args, "thickness")?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.pattern",
                description: "Repeat an extrude or hole in a grid along its sketch's X and Y.",
                args: &[
                    ArgSpec {
                        name: "feature",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The extrude or hole to repeat.",
                    },
                    GRID_ARGS[0],
                    GRID_ARGS[1],
                    GRID_ARGS[2],
                    GRID_ARGS[3],
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next PatternN.",
                    },
                ],
                build: |args| {
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(SetPattern::add(
                        FeatureId(id(args, "feature")?),
                        grid(args)?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_pattern",
                description: "Change a pattern's grid.",
                args: &[
                    FEATURE,
                    GRID_ARGS[0],
                    GRID_ARGS[1],
                    GRID_ARGS[2],
                    GRID_ARGS[3],
                ],
                build: |args| {
                    Ok(Box::new(SetPattern::edit(
                        FeatureId(id(args, "feature")?),
                        grid(args)?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.circular_pattern",
                description: "Repeat an extrude, hole or revolve turned about its sketch's normal through a point.",
                args: &[
                    ArgSpec {
                        name: "feature",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The extrude, hole or revolve to repeat.",
                    },
                    CIRCULAR_ARGS[0],
                    CIRCULAR_ARGS[1],
                    CIRCULAR_ARGS[2],
                    CIRCULAR_ARGS[3],
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next CircularPatternN.",
                    },
                ],
                build: |args| {
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(SetCircularPattern::add(
                        FeatureId(id(args, "feature")?),
                        id(args, "count")?,
                        circular_angle(args)?,
                        circular_center(args)?,
                        axis_work(args)?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_circular_pattern",
                description: "Change a circular pattern's count, angle and centre.",
                args: &[
                    FEATURE,
                    CIRCULAR_ARGS[0],
                    CIRCULAR_ARGS[1],
                    CIRCULAR_ARGS[2],
                    CIRCULAR_ARGS[3],
                ],
                build: |args| {
                    Ok(Box::new(SetCircularPattern::edit(
                        FeatureId(id(args, "feature")?),
                        id(args, "count")?,
                        circular_angle(args)?,
                        circular_center(args)?,
                        axis_work(args)?,
                    )))
                },
            },
            CommandSpec {
                name: "feature.sweep",
                description: "Carry a sketch's outline along a path of lines and arcs drawn in another sketch.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "path",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The sketch with the path: one open, smooth chain starting on the outline's plane.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Operation,
                        required: false,
                        description: "join (default) or cut.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next SweepN.",
                    },
                ],
                build: |args| {
                    let sketch = sketch_id(args)?;
                    let path = SketchId(id(args, "path")?);
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    let operation = if args.contains_key("operation") {
                        operation(args)?
                    } else {
                        Operation::Join
                    };
                    Ok(Box::new(AddSweep::new(sketch, path, operation, name)))
                },
            },
            CommandSpec {
                name: "sheet.base",
                description: "Make a sheet-metal blank from a sketch: straight outline, round holes.",
                args: &[
                    ArgSpec {
                        name: "sketch",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The blank's sketch.",
                    },
                    ArgSpec {
                        name: "thickness",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Sheet thickness, mm.",
                    },
                    ArgSpec {
                        name: "radius",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Inside bend radius, mm; the thickness by default.",
                    },
                    ArgSpec {
                        name: "k_factor",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Neutral axis, 0 to 1; 0.44 by default.",
                    },
                ],
                build: |args| {
                    let thickness = number(args, "thickness")?;
                    Ok(Box::new(crate::feature_commands::SheetMetal::new(
                        crate::feature_commands::SheetChange::Base {
                            sketch: SketchId(id(args, "sketch")?),
                            sheet: cndt_model::sheet::SheetSpec {
                                thickness,
                                radius: optional_number(args, "radius")?.unwrap_or(thickness),
                                k_factor: optional_number(args, "k_factor")?.unwrap_or(0.44),
                                folds: Vec::new(),
                            },
                        },
                    )))
                },
            },
            CommandSpec {
                name: "sheet.flange",
                description: "Add a wall on a straight edge of a blank.",
                args: &[
                    ArgSpec {
                        name: "sheet",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The feature that made the blank.",
                    },
                    ArgSpec {
                        name: "edge",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The line of the blank's sketch.",
                    },
                    ArgSpec {
                        name: "length",
                        kind: ArgKind::Number,
                        required: true,
                        description: "The flat wall beyond the bend, mm.",
                    },
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Degrees turned, 90 by default; negative folds down.",
                    },
                ],
                build: |args| {
                    let angle = optional_number(args, "angle")?.unwrap_or(90.0);
                    Ok(Box::new(crate::feature_commands::SheetMetal::new(
                        crate::feature_commands::SheetChange::Fold {
                            sheet: FeatureId(id(args, "sheet")?),
                            fold: cndt_model::sheet::Fold::Flange {
                                edge: EntityId(id(args, "edge")?),
                                length: number(args, "length")?,
                                angle,
                            },
                        },
                    )))
                },
            },
            CommandSpec {
                name: "sheet.bend",
                description: "Fold a blank along a construction line of its sketch.",
                args: &[
                    ArgSpec {
                        name: "sheet",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The feature that made the blank.",
                    },
                    ArgSpec {
                        name: "line",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The construction line in the middle of the bend.",
                    },
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Degrees turned, 90 by default; negative folds down.",
                    },
                ],
                build: |args| {
                    let angle = optional_number(args, "angle")?.unwrap_or(90.0);
                    Ok(Box::new(crate::feature_commands::SheetMetal::new(
                        crate::feature_commands::SheetChange::Fold {
                            sheet: FeatureId(id(args, "sheet")?),
                            fold: cndt_model::sheet::Fold::Bend {
                                line: EntityId(id(args, "line")?),
                                angle,
                            },
                        },
                    )))
                },
            },
            CommandSpec {
                name: "feature.surface",
                description: "Make or change a surface body: extrude, revolve, loft, patch, trim, stitch, or thicken into a solid.",
                args: &[
                    ArgSpec {
                        name: "type",
                        kind: ArgKind::Text,
                        required: true,
                        description: "extrude, revolve, loft, patch, trim, stitch or thicken.",
                    },
                    ArgSpec {
                        name: "sketch",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For extrude, revolve, patch and trim.",
                    },
                    ArgSpec {
                        name: "distance",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For extrude: mm along the sketch's normal.",
                    },
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For revolve: degrees; 360 by default.",
                    },
                    ArgSpec {
                        name: "axis",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For revolve: x or y (default) of the sketch.",
                    },
                    ArgSpec {
                        name: "axis_line",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For revolve: a sketch line to turn about.",
                    },
                    ArgSpec {
                        name: "sketches",
                        kind: ArgKind::Ids,
                        required: false,
                        description: "For loft: two or more, in order.",
                    },
                    ArgSpec {
                        name: "surface",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For trim and thicken: the feature that made the surface.",
                    },
                    ArgSpec {
                        name: "surfaces",
                        kind: ArgKind::Ids,
                        required: false,
                        description: "For stitch: the features that made them.",
                    },
                    ArgSpec {
                        name: "keep_inside",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "For trim: keep what is inside the outline.",
                    },
                    ArgSpec {
                        name: "thickness",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For thicken: mm; the sign picks the side.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next SurfaceN.",
                    },
                ],
                build: |args| {
                    use cndt_model::SurfaceOp;
                    let sketch = || id(args, "sketch").map(SketchId);
                    let surface = || id(args, "surface").map(FeatureId);
                    let op = match text(args, "type")?.as_str() {
                        "extrude" => SurfaceOp::Extrude {
                            sketch: sketch()?,
                            distance: number(args, "distance")?,
                        },
                        "revolve" => SurfaceOp::Revolve {
                            sketch: sketch()?,
                            axis: revolve_axis(args)?.unwrap_or(RevolveAxis::SketchY),
                            angle: optional_number(args, "angle")?.unwrap_or(360.0),
                        },
                        "loft" => SurfaceOp::Loft {
                            sketches: ids(args, "sketches")?
                                .into_iter()
                                .map(|s| SketchId(s.0))
                                .collect(),
                        },
                        "patch" => SurfaceOp::Patch { sketch: sketch()? },
                        "trim" => SurfaceOp::Trim {
                            surface: surface()?,
                            sketch: sketch()?,
                            keep_inside: args.contains_key("keep_inside")
                                && boolean(args, "keep_inside")?,
                        },
                        "stitch" => SurfaceOp::Stitch {
                            surfaces: ids(args, "surfaces")?
                                .into_iter()
                                .map(|s| FeatureId(s.0))
                                .collect(),
                        },
                        "thicken" => SurfaceOp::Thicken {
                            surface: surface()?,
                            thickness: number(args, "thickness")?,
                        },
                        other => return Err(format!("there is no surface type {other}")),
                    };
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(crate::feature_commands::AddSurface::new(op, name)))
                },
            },
            CommandSpec {
                name: "feature.loft",
                description: "Make a solid through the outlines of two or more sketches, or cut it from the part.",
                args: &[
                    ArgSpec {
                        name: "sketches",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "The sketches, first to last; each with one closed outline.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Operation,
                        required: false,
                        description: "join (default) or cut.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next LoftN.",
                    },
                ],
                build: |args| {
                    let sketches = ids(args, "sketches")?
                        .into_iter()
                        .map(|sketch| SketchId(sketch.0))
                        .collect();
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    let operation = if args.contains_key("operation") {
                        operation(args)?
                    } else {
                        Operation::Join
                    };
                    Ok(Box::new(AddLoft::new(sketches, operation, name)))
                },
            },
            CommandSpec {
                name: "feature.combine",
                description: "Join, cut or intersect bodies. A body is named by the feature that made it.",
                args: &[
                    ArgSpec {
                        name: "target",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The body to change.",
                    },
                    ArgSpec {
                        name: "tools",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "The bodies to put to it.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Text,
                        required: true,
                        description: "join, cut or intersect.",
                    },
                    ArgSpec {
                        name: "keep_tools",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "Keep the tool bodies; by default they are used up.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next CombineN.",
                    },
                ],
                build: |args| {
                    let target = FeatureId(id(args, "target")?);
                    let tools = ids(args, "tools")?
                        .into_iter()
                        .map(|tool| FeatureId(tool.0))
                        .collect();
                    let keep_tools =
                        args.contains_key("keep_tools") && boolean(args, "keep_tools")?;
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    let operation = match text(args, "operation")?.as_str() {
                        "join" => CombineOperation::Join,
                        "cut" => CombineOperation::Cut,
                        "intersect" => CombineOperation::Intersect,
                        other => {
                            return Err(format!(
                                "unknown operation {other:?}; use join, cut or intersect"
                            ));
                        }
                    };
                    Ok(Box::new(AddCombine::new(
                        target, tools, operation, keep_tools, name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.mirror",
                description: "Add the mirror image of an extrude, hole or revolve.",
                args: &[
                    ArgSpec {
                        name: "feature",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The extrude, hole or revolve to mirror.",
                    },
                    MIRROR_PLANE,
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next MirrorN.",
                    },
                ],
                build: |args| {
                    let name = if args.contains_key("name") {
                        Some(text(args, "name")?)
                    } else {
                        None
                    };
                    Ok(Box::new(SetMirror::add(
                        FeatureId(id(args, "feature")?),
                        mirror_plane(args)?,
                        name,
                    )))
                },
            },
            CommandSpec {
                name: "feature.edit_mirror",
                description: "Change the plane a mirror reflects in.",
                args: &[FEATURE, MIRROR_PLANE],
                build: |args| {
                    Ok(Box::new(SetMirror::edit(
                        FeatureId(id(args, "feature")?),
                        mirror_plane(args)?,
                    )))
                },
            },
            CommandSpec {
                name: "assembly.add",
                description: "Make a component from bodies of the design, to place and joint.",
                args: &[
                    ArgSpec {
                        name: "bodies",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "The features that made the bodies.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to Part N.",
                    },
                ],
                build: |args| {
                    let bodies = ids(args, "bodies")?
                        .into_iter()
                        .map(|id| FeatureId(id.0))
                        .collect();
                    let name = if args.contains_key("name") {
                        text(args, "name")?
                    } else {
                        String::new()
                    };
                    Ok(Box::new(EditAssembly::new(AssemblyChange::Add {
                        name,
                        bodies,
                    })))
                },
            },
            CommandSpec {
                name: "assembly.place",
                description: "Move a component from where it was designed: turned about X, Y and Z, then moved. What is left out is zero.",
                args: &[
                    ArgSpec {
                        name: "component",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The component's number.",
                    },
                    ArgSpec {
                        name: "x",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "y",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "z",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "rx",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Degrees about X.",
                    },
                    ArgSpec {
                        name: "ry",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Degrees about Y.",
                    },
                    ArgSpec {
                        name: "rz",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Degrees about Z.",
                    },
                ],
                build: |args| {
                    let get = |key| optional_number(args, key).map(|v| v.unwrap_or(0.0));
                    Ok(Box::new(EditAssembly::new(AssemblyChange::Place {
                        component: id(args, "component")?,
                        translate: [get("x")?, get("y")?, get("z")?],
                        rotate: [get("rx")?, get("ry")?, get("rz")?],
                    })))
                },
            },
            CommandSpec {
                name: "assembly.remove",
                description: "Delete a component and the joints on it.",
                args: &[ArgSpec {
                    name: "component",
                    kind: ArgKind::Id,
                    required: true,
                    description: "The component's number.",
                }],
                build: |args| {
                    Ok(Box::new(EditAssembly::new(AssemblyChange::Remove {
                        component: id(args, "component")?,
                    })))
                },
            },
            CommandSpec {
                name: "assembly.joint",
                description: "Tie a child component to a parent: rigid, revolute about a face's axis, or a slider along it.",
                args: &[
                    ArgSpec {
                        name: "type",
                        kind: ArgKind::Text,
                        required: true,
                        description: "rigid, revolute or slider.",
                    },
                    ArgSpec {
                        name: "parent",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The component it hangs from.",
                    },
                    ArgSpec {
                        name: "child",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The component that moves.",
                    },
                    ArgSpec {
                        name: "face",
                        kind: ArgKind::Text,
                        required: false,
                        description: "A face of the parent: a round one's axis, or a flat one's normal.",
                    },
                    ArgSpec {
                        name: "value",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Degrees turned or mm slid (default 0).",
                    },
                    ArgSpec {
                        name: "min",
                        kind: ArgKind::Number,
                        required: false,
                        description: "The least the value may be.",
                    },
                    ArgSpec {
                        name: "max",
                        kind: ArgKind::Number,
                        required: false,
                        description: "The most.",
                    },
                ],
                build: |args| {
                    let kind = serde_json::from_value(Value::String(text(args, "type")?))
                        .map_err(|_| String::from("\"type\" is rigid, revolute or slider"))?;
                    let face = if args.contains_key("face") {
                        text(args, "face")?
                    } else {
                        String::new()
                    };
                    Ok(Box::new(EditAssembly::new(AssemblyChange::Joint(
                        cndt_model::assembly::Joint {
                            id: 0,
                            kind,
                            parent: id(args, "parent")?,
                            child: id(args, "child")?,
                            face,
                            value: optional_number(args, "value")?.unwrap_or(0.0),
                            min: optional_number(args, "min")?,
                            max: optional_number(args, "max")?,
                        },
                    ))))
                },
            },
            CommandSpec {
                name: "assembly.set_joint",
                description: "Turn or slide a joint.",
                args: &[
                    ArgSpec {
                        name: "joint",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The joint's number.",
                    },
                    ArgSpec {
                        name: "value",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Degrees or mm.",
                    },
                ],
                build: |args| {
                    Ok(Box::new(EditAssembly::new(AssemblyChange::SetJoint {
                        joint: id(args, "joint")?,
                        value: number(args, "value")?,
                    })))
                },
            },
            CommandSpec {
                name: "assembly.remove_joint",
                description: "Delete a joint.",
                args: &[ArgSpec {
                    name: "joint",
                    kind: ArgKind::Id,
                    required: true,
                    description: "The joint's number.",
                }],
                build: |args| {
                    Ok(Box::new(EditAssembly::new(AssemblyChange::RemoveJoint {
                        joint: id(args, "joint")?,
                    })))
                },
            },
            CommandSpec {
                name: "drawing.set",
                description: "Set the drawing sheet: paper, scale and title block. What is left out stays as it was.",
                args: &[
                    ArgSpec {
                        name: "sheet",
                        kind: ArgKind::Text,
                        required: false,
                        description: "a4, a3, letter or tabloid.",
                    },
                    ArgSpec {
                        name: "scale",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Sheet mm per part mm, such as 0.5 for 1:2; 0 chooses one that fits.",
                    },
                    ArgSpec {
                        name: "no_hidden",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "Leave out hidden lines.",
                    },
                    ArgSpec {
                        name: "title",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the document's name.",
                    },
                    ArgSpec {
                        name: "number",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Drawing or part number.",
                    },
                    ArgSpec {
                        name: "revision",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Revision.",
                    },
                    ArgSpec {
                        name: "drawn_by",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Who drew it.",
                    },
                    ArgSpec {
                        name: "date",
                        kind: ArgKind::Text,
                        required: false,
                        description: "As it should be shown.",
                    },
                    ArgSpec {
                        name: "material",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Material.",
                    },
                    ArgSpec {
                        name: "section",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Axis the section view's cut is square to: x, y or z; none removes it.",
                    },
                    ArgSpec {
                        name: "section_at",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Where the cut is along that axis, in model mm.",
                    },
                ],
                build: |args| {
                    let mut change = Map::new();
                    for key in [
                        "sheet", "title", "number", "revision", "drawn_by", "date", "material",
                    ] {
                        if args.contains_key(key) {
                            change.insert(key.to_owned(), Value::String(text(args, key)?));
                        }
                    }
                    if args.contains_key("no_hidden") {
                        change.insert(
                            String::from("no_hidden"),
                            boolean(args, "no_hidden")?.into(),
                        );
                    }
                    if let Some(scale) = optional_number(args, "scale")? {
                        change.insert(String::from("scale"), scale.into());
                    }
                    if let Some(sheet) = change.get("sheet") {
                        serde_json::from_value::<cndt_model::drawing::SheetSize>(sheet.clone())
                            .map_err(|_| String::from("\"sheet\" is a4, a3, letter or tabloid"))?;
                    }
                    match args
                        .get("section")
                        .map(|_| text(args, "section"))
                        .transpose()?
                    {
                        Some(axis) if axis == "none" => {
                            change.insert(String::from("section"), Value::Null);
                        }
                        Some(axis) => {
                            let section = serde_json::json!({
                                "axis": axis,
                                "at": optional_number(args, "section_at")?.unwrap_or(0.0),
                            });
                            serde_json::from_value::<cndt_model::drawing::Section>(section.clone())
                                .map_err(|_| String::from("\"section\" is x, y, z or none"))?;
                            change.insert(String::from("section"), section);
                        }
                        None => {
                            if args.contains_key("section_at") {
                                return Err(String::from("\"section_at\" needs \"section\""));
                            }
                        }
                    }
                    if change.is_empty() {
                        return Err(String::from(
                            "give something to change, such as \"title\" or \"sheet\"",
                        ));
                    }
                    Ok(Box::new(SetDrawing::new(change)))
                },
            },
            CommandSpec {
                name: "drawing.annotate",
                description: "Add a dimension, hole callout or note to the drawing.",
                args: &[
                    ArgSpec {
                        name: "type",
                        kind: ArgKind::Text,
                        required: true,
                        description: "overall, distance, diameter, hole_callout or note.",
                    },
                    ArgSpec {
                        name: "view",
                        kind: ArgKind::Text,
                        required: false,
                        description: "front, top, right or section.",
                    },
                    ArgSpec {
                        name: "vertical",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "For overall: the height instead of the width.",
                    },
                    ArgSpec {
                        name: "from",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For distance: a flat face, by name.",
                    },
                    ArgSpec {
                        name: "to",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For distance: the face parallel to it.",
                    },
                    ArgSpec {
                        name: "face",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For diameter and hole_callout: the round face.",
                    },
                    ArgSpec {
                        name: "x",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For note: sheet mm from the left.",
                    },
                    ArgSpec {
                        name: "y",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For note: sheet mm from the bottom.",
                    },
                    ArgSpec {
                        name: "text",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For note: the words.",
                    },
                ],
                build: |args| {
                    let mut value = Map::new();
                    for key in ["type", "view", "from", "to", "face", "text"] {
                        if args.contains_key(key) {
                            value.insert(key.to_owned(), Value::String(text(args, key)?));
                        }
                    }
                    if args.contains_key("vertical") {
                        value.insert(String::from("vertical"), boolean(args, "vertical")?.into());
                    }
                    for key in ["x", "y"] {
                        if let Some(v) = optional_number(args, key)? {
                            value.insert(key.to_owned(), v.into());
                        }
                    }
                    let annotation = serde_json::from_value(Value::Object(value))
                        .map_err(|e| format!("annotation: {e}"))?;
                    Ok(Box::new(EditAnnotation::add(annotation)))
                },
            },
            CommandSpec {
                name: "drawing.remove",
                description: "Delete a dimension, callout or note from the drawing.",
                args: &[ArgSpec {
                    name: "annotation",
                    kind: ArgKind::Id,
                    required: true,
                    description: "Its number.",
                }],
                build: |args| Ok(Box::new(EditAnnotation::remove(id(args, "annotation")?))),
            },
            CommandSpec {
                name: "cam.set_stock",
                description: "Set the raw stock: the part's box plus allowances.",
                args: &[
                    ArgSpec {
                        name: "side",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres on each of the four sides.",
                    },
                    ArgSpec {
                        name: "top",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres above the part.",
                    },
                    ArgSpec {
                        name: "bottom",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres below the part.",
                    },
                ],
                build: |args| {
                    let stock = cndt_model::cam::Stock {
                        side: number(args, "side")?,
                        top: number(args, "top")?,
                        bottom: number(args, "bottom")?,
                    };
                    cam("cam.set_stock", cndt_model::cam::CamEdit::SetStock(stock))
                },
            },
            CommandSpec {
                name: "cam.add_setup",
                description: "Add a setup: which side faces the spindle, and the work offset. The first setup brings in the default tool library.",
                args: &[
                    ArgSpec {
                        name: "side",
                        kind: ArgKind::Text,
                        required: true,
                        description: "top; bottom for the part turned over; front, back, left or right for a side turned a quarter to the spindle.",
                    },
                    ArgSpec {
                        name: "flip_about",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For the bottom: x (the default) or y, the model axis the part is turned about. A horizontal's B table turns it about the upright axis.",
                    },
                    ArgSpec {
                        name: "index",
                        kind: ArgKind::Number,
                        required: false,
                        description: "B angle in degrees (0 to under 360) when the rotary table, not the operator, turns this side to the spindle.",
                    },
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For side turned: degrees the part is turned about model Y to bring the face to the spindle (0 the top, 90 the right).",
                    },
                    ArgSpec {
                        name: "work_offset",
                        kind: ArgKind::Id,
                        required: false,
                        description: "1 (G54, the default) to 6 (G59).",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to Setup N (side).",
                    },
                ],
                build: |args| {
                    let work_offset = if args.contains_key("work_offset") {
                        u8::try_from(id(args, "work_offset")?)
                            .map_err(|_| String::from("\"work_offset\" must be 1 to 6"))?
                    } else {
                        1
                    };
                    let name = if args.contains_key("name") {
                        text(args, "name")?
                    } else {
                        String::new()
                    };
                    cam(
                        "cam.add_setup",
                        cndt_model::cam::CamEdit::AddSetup {
                            name,
                            side: side(args)?,
                            work_offset,
                            flip_about: if args.contains_key("flip_about") {
                                match text(args, "flip_about")?.as_str() {
                                    "x" => cndt_model::cam::FlipAxis::X,
                                    "y" => cndt_model::cam::FlipAxis::Y,
                                    other => {
                                        return Err(format!(
                                            "unknown flip axis {other:?}; use x or y"
                                        ));
                                    }
                                }
                            } else {
                                cndt_model::cam::FlipAxis::X
                            },
                            index: optional_number(args, "index")?,
                            angle: optional_number(args, "angle")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.set_repeat",
                description: "Run a setup's program at further work offsets too, for identical parts held side by side. The tool goes home between parts. An empty list runs it once.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "offsets",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "The other work offsets, 1 (G54) to 6 (G59), such as [2, 3].",
                    },
                    ArgSpec {
                        name: "by_tool",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "Each tool does every part before the next tool.",
                    },
                ],
                build: |args| {
                    let offsets = ids(args, "offsets")?
                        .into_iter()
                        .map(|id| {
                            u8::try_from(id.0).map_err(|_| String::from("\"offsets\" are 1 to 6"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    cam(
                        "cam.set_repeat",
                        cndt_model::cam::CamEdit::SetRepeat {
                            setup: id(args, "setup")?,
                            offsets,
                            by_tool: args.contains_key("by_tool") && boolean(args, "by_tool")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.set_setup_body",
                description: "Choose which body a setup machines, when the part has several.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "body",
                        kind: ArgKind::Id,
                        required: false,
                        description: "The feature that made the body; leave out for the only one.",
                    },
                ],
                build: |args| {
                    let body = if args.contains_key("body") {
                        Some(FeatureId(id(args, "body")?))
                    } else {
                        None
                    };
                    cam(
                        "cam.set_setup_body",
                        cndt_model::cam::CamEdit::SetBody {
                            setup: id(args, "setup")?,
                            body,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.add_fixture",
                description: "Add a clamp or plate to a setup, in program coordinates. The simulation checks every tool against it; enter it at least as large as it is.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: true,
                        description: "Unique in the setup.",
                    },
                    ArgSpec {
                        name: "x",
                        kind: ArgKind::Number,
                        required: true,
                        description: "X of its middle.",
                    },
                    ArgSpec {
                        name: "y",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Y of its middle.",
                    },
                    ArgSpec {
                        name: "top",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Program Z of its top.",
                    },
                    ArgSpec {
                        name: "width",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For a box: size along X.",
                    },
                    ArgSpec {
                        name: "length",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For a box: size along Y.",
                    },
                    ArgSpec {
                        name: "diameter",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For a cylinder.",
                    },
                    ArgSpec {
                        name: "shape",
                        kind: ArgKind::Text,
                        required: true,
                        description: "box or cylinder.",
                    },
                ],
                build: |args| {
                    let setup = id(args, "setup")?;
                    let name = text(args, "name")?;
                    let (x, y) = (number(args, "x")?, number(args, "y")?);
                    let top = number(args, "top")?;
                    let width = optional_number(args, "width")?;
                    let length = optional_number(args, "length")?;
                    let diameter = optional_number(args, "diameter")?;
                    let shape = match (text(args, "shape")?.as_str(), width, length, diameter) {
                        ("box", Some(width), Some(length), None) => {
                            cndt_model::cam::FixtureShape::Box { width, length }
                        }
                        ("cylinder", None, None, Some(diameter)) => {
                            cndt_model::cam::FixtureShape::Cylinder { diameter }
                        }
                        ("box", ..) => {
                            return Err(String::from("a box takes \"width\" and \"length\""));
                        }
                        ("cylinder", ..) => {
                            return Err(String::from("a cylinder takes \"diameter\""));
                        }
                        (other, ..) => {
                            return Err(format!("unknown shape {other:?}; use box or cylinder"));
                        }
                    };
                    cam(
                        "cam.add_fixture",
                        cndt_model::cam::CamEdit::AddFixture {
                            setup,
                            fixture: cndt_model::cam::Fixture {
                                name,
                                x,
                                y,
                                top,
                                shape,
                            },
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.remove_fixture",
                description: "Delete a setup's fixture.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: true,
                        description: "The fixture's name.",
                    },
                ],
                build: |args| {
                    cam(
                        "cam.remove_fixture",
                        cndt_model::cam::CamEdit::RemoveFixture {
                            setup: id(args, "setup")?,
                            name: text(args, "name")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.remove_setup",
                description: "Delete a setup and its operations.",
                args: &[ArgSpec {
                    name: "setup",
                    kind: ArgKind::Id,
                    required: true,
                    description: "The setup's id.",
                }],
                build: |args| {
                    cam(
                        "cam.remove_setup",
                        cndt_model::cam::CamEdit::RemoveSetup(id(args, "setup")?),
                    )
                },
            },
            CommandSpec {
                name: "cam.add_operation",
                description: "Add an operation at the end of a setup. Kinds: face (face the stock down to the part), contour (follow a face's outline outside it), pocket (clear down to a floor face), holes (spot, drill, tap and ream every hole facing the spindle), surface (3D finishing with a ball end mill), rough (3D roughing above the part with a flat end mill), waterline (level lines with a ball end mill, for steep walls), pencil (a ball end mill along inside corners; these two follow rough or surface) and engrave (a sketch's lines, curves and text).",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "type",
                        kind: ArgKind::Text,
                        required: true,
                        description: "face, contour, pocket, holes, chamfer, surface, rough, waterline, pencil, engrave, probe, turn, wire or swarf",
                    },
                    ArgSpec {
                        name: "width",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For chamfer: the chamfer's width in mm, as modelled.",
                    },
                    ArgSpec {
                        name: "floor",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For pocket: the pocket's flat floor face.",
                    },
                    ArgSpec {
                        name: "finish",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For pocket: mm the roughing leaves on the walls, taken off by one full-depth finishing lap.",
                    },
                    ArgSpec {
                        name: "compensation",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "For contour, and pocket with a finish allowance: cutter compensation (G41) with a wear offset on the finishing pass.",
                    },
                    ArgSpec {
                        name: "lead",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For contour and a pocket's finishing lap: line (default) or arc lead-in and lead-out.",
                    },
                    ArgSpec {
                        name: "lead_size",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For lead: the arc's radius or the line's length in mm.",
                    },
                    ArgSpec {
                        name: "entry",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For contour and pocket: auto (default), plunge, ramp or helix.",
                    },
                    ArgSpec {
                        name: "tabs",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For contour: how many holding tabs to leave.",
                    },
                    ArgSpec {
                        name: "tab_width",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For tabs: each one's width in mm (default 5).",
                    },
                    ArgSpec {
                        name: "tab_height",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For tabs: their height above the bottom of the cut in mm (default 1.5).",
                    },
                    ArgSpec {
                        name: "sketch",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For engrave: the sketch whose lines, curves and text are followed.",
                    },
                    ArgSpec {
                        name: "pattern",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For surface: parallel (default), spiral, radial, scallop or morph.",
                    },
                    ArgSpec {
                        name: "curves",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For morph: the sketch holding the two curves.",
                    },
                    ArgSpec {
                        name: "set_offset",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "For probe: write what is measured into the setup's work offset.",
                    },
                    ArgSpec {
                        name: "tolerance",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For probe checks: the most it may be out in mm (default 0.05).",
                    },
                    ArgSpec {
                        name: "turn",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For turn: face, rough, finish, groove, part, drill, thread or live_drill.",
                    },
                    ArgSpec {
                        name: "cut_depth",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For turn: the roughing cut's depth, or how deep to drill.",
                    },
                    ArgSpec {
                        name: "pitch",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For turn thread: the pitch in mm.",
                    },
                    ArgSpec {
                        name: "hole",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For wire: 0 the face's outside (default), 1 onwards its openings.",
                    },
                    ArgSpec {
                        name: "taper",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For wire: degrees of taper, positive larger at the top.",
                    },
                    ArgSpec {
                        name: "top",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For wire: the face whose outline the upper guide follows.",
                    },
                    ArgSpec {
                        name: "tilt",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For surface: degrees the ball mill leans towards +Y (five axis).",
                    },
                    ArgSpec {
                        name: "rest",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "For pocket: cut only what the earlier pocket on this floor could not reach, with a smaller end mill.",
                    },
                    ArgSpec {
                        name: "trochoidal",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "For pocket: clear a slot wider than the cutter by circles advancing along it.",
                    },
                    ArgSpec {
                        name: "adaptive",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "For pocket: adaptive clearing, holding the width the cutter takes.",
                    },
                    ArgSpec {
                        name: "stepover",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For surface and rough: mm between passes (default 0.1 and 0.4 of the cutter).",
                    },
                    ArgSpec {
                        name: "stepdown",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For rough: the depth of a level (default half the cutter); for waterline: between levels (default a tenth).",
                    },
                    ArgSpec {
                        name: "allowance",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For rough: mm left on the part (default 0.5).",
                    },
                    ArgSpec {
                        name: "step",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For trochoidal: mm each circle advances (default a tenth of the cutter); for adaptive: mm of width taken (default 0.15 of the cutter).",
                    },
                    ArgSpec {
                        name: "tool",
                        kind: ArgKind::Id,
                        required: false,
                        description: "For face and contour: the tool number; by default the first face mill or end mill.",
                    },
                    ArgSpec {
                        name: "face",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For contour: the flat face whose outline is followed; for chamfer: the face whose edges are chamfered.",
                    },
                    ArgSpec {
                        name: "depth",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For contour: millimetres below Z0 (default the face's depth); for engrave: below the sketch (default 0.2).",
                    },
                ],
                build: |args| {
                    let operation = match text(args, "type")?.as_str() {
                        "holes" => cndt_model::cam::OperationDef::Holes,
                        "surface" => cndt_model::cam::OperationDef::Surface {
                            pattern: choice(args, "pattern")?,
                            tilt: optional_number(args, "tilt")?,
                            curves: if args.contains_key("curves") {
                                Some(id(args, "curves")?)
                            } else {
                                None
                            },
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                            stepover: optional_number(args, "stepover")?,
                        },
                        "rough" => cndt_model::cam::OperationDef::Rough {
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                            stepover: optional_number(args, "stepover")?,
                            stepdown: optional_number(args, "stepdown")?,
                            allowance: optional_number(args, "allowance")?,
                        },
                        "waterline" => cndt_model::cam::OperationDef::Waterline {
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                            stepdown: optional_number(args, "stepdown")?,
                        },
                        "pencil" => cndt_model::cam::OperationDef::Pencil {
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                        },
                        "chamfer" => cndt_model::cam::OperationDef::Chamfer {
                            face: text(args, "face")?,
                            width: number(args, "width")?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                        },
                        "pocket" => cndt_model::cam::OperationDef::Pocket {
                            floor: text(args, "floor")?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                            finish: optional_number(args, "finish")?,
                            rest: args.contains_key("rest") && boolean(args, "rest")?,
                            trochoidal: args.contains_key("trochoidal")
                                && boolean(args, "trochoidal")?,
                            adaptive: args.contains_key("adaptive") && boolean(args, "adaptive")?,
                            step: optional_number(args, "step")?,
                            compensation: args.contains_key("compensation")
                                && boolean(args, "compensation")?,
                            lead: choice(args, "lead")?,
                            lead_size: optional_number(args, "lead_size")?,
                            entry: choice(args, "entry")?,
                        },
                        "contour" => cndt_model::cam::OperationDef::Contour {
                            tabs: tabs(args)?,
                            face: text(args, "face")?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                            depth: optional_number(args, "depth")?,
                            compensation: args.contains_key("compensation")
                                && boolean(args, "compensation")?,
                            lead: choice(args, "lead")?,
                            lead_size: optional_number(args, "lead_size")?,
                            entry: choice(args, "entry")?,
                        },
                        "engrave" => cndt_model::cam::OperationDef::Engrave {
                            sketch: id(args, "sketch")?,
                            depth: optional_number(args, "depth")?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                        },
                        "turn" => cndt_model::cam::OperationDef::Turn {
                            kind: serde_json::from_value(
                                args.get("turn").cloned().unwrap_or_default(),
                            )
                            .map_err(|_| {
                                String::from(
                                    "\"turn\" is face, rough, finish, groove, part, drill, thread or live_drill",
                                )
                            })?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                            cut_depth: optional_number(args, "cut_depth")?,
                            allowance: optional_number(args, "allowance")?,
                            pitch: optional_number(args, "pitch")?,
                            face: if args.contains_key("face") {
                                Some(text(args, "face")?)
                            } else {
                                None
                            },
                        },
                        "swarf" => cndt_model::cam::OperationDef::Swarf {
                            face: text(args, "face")?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                        },
                        "wire" => cndt_model::cam::OperationDef::Wire {
                            face: text(args, "face")?,
                            hole: if args.contains_key("hole") {
                                id(args, "hole")?
                            } else {
                                0
                            },
                            lead: optional_number(args, "lead_size")?,
                            taper: optional_number(args, "taper")?,
                            top: if args.contains_key("top") {
                                Some(text(args, "top")?)
                            } else {
                                None
                            },
                        },
                        "probe" => cndt_model::cam::OperationDef::Probe {
                            face: text(args, "face")?,
                            set_offset: args.contains_key("set_offset")
                                && boolean(args, "set_offset")?,
                            tolerance: optional_number(args, "tolerance")?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                        },
                        "face" => cndt_model::cam::OperationDef::Face {
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                        },
                        other => {
                            return Err(format!(
                                "unknown operation {other:?}; use face, contour or holes"
                            ));
                        }
                    };
                    cam(
                        "cam.add_operation",
                        cndt_model::cam::CamEdit::AddOperation {
                            setup: id(args, "setup")?,
                            operation,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.add_operations",
                description: "Add several operations at the end of a setup as one step, such as those the detect request suggests.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "operations",
                        kind: ArgKind::Operations,
                        required: true,
                        description: "The operations, as the document stores them.",
                    },
                ],
                build: |args| {
                    let operations = args
                        .get("operations")
                        .cloned()
                        .ok_or_else(|| String::from("missing argument operations"))
                        .and_then(|value| {
                            serde_json::from_value::<Vec<cndt_model::cam::OperationDef>>(value)
                                .map_err(|e| format!("operations: {e}"))
                        })?;
                    cam(
                        "cam.add_operations",
                        cndt_model::cam::CamEdit::AddOperations {
                            setup: id(args, "setup")?,
                            operations,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.set_operation",
                description: "Change an operation's settings, such as compensation or the finishing allowance. It keeps its place in the setup.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The operation's id.",
                    },
                    ArgSpec {
                        name: "definition",
                        kind: ArgKind::Definition,
                        required: true,
                        description: "The whole operation as the document stores it.",
                    },
                ],
                build: |args| {
                    let definition = args
                        .get("definition")
                        .cloned()
                        .ok_or_else(|| String::from("missing argument definition"))
                        .and_then(|value| {
                            serde_json::from_value::<cndt_model::cam::OperationDef>(value)
                                .map_err(|e| format!("definition: {e}"))
                        })?;
                    cam(
                        "cam.set_operation",
                        cndt_model::cam::CamEdit::SetOperation {
                            setup: id(args, "setup")?,
                            operation: id(args, "operation")?,
                            definition,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.add_lathe_setup",
                description: "Add a lathe setup: the part turns about a model axis through the origin. The first brings in lathe tools.",
                args: &[
                    ArgSpec {
                        name: "stock_diameter",
                        kind: ArgKind::Number,
                        required: true,
                        description: "The bar's diameter in mm.",
                    },
                    ArgSpec {
                        name: "axis",
                        kind: ArgKind::Text,
                        required: false,
                        description: "x, y or z (default): the model axis the spindle turns about.",
                    },
                    ArgSpec {
                        name: "face_stock",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Stock ahead of the front end (default 1).",
                    },
                    ArgSpec {
                        name: "behind",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Bar between the part and the chuck (default 10).",
                    },
                    ArgSpec {
                        name: "work_offset",
                        kind: ArgKind::Id,
                        required: false,
                        description: "1 (G54, the default) to 6 (G59).",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to Setup N (lathe).",
                    },
                ],
                build: |args| {
                    let axis = args
                        .get("axis")
                        .cloned()
                        .unwrap_or_else(|| Value::String(String::from("z")));
                    let axis = serde_json::from_value(axis)
                        .map_err(|_| String::from("\"axis\" is x, y or z"))?;
                    let work_offset = if args.contains_key("work_offset") {
                        u8::try_from(id(args, "work_offset")?)
                            .map_err(|_| String::from("\"work_offset\" is 1 to 6"))?
                    } else {
                        1
                    };
                    cam(
                        "cam.add_lathe_setup",
                        cndt_model::cam::CamEdit::AddLatheSetup {
                            name: if args.contains_key("name") {
                                text(args, "name")?
                            } else {
                                String::new()
                            },
                            lathe: cndt_model::cam::LatheSetup {
                                axis,
                                stock_diameter: number(args, "stock_diameter")?,
                                face_stock: optional_number(args, "face_stock")?.unwrap_or(1.0),
                                behind: optional_number(args, "behind")?.unwrap_or(10.0),
                            },
                            work_offset,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.add_wire_setup",
                description: "Add a wire EDM setup: the wire runs along Z through the part.",
                args: &[
                    ArgSpec {
                        name: "diameter",
                        kind: ArgKind::Number,
                        required: true,
                        description: "The wire's diameter in mm, such as 0.25.",
                    },
                    ArgSpec {
                        name: "gap",
                        kind: ArgKind::Number,
                        required: false,
                        description: "The spark gap on one side in mm (default 0.02).",
                    },
                    ArgSpec {
                        name: "work_offset",
                        kind: ArgKind::Id,
                        required: false,
                        description: "1 (G54, the default) to 6 (G59).",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to Setup N (wire).",
                    },
                ],
                build: |args| {
                    let work_offset = if args.contains_key("work_offset") {
                        u8::try_from(id(args, "work_offset")?)
                            .map_err(|_| String::from("\"work_offset\" is 1 to 6"))?
                    } else {
                        1
                    };
                    cam(
                        "cam.add_wire_setup",
                        cndt_model::cam::CamEdit::AddWireSetup {
                            name: if args.contains_key("name") {
                                text(args, "name")?
                            } else {
                                String::new()
                            },
                            wire: cndt_model::cam::WireSetup {
                                diameter: number(args, "diameter")?,
                                gap: optional_number(args, "gap")?.unwrap_or(0.02),
                            },
                            work_offset,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.add_wrap_setup",
                description: "Add a fourth-axis setup: a sketch engraved round a cylinder turned by the A axis.",
                args: &[
                    ArgSpec {
                        name: "radius",
                        kind: ArgKind::Number,
                        required: true,
                        description: "The cylinder's radius in mm.",
                    },
                    ArgSpec {
                        name: "work_offset",
                        kind: ArgKind::Id,
                        required: false,
                        description: "1 (G54, the default) to 6 (G59).",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to Setup N (wrap).",
                    },
                ],
                build: |args| {
                    let work_offset = if args.contains_key("work_offset") {
                        u8::try_from(id(args, "work_offset")?)
                            .map_err(|_| String::from("\"work_offset\" is 1 to 6"))?
                    } else {
                        1
                    };
                    cam(
                        "cam.add_wrap_setup",
                        cndt_model::cam::CamEdit::AddWrapSetup {
                            name: if args.contains_key("name") {
                                text(args, "name")?
                            } else {
                                String::new()
                            },
                            wrap: cndt_model::cam::WrapSetup {
                                radius: number(args, "radius")?,
                            },
                            work_offset,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.set_tilt",
                description: "Turn a setup to any angle on a tilting rotary table: C about Z, then A about X. With neither, the tilt is removed.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "a",
                        kind: ArgKind::Number,
                        required: false,
                        description: "A axis in degrees, -120 to 120.",
                    },
                    ArgSpec {
                        name: "c",
                        kind: ArgKind::Number,
                        required: false,
                        description: "C axis in degrees, 0 up to 360.",
                    },
                    ArgSpec {
                        name: "table",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "The program turns the table there; otherwise the operator holds the part so.",
                    },
                ],
                build: |args| {
                    let (a, c) = (optional_number(args, "a")?, optional_number(args, "c")?);
                    let table = args.contains_key("table") && boolean(args, "table")?;
                    let tilt = (a.is_some() || c.is_some()).then(|| cndt_model::cam::Tilt {
                        a: a.unwrap_or(0.0),
                        c: c.unwrap_or(0.0),
                        table,
                    });
                    cam(
                        "cam.set_tilt",
                        cndt_model::cam::CamEdit::SetTilt {
                            setup: id(args, "setup")?,
                            tilt,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.remove_operation",
                description: "Delete an operation from a setup.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup's id.",
                    },
                    ArgSpec {
                        name: "operation",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The operation's id.",
                    },
                ],
                build: |args| {
                    cam(
                        "cam.remove_operation",
                        cndt_model::cam::CamEdit::RemoveOperation {
                            setup: id(args, "setup")?,
                            operation: id(args, "operation")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.set_tool",
                description: "Add a tool to the library, or replace one.",
                args: &[
                    ArgSpec {
                        name: "number",
                        kind: ArgKind::Id,
                        required: true,
                        description: "Pocket and length offset number, 1 to 999.",
                    },
                    ArgSpec {
                        name: "kind",
                        kind: ArgKind::Text,
                        required: true,
                        description: "spot_drill, drill, tap, thread_mill, reamer, end_mill, ball_mill, face_mill, chamfer_mill, probe, turning, grooving or threading.",
                    },
                    ArgSpec {
                        name: "thread",
                        kind: ArgKind::Text,
                        required: false,
                        description: "For a tap: its thread, such as M6x1.0.",
                    },
                    ArgSpec {
                        name: "pitch",
                        kind: ArgKind::Number,
                        required: false,
                        description: "For a thread mill: the thread pitch in mm.",
                    },
                    ArgSpec {
                        name: "diameter",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres.",
                    },
                    ArgSpec {
                        name: "rpm",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Spindle speed.",
                    },
                    ArgSpec {
                        name: "feed",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres per minute.",
                    },
                    ArgSpec {
                        name: "description",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Shown in the program.",
                    },
                    ArgSpec {
                        name: "flutes",
                        kind: ArgKind::Id,
                        required: false,
                        description: "Cutting teeth, for working out feeds; by default the usual number for the kind.",
                    },
                    ArgSpec {
                        name: "flute_length",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Measured assembly, mm: how far up from the tip it cuts. Give all five assembly values, or none for typical sizes.",
                    },
                    ArgSpec {
                        name: "stickout",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Measured assembly, mm: tip to holder face.",
                    },
                    ArgSpec {
                        name: "shank_diameter",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Measured assembly, mm.",
                    },
                    ArgSpec {
                        name: "holder_diameter",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Measured assembly, mm.",
                    },
                    ArgSpec {
                        name: "holder_length",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Measured assembly, mm: from the holder face towards the spindle.",
                    },
                ],
                build: |args| {
                    const ASSEMBLY: [&str; 5] = [
                        "flute_length",
                        "stickout",
                        "shank_diameter",
                        "holder_diameter",
                        "holder_length",
                    ];
                    let given = ASSEMBLY.iter().filter(|k| args.contains_key(**k)).count();
                    let assembly = match given {
                        0 => None,
                        5 => Some(cndt_model::cam::Assembly {
                            flute_length: number(args, "flute_length")?,
                            stickout: number(args, "stickout")?,
                            shank_diameter: number(args, "shank_diameter")?,
                            holder_diameter: number(args, "holder_diameter")?,
                            holder_length: number(args, "holder_length")?,
                        }),
                        _ => {
                            return Err(String::from(
                                "give all five assembly values (flute_length, stickout, shank_diameter, holder_diameter, holder_length) or none",
                            ));
                        }
                    };
                    // Checked whatever the kind, so a bad value is named.
                    optional_number(args, "pitch")?;
                    let tool = cndt_model::cam::Tool {
                        kind: tool_kind(args)?,
                        diameter: number(args, "diameter")?,
                        rpm: number(args, "rpm")?,
                        feed: number(args, "feed")?,
                        description: if args.contains_key("description") {
                            text(args, "description")?
                        } else {
                            String::new()
                        },
                        assembly,
                        flutes: if args.contains_key("flutes") {
                            let teeth = id(args, "flutes")?;
                            if !(1..=64).contains(&teeth) {
                                return Err(String::from("\"flutes\" must be 1 to 64"));
                            }
                            Some(teeth)
                        } else {
                            None
                        },
                    };
                    cam(
                        "cam.set_tool",
                        cndt_model::cam::CamEdit::SetTool {
                            number: id(args, "number")?,
                            tool,
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.apply_material",
                description: "Set spindle speeds and feeds from the stock material's cutting speed and chip load. Cautious starting values: check them against the tool maker's data.",
                args: &[
                    ArgSpec {
                        name: "material",
                        kind: ArgKind::Text,
                        required: true,
                        description: "aluminium, brass, mild_steel, stainless, tool_steel, cast_iron, titanium, acetal or wood.",
                    },
                    ArgSpec {
                        name: "tooling",
                        kind: ArgKind::Text,
                        required: false,
                        description: "carbide (default) or hss.",
                    },
                    ArgSpec {
                        name: "tool",
                        kind: ArgKind::Id,
                        required: false,
                        description: "One tool number; by default every tool.",
                    },
                    ArgSpec {
                        name: "max_rpm",
                        kind: ArgKind::Number,
                        required: false,
                        description: "The spindle's top speed (default 10000).",
                    },
                ],
                build: |args| {
                    cam(
                        "cam.apply_material",
                        cndt_model::cam::CamEdit::ApplyMaterial {
                            material: text(args, "material")?,
                            tooling: choice(args, "tooling")?,
                            tool: if args.contains_key("tool") {
                                Some(id(args, "tool")?)
                            } else {
                                None
                            },
                            max_rpm: optional_number(args, "max_rpm")?.unwrap_or(10_000.0),
                        },
                    )
                },
            },
            CommandSpec {
                name: "cam.set_vise",
                description: "Hold a setup's stock in a vise, so the simulation checks no tool touches its jaws; with the setup alone, remove it.",
                args: &[
                    ArgSpec {
                        name: "setup",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The setup.",
                    },
                    ArgSpec {
                        name: "grip",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Millimetres of the stock held in the jaws, from its bottom up. Leave out to remove the vise.",
                    },
                    ArgSpec {
                        name: "along",
                        kind: ArgKind::Text,
                        required: false,
                        description: "x (the default: jaws on the front and back) or y.",
                    },
                    ArgSpec {
                        name: "jaw",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Each jaw's thickness in millimetres; 25 by default.",
                    },
                    ArgSpec {
                        name: "body",
                        kind: ArgKind::Number,
                        required: false,
                        description: "How far below the stock's bottom the vise's fixed body (its floor) stands, in millimetres. Leave out for none.",
                    },
                ],
                build: |args| {
                    use cndt_model::cam::{CamEdit, DEFAULT_JAW, JawAxis, Vise};
                    let setup = id(args, "setup")?;
                    let vise = if args.contains_key("grip") {
                        let along = if args.contains_key("along") {
                            match text(args, "along")?.as_str() {
                                "x" => JawAxis::X,
                                "y" => JawAxis::Y,
                                other => {
                                    return Err(format!("unknown jaw axis {other:?}; use x or y"));
                                }
                            }
                        } else {
                            JawAxis::X
                        };
                        Some(Vise {
                            grip: number(args, "grip")?,
                            along,
                            jaw: optional_number(args, "jaw")?.unwrap_or(DEFAULT_JAW),
                            body: optional_number(args, "body")?,
                        })
                    } else {
                        // Removing takes the setup alone: anything else given
                        // without a grip is a change that lost its grip.
                        if let Some(extra) = args.keys().find(|key| key.as_str() != "setup") {
                            return Err(format!(
                                "{extra:?} needs \"grip\"; give only \"setup\" to remove the vise"
                            ));
                        }
                        None
                    };
                    Ok(Box::new(EditCam::new(
                        "cam.set_vise",
                        CamEdit::SetVise { setup, vise },
                    )))
                },
            },
            CommandSpec {
                name: "cam.remove_tool",
                description: "Delete a tool from the library.",
                args: &[ArgSpec {
                    name: "number",
                    kind: ArgKind::Id,
                    required: true,
                    description: "The tool's number.",
                }],
                build: |args| {
                    cam(
                        "cam.remove_tool",
                        cndt_model::cam::CamEdit::RemoveTool(id(args, "number")?),
                    )
                },
            },
            CommandSpec {
                name: "feature.delete",
                description: "Delete a feature from the timeline.",
                args: &[FEATURE],
                build: |args| {
                    Ok(Box::new(DeleteFeature::new(FeatureId(id(
                        args, "feature",
                    )?))))
                },
            },
            CommandSpec {
                name: "feature.suppress",
                description: "Leave a feature out of the part, or put it back. Features that repeat a suppressed one fail with the reason.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "suppressed",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "true to suppress (the default), false to put it back.",
                    },
                ],
                build: |args| {
                    let suppressed = if args.contains_key("suppressed") {
                        boolean(args, "suppressed")?
                    } else {
                        true
                    };
                    Ok(Box::new(SuppressFeature::new(
                        FeatureId(id(args, "feature")?),
                        suppressed,
                    )))
                },
            },
            CommandSpec {
                name: "feature.move",
                description: "Move a feature to another position of the timeline. Refused when it would come before the feature it repeats or the face it is sketched on.",
                args: &[
                    FEATURE,
                    ArgSpec {
                        name: "position",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The new position in the timeline, counting from 0.",
                    },
                ],
                build: |args| {
                    let to = usize::try_from(id(args, "position")?)
                        .map_err(|_| String::from("position is too large"))?;
                    Ok(Box::new(MoveFeature::new(
                        FeatureId(id(args, "feature")?),
                        to,
                    )))
                },
            },
            CommandSpec {
                name: "sketch.create",
                description: "Create an empty sketch on an origin plane or on a flat face of the part.",
                args: &[
                    ArgSpec {
                        name: "plane",
                        kind: ArgKind::Plane,
                        required: false,
                        description: "xy, xz or yz. Give this, face or work_plane.",
                    },
                    ArgSpec {
                        name: "work_plane",
                        kind: ArgKind::Id,
                        required: false,
                        description: "The id of a work plane (reference.add_work_plane). Give this, plane or face.",
                    },
                    ArgSpec {
                        name: "face",
                        kind: ArgKind::Text,
                        required: false,
                        description: "A flat face's persistent name, such as f0/end/4-5-6-7. Give this or plane.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next SketchN.",
                    },
                ],
                build: |args| {
                    let name = if args.contains_key("name") {
                        text(args, "name")?
                    } else {
                        String::new()
                    };
                    let plane = match (
                        args.contains_key("plane"),
                        args.contains_key("face"),
                        args.contains_key("work_plane"),
                    ) {
                        (true, false, false) => plane(args, "plane")?,
                        (false, true, false) => Plane::Face(text(args, "face")?),
                        (false, false, true) => Plane::Work(ReferenceId(id(args, "work_plane")?)),
                        _ => {
                            return Err(String::from(
                                "give either \"plane\", \"face\" or \"work_plane\", and only one",
                            ));
                        }
                    };
                    Ok(Box::new(CreateSketch::new(&name, plane)))
                },
            },
            CommandSpec {
                name: "reference.add_work_plane",
                description: "Add a work plane: an origin plane moved along its normal. Sketches can lie on it.",
                args: &[
                    ArgSpec {
                        name: "plane",
                        kind: ArgKind::Plane,
                        required: true,
                        description: "The origin plane to start from: xy, xz or yz.",
                    },
                    ArgSpec {
                        name: "offset",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres along the plane's normal; negative goes the other way.",
                    },
                    WORK_NAME,
                ],
                build: |args| {
                    let given = text(args, "plane")?;
                    let base = OriginPlane::from_name(&given)
                        .ok_or_else(|| format!("unknown plane {given:?}; use xy, xz or yz"))?;
                    Ok(Box::new(AddWorkGeometry::new(Reference::WorkPlane {
                        name: optional_text(args, "name")?,
                        base,
                        offset: number(args, "offset")?,
                    })))
                },
            },
            CommandSpec {
                name: "reference.add_work_axis",
                description: "Add a work axis: a line through a point in a direction, in model coordinates. A revolve or circular pattern can turn about it.",
                args: &[
                    WORK_X,
                    WORK_Y,
                    WORK_Z,
                    ArgSpec {
                        name: "dx",
                        kind: ArgKind::Number,
                        required: false,
                        description: "X of the direction. 0 by default; the direction must not be all zero.",
                    },
                    ArgSpec {
                        name: "dy",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Y of the direction. 0 by default.",
                    },
                    ArgSpec {
                        name: "dz",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Z of the direction. 0 by default.",
                    },
                    WORK_NAME,
                ],
                build: |args| {
                    Ok(Box::new(AddWorkGeometry::new(Reference::WorkAxis {
                        name: optional_text(args, "name")?,
                        through: triple(args, "")?,
                        direction: triple(args, "d")?,
                    })))
                },
            },
            CommandSpec {
                name: "reference.add_work_point",
                description: "Add a work point at a position in model coordinates.",
                args: &[WORK_X, WORK_Y, WORK_Z, WORK_NAME],
                build: |args| {
                    Ok(Box::new(AddWorkGeometry::new(Reference::WorkPoint {
                        name: optional_text(args, "name")?,
                        position: triple(args, "")?,
                    })))
                },
            },
            CommandSpec {
                name: "reference.delete",
                description: "Delete a work plane, axis or point that no sketch or feature uses.",
                args: &[ArgSpec {
                    name: "reference",
                    kind: ArgKind::Id,
                    required: true,
                    description: "The reference geometry's id.",
                }],
                build: |args| {
                    Ok(Box::new(DeleteWorkGeometry::new(ReferenceId(id(
                        args,
                        "reference",
                    )?))))
                },
            },
            CommandSpec {
                name: "sketch.import",
                description: "Create a sketch holding curves, such as those read from a DXF file, as one step. Ends that meet become one point.",
                args: &[
                    ArgSpec {
                        name: "curves",
                        kind: ArgKind::Curves,
                        required: true,
                        description: "The lines, arcs and circles.",
                    },
                    ArgSpec {
                        name: "plane",
                        kind: ArgKind::Plane,
                        required: false,
                        description: "xy (the default), xz or yz.",
                    },
                    ArgSpec {
                        name: "name",
                        kind: ArgKind::Text,
                        required: false,
                        description: "Defaults to the next SketchN.",
                    },
                ],
                build: |args| {
                    let curves = args
                        .get("curves")
                        .cloned()
                        .ok_or_else(|| String::from("missing argument curves"))
                        .and_then(|value| {
                            serde_json::from_value::<Vec<crate::ImportCurve>>(value)
                                .map_err(|e| format!("curves: {e}"))
                        })?;
                    let content = crate::sketch_from_curves(&curves)?;
                    let name = if args.contains_key("name") {
                        text(args, "name")?
                    } else {
                        String::new()
                    };
                    let plane = if args.contains_key("plane") {
                        plane(args, "plane")?
                    } else {
                        Plane::Xy
                    };
                    Ok(Box::new(CreateSketch::with_content(&name, plane, content)))
                },
            },
            CommandSpec {
                name: "sketch.delete",
                description: "Delete a sketch.",
                args: &[SKETCH],
                build: |args| Ok(Box::new(DeleteSketch::new(sketch_id(args)?))),
            },
            CommandSpec {
                name: "sketch.add_point",
                description: "Add a point.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "at",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position in millimetres.",
                    },
                ],
                build: |args| edit(args, SketchEdit::AddPoint(position(args, "at")?)),
            },
            CommandSpec {
                name: "sketch.add_line",
                description: "Add a line. Each end is a new position or an existing point's id.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "start",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                    ArgSpec {
                        name: "end",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                ],
                build: |args| {
                    let (start, end) = (point_ref(args, "start")?, point_ref(args, "end")?);
                    edit(args, SketchEdit::AddLine { start, end })
                },
            },
            CommandSpec {
                name: "sketch.add_circle",
                description: "Add a circle.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "center",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                    ArgSpec {
                        name: "radius",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres.",
                    },
                ],
                build: |args| {
                    let center = point_ref(args, "center")?;
                    edit(
                        args,
                        SketchEdit::AddCircle {
                            center,
                            radius: number(args, "radius")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.add_arc",
                description: "Add an arc, counter-clockwise from start to end around center. The end is brought onto the circle through the start.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "center",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                    ArgSpec {
                        name: "start",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                    ArgSpec {
                        name: "end",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                ],
                build: |args| {
                    let center = point_ref(args, "center")?;
                    let (start, end) = (point_ref(args, "start")?, point_ref(args, "end")?);
                    edit(args, SketchEdit::AddArc { center, start, end })
                },
            },
            CommandSpec {
                name: "sketch.add_rectangle",
                description: "Add a rectangle from two opposite corners, with horizontal and vertical constraints.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "from",
                        kind: ArgKind::Point,
                        required: true,
                        description: "One corner, in millimetres.",
                    },
                    ArgSpec {
                        name: "to",
                        kind: ArgKind::Point,
                        required: true,
                        description: "The opposite corner.",
                    },
                ],
                build: |args| {
                    let (from, to) = (position(args, "from")?, position(args, "to")?);
                    edit(args, SketchEdit::AddRectangle { from, to })
                },
            },
            CommandSpec {
                name: "sketch.add_slot",
                description: "Add a slot: two arcs joined by two tangent lines, from the centres of its two ends and its width. Its width (as a radius) and the distance between the centres are dimensions.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "from",
                        kind: ArgKind::Point,
                        required: true,
                        description: "The centre of one end, in millimetres.",
                    },
                    ArgSpec {
                        name: "to",
                        kind: ArgKind::Point,
                        required: true,
                        description: "The centre of the other end.",
                    },
                    ArgSpec {
                        name: "width",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Width across the slot, in millimetres.",
                    },
                ],
                build: |args| {
                    let (from, to) = (position(args, "from")?, position(args, "to")?);
                    edit(
                        args,
                        SketchEdit::AddSlot {
                            from,
                            to,
                            width: number(args, "width")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.add_polygon",
                description: "Add a regular polygon from its centre and first corner. Its corners stay on a construction circle and its sides stay equal.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "center",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                    ArgSpec {
                        name: "corner",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Where the first corner is, in millimetres.",
                    },
                    ArgSpec {
                        name: "sides",
                        kind: ArgKind::Id,
                        required: true,
                        description: "3 to 64.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::AddPolygon {
                            center: point_ref(args, "center")?,
                            corner: position(args, "corner")?,
                            sides: id(args, "sides")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.add_ellipse",
                description: "Add an ellipse: a centre, the end of one semi-axis, and the length of the other.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "center",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Position, or existing point id.",
                    },
                    ArgSpec {
                        name: "major",
                        kind: ArgKind::Point,
                        required: true,
                        description: "The end of the first semi-axis: position, or existing point id.",
                    },
                    ArgSpec {
                        name: "minor",
                        kind: ArgKind::Number,
                        required: true,
                        description: "The other semi-axis in millimetres.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::AddEllipse {
                            center: point_ref(args, "center")?,
                            major: point_ref(args, "major")?,
                            minor: number(args, "minor")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.add_text",
                description: "Add text in a single-line font, for engraving. It is never part of a profile.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "at",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Where the baseline starts: position, or existing point id.",
                    },
                    ArgSpec {
                        name: "text",
                        kind: ArgKind::Text,
                        required: true,
                        description: "ASCII; a new line starts a second line.",
                    },
                    ArgSpec {
                        name: "height",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Height of a capital in millimetres.",
                    },
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: false,
                        description: "Degrees anticlockwise (default 0).",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::AddText {
                            at: point_ref(args, "at")?,
                            text: text(args, "text")?,
                            height: number(args, "height")?,
                            angle: optional_number(args, "angle")?.unwrap_or(0.0),
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.add_spline",
                description: "Add a spline: a smooth curve through three or more points, each a new position or an existing point's id. Closed, it also returns from the last point to the first. Move a point and the curve follows; constrain the points as usual. It can be a profile, but cannot be trimmed or offset.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "through",
                        kind: ArgKind::Points,
                        required: true,
                        description: "At least three points, in order: positions or existing point ids.",
                    },
                    ArgSpec {
                        name: "closed",
                        kind: ArgKind::Boolean,
                        required: false,
                        description: "true to close the curve back on its first point (default false).",
                    },
                ],
                build: |args| {
                    let items = args
                        .get("through")
                        .and_then(Value::as_array)
                        .ok_or_else(|| String::from("\"through\" must be a list of points"))?;
                    let through = items
                        .iter()
                        .map(|item| {
                            let mut one = Map::new();
                            one.insert(String::from("point"), item.clone());
                            point_ref(&one, "point").map_err(|_| {
                                String::from(
                                    "\"through\" must hold positions like {\"x\": 1, \"y\": 2} or point ids",
                                )
                            })
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let closed = if args.contains_key("closed") {
                        boolean(args, "closed")?
                    } else {
                        false
                    };
                    edit(args, SketchEdit::AddSpline { through, closed })
                },
            },
            CommandSpec {
                name: "sketch.trim",
                description: "Trim a line, arc or circle: remove the stretch of it nearest a picked point, between the places where other curves cross it. Refused if nothing crosses it. Constraints on the trimmed entity are dropped.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "entity",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The line, arc or circle to trim.",
                    },
                    ArgSpec {
                        name: "at",
                        kind: ArgKind::Point,
                        required: true,
                        description: "A point on the stretch to remove, in millimetres.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::Trim {
                            entity: EntityId(id(args, "entity")?),
                            at: position(args, "at")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.project_edge",
                description: "Project a model edge, named by the two faces that meet at it, into a sketch as a line, arc or circle with its points fixed. The sketch remembers the edge: if the part changes so the edge is lost or moves, features using the sketch fail and say so. Refused for an edge square to the sketch plane or one that does not project to a line, arc or circle.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "first",
                        kind: ArgKind::Text,
                        required: true,
                        description: "The name of one face at the edge.",
                    },
                    ArgSpec {
                        name: "second",
                        kind: ArgKind::Text,
                        required: true,
                        description: "The name of the other face.",
                    },
                    ArgSpec {
                        name: "shape",
                        kind: ArgKind::Shape,
                        required: false,
                        description: "Filled in by the API from the part; commands run without the API refuse.",
                    },
                ],
                build: |args| {
                    let shape = args.get("shape").cloned().ok_or_else(|| {
                        String::from(
                            "projecting an edge needs the geometry kernel; run it through the API",
                        )
                    })?;
                    let shape: ProjectedShape = serde_json::from_value(shape)
                        .map_err(|e| format!("shape is not a projected shape: {e}"))?;
                    Ok(Box::new(ProjectEdge::new(
                        sketch_id(args)?,
                        &text(args, "first")?,
                        &text(args, "second")?,
                        shape,
                    )))
                },
            },
            CommandSpec {
                name: "sketch.offset",
                description: "Offset a circle, or lines and arcs joined end to end into one chain, a distance toward a picked side. The copy is new geometry; the original stays. Corners are extended to meet. Refused if the copy would collapse.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "entities",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "One circle, or the lines and arcs of one chain.",
                    },
                    ArgSpec {
                        name: "distance",
                        kind: ArgKind::Number,
                        required: true,
                        description: "How far to offset, in millimetres; more than zero.",
                    },
                    ArgSpec {
                        name: "toward",
                        kind: ArgKind::Point,
                        required: true,
                        description: "A point on the side to offset toward, in millimetres.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::Offset {
                            entities: ids(args, "entities")?,
                            distance: number(args, "distance")?,
                            toward: position(args, "toward")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.mirror",
                description: "Copy lines, arcs, circles and points to the other side of a line. Each copied point is held symmetric to its original about the line, so editing one moves the other. Points on the line are shared. The originals stay.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "entities",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "The entities to copy.",
                    },
                    ArgSpec {
                        name: "axis",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The line to mirror about.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::Mirror {
                            entities: ids(args, "entities")?,
                            axis: EntityId(id(args, "axis")?),
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.pattern_linear",
                description: "Repeat entities along a straight step. The count includes the original. Each copy is held equal to its original in length or radius.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "entities",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "The entities to repeat.",
                    },
                    ArgSpec {
                        name: "count",
                        kind: ArgKind::Id,
                        required: true,
                        description: "How many in all, the original included; 2 to 200.",
                    },
                    ArgSpec {
                        name: "step",
                        kind: ArgKind::Point,
                        required: true,
                        description: "The offset from one copy to the next, in millimetres.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::PatternLinear {
                            entities: ids(args, "entities")?,
                            count: id(args, "count")?,
                            step: position(args, "step")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.pattern_circular",
                description: "Repeat entities round a centre. The count includes the original. At 360 degrees the copies are spread round the full circle; less is the turn to the last copy. Each copy is held equal to its original in length or radius.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "entities",
                        kind: ArgKind::Ids,
                        required: true,
                        description: "The entities to repeat.",
                    },
                    ArgSpec {
                        name: "count",
                        kind: ArgKind::Id,
                        required: true,
                        description: "How many in all, the original included; 2 to 200.",
                    },
                    ArgSpec {
                        name: "center",
                        kind: ArgKind::Point,
                        required: true,
                        description: "The centre to turn about, in millimetres.",
                    },
                    ArgSpec {
                        name: "angle",
                        kind: ArgKind::Number,
                        required: false,
                        description: "The turn in degrees, more than 0 and at most 360. Default 360.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::PatternCircular {
                            entities: ids(args, "entities")?,
                            count: id(args, "count")?,
                            center: position(args, "center")?,
                            angle: optional_number(args, "angle")?.unwrap_or(360.0),
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.constrain",
                description: "Add a constraint or dimension. Refused if it conflicts with or repeats the existing ones.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "constraint",
                        kind: ArgKind::Constraint,
                        required: true,
                        description: "The constraint, with its type and references.",
                    },
                ],
                build: |args| {
                    let value = args.get("constraint").cloned().unwrap_or_default();
                    let constraint: Constraint =
                        serde_json::from_value(value).map_err(|error| {
                            format!("\"constraint\" is not a valid constraint: {error}")
                        })?;
                    edit(args, SketchEdit::Constrain(constraint))
                },
            },
            CommandSpec {
                name: "sketch.set_dimension",
                description: "Change a dimension's value.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "constraint",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The dimension's id.",
                    },
                    ArgSpec {
                        name: "value",
                        kind: ArgKind::Number,
                        required: true,
                        description: "Millimetres, or degrees for an angle; or an expression of the parameters, such as \"thickness / 2\".",
                    },
                ],
                build: |args| {
                    let constraint = ConstraintId(id(args, "constraint")?);
                    let edit_kind = match number_or_expression(args, "value")? {
                        (_, Some(expression)) => SketchEdit::SetDimensionExpression {
                            constraint,
                            expression,
                        },
                        (value, None) => SketchEdit::SetDimension { constraint, value },
                    };
                    edit(args, edit_kind)
                },
            },
            CommandSpec {
                name: "sketch.move_point",
                description: "Drag a point; the constraints keep holding.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "point",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The point's id.",
                    },
                    ArgSpec {
                        name: "to",
                        kind: ArgKind::Point,
                        required: true,
                        description: "Where to, in millimetres.",
                    },
                ],
                build: |args| {
                    let point = EntityId(id(args, "point")?);
                    edit(
                        args,
                        SketchEdit::MovePoint {
                            point,
                            to: position(args, "to")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.set_construction",
                description: "Mark an entity as construction geometry, or back.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "entity",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The entity's id.",
                    },
                    ArgSpec {
                        name: "construction",
                        kind: ArgKind::Boolean,
                        required: true,
                        description: "true for construction.",
                    },
                ],
                build: |args| {
                    let entity = EntityId(id(args, "entity")?);
                    edit(
                        args,
                        SketchEdit::SetConstruction {
                            entity,
                            construction: boolean(args, "construction")?,
                        },
                    )
                },
            },
            CommandSpec {
                name: "sketch.remove_entity",
                description: "Delete an entity and its constraints. Deleting a point deletes what is drawn from it.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "entity",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The entity's id.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::RemoveEntity(EntityId(id(args, "entity")?)),
                    )
                },
            },
            CommandSpec {
                name: "sketch.remove_constraint",
                description: "Delete a constraint or dimension.",
                args: &[
                    SKETCH,
                    ArgSpec {
                        name: "constraint",
                        kind: ArgKind::Id,
                        required: true,
                        description: "The constraint's id.",
                    },
                ],
                build: |args| {
                    edit(
                        args,
                        SketchEdit::RemoveConstraint(ConstraintId(id(args, "constraint")?)),
                    )
                },
            },
        ];
        Self {
            commands: specs.into_iter().map(|spec| (spec.name, spec)).collect(),
        }
    }

    /// Every registered command, sorted by name.
    pub fn specs(&self) -> impl Iterator<Item = &CommandSpec> {
        self.commands.values()
    }

    /// One command's description.
    #[must_use]
    pub fn spec(&self, name: &str) -> Option<&CommandSpec> {
        self.commands.get(name)
    }

    /// Builds a command from a JSON object of arguments.
    ///
    /// # Errors
    ///
    /// Returns an error if no command has this name, the arguments are not a
    /// JSON object, a required argument is missing, an argument has the wrong
    /// type, or an argument is not one the command accepts.
    pub fn build(&self, name: &str, args: &Value) -> Result<Box<dyn Command>, CommandError> {
        let spec = self
            .commands
            .get(name)
            .ok_or_else(|| CommandError::UnknownCommand(name.to_owned()))?;
        let invalid = |reason: String| CommandError::InvalidArguments {
            command: name.to_owned(),
            reason,
        };
        let empty = Map::new();
        let args = match args {
            Value::Object(map) => map,
            Value::Null => &empty,
            _ => return Err(invalid(String::from("arguments must be a JSON object"))),
        };
        for key in args.keys() {
            if !spec.args.iter().any(|arg| arg.name == key) {
                return Err(invalid(format!("unexpected argument {key:?}")));
            }
        }
        for arg in spec.args.iter().filter(|arg| arg.required) {
            if !args.contains_key(arg.name) {
                return Err(invalid(format!("missing argument {:?}", arg.name)));
            }
        }
        (spec.build)(args).map_err(invalid)
    }
}

fn text(args: &Map<String, Value>, key: &str) -> Result<String, String> {
    match args.get(key) {
        Some(Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(format!("{key:?} must be a string")),
        None => Err(format!("missing argument {key:?}")),
    }
}

/// `"new"`, or the number of the feature that made a body.
fn body_choice(text: &str) -> Result<BodyChoice, String> {
    if text == "new" {
        return Ok(BodyChoice::New);
    }
    text.parse()
        .map(|id| BodyChoice::Body {
            feature: FeatureId(id),
        })
        .map_err(|_| format!("\"body\" must be \"new\" or a feature number, not {text:?}"))
}

fn number(args: &Map<String, Value>, key: &str) -> Result<f64, String> {
    match args.get(key).and_then(Value::as_f64) {
        Some(value) if value.is_finite() => Ok(value),
        Some(_) => Err(format!("{key:?} must be finite")),
        None => Err(format!("{key:?} must be a number")),
    }
}

const HOLE_ARGS: [ArgSpec; 8] = [
    ArgSpec {
        name: "diameter",
        kind: ArgKind::Number,
        required: false,
        description: "Drill diameter in mm. Defaults to the tap drill when a thread is given.",
    },
    ArgSpec {
        name: "depth",
        kind: ArgKind::Depth,
        required: true,
        description: "Millimetres to the end of the full diameter, or \"through\".",
    },
    ArgSpec {
        name: "tip_angle",
        kind: ArgKind::Number,
        required: false,
        description: "Drill point angle in degrees, 118 by default; 180 is flat.",
    },
    ArgSpec {
        name: "counterbore_diameter",
        kind: ArgKind::Number,
        required: false,
        description: "Counterbore diameter in mm; give with counterbore_depth.",
    },
    ArgSpec {
        name: "counterbore_depth",
        kind: ArgKind::Number,
        required: false,
        description: "Counterbore depth in mm.",
    },
    ArgSpec {
        name: "thread",
        kind: ArgKind::Text,
        required: false,
        description: "Thread size, such as M6 or M6x1.0.",
    },
    ArgSpec {
        name: "thread_depth",
        kind: ArgKind::Number,
        required: false,
        description: "Full-thread depth in mm; defaults to the hole depth.",
    },
    ArgSpec {
        name: "fit",
        kind: ArgKind::Text,
        required: false,
        description: "A fit such as H7, for CAM to finish to.",
    },
];

const ADD_HOLE_ARGS: &[ArgSpec] = &[
    SKETCH,
    ArgSpec {
        name: "points",
        kind: ArgKind::Ids,
        required: false,
        description: "Point ids; by default every free-standing point of the sketch.",
    },
    ArgSpec {
        name: "name",
        kind: ArgKind::Text,
        required: false,
        description: "Defaults to the next HoleN.",
    },
    HOLE_ARGS[0],
    HOLE_ARGS[1],
    HOLE_ARGS[2],
    HOLE_ARGS[3],
    HOLE_ARGS[4],
    HOLE_ARGS[5],
    HOLE_ARGS[6],
    HOLE_ARGS[7],
];

const EDIT_HOLE_ARGS: &[ArgSpec] = &[
    FEATURE,
    HOLE_ARGS[0],
    HOLE_ARGS[1],
    HOLE_ARGS[2],
    HOLE_ARGS[3],
    HOLE_ARGS[4],
    HOLE_ARGS[5],
    HOLE_ARGS[6],
    HOLE_ARGS[7],
];

/// A number, or an expression of the parameters such as `"thickness / 2"`
/// (evaluated when the command runs; the number is then a placeholder).
fn number_or_expression(
    args: &Map<String, Value>,
    key: &str,
) -> Result<(f64, Option<String>), String> {
    match args.get(key) {
        Some(Value::String(text)) if !text.trim().is_empty() => {
            Ok((0.0, Some(text.trim().to_owned())))
        }
        _ => number(args, key).map(|n| (n, None)),
    }
}

/// The holding tabs asked for, if any.
fn tabs(args: &Map<String, Value>) -> Result<Option<cndt_model::cam::Tabs>, String> {
    let width = optional_number(args, "tab_width")?;
    let height = optional_number(args, "tab_height")?;
    if !args.contains_key("tabs") {
        return if width.is_none() && height.is_none() {
            Ok(None)
        } else {
            Err(String::from("tab_width and tab_height need tabs"))
        };
    }
    let mut value = serde_json::json!({"count": id(args, "tabs")?});
    if let (Some(width), Some(map)) = (width, value.as_object_mut()) {
        map.insert(String::from("width"), width.into());
    }
    if let (Some(height), Some(map)) = (height, value.as_object_mut()) {
        map.insert(String::from("height"), height.into());
    }
    serde_json::from_value(value)
        .map(Some)
        .map_err(|e| format!("tabs: {e}"))
}

/// An optional argument naming one of a type's choices; left out, the
/// default.
fn choice<T: serde::de::DeserializeOwned + Default>(
    args: &Map<String, Value>,
    key: &str,
) -> Result<T, String> {
    match args.get(key) {
        None => Ok(T::default()),
        Some(value) => serde_json::from_value(value.clone()).map_err(|e| format!("{key:?}: {e}")),
    }
}

fn optional_number(args: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    if args.contains_key(key) {
        number(args, key).map(Some)
    } else {
        Ok(None)
    }
}

/// Reads a hole's size and type from command arguments.
fn hole_spec(args: &Map<String, Value>) -> Result<HoleSpec, String> {
    let depth = match args.get("depth") {
        Some(Value::String(s)) if s == "through" => HoleDepth::Through,
        Some(_) => HoleDepth::Blind(
            number(args, "depth")
                .map_err(|_| String::from("\"depth\" must be a number of mm or \"through\""))?,
        ),
        None => return Err(String::from("missing argument \"depth\"")),
    };
    let thread_size = if args.contains_key("thread") {
        Some(text(args, "thread")?)
    } else {
        None
    };
    let known = thread_size
        .as_deref()
        .map(|t| {
            cndt_model::threads::thread(t)
                .ok_or_else(|| format!("unknown thread {t:?}; use a size such as M6x1.0 or 1/4-20"))
        })
        .transpose()?;
    let diameter = match (optional_number(args, "diameter")?, known) {
        (Some(d), _) => d,
        (None, Some(t)) => t.tap_drill(),
        (None, None) => {
            return Err(String::from(
                "give \"diameter\", or a \"thread\" to use its tap drill",
            ));
        }
    };
    let thread = match known {
        Some(t) => {
            let depth = match (optional_number(args, "thread_depth")?, depth) {
                (Some(d), _) | (None, HoleDepth::Blind(d)) => d,
                (None, HoleDepth::Through) => {
                    return Err(String::from(
                        "give \"thread_depth\" for a through tapped hole",
                    ));
                }
            };
            Some(Thread {
                size: t.designation.to_owned(),
                depth,
            })
        }
        None => None,
    };
    let counterbore = match (
        optional_number(args, "counterbore_diameter")?,
        optional_number(args, "counterbore_depth")?,
    ) {
        (Some(diameter), Some(depth)) => Some(Counterbore { diameter, depth }),
        (None, None) => None,
        _ => {
            return Err(String::from(
                "give both \"counterbore_diameter\" and \"counterbore_depth\"",
            ));
        }
    };
    let fit = if args.contains_key("fit") {
        Some(text(args, "fit")?)
    } else {
        None
    };
    Ok(HoleSpec {
        diameter,
        depth,
        tip_angle: optional_number(args, "tip_angle")?.unwrap_or(118.0),
        counterbore,
        thread,
        fit,
    })
}

fn ids(args: &Map<String, Value>, key: &str) -> Result<Vec<EntityId>, String> {
    serde_json::from_value(args.get(key).cloned().unwrap_or_default())
        .map_err(|_| format!("{key:?} must be a list of ids, like [3, 8]"))
}

const BLEND_TARGETS: [ArgSpec; 2] = [
    ArgSpec {
        name: "faces",
        kind: ArgKind::Faces,
        required: false,
        description: "Faces whose every edge is blended.",
    },
    ArgSpec {
        name: "edges",
        kind: ArgKind::Edges,
        required: false,
        description: "Single edges, each named by its two faces.",
    },
];

/// Reads the edges a chamfer or fillet blends.
fn edge_targets(args: &Map<String, Value>) -> Result<Vec<EdgeTarget>, String> {
    let mut targets = Vec::new();
    if args.contains_key("faces") {
        let faces: Vec<String> =
            serde_json::from_value(args.get("faces").cloned().unwrap_or_default())
                .map_err(|_| String::from("\"faces\" must be a list of face names"))?;
        targets.extend(faces.into_iter().map(EdgeTarget::Face));
    }
    if args.contains_key("edges") {
        let edges: Vec<(String, String)> =
            serde_json::from_value(args.get("edges").cloned().unwrap_or_default())
                .map_err(|_| String::from("\"edges\" must be a list of face-name pairs"))?;
        targets.extend(edges.into_iter().map(|(a, b)| EdgeTarget::Between(a, b)));
    }
    if targets.is_empty() {
        return Err(String::from("give \"faces\" or \"edges\" to blend"));
    }
    Ok(targets)
}

fn blend(
    args: &Map<String, Value>,
    kind: BlendKind,
    size: &str,
) -> Result<Box<dyn Command>, String> {
    let name = if args.contains_key("name") {
        Some(text(args, "name")?)
    } else {
        None
    };
    Ok(Box::new(AddBlend::new(
        kind,
        edge_targets(args)?,
        number(args, size)?,
        name,
    )))
}

const GRID_ARGS: [ArgSpec; 4] = [
    ArgSpec {
        name: "count_x",
        kind: ArgKind::Id,
        required: true,
        description: "Copies along the sketch's X, counting the original.",
    },
    ArgSpec {
        name: "spacing_x",
        kind: ArgKind::Number,
        required: false,
        description: "Millimetres between them (needed when count_x > 1).",
    },
    ArgSpec {
        name: "count_y",
        kind: ArgKind::Id,
        required: false,
        description: "Copies along the sketch's Y; 1 by default.",
    },
    ArgSpec {
        name: "spacing_y",
        kind: ArgKind::Number,
        required: false,
        description: "Millimetres between them.",
    },
];

const CIRCULAR_ARGS: [ArgSpec; 4] = [
    ArgSpec {
        name: "count",
        kind: ArgKind::Id,
        required: true,
        description: "Copies, counting the original; at least 2.",
    },
    ArgSpec {
        name: "angle",
        kind: ArgKind::Number,
        required: false,
        description: "Degrees the copies span, more than 0 up to 360. 360 by default.",
    },
    ArgSpec {
        name: "center",
        kind: ArgKind::Id,
        required: false,
        description: "A point of the source's sketch to turn about; the sketch origin by default.",
    },
    AXIS_WORK,
];

const AXIS_WORK: ArgSpec = ArgSpec {
    name: "axis_work",
    kind: ArgKind::Id,
    required: false,
    description: "The id of a work axis to turn about (reference.add_work_axis). For a revolve the axis must lie in the sketch's plane; instead of axis and axis_line. For a circular pattern, instead of center.",
};

fn axis_work(args: &Map<String, Value>) -> Result<Option<ReferenceId>, String> {
    if args.contains_key("axis_work") {
        id(args, "axis_work").map(|value| Some(ReferenceId(value)))
    } else {
        Ok(None)
    }
}

const MIRROR_PLANE: ArgSpec = ArgSpec {
    name: "plane",
    kind: ArgKind::Text,
    required: true,
    description: "sketch_x, sketch_y or sketch_z (through the sketch's origin, normal along its X, Y or Z), or model_x, model_y or model_z (through the model's origin).",
};

fn mirror_plane(args: &Map<String, Value>) -> Result<MirrorPlane, String> {
    let given = text(args, "plane")?;
    MirrorPlane::parse(&given).ok_or_else(|| {
        format!(
            "unknown mirror plane \"{given}\"; use sketch_x, sketch_y, sketch_z, model_x, model_y or model_z"
        )
    })
}

fn circular_angle(args: &Map<String, Value>) -> Result<f64, String> {
    Ok(optional_number(args, "angle")?.unwrap_or(360.0))
}

fn circular_center(args: &Map<String, Value>) -> Result<Option<EntityId>, String> {
    if args.contains_key("center") {
        id(args, "center").map(|value| Some(EntityId(value)))
    } else {
        Ok(None)
    }
}

fn grid(args: &Map<String, Value>) -> Result<Grid, String> {
    Ok(Grid {
        count_x: id(args, "count_x")?,
        spacing_x: optional_number(args, "spacing_x")?.unwrap_or(0.0),
        count_y: if args.contains_key("count_y") {
            id(args, "count_y")?
        } else {
            1
        },
        spacing_y: optional_number(args, "spacing_y")?.unwrap_or(0.0),
    })
}

fn side(args: &Map<String, Value>) -> Result<cndt_model::cam::Side, String> {
    match text(args, "side")?.as_str() {
        "top" => Ok(cndt_model::cam::Side::Top),
        "bottom" => Ok(cndt_model::cam::Side::Bottom),
        "front" => Ok(cndt_model::cam::Side::Front),
        "back" => Ok(cndt_model::cam::Side::Back),
        "left" => Ok(cndt_model::cam::Side::Left),
        "right" => Ok(cndt_model::cam::Side::Right),
        "turned" => Ok(cndt_model::cam::Side::Turned),
        other => Err(format!(
            "unknown side {other:?}; use top, bottom, front, back, left, right or turned"
        )),
    }
}

fn tool_kind(args: &Map<String, Value>) -> Result<cndt_model::cam::ToolKind, String> {
    use cndt_model::cam::ToolKind as K;
    Ok(match text(args, "kind")?.as_str() {
        "spot_drill" => K::SpotDrill,
        "drill" => K::Drill,
        "tap" => K::Tap {
            thread: text(args, "thread")?,
        },
        "thread_mill" => K::ThreadMill {
            pitch: number(args, "pitch")?,
        },
        "reamer" => K::Reamer,
        "end_mill" => K::EndMill,
        "ball_mill" => K::BallMill,
        "face_mill" => K::FaceMill,
        "probe" => cndt_model::cam::ToolKind::Probe,
        "turning" => cndt_model::cam::ToolKind::TurningInsert,
        "grooving" => cndt_model::cam::ToolKind::GroovingInsert,
        "threading" => cndt_model::cam::ToolKind::ThreadingInsert,
        "chamfer_mill" => K::ChamferMill,
        other => {
            return Err(format!(
                "unknown tool kind {other:?}; use spot_drill, drill, tap, reamer, end_mill, ball_mill, face_mill or chamfer_mill"
            ));
        }
    })
}

fn cam(name: &'static str, edit: cndt_model::cam::CamEdit) -> Result<Box<dyn Command>, String> {
    Ok(Box::new(EditCam::new(name, edit)))
}

/// The `feature` argument of the timeline commands.
/// The arguments of `feature.revolve`; `feature.edit_revolve` takes all but
/// the first, after the feature id.
const REVOLVE_ARGS: &[ArgSpec] = &[
    SKETCH,
    ArgSpec {
        name: "angle",
        kind: ArgKind::Number,
        required: false,
        description: "Degrees, more than 0 up to 360; 360 (a full turn) by default. May be an expression of the parameters.",
    },
    ArgSpec {
        name: "axis",
        kind: ArgKind::Text,
        required: false,
        description: "x or y: the sketch plane's own axis to turn about; y by default. Or give axis_line.",
    },
    ArgSpec {
        name: "axis_line",
        kind: ArgKind::Id,
        required: false,
        description: "A line of the sketch to turn about, usually construction geometry. Instead of axis.",
    },
    ArgSpec {
        name: "operation",
        kind: ArgKind::Operation,
        required: false,
        description: "join (default) or cut.",
    },
    ArgSpec {
        name: "profiles",
        kind: ArgKind::Profiles,
        required: false,
        description: "Which regions; by default every region that is material.",
    },
    ArgSpec {
        name: "name",
        kind: ArgKind::Text,
        required: false,
        description: "Defaults to the next RevolveN.",
    },
    AXIS_WORK,
];

const EDIT_REVOLVE_ARGS: &[ArgSpec] = &[
    FEATURE,
    REVOLVE_ARGS[1],
    REVOLVE_ARGS[2],
    REVOLVE_ARGS[3],
    REVOLVE_ARGS[4],
    REVOLVE_ARGS[5],
    AXIS_WORK,
];

/// The axis a revolve turns about, if the arguments name one.
fn revolve_axis(args: &Map<String, Value>) -> Result<Option<RevolveAxis>, String> {
    let given = ["axis", "axis_line", "axis_work"]
        .iter()
        .filter(|key| args.contains_key(**key))
        .count();
    if args.contains_key("axis") && args.contains_key("axis_line") && given == 2 {
        return Err(String::from("give axis or axis_line, not both"));
    }
    if given > 1 {
        return Err(String::from(
            "give one of axis, axis_line or axis_work, not several",
        ));
    }
    if let Some(reference) = axis_work(args)? {
        return Ok(Some(RevolveAxis::Work { reference }));
    }
    if args.contains_key("axis_line") {
        return Ok(Some(RevolveAxis::Line {
            entity: EntityId(id(args, "axis_line")?),
        }));
    }
    if !args.contains_key("axis") {
        return Ok(None);
    }
    match text(args, "axis")?.as_str() {
        "x" => Ok(Some(RevolveAxis::SketchX)),
        "y" => Ok(Some(RevolveAxis::SketchY)),
        other => Err(format!(
            "unknown axis {other:?}; use x or y, or give axis_line or axis_work"
        )),
    }
}

const WORK_X: ArgSpec = ArgSpec {
    name: "x",
    kind: ArgKind::Number,
    required: false,
    description: "X in model coordinates, mm. 0 by default.",
};
const WORK_Y: ArgSpec = ArgSpec {
    name: "y",
    kind: ArgKind::Number,
    required: false,
    description: "Y in model coordinates, mm. 0 by default.",
};
const WORK_Z: ArgSpec = ArgSpec {
    name: "z",
    kind: ArgKind::Number,
    required: false,
    description: "Z in model coordinates, mm. 0 by default.",
};

const WORK_NAME: ArgSpec = ArgSpec {
    name: "name",
    kind: ArgKind::Text,
    required: false,
    description: "Defaults to the next PlaneN, AxisN or PointN.",
};

fn optional_text(args: &Map<String, Value>, key: &str) -> Result<String, String> {
    if args.contains_key(key) {
        text(args, key)
    } else {
        Ok(String::new())
    }
}

/// The three-number argument pair of a work point or axis: `x`, `y`, `z`
/// with a prefix (`d` for a direction), each 0 when left out.
fn triple(args: &Map<String, Value>, prefix: &str) -> Result<[f64; 3], String> {
    let mut out = [0.0; 3];
    for (slot, axis) in out.iter_mut().zip(["x", "y", "z"]) {
        *slot = optional_number(args, &format!("{prefix}{axis}"))?.unwrap_or(0.0);
    }
    Ok(out)
}

const FEATURE: ArgSpec = ArgSpec {
    name: "feature",
    kind: ArgKind::Id,
    required: true,
    description: "The feature's id.",
};

fn operation(args: &Map<String, Value>) -> Result<Operation, String> {
    match text(args, "operation")?.as_str() {
        "join" => Ok(Operation::Join),
        "cut" => Ok(Operation::Cut),
        other => Err(format!("unknown operation {other:?}; use join or cut")),
    }
}

fn profiles(args: &Map<String, Value>) -> Result<Vec<ProfileKey>, String> {
    serde_json::from_value(args.get("profiles").cloned().unwrap_or_default()).map_err(|_| {
        String::from("\"profiles\" must be a list of curve-id lists, like [[4, 5, 6, 7]]")
    })
}

/// The `sketch` argument every sketch command takes.
const SKETCH: ArgSpec = ArgSpec {
    name: "sketch",
    kind: ArgKind::Id,
    required: true,
    description: "The sketch's id.",
};

fn id(args: &Map<String, Value>, key: &str) -> Result<u32, String> {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|value| u32::try_from(value).ok())
        .ok_or_else(|| format!("{key:?} must be a whole number id"))
}

fn sketch_id(args: &Map<String, Value>) -> Result<SketchId, String> {
    id(args, "sketch").map(SketchId)
}

fn boolean(args: &Map<String, Value>, key: &str) -> Result<bool, String> {
    args.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("{key:?} must be true or false"))
}

fn plane(args: &Map<String, Value>, key: &str) -> Result<Plane, String> {
    let name = text(args, key)?;
    Plane::from_name(&name).ok_or_else(|| format!("unknown plane {name:?}; use xy, xz or yz"))
}

fn position(args: &Map<String, Value>, key: &str) -> Result<Point2, String> {
    let bad = || format!("{key:?} must be a position like {{\"x\": 1, \"y\": 2}}");
    let object = args.get(key).and_then(Value::as_object).ok_or_else(bad)?;
    if object.keys().any(|k| k != "x" && k != "y") {
        return Err(bad());
    }
    let x = number(object, "x").map_err(|_| bad())?;
    let y = number(object, "y").map_err(|_| bad())?;
    Ok(Point2::new(x, y))
}

fn point_ref(args: &Map<String, Value>, key: &str) -> Result<PointRef, String> {
    if args.get(key).is_some_and(Value::is_number) {
        return id(args, key).map(|value| PointRef::Existing(EntityId(value)));
    }
    position(args, key).map(PointRef::New).map_err(|_| {
        format!("{key:?} must be a position like {{\"x\": 1, \"y\": 2}} or a point id")
    })
}

fn edit(args: &Map<String, Value>, edit: SketchEdit) -> Result<Box<dyn Command>, String> {
    Ok(Box::new(EditSketch::new(sketch_id(args)?, edit)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use cndt_model::Document;
    use serde_json::json;

    #[test]
    fn builds_and_runs_a_command_from_json() {
        let registry = Registry::standard();
        let mut session = Session::new(Document::default());
        let command = registry
            .build(
                "parameter.set",
                &json!({"name": "thickness", "value": 12, "unit": "mm"}),
            )
            .unwrap();
        session.execute(command).unwrap();
        let parameter = session.document().parameter("thickness").unwrap();
        assert!((parameter.value - 12.0).abs() < f64::EPSILON);
        assert_eq!(parameter.unit, Unit::Millimetre);
    }

    #[test]
    fn rejects_bad_input_with_a_reason() {
        let registry = Registry::standard();
        let cases = [
            ("nope", json!({}), "no command named nope"),
            ("parameter.set", json!([]), "must be a JSON object"),
            (
                "parameter.set",
                json!({"name": "a", "unit": "mm"}),
                "missing argument \"value\"",
            ),
            (
                "parameter.set",
                json!({"name": "a", "value": "1", "unit": "mm"}),
                "must be a number",
            ),
            (
                "parameter.set",
                json!({"name": "a", "value": 1, "unit": "in"}),
                "unknown unit",
            ),
            (
                "document.rename",
                json!({"name": "a", "colour": "red"}),
                "unexpected argument",
            ),
            ("sketch.create", json!({"plane": "top"}), "unknown plane"),
            ("sketch.create", json!({}), "either"),
            ("cam.add_setup", json!({"side": "upside"}), "unknown side"),
            (
                "cam.add_operation",
                json!({"setup": 0, "type": "polish"}),
                "unknown operation",
            ),
            (
                "cam.set_tool",
                json!({"number": 1, "kind": "saw", "diameter": 1, "rpm": 1, "feed": 1}),
                "unknown tool kind",
            ),
            (
                "feature.chamfer",
                json!({"distance": 1}),
                "give \"faces\" or \"edges\"",
            ),
            (
                "feature.fillet",
                json!({"edges": [["a"]], "radius": 1}),
                "face-name pairs",
            ),
            (
                "feature.hole",
                json!({"sketch": 0, "depth": 5}),
                "give \"diameter\"",
            ),
            (
                "feature.hole",
                json!({"sketch": 0, "diameter": 5, "depth": "deep"}),
                "or \"through\"",
            ),
            (
                "feature.hole",
                json!({"sketch": 0, "thread": "M7", "depth": 5}),
                "unknown thread",
            ),
            (
                "feature.hole",
                json!({"sketch": 0, "diameter": 5, "depth": 9, "counterbore_depth": 2}),
                "both",
            ),
            (
                "feature.hole",
                json!({"sketch": 0, "thread": "M6", "depth": "through"}),
                "thread_depth",
            ),
            (
                "sketch.create",
                json!({"plane": "xy", "face": "f0/end/1"}),
                "either",
            ),
            (
                "feature.extrude",
                json!({"sketch": 0, "distance": 1, "operation": "add"}),
                "unknown operation",
            ),
            (
                "feature.extrude",
                json!({"sketch": 0, "distance": 1, "profiles": [1, 2]}),
                "curve-id lists",
            ),
            ("sketch.delete", json!({"sketch": -1}), "whole number id"),
            (
                "sketch.add_point",
                json!({"sketch": 0, "at": [1, 2]}),
                "must be a position",
            ),
            (
                "sketch.add_point",
                json!({"sketch": 0, "at": {"x": 1, "y": 2, "z": 3}}),
                "must be a position",
            ),
            (
                "sketch.add_line",
                json!({"sketch": 0, "start": "a", "end": 1}),
                "or a point id",
            ),
            (
                "sketch.constrain",
                json!({"sketch": 0, "constraint": {"type": "glue"}}),
                "not a valid constraint",
            ),
            (
                "sketch.constrain",
                json!({"sketch": 0, "constraint": {"type": "fix", "point": 1, "extra": 2}}),
                "not a valid constraint",
            ),
            (
                "sketch.set_construction",
                json!({"sketch": 0, "entity": 1, "construction": 1}),
                "true or false",
            ),
        ];
        for (name, args, expected) in cases {
            let error = registry.build(name, &args).unwrap_err().to_string();
            assert!(error.contains(expected), "{name} {args}: {error}");
        }
    }

    #[test]
    fn every_spec_names_match_the_command_it_builds() {
        let registry = Registry::standard();
        let samples = [
            ("document.rename", json!({"name": "x"})),
            ("document.set_units", json!({"units": "inch"})),
            (
                "parameter.set",
                json!({"name": "x", "value": 1, "unit": "none"}),
            ),
            ("parameter.remove", json!({"name": "x"})),
            ("feature.extrude", json!({"sketch": 0, "distance": 20})),
            (
                "feature.edit_extrude",
                json!({"feature": 0, "distance": 25, "operation": "cut", "profiles": [[4, 5, 6, 7]]}),
            ),
            (
                "feature.revolve",
                json!({"sketch": 0, "angle": 270, "axis": "x", "operation": "cut"}),
            ),
            (
                "feature.edit_revolve",
                json!({"feature": 0, "angle": "sweep / 2", "axis_line": 3, "profiles": [[4, 5, 6, 7]]}),
            ),
            ("feature.delete", json!({"feature": 0})),
            ("feature.suppress", json!({"feature": 0})),
            ("feature.move", json!({"feature": 0, "position": 1})),
            ("cam.set_stock", json!({"side": 2, "top": 2, "bottom": 3})),
            ("cam.add_setup", json!({"side": "top"})),
            ("cam.set_setup_body", json!({"setup": 0, "body": 0})),
            (
                "cam.add_fixture",
                json!({"setup": 0, "name": "clamp", "shape": "cylinder", "x": 0, "y": 0, "top": 5, "diameter": 10}),
            ),
            ("cam.remove_fixture", json!({"setup": 0, "name": "clamp"})),
            ("cam.add_lathe_setup", json!({"stock_diameter": 30})),
            ("cam.add_wire_setup", json!({"diameter": 0.25})),
            ("cam.add_wrap_setup", json!({"radius": 25})),
            ("cam.set_tilt", json!({"setup": 0, "a": 30, "c": 90})),
            ("cam.set_repeat", json!({"setup": 0, "offsets": [2, 3]})),
            ("cam.remove_setup", json!({"setup": 0})),
            (
                "cam.add_operation",
                json!({"setup": 0, "type": "contour", "face": "f0/start/4-5-6-7", "tool": 11, "depth": 20}),
            ),
            (
                "cam.set_operation",
                json!({"setup": 0, "operation": 0, "definition": {"type": "pocket", "floor": "f1/end/e0"}}),
            ),
            ("cam.remove_operation", json!({"setup": 0, "operation": 0})),
            (
                "cam.set_tool",
                json!({"number": 20, "kind": "tap", "thread": "M5x0.8", "diameter": 5, "rpm": 500, "feed": 400}),
            ),
            (
                "cam.apply_material",
                json!({"material": "brass", "tool": 20}),
            ),
            ("cam.remove_tool", json!({"number": 20})),
            (
                "feature.pattern",
                json!({"feature": 1, "count_x": 4, "spacing_x": 20}),
            ),
            (
                "feature.edit_pattern",
                json!({"feature": 2, "count_x": 3, "spacing_x": 20, "count_y": 2, "spacing_y": 10}),
            ),
            (
                "feature.circular_pattern",
                json!({"feature": 1, "count": 6, "angle": 360, "center": 2}),
            ),
            (
                "feature.edit_circular_pattern",
                json!({"feature": 2, "count": 4, "angle": 90}),
            ),
            ("feature.loft", json!({"sketches": [0, 1]})),
            ("sheet.base", json!({"sketch": 0, "thickness": 1})),
            ("sheet.flange", json!({"sheet": 0, "edge": 4, "length": 10})),
            ("sheet.bend", json!({"sheet": 0, "line": 4})),
            (
                "feature.surface",
                json!({"type": "extrude", "sketch": 0, "distance": 5}),
            ),
            ("feature.sweep", json!({"sketch": 0, "path": 1})),
            (
                "feature.combine",
                json!({"target": 0, "tools": [1], "operation": "join"}),
            ),
            ("feature.mirror", json!({"feature": 1, "plane": "sketch_x"})),
            (
                "reference.add_work_plane",
                json!({"plane": "xy", "offset": 5}),
            ),
            (
                "reference.add_work_axis",
                json!({"x": 1, "dz": 1, "name": "A"}),
            ),
            ("reference.add_work_point", json!({"x": 1, "y": 2})),
            ("reference.delete", json!({"reference": 0})),
            (
                "feature.edit_mirror",
                json!({"feature": 2, "plane": "model_z"}),
            ),
            (
                "feature.chamfer",
                json!({"faces": ["f0/end/4-5-6-7"], "distance": 0.5}),
            ),
            (
                "feature.fillet",
                json!({"edges": [["f0/side/e4", "f0/side/e5"]], "radius": 3}),
            ),
            ("feature.edit_blend", json!({"feature": 3, "size": 1})),
            (
                "feature.shell",
                json!({"faces": ["f0/end/4-5-6-7"], "thickness": 1.5}),
            ),
            ("feature.edit_shell", json!({"feature": 3, "thickness": 2})),
            (
                "feature.press_pull",
                json!({"face": "f0/end/4-5-6-7", "distance": 2}),
            ),
            (
                "feature.edit_press_pull",
                json!({"feature": 4, "distance": 3}),
            ),
            (
                "feature.draft",
                json!({"faces": ["f0/side/e1"], "neutral": "f0/start/1", "angle": 2}),
            ),
            ("feature.edit_draft", json!({"feature": 0, "angle": 3})),
            ("assembly.add", json!({"bodies": [0]})),
            ("assembly.place", json!({"component": 0, "x": 5})),
            ("assembly.remove", json!({"component": 0})),
            (
                "assembly.joint",
                json!({"type": "rigid", "parent": 0, "child": 1}),
            ),
            ("assembly.set_joint", json!({"joint": 0, "value": 5})),
            ("assembly.remove_joint", json!({"joint": 0})),
            ("drawing.set", json!({"sheet": "a3", "title": "Bracket"})),
            (
                "drawing.annotate",
                json!({"type": "overall", "view": "front"}),
            ),
            ("drawing.remove", json!({"annotation": 0})),
            ("feature.rib", json!({"sketch": 0, "thickness": 3})),
            ("feature.edit_rib", json!({"feature": 0, "thickness": 4})),
            ("feature.delete_faces", json!({"faces": ["f0/end/4-5-6-7"]})),
            (
                "cam.set_vise",
                json!({"setup": 0, "grip": 6, "along": "y", "jaw": 20}),
            ),
            (
                "feature.import",
                json!({"source": "bracket.step", "content": "ISO-10303-21;", "operation": "cut"}),
            ),
            (
                "feature.hole",
                json!({"sketch": 0, "thread": "M6", "depth": 15}),
            ),
            (
                "feature.edit_hole",
                json!({"feature": 0, "diameter": 5.5, "depth": "through", "counterbore_diameter": 9.5, "counterbore_depth": 5.4}),
            ),
            (
                "cam.add_operations",
                json!({"setup": 0, "operations": [{"type": "face"}, {"type": "pocket", "floor": "f1/end/e0", "finish": 0.2}]}),
            ),
            ("sketch.create", json!({"face": "f0/end/4-5-6-7"})),
            (
                "sketch.import",
                json!({"curves": [{"type": "line", "start": [0, 0], "end": [10, 0]}, {"type": "circle", "center": [5, 5], "radius": 2}]}),
            ),
            ("sketch.delete", json!({"sketch": 0})),
            (
                "sketch.add_point",
                json!({"sketch": 0, "at": {"x": 1, "y": 2}}),
            ),
            (
                "sketch.add_line",
                json!({"sketch": 0, "start": 3, "end": {"x": 1, "y": 2}}),
            ),
            (
                "sketch.add_circle",
                json!({"sketch": 0, "center": {"x": 0, "y": 0}, "radius": 3.3}),
            ),
            (
                "sketch.add_arc",
                json!({"sketch": 0, "center": 0, "start": 1, "end": 2}),
            ),
            (
                "sketch.add_rectangle",
                json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 96, "y": 56}}),
            ),
            (
                "sketch.add_text",
                json!({"sketch": 0, "at": {"x": 0, "y": 0}, "text": "A1", "height": 5}),
            ),
            (
                "sketch.add_polygon",
                json!({"sketch": 0, "center": {"x": 0, "y": 0}, "corner": {"x": 9, "y": 0}, "sides": 6}),
            ),
            (
                "sketch.add_ellipse",
                json!({"sketch": 0, "center": {"x": 0, "y": 0}, "major": {"x": 9, "y": 0}, "minor": 4}),
            ),
            (
                "sketch.add_slot",
                json!({"sketch": 0, "from": {"x": 0, "y": 0}, "to": {"x": 20, "y": 0}, "width": 6}),
            ),
            (
                "sketch.add_spline",
                json!({"sketch": 0, "through": [{"x": 0, "y": 0}, {"x": 5, "y": 4}, {"x": 10, "y": 0}]}),
            ),
            (
                "sketch.trim",
                json!({"sketch": 0, "entity": 1, "at": {"x": 5, "y": 0}}),
            ),
            (
                "sketch.offset",
                json!({"sketch": 0, "entities": [1], "distance": 2, "toward": {"x": 0, "y": 5}}),
            ),
            (
                "sketch.project_edge",
                json!({"sketch": 0, "first": "f0/end/4-5-6-7", "second": "f0/side/e4",
                       "shape": {"type": "line", "start": {"x": 0, "y": 0}, "end": {"x": 10, "y": 0}}}),
            ),
            (
                "sketch.mirror",
                json!({"sketch": 0, "entities": [1], "axis": 4}),
            ),
            (
                "sketch.pattern_linear",
                json!({"sketch": 0, "entities": [1], "count": 3, "step": {"x": 5, "y": 0}}),
            ),
            (
                "sketch.pattern_circular",
                json!({"sketch": 0, "entities": [1], "count": 3, "center": {"x": 0, "y": 0}}),
            ),
            (
                "sketch.constrain",
                json!({"sketch": 0, "constraint": {"type": "length", "line": 4, "value": 96}}),
            ),
            (
                "sketch.set_dimension",
                json!({"sketch": 0, "constraint": 4, "value": 100}),
            ),
            (
                "sketch.move_point",
                json!({"sketch": 0, "point": 1, "to": {"x": 3, "y": 4}}),
            ),
            (
                "sketch.set_construction",
                json!({"sketch": 0, "entity": 1, "construction": true}),
            ),
            ("sketch.remove_entity", json!({"sketch": 0, "entity": 1})),
            (
                "sketch.remove_constraint",
                json!({"sketch": 0, "constraint": 1}),
            ),
        ];
        assert_eq!(
            registry.specs().count(),
            samples.len(),
            "add a sample for each command"
        );
        for (name, args) in samples {
            assert_eq!(registry.build(name, &args).unwrap().name(), name);
        }
    }

    #[test]
    fn specs_serialise_for_front_ends() {
        let registry = Registry::standard();
        let json = serde_json::to_value(registry.spec("parameter.set").unwrap()).unwrap();
        assert_eq!(json["args"][2]["kind"], "unit");
        assert!(json.get("build").is_none());
    }
}
