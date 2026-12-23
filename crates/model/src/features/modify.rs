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
/// The curves of a sketch's one open chain, in running order from one free
/// end to the other.
fn open_chain(sketch: &Sketch, frame: &Frame) -> Result<Vec<(Curve, EntityId)>, String> {
    let one = || {
        String::from("a rib needs one open chain of lines and arcs in its sketch, and nothing else")
    };
    let mut ends: BTreeMap<EntityId, Vec<EntityId>> = BTreeMap::new();
    let mut curves: BTreeMap<EntityId, (EntityId, EntityId)> = BTreeMap::new();
    for (id, entity) in sketch.entities() {
        if entity.construction {
            continue;
        }
        match entity.geometry {
            Geometry::Point { .. } | Geometry::Text { .. } => {}
            Geometry::Line { start, end } | Geometry::Arc { start, end, .. } => {
                curves.insert(id, (start, end));
                ends.entry(start).or_default().push(id);
                ends.entry(end).or_default().push(id);
            }
            _ => return Err(one()),
        }
    }
    if ends.values().any(|v| v.len() > 2) {
        return Err(one());
    }
    let mut free = ends.iter().filter(|(_, v)| v.len() == 1).map(|(p, _)| *p);
    let (Some(first), Some(_), None) = (free.next(), free.next(), free.next()) else {
        return Err(one());
    };
    let mut at = first;
    let mut left = curves.clone();
    let mut run = Vec::new();
    while let Some(next) = ends
        .get(&at)
        .and_then(|v| v.iter().find(|c| left.contains_key(c)).copied())
    {
        let Some((start, end)) = left.remove(&next) else {
            break;
        };
        let reversed = start != at;
        run.push(cndt_sketch::LoopCurve {
            entity: next,
            reversed,
        });
        at = if reversed { start } else { end };
    }
    if !left.is_empty() {
        return Err(one());
    }
    let l = Loop {
        curves: run,
        area: 0.0,
    };
    loop_curves(sketch, frame, &l)
}

/// Folds a sheet: the flat part, and for each bend its curve and wall.
pub(super) fn sheet_tool(
    kernel: &dyn Kernel,
    id: FeatureId,
    sketch: &Sketch,
    spec: &SheetSpec,
    frame: &Frame,
) -> Result<(Body, Names), String> {
    let layout = crate::sheet::layout(sketch, spec)?;
    let n = frame.normal;
    let fail = |e: cndt_kernel::KernelError| format!("the sheet could not be made: {e}");
    let lines = |points: &[Point3]| -> Vec<Curve> {
        points
            .iter()
            .zip(points.iter().cycle().skip(1))
            .map(|(start, end)| Curve::Line {
                start: *start,
                end: *end,
            })
            .collect()
    };
    let flat: Vec<Point3> = layout.base.iter().map(|p| frame.at(p[0], p[1])).collect();
    let mut loops = vec![lines(&flat)];
    loops.extend(layout.holes.iter().map(|(c, r)| {
        vec![Curve::Circle {
            center: frame.at(c[0], c[1]),
            radius: *r,
        }]
    }));
    let t = spec.thickness;
    let mut body = kernel.extrude(&loops, n, t).map_err(fail)?.body;
    let direction = |d: [f64; 2]| [0, 1, 2].map(|k| frame.x[k] * d[0] + frame.y[k] * d[1]);
    for leg in &layout.legs {
        let (u, v) = (direction(leg.along), direction(leg.out));
        let origin = frame.at(leg.origin[0], leg.origin[1]);
        let angle = leg.angle.abs().to_radians();
        let up = leg.angle > 0.0;
        let r = spec.radius;
        // A point `a` along the hinge, `b` out from it and `z` above the
        // blank's lower face; folding down is the same, mirrored in z.
        let at = |a: f64, b: f64, z: f64| {
            let z = if up { z } else { t - z };
            Point3::new(
                origin.x + u[0] * a + v[0] * b + n[0] * z,
                origin.y + u[1] * a + v[1] * b + n[1] * z,
                origin.z + u[2] * a + v[2] * b + n[2] * z,
            )
        };
        let [from, to] = leg.span;
        let turned =
            |radius: f64, angle: f64| at(from, radius * angle.sin(), t + r - radius * angle.cos());
        let centre = at(from, 0.0, t + r);
        // Arcs run anticlockwise about the hinge.
        let arc = |radius: f64, first: f64, last: f64| {
            let (start, end) = if up { (last, first) } else { (first, last) };
            Curve::Arc {
                center: centre,
                start: turned(radius, start),
                end: turned(radius, end),
            }
        };
        let curve = vec![
            arc(r, 0.0, angle),
            Curve::Line {
                start: turned(r, angle),
                end: turned(r + t, angle),
            },
            arc(r + t, 0.0, angle),
            Curve::Line {
                start: turned(r + t, 0.0),
                end: turned(r, 0.0),
            },
        ];
        let bend = kernel.extrude(&[curve], u, to - from).map_err(fail)?.body;
        // The wall leaves the end of the curve along its tangent.
        let (sin, cos) = angle.sin_cos();
        let allowance = spec.allowance(leg.angle);
        let start = turned(r + t, angle);
        let sign = if up { 1.0 } else { -1.0 };
        let onward = [0, 1, 2].map(|k| v[k] * cos + n[k] * sin * sign);
        let through = [0, 1, 2].map(|k| -v[k] * sin + n[k] * cos * sign);
        let wall: Vec<Point3> = leg
            .wall
            .iter()
            .map(|p| {
                let (a, b) = (p[0] - from, p[1] - allowance);
                Point3::new(
                    start.x + u[0] * a + onward[0] * b,
                    start.y + u[1] * a + onward[1] * b,
                    start.z + u[2] * a + onward[2] * b,
                )
            })
            .collect();
        let wall = kernel
            .extrude(&[lines(&wall)], through, t)
            .map_err(fail)?
            .body;
        for piece in [bend, wall] {
            body = kernel
                .boolean(&body, &piece, BooleanOp::Fuse)
                .map_err(fail)?
                .body;
        }
    }
    let faces = kernel.properties(&body).map_err(|e| e.to_string())?.faces;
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

/// The curves a surface takes from a sketch: its one closed outline, or
/// else its one open chain.
fn surface_curves(sketch: &Sketch, frame: &Frame) -> Result<Vec<Curve>, String> {
    let profiles = sketch.profiles();
    let mut found = profiles.profiles.iter();
    let curves = match (found.next(), found.next()) {
        (Some(profile), None) if profile.holes.is_empty() => {
            loop_curves(sketch, frame, &profile.outer)?
        }
        (None, _) => open_chain(sketch, frame).map_err(|_| {
            String::from("a surface needs one open chain or one closed outline in its sketch")
        })?,
        _ => {
            return Err(String::from(
                "a surface needs one open chain or one closed outline in its sketch",
            ));
        }
    };
    Ok(curves.into_iter().map(|(c, _)| c).collect())
}

/// Every closed loop of a sketch's one outline: the outline, then openings.
fn surface_outline(sketch: &Sketch, frame: &Frame) -> Result<Vec<Vec<Curve>>, String> {
    let profiles = sketch.profiles();
    let mut found = profiles.profiles.iter();
    let (Some(profile), None) = (found.next(), found.next()) else {
        return Err(String::from("the sketch needs exactly one closed outline"));
    };
    std::iter::once(&profile.outer)
        .chain(&profile.holes)
        .map(|l| {
            Ok(loop_curves(sketch, frame, l)?
                .into_iter()
                .map(|(c, _)| c)
                .collect())
        })
        .collect()
}

/// Makes a surface feature's shape, taking out of `surfaces` those it uses
/// up. A solid comes back for the part; a surface goes into `surfaces`.
pub(super) fn surface_feature(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    op: &SurfaceOp,
    part: Option<&(Body, Names)>,
    surfaces: &mut BTreeMap<FeatureId, Body>,
) -> Result<Option<(Body, Names)>, String> {
    let placed = |sketch: SketchId| -> Result<(&Sketch, Frame), String> {
        let record = document
            .sketch(sketch)
            .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
        let frame = resolve(document, &record.plane, part, kernel)
            .map_err(|reason| format!("{} cannot be placed: {reason}", record.name))?;
        check_projections(record, &frame, part, kernel)?;
        Ok((&record.sketch, frame))
    };
    let get = |surface: &FeatureId| {
        surfaces
            .get(surface)
            .ok_or_else(|| format!("the surface it uses ({surface}) does not exist at this point"))
    };
    let mut used = Vec::new();
    let shape = match op {
        SurfaceOp::Extrude { sketch, distance } => {
            let (drawn, frame) = placed(*sketch)?;
            SurfaceShape::Extrude {
                curves: surface_curves(drawn, &frame)?,
                normal: frame.normal,
                by: frame.normal.map(|v| v * distance),
            }
        }
        SurfaceOp::Revolve {
            sketch,
            axis,
            angle,
        } => {
            let (drawn, frame) = placed(*sketch)?;
            let (at, along) = axis_in_sketch(document, drawn, &frame, *axis)?;
            let origin = frame.at(at[0], at[1]);
            let next = frame.at(at[0] + along[0], at[1] + along[1]);
            SurfaceShape::Revolve {
                curves: surface_curves(drawn, &frame)?,
                normal: frame.normal,
                origin,
                axis: [next.x - origin.x, next.y - origin.y, next.z - origin.z],
                angle: *angle,
            }
        }
        SurfaceOp::Loft { sketches } => SurfaceShape::Loft(
            sketches
                .iter()
                .map(|s| {
                    let (drawn, frame) = placed(*s)?;
                    Ok((surface_curves(drawn, &frame)?, frame.normal))
                })
                .collect::<Result<_, String>>()?,
        ),
        SurfaceOp::Patch { sketch } => {
            let (drawn, frame) = placed(*sketch)?;
            SurfaceShape::Patch {
                loops: surface_outline(drawn, &frame)?,
                normal: frame.normal,
            }
        }
        SurfaceOp::Trim {
            surface,
            sketch,
            keep_inside,
        } => {
            let (drawn, frame) = placed(*sketch)?;
            used.push(*surface);
            SurfaceShape::Trim {
                body: get(surface)?,
                loops: surface_outline(drawn, &frame)?,
                normal: frame.normal,
                keep_inside: *keep_inside,
            }
        }
        SurfaceOp::Stitch { surfaces: ids } => {
            used.extend(ids);
            SurfaceShape::Stitch(ids.iter().map(get).collect::<Result<_, _>>()?)
        }
        SurfaceOp::Thicken { surface, thickness } => {
            used.push(*surface);
            SurfaceShape::Thicken {
                body: get(surface)?,
                thickness: *thickness,
            }
        }
    };
    let (body, solid) = kernel
        .surface(shape)
        .map_err(|e| format!("the surface could not be made: {e}"))?;
    let made = if solid {
        let faces = kernel.properties(&body).map_err(|e| e.to_string())?.faces;
        let names: Names = (0..faces)
            .map(|face| {
                BTreeSet::from([FaceName {
                    feature: id,
                    origin: FaceOrigin::Imported { face },
                }])
            })
            .collect();
        Some(apply_tool(kernel, part, &body, &names, Operation::Join)?)
    } else {
        None
    };
    for gone in used {
        surfaces.remove(&gone);
    }
    if made.is_none() {
        surfaces.insert(id, body);
        return Ok(part.cloned());
    }
    Ok(made)
}

/// The web a rib adds: the piece between its chain and the part.
pub(super) fn rib_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    frame: &Frame,
    part: &Body,
) -> Result<(Body, Names), String> {
    let Feature::Rib {
        sketch,
        thickness,
        flip,
        ..
    } = feature
    else {
        return Err(String::from("not a rib"));
    };
    let record = document
        .sketch(*sketch)
        .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
    let chain = open_chain(&record.sketch, frame)?;
    let ends = |c: &Curve| match *c {
        Curve::Line { start, end } | Curve::Arc { start, end, .. } => Some((start, end)),
        _ => None,
    };
    // An arc runs anticlockwise about the normal, whichever way the chain
    // takes it, so the chain's own ends come from the points it passes.
    let walk = |i: usize| chain.get(i).and_then(|(c, _)| ends(c));
    let sub = |a: Point3, b: Point3| [a.x - b.x, a.y - b.y, a.z - b.z];
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let length = |v: [f64; 3]| dot(v, v).sqrt();
    let same = |a: Point3, b: Point3| length(sub(a, b)) < 1e-6;
    let (mut from, mut to) = walk(0).ok_or("the chain is empty")?;
    if let Some((a, b)) = walk(1)
        && (same(from, a) || same(from, b))
    {
        std::mem::swap(&mut from, &mut to);
    }
    let first = from;
    let mut last = to;
    for i in 1..chain.len() {
        let (a, b) = walk(i).ok_or("the chain is broken")?;
        last = if same(a, last) { b } else { a };
    }
    let chord = sub(last, first);
    if length(chord) < 1e-6 {
        return Err(String::from("the rib's chain ends where it starts"));
    }
    let n = frame.normal;
    // In the sketch plane, square to the chord.
    let side = [
        n[1] * chord[2] - n[2] * chord[1],
        n[2] * chord[0] - n[0] * chord[2],
        n[0] * chord[1] - n[1] * chord[0],
    ];
    let side = side.map(|v| v / length(side));
    let properties = kernel.properties(part).map_err(|e| e.to_string())?;
    let far = 2.0 * length(sub(properties.bounds.max, properties.bounds.min)) + 2.0 * length(chord);
    let half = thickness / 2.0;
    let back = |p: Point3| Point3::new(p.x - n[0] * half, p.y - n[1] * half, p.z - n[2] * half);
    let shifted = |c: &Curve| match *c {
        Curve::Line { start, end } => Curve::Line {
            start: back(start),
            end: back(end),
        },
        Curve::Arc { center, start, end } => Curve::Arc {
            center: back(center),
            start: back(start),
            end: back(end),
        },
        ref other => other.clone(),
    };
    let attempt = |sign: f64| -> Result<Option<(Body, Names)>, String> {
        let d = side.map(|v| v * sign);
        let out = |p: Point3| Point3::new(p.x + d[0] * far, p.y + d[1] * far, p.z + d[2] * far);
        let mut outline: Vec<Curve> = chain.iter().map(|(c, _)| shifted(c)).collect();
        for (start, end) in [
            (last, out(last)),
            (out(last), out(first)),
            (out(first), first),
        ] {
            outline.push(Curve::Line {
                start: back(start),
                end: back(end),
            });
        }
        let count = u32::try_from(outline.len()).unwrap_or(u32::MAX);
        let prism = kernel
            .extrude(&[outline], n, *thickness)
            .map_err(|e| format!("the rib could not be made: {e}"))?;
        let curves = u32::try_from(chain.len()).unwrap_or(u32::MAX);
        let key = ProfileKey(chain.iter().map(|(_, e)| *e).collect());
        let name = |origin| {
            BTreeSet::from([FaceName {
                feature: id,
                origin,
            }])
        };
        let prism_names = carry(&prism, &|source| {
            let origin = if source < curves {
                FaceOrigin::Side {
                    curve: chain.get(source as usize)?.1,
                }
            } else if source < count {
                FaceOrigin::Pushed {
                    of: format!("rib-edge-{}", source - curves),
                }
            } else if source == count {
                FaceOrigin::Start {
                    profile: key.clone(),
                }
            } else {
                FaceOrigin::End {
                    profile: key.clone(),
                }
            };
            Some(name(origin))
        });
        let cut = kernel
            .boolean(&prism.body, part, BooleanOp::Cut)
            .map_err(|e| e.to_string())?;
        let split = u32::try_from(prism_names.len()).unwrap_or(u32::MAX);
        let cut_names = carry(&cut, &|source| {
            (source < split)
                .then(|| prism_names.get(source as usize).cloned())
                .flatten()
        });
        // Just inside the web, beside the middle of the chain's first curve.
        let (a, b) = walk(0).ok_or("the chain is empty")?;
        let middle = Point3::new(
            (a.x + b.x) / 2.0 + d[0] * 1e-3,
            (a.y + b.y) / 2.0 + d[1] * 1e-3,
            (a.z + b.z) / 2.0 + d[2] * 1e-3,
        );
        let Some(piece) = kernel
            .solid_at(&cut.body, middle)
            .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        // A web that runs all the way to the far end has nothing to stop it.
        let reach = far * 0.999;
        let beyond = Point3::new(
            (first.x + last.x) / 2.0 + d[0] * reach,
            (first.y + last.y) / 2.0 + d[1] * reach,
            (first.z + last.z) / 2.0 + d[2] * reach,
        );
        if kernel
            .solid_at(&piece.body, beyond)
            .map_err(|e| e.to_string())?
            .is_some()
        {
            return Ok(None);
        }
        let names = carry(&piece, &|source| cut_names.get(source as usize).cloned());
        Ok(Some((piece.body, names)))
    };
    let order = if *flip { [-1.0, 1.0] } else { [1.0, -1.0] };
    for sign in order {
        if let Some(found) = attempt(sign)? {
            return Ok(found);
        }
    }
    Err(String::from(
        "the rib meets nothing: its chain must lie beside the part with both ends reaching it",
    ))
}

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
        Feature::Draft {
            faces,
            neutral,
            angle,
            ..
        } => {
            let base = unique_face(names, neutral)?;
            let (point, normal) = kernel
                .face_plane(body, base)
                .map_err(|_| String::from("the neutral face must be flat"))?;
            let mut picked: BTreeSet<u32> = BTreeSet::new();
            for token in faces {
                picked.insert(unique_face(names, token)?);
            }
            if picked.contains(&base) {
                return Err(String::from("the neutral face cannot also be drafted"));
            }
            let picked: Vec<u32> = picked.into_iter().collect();
            // Pulled into the part, away from the neutral face.
            let pull = [-normal[0], -normal[1], -normal[2]];
            let made = kernel
                .draft(body, &picked, point, pull, angle.to_radians())
                .map_err(|e| e.to_string())?;
            let carried = carry(&made, &|source| names.get(source as usize).cloned());
            Ok((made.body, carried))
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
