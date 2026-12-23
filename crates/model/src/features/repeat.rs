// SPDX-License-Identifier: AGPL-3.0-or-later
//! Combining bodies, patterns, mirrors, imports, and applying a feature's solid to the part.

use super::*;

/// Fuses or cuts, carrying both sides' names.
pub(super) fn combine(
    kernel: &dyn Kernel,
    a: &Body,
    a_names: &Names,
    b: &Body,
    b_names: &Names,
    op: BooleanOp,
) -> Result<(Body, Names), String> {
    let made = kernel.boolean(a, b, op).map_err(|e| e.to_string())?;
    let split = u32::try_from(a_names.len()).unwrap_or(u32::MAX);
    let names = carry(&made, &|source| {
        if source < split {
            a_names.get(source as usize).cloned()
        } else {
            b_names.get((source - split) as usize).cloned()
        }
    });
    Ok((made.body, names))
}

/// Does a combine on the list of bodies: the target is replaced by the
/// result, and the tools are taken out unless kept. A kept tool shares face
/// names with the result; names are looked up within one body.
pub(super) fn combine_bodies(
    kernel: &dyn Kernel,
    bodies: &mut Vec<(FeatureId, Body, Names)>,
    target: FeatureId,
    tools: &[FeatureId],
    operation: CombineOperation,
    keep_tools: bool,
) -> Result<(), String> {
    let find = |id: FeatureId| {
        bodies
            .iter()
            .find(|b| b.0 == id)
            .ok_or_else(|| format!("the body it names ({id}) does not exist at this point"))
    };
    let start = find(target)?;
    let mut result = (start.1.clone(), start.2.clone());
    let op = match operation {
        CombineOperation::Join => BooleanOp::Fuse,
        CombineOperation::Cut => BooleanOp::Cut,
        CombineOperation::Intersect => BooleanOp::Common,
    };
    for id in tools {
        let tool = find(*id)?;
        result = combine(kernel, &result.0, &result.1, &tool.1, &tool.2, op)?;
    }
    let solids = kernel
        .properties(&result.0)
        .map_err(|e| e.to_string())?
        .solids;
    if solids != 1 {
        return Err(format!(
            "the result falls apart into {solids} separate solids"
        ));
    }
    for body in bodies.iter_mut().filter(|b| b.0 == target) {
        body.1 = result.0.clone();
        body.2.clone_from(&result.1);
    }
    if !keep_tools {
        bodies.retain(|b| !tools.contains(&b.0));
    }
    Ok(())
}

/// What an extrude or hole added or removed, kept for patterns.
pub(super) struct Tool {
    pub(super) body: Body,
    pub(super) names: Names,
    pub(super) operation: Operation,
    pub(super) frame: Frame,
    pub(super) sketch: SketchId,
}

/// Builds a pattern's copies of an earlier feature's tool, fused into one
/// body with every face named by its original and its place in the grid.
pub(super) fn pattern_tool(
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    tools: &BTreeMap<FeatureId, Tool>,
) -> Result<(Body, Names, Operation), String> {
    let Feature::Pattern {
        feature: source,
        count_x,
        spacing_x,
        count_y,
        spacing_y,
        ..
    } = feature
    else {
        return Err(String::from("not a pattern"));
    };
    let original = tools.get(source).ok_or_else(|| {
        format!("the feature it repeats ({source}) did not build, comes later, or is not an extrude or hole")
    })?;
    let mut tool: Option<(Body, Names)> = None;
    for j in 0..*count_y {
        for i in 0..*count_x {
            if i == 0 && j == 0 {
                continue;
            }
            let (di, dj) = (f64::from(i) * spacing_x, f64::from(j) * spacing_y);
            let x = original.frame.x;
            let y = original.frame.y;
            let offset = [
                di * x[0] + dj * y[0],
                di * x[1] + dj * y[1],
                di * x[2] + dj * y[2],
            ];
            let body = kernel
                .translate(&original.body, offset)
                .map_err(|e| e.to_string())?;
            let names: Names = original
                .names
                .iter()
                .map(|set| {
                    set.iter()
                        .map(|n| FaceName {
                            feature: id,
                            origin: FaceOrigin::Copy {
                                at: (i, j),
                                original: n.to_string(),
                            },
                        })
                        .collect()
                })
                .collect();
            tool = Some(match tool {
                None => (body, names),
                Some((acc, before)) => {
                    combine(kernel, &acc, &before, &body, &names, BooleanOp::Fuse)?
                }
            });
        }
    }
    let (body, names) = tool.ok_or_else(|| String::from("a pattern needs more than one copy"))?;
    Ok((body, names, original.operation))
}

/// The matrix turning by `degrees` about the unit vector `axis` (Rodrigues'
/// formula), by rows.
pub(super) fn axis_angle_rows(axis: [f64; 3], degrees: f64) -> [[f64; 3]; 3] {
    let (s, c) = degrees.to_radians().sin_cos();
    let t = 1.0 - c;
    let [x, y, z] = axis;
    [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ]
}

/// Builds a circular pattern's copies of an earlier feature's tool, fused
/// into one body with every face named by its original and its place round.
pub(super) fn circular_pattern_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    tools: &BTreeMap<FeatureId, Tool>,
) -> Result<(Body, Names, Operation), String> {
    let Feature::CircularPattern {
        feature: source,
        count,
        angle,
        center,
        axis,
        ..
    } = feature
    else {
        return Err(String::from("not a circular pattern"));
    };
    let original = tools.get(source).ok_or_else(|| {
        format!("the feature it repeats ({source}) did not build, comes later, or is not an extrude, hole or revolve")
    })?;
    let (cx, cy) = match center {
        None => (0.0, 0.0),
        Some(entity) => {
            let record = document.sketch(original.sketch).ok_or_else(|| {
                format!(
                    "the sketch of {source} ({}) has been deleted",
                    original.sketch
                )
            })?;
            let point = record.sketch.point(*entity).ok_or_else(|| {
                format!("the centre {entity} is not a point of the sketch of {source}")
            })?;
            (point.x, point.y)
        }
    };
    let c = original.frame.at(cx, cy);
    let mut c = [c.x, c.y, c.z];
    let mut turn_about = original.frame.normal;
    if let Some(reference) = axis {
        let Some(Reference::WorkAxis {
            through, direction, ..
        }) = document.reference(*reference)
        else {
            return Err(format!("the work axis ({reference}) does not exist"));
        };
        c = *through;
        turn_about = unit(*direction).ok_or_else(|| String::from("the work axis has no length"))?;
    }
    let step = if *angle >= 360.0 - 1e-9 {
        angle / f64::from(*count)
    } else {
        angle / f64::from(*count - 1)
    };
    let mut tool: Option<(Body, Names)> = None;
    for i in 1..*count {
        let rows = axis_angle_rows(turn_about, f64::from(i) * step);
        let moved = kernel
            .translate(&original.body, [-c[0], -c[1], -c[2]])
            .map_err(|e| e.to_string())?;
        let turned = kernel.rotate(&moved, rows).map_err(|e| e.to_string())?;
        let body = kernel.translate(&turned, c).map_err(|e| e.to_string())?;
        let names: Names = original
            .names
            .iter()
            .map(|set| {
                set.iter()
                    .map(|n| FaceName {
                        feature: id,
                        origin: FaceOrigin::Copy {
                            at: (i, 0),
                            original: n.to_string(),
                        },
                    })
                    .collect()
            })
            .collect();
        tool = Some(match tool {
            None => (body, names),
            Some((acc, before)) => combine(kernel, &acc, &before, &body, &names, BooleanOp::Fuse)?,
        });
    }
    let (body, names) =
        tool.ok_or_else(|| String::from("a circular pattern needs at least 2 copies"))?;
    Ok((body, names, original.operation))
}

/// Builds a mirror's copy of an earlier feature's tool, with every face named
/// by its original.
pub(super) fn mirror_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    tools: &BTreeMap<FeatureId, Tool>,
) -> Result<(Body, Names, Operation), String> {
    let Feature::Mirror {
        feature: source,
        plane,
        ..
    } = feature
    else {
        return Err(String::from("not a mirror"));
    };
    let original = tools.get(source).ok_or_else(|| {
        format!("the feature it mirrors ({source}) did not build, comes later, or is not an extrude, hole or revolve")
    })?;
    if document.sketch(original.sketch).is_none() {
        return Err(format!(
            "the sketch of {source} ({}) has been deleted",
            original.sketch
        ));
    }
    let frame = &original.frame;
    let o = frame.origin;
    let (point, normal) = match plane {
        MirrorPlane::SketchX => ([o.x, o.y, o.z], frame.x),
        MirrorPlane::SketchY => ([o.x, o.y, o.z], frame.y),
        MirrorPlane::SketchZ => ([o.x, o.y, o.z], frame.normal),
        MirrorPlane::ModelX => ([0.0; 3], [1.0, 0.0, 0.0]),
        MirrorPlane::ModelY => ([0.0; 3], [0.0, 1.0, 0.0]),
        MirrorPlane::ModelZ => ([0.0; 3], [0.0, 0.0, 1.0]),
    };
    let body = kernel
        .mirror(&original.body, point, normal)
        .map_err(|e| e.to_string())?;
    let names: Names = original
        .names
        .iter()
        .map(|set| {
            set.iter()
                .map(|n| FaceName {
                    feature: id,
                    origin: FaceOrigin::Copy {
                        at: (1, 0),
                        original: n.to_string(),
                    },
                })
                .collect()
        })
        .collect();
    Ok((body, names, original.operation))
}

/// Reads an imported solid, naming each face by its number.
pub(super) fn import_tool(
    kernel: &dyn Kernel,
    id: FeatureId,
    data: &ImportData,
    format: ImportFormat,
) -> Result<(Body, Names), String> {
    let format = match format {
        ImportFormat::Step => cndt_kernel::SolidFormat::Step,
        ImportFormat::Iges => cndt_kernel::SolidFormat::Iges,
    };
    let body = kernel
        .read_solid(&data.0, format)
        .map_err(|error| format!("the imported file cannot be read: {error}"))?;
    let faces = kernel
        .properties(&body)
        .map_err(|error| error.to_string())?
        .faces;
    let names = (0..faces)
        .map(|face| {
            BTreeSet::from([FaceName {
                feature: id,
                origin: FaceOrigin::Imported { face },
            }])
        })
        .collect();
    Ok((body, names))
}

/// Joins a tool to the part or cuts it away, carrying names.
pub(super) fn apply_tool(
    kernel: &dyn Kernel,
    part: Option<&(Body, Names)>,
    tool: &Body,
    names: &Names,
    operation: Operation,
) -> Result<(Body, Names), String> {
    match (part, operation) {
        (None, Operation::Join) => Ok((tool.clone(), names.clone())),
        (None, Operation::Cut) => Err(String::from(
            "there is no body to cut yet; add a joining extrude first",
        )),
        (Some((body, before)), Operation::Join) => {
            combine(kernel, body, before, tool, names, BooleanOp::Fuse)
        }
        (Some((body, before)), Operation::Cut) => {
            combine(kernel, body, before, tool, names, BooleanOp::Cut)
        }
    }
}
