// SPDX-License-Identifier: AGPL-3.0-or-later
//! Changes to a body's faces and edges: blends, shell, direct edits, and finding them by name.

use super::*;

/// The one face named `token`, or why not.
pub(super) fn unique_face(names: &[BTreeSet<FaceName>], token: &str) -> Result<u32, String> {
    let found: Vec<usize> = names
        .iter()
        .enumerate()
        .filter(|(_, n)| n.iter().any(|name| name.to_string() == token))
        .map(|(i, _)| i)
        .collect();
    match found.as_slice() {
        [one] => u32::try_from(*one).map_err(|_| String::from("too many faces")),
        [] => Err(format!(
            "the face {token} no longer exists; edit the feature and pick again"
        )),
        _ => Err(format!(
            "the face {token} is now split into {} faces; edit the feature and pick again",
            found.len()
        )),
    }
}

/// The shape the edge where faces `first` and `second` meet makes in the
/// plane of `frame`, straight-projected (decision 0033).
pub(super) fn edge_shape(
    kernel: &dyn Kernel,
    body: &Body,
    names: &[BTreeSet<FaceName>],
    frame: &Frame,
    first: &str,
    second: &str,
) -> Result<ProjectedShape, String> {
    let face = |token: &str| {
        unique_face(names, token).map_err(|_| {
            let count = names
                .iter()
                .filter(|n| n.iter().any(|name| name.to_string() == token))
                .count();
            if count == 0 {
                format!("the face {token} no longer exists")
            } else {
                format!("the face {token} is now split into {count} faces")
            }
        })
    };
    let (fa, fb) = (face(first)?, face(second)?);
    let joins = kernel.edges(body).map_err(|e| e.to_string())?;
    let found: Vec<usize> = joins
        .iter()
        .enumerate()
        .filter(|(_, (a, b))| (*a == fa && *b == fb) || (*a == fb && *b == fa))
        .map(|(e, _)| e)
        .collect();
    let edge = match found.as_slice() {
        [one] => *one,
        [] => return Err(format!("{first} and {second} no longer meet at an edge")),
        _ => {
            return Err(format!(
                "{first} and {second} now meet at {} edges",
                found.len()
            ));
        }
    };
    let outlines = kernel
        .edge_polylines(body, 0.01)
        .map_err(|e| e.to_string())?;
    let outline = outlines
        .get(edge)
        .ok_or_else(|| String::from("the kernel gave no outline for the edge"))?;
    let o = frame.origin;
    let points: Vec<cndt_geom::Point2> = outline
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| {
            let p = [
                f64::from(c.first().copied().unwrap_or_default()) - o.x,
                f64::from(c.get(1).copied().unwrap_or_default()) - o.y,
                f64::from(c.get(2).copied().unwrap_or_default()) - o.z,
            ];
            cndt_geom::Point2::new(dot(p, frame.x), dot(p, frame.y))
        })
        .collect();
    ProjectedShape::fit(&points)
}

/// The shape of the model edge where faces `first` and `second` meet, in the
/// plane of `sketch`, from the part as it is just before the first feature
/// that uses the sketch (all of it if none does).
///
/// # Errors
///
/// Says why when the sketch cannot be placed, the edge is not there or is
/// not one, or it does not project to a line, an arc or a circle.
pub fn project_edge(
    document: &Document,
    kernel: &dyn Kernel,
    sketch: SketchId,
    first: &str,
    second: &str,
) -> Result<ProjectedShape, String> {
    let record = document
        .sketch(sketch)
        .ok_or_else(|| format!("{sketch} does not exist"))?;
    let at = document
        .features()
        .iter()
        .position(|e| e.feature.sketch() == Some(sketch));
    let before = rebuild_to(document, kernel, at);
    let part = before.body.map(|body| (body, before.faces));
    let frame = resolve(document, &record.plane, part.as_ref(), kernel)
        .map_err(|reason| format!("{} cannot be placed: {reason}", record.name))?;
    let (body, names) = part
        .as_ref()
        .ok_or_else(|| String::from("there is no part to project from; add an extrude first"))?;
    edge_shape(kernel, body, names, &frame, first, second)
}

/// Looks every projected edge of a sketch up again. A lost edge, or one
/// that has moved, fails with the reason: stale geometry is never used.
pub(super) fn check_projections(
    record: &crate::SketchRecord,
    frame: &Frame,
    part: Option<&(Body, Names)>,
    kernel: &dyn Kernel,
) -> Result<(), String> {
    for projection in &record.projections {
        let Some(stored) = ProjectedShape::of_entity(&record.sketch, projection.entity) else {
            // The user deleted what it made.
            continue;
        };
        let lost = |why: &str| {
            format!(
                "{} has an edge projected from {} and {} that is out of date: {why}; delete it and project the edge again",
                record.name, projection.first, projection.second
            )
        };
        let (body, names) = part.ok_or_else(|| lost("there is no part at this point"))?;
        let fresh = edge_shape(
            kernel,
            body,
            names,
            frame,
            &projection.first,
            &projection.second,
        )
        .map_err(|why| lost(&why))?;
        if !stored.matches(&fresh) {
            return Err(lost("the edge has moved"));
        }
    }
    Ok(())
}

/// Chamfers or fillets the part, naming each new face by the faces its edge
/// joined.
pub(super) fn blend_feature(
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    body: &Body,
    names: &Names,
) -> Result<(Body, Names), String> {
    let (targets, blend) = match feature {
        Feature::Chamfer {
            edges, distance, ..
        } => (edges, Blend::Chamfer(*distance)),
        Feature::Fillet { edges, radius, .. } => (edges, Blend::Fillet(*radius)),
        _ => return Err(String::from("not a chamfer or fillet")),
    };
    let joins = kernel.edges(body).map_err(|e| e.to_string())?;
    let mut picked: BTreeSet<u32> = BTreeSet::new();
    for target in targets {
        match target {
            EdgeTarget::Face(token) => {
                let face = unique_face(names, token)?;
                for (e, (a, b)) in joins.iter().enumerate() {
                    if *a == face || *b == face {
                        picked
                            .insert(u32::try_from(e).map_err(|_| String::from("too many edges"))?);
                    }
                }
            }
            EdgeTarget::Between(first, second) => {
                let (fa, fb) = (unique_face(names, first)?, unique_face(names, second)?);
                let found: Vec<usize> = joins
                    .iter()
                    .enumerate()
                    .filter(|(_, (a, b))| (*a == fa && *b == fb) || (*a == fb && *b == fa))
                    .map(|(e, _)| e)
                    .collect();
                match found.as_slice() {
                    [one] => {
                        picked.insert(
                            u32::try_from(*one).map_err(|_| String::from("too many edges"))?,
                        );
                    }
                    [] => {
                        return Err(format!(
                            "{first} and {second} no longer meet at an edge; edit the feature and pick again"
                        ));
                    }
                    _ => {
                        return Err(format!(
                            "{first} and {second} now meet at {} edges; edit the feature and pick one",
                            found.len()
                        ));
                    }
                }
            }
        }
    }
    let edges: Vec<u32> = picked.into_iter().collect();
    let made = kernel
        .blend(body, &edges, blend)
        .map_err(|e| e.to_string())?;
    let split = u32::try_from(names.len()).unwrap_or(u32::MAX);
    // A face's first name stands for it in the new face's name.
    let label = |face: u32| {
        names
            .get(face as usize)
            .and_then(|n| n.iter().next())
            .map(ToString::to_string)
    };
    let carried = carry(&made, &|source| {
        if source < split {
            names.get(source as usize).cloned()
        } else {
            let edge = *edges.get((source - split) as usize)?;
            let (a, b) = *joins.get(edge as usize)?;
            let (mut x, mut y) = (label(a)?, label(b)?);
            if y < x {
                std::mem::swap(&mut x, &mut y);
            }
            Some(BTreeSet::from([FaceName {
                feature: id,
                origin: FaceOrigin::Blend { between: (x, y) },
            }]))
        }
    });
    Ok((made.body, carried))
}

/// Hollows the part, leaving the picked faces open. Each inner wall is named
/// by the face it lies behind; the outer faces and the rims round the
/// openings keep their names.
pub(super) fn shell_feature(
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    body: &Body,
    names: &Names,
) -> Result<(Body, Names), String> {
    let Feature::Shell {
        faces, thickness, ..
    } = feature
    else {
        return Err(String::from("not a shell"));
    };
    let mut open: BTreeSet<u32> = BTreeSet::new();
    for token in faces {
        open.insert(unique_face(names, token)?);
    }
    let open: Vec<u32> = open.into_iter().collect();
    if open.len() >= names.len() {
        return Err(String::from("at least one face must stay closed"));
    }
    let made = kernel
        .shell(body, &open, *thickness)
        .map_err(|e| e.to_string())?;
    let split = u32::try_from(names.len()).unwrap_or(u32::MAX);
    let carried = carry(&made, &|source| {
        if source < split {
            names.get(source as usize).cloned()
        } else if source < split.saturating_mul(2) {
            let behind = names.get((source - split) as usize)?.iter().next()?;
            Some(BTreeSet::from([FaceName {
                feature: id,
                origin: FaceOrigin::Inner {
                    of: behind.to_string(),
                },
            }]))
        } else {
            names.get((source - 2 * split) as usize).cloned()
        }
    });
    Ok((made.body, carried))
}

/// Pushes or pulls a face, or deletes faces (decision 0051). A moved face
/// keeps its name, so what refers to it follows it.
pub(super) fn direct_edit(
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    body: &Body,
    names: &Names,
) -> Result<(Body, Names), String> {
    match feature {
        Feature::PressPull { face, distance, .. } => {
            let index = unique_face(names, face)?;
            let prism = kernel
                .face_prism(body, index, *distance)
                .map_err(|e| e.to_string())?;
            let tool = carry(&prism, &|source| {
                if source == 0 {
                    names.get(index as usize).cloned()
                } else {
                    let beside = names.get((source - 1) as usize)?.iter().next()?;
                    Some(BTreeSet::from([FaceName {
                        feature: id,
                        origin: FaceOrigin::Pushed {
                            of: beside.to_string(),
                        },
                    }]))
                }
            });
            let operation = if *distance > 0.0 {
                Operation::Join
            } else {
                Operation::Cut
            };
            // The moved face's old place is inside what is joined or cut, so
            // only the far end still answers to its name.
            let mut before = names.clone();
            if let Some(slot) = before.get_mut(index as usize) {
                slot.clear();
            }
            let part = (body.clone(), before);
            let made = apply_tool(kernel, Some(&part), &prism.body, &tool, operation)?;
            let solids = kernel
                .properties(&made.0)
                .map_err(|e| e.to_string())?
                .solids;
            if solids != 1 {
                return Err(String::from(
                    "moving the face that far would leave the part in pieces",
                ));
            }
            Ok(made)
        }
        Feature::DeleteFaces { faces, .. } => {
            let mut picked: BTreeSet<u32> = BTreeSet::new();
            for token in faces {
                picked.insert(unique_face(names, token)?);
            }
            let picked: Vec<u32> = picked.into_iter().collect();
            let made = kernel
                .delete_faces(body, &picked)
                .map_err(|e| e.to_string())?;
            let carried = carry(&made, &|source| names.get(source as usize).cloned());
            Ok((made.body, carried))
        }
        _ => Err(String::from("not a direct edit")),
    }
}
