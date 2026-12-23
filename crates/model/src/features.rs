// SPDX-License-Identifier: AGPL-3.0-or-later
//! Solid features, and rebuilding the part from them.
//!
//! Features are applied in timeline order. A feature that cannot be built
//! is flagged with the reason and skipped, and the rest still build, as in
//! Fusion 360's timeline. Every face of the result is named by its history
//! (decision 0012): the feature and sketch curve that made it, carried
//! through every later operation by the kernel's face history.

use crate::sheet::SheetSpec;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use cndt_geom::{BoundingBox, Point3, TriangleMesh};
use cndt_kernel::{Blend, Body, BodyProperties, BooleanOp, Curve, Kernel, Made, SurfaceShape};
use cndt_sketch::{EntityId, Geometry, Loop, ProfileKey, Sketch};
use serde::{Deserialize, Serialize};

use crate::{Document, OriginPlane, Plane, ProjectedShape, Reference, ReferenceId, SketchId};

mod frame;
mod modify;
mod rebuilt;
mod repeat;
mod solids;
mod types;
pub use frame::*;
pub use modify::*;
pub use rebuilt::*;
use repeat::*;
pub use solids::*;
pub use types::*;

/// Rebuilds the part from the timeline.
#[must_use]
pub fn rebuild(document: &Document, kernel: &dyn Kernel) -> Rebuilt {
    rebuild_to(document, kernel, None)
}

/// Rebuilds the part from the first `count` features of the timeline only,
/// or all of them for `None`: the part as it was at that point of its
/// history. Later features get no status.
#[must_use]
pub fn rebuild_to(document: &Document, kernel: &dyn Kernel, count: Option<usize>) -> Rebuilt {
    rebuild_to_with(document, kernel, count, &|| false).unwrap_or_default()
}

/// [`rebuild_to`] that asks `cancel` before each feature: once it says
/// `true` the rebuild stops and returns `None`, so the caller keeps the part
/// it had (decision 0035). It only reads the document.
#[must_use]
pub fn rebuild_to_with(
    document: &Document,
    kernel: &dyn Kernel,
    count: Option<usize>,
    cancel: &dyn Fn() -> bool,
) -> Option<Rebuilt> {
    let mut part: Option<(Body, Names)> = None;
    let mut first: Option<FeatureId> = None;
    let mut others: Vec<(FeatureId, Body, Names)> = Vec::new();
    // Features on a later body, which patterns cannot repeat yet.
    let mut elsewhere: BTreeSet<FeatureId> = BTreeSet::new();
    let mut status = BTreeMap::new();
    let mut frames = BTreeMap::new();
    let mut tools: BTreeMap<FeatureId, Tool> = BTreeMap::new();
    let mut references = BTreeMap::new();
    let mut surfaces: BTreeMap<FeatureId, Body> = BTreeMap::new();
    let mut suppressed: BTreeSet<FeatureId> = BTreeSet::new();
    let features = document.features();
    let features = &features[..count.map_or(features.len(), |n| n.min(features.len()))];
    for entry in features {
        if cancel() {
            return None;
        }
        if entry.suppressed {
            suppressed.insert(entry.id);
            status.insert(entry.id, FeatureStatus::Suppressed);
            continue;
        }
        let outcome = (|| -> Result<Option<(Body, Names)>, String> {
            if let Some(source) = entry.feature.source().filter(|s| suppressed.contains(s)) {
                let name = document.feature(source).map_or("", Feature::name);
                return Err(format!(
                    "it repeats {name}, which is suppressed; unsuppress {name} or delete this"
                ));
            }
            if let Some(source) = entry.feature.source().filter(|s| elsewhere.contains(s)) {
                let name = document.feature(source).map_or("", Feature::name);
                return Err(format!(
                    "it repeats {name}, which is not on the first body; that is not supported yet"
                ));
            }
            let Some(sketch) = entry.feature.sketch() else {
                if let Feature::Reference { data, .. } = &entry.feature {
                    let mesh = reference_mesh(data)
                        .map_err(|reason| format!("the mesh cannot be read: {reason}"))?;
                    references.insert(entry.id, mesh);
                    return Ok(part.clone());
                }
                if let Feature::Surface { surface, .. } = &entry.feature {
                    return surface_feature(
                        document,
                        kernel,
                        entry.id,
                        surface,
                        part.as_ref(),
                        &mut surfaces,
                    );
                }
                if let Feature::Import {
                    data,
                    operation,
                    format,
                    ..
                } = &entry.feature
                {
                    let (tool, names) = import_tool(kernel, entry.id, data, *format)?;
                    return apply_tool(kernel, part.as_ref(), &tool, &names, *operation).map(Some);
                }
                if let Feature::Pattern { .. } = &entry.feature {
                    let (tool, names, operation) =
                        pattern_tool(kernel, entry.id, &entry.feature, &tools)?;
                    return apply_tool(kernel, part.as_ref(), &tool, &names, operation).map(Some);
                }
                if let Feature::Mirror { .. } = &entry.feature {
                    let (tool, names, operation) =
                        mirror_tool(document, kernel, entry.id, &entry.feature, &tools)?;
                    return apply_tool(kernel, part.as_ref(), &tool, &names, operation).map(Some);
                }
                if let Feature::CircularPattern { .. } = &entry.feature {
                    let (tool, names, operation) =
                        circular_pattern_tool(document, kernel, entry.id, &entry.feature, &tools)?;
                    return apply_tool(kernel, part.as_ref(), &tool, &names, operation).map(Some);
                }
                if let Feature::Combine {
                    target,
                    tools: with,
                    operation,
                    keep_tools,
                    ..
                } = &entry.feature
                {
                    let mut bodies: Vec<(FeatureId, Body, Names)> = Vec::new();
                    if let (Some(id), Some((body, names))) = (first, part.as_ref()) {
                        bodies.push((id, body.clone(), names.clone()));
                    }
                    bodies.extend(others.iter().cloned());
                    combine_bodies(kernel, &mut bodies, *target, with, *operation, *keep_tools)?;
                    let next = bodies.remove(0);
                    if first != Some(next.0) {
                        // What patterns repeat is no longer on the first body.
                        elsewhere.extend(tools.keys().copied());
                        first = Some(next.0);
                    }
                    others = bodies;
                    return Ok(Some((next.1, next.2)));
                }
                if let Feature::Shell { .. } = &entry.feature {
                    let (body, names) = part.as_ref().ok_or_else(|| {
                        String::from("there is no body to hollow yet; add an extrude first")
                    })?;
                    return shell_feature(kernel, entry.id, &entry.feature, body, names).map(Some);
                }
                if matches!(
                    entry.feature,
                    Feature::PressPull { .. } | Feature::DeleteFaces { .. } | Feature::Draft { .. }
                ) {
                    let (body, names) = part.as_ref().ok_or_else(|| {
                        String::from("there is no body to edit yet; add an extrude first")
                    })?;
                    return direct_edit(kernel, entry.id, &entry.feature, body, names).map(Some);
                }
                // Chamfers and fillets work on the part itself.
                let (body, names) = part.as_ref().ok_or_else(|| {
                    String::from("there is no body to blend yet; add an extrude first")
                })?;
                return blend_feature(kernel, entry.id, &entry.feature, body, names).map(Some);
            };
            let record = document
                .sketch(sketch)
                .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
            // An extrude on a later body, or starting one.
            let target = match &entry.feature {
                Feature::Extrude {
                    body: Some(BodyChoice::New),
                    ..
                } if part.is_some() => Some(None),
                Feature::Extrude {
                    body: Some(BodyChoice::Body { feature }),
                    ..
                } if first != Some(*feature) => {
                    let index = others.iter().position(|(id, ..)| id == feature);
                    Some(Some(index.ok_or_else(|| {
                        format!("the body it names ({feature}) does not exist at this point")
                    })?))
                }
                _ => None,
            };
            // A sketch on a face of the body it works on; a new body's sketch
            // may lie on the first.
            let on = target
                .flatten()
                .and_then(|index| others.get(index))
                .map(|(_, body, names)| (body.clone(), names.clone()));
            let on = on.as_ref().or(part.as_ref());
            let placed = resolve(document, &record.plane, on, kernel);
            frames.entry(sketch).or_insert_with(|| match &placed {
                Ok(frame) => FrameStatus::Ok { frame: *frame },
                Err(reason) => FrameStatus::Failed {
                    reason: reason.clone(),
                },
            });
            let frame =
                placed.map_err(|reason| format!("{} cannot be placed: {reason}", record.name))?;
            check_projections(record, &frame, on, kernel)?;
            let (tool, names, operation) = match &entry.feature {
                Feature::Extrude { operation, .. } => {
                    let (tool, names) =
                        extrude_tool(document, kernel, entry.id, &entry.feature, &frame)?;
                    (tool, names, *operation)
                }
                Feature::Sweep { operation, .. } => {
                    let (tool, names) = sweep_tool(
                        document,
                        kernel,
                        entry.id,
                        &entry.feature,
                        &frame,
                        part.as_ref(),
                    )?;
                    (tool, names, *operation)
                }
                Feature::Loft { operation, .. } => {
                    let (tool, names) =
                        loft_tool(document, kernel, entry.id, &entry.feature, part.as_ref())?;
                    (tool, names, *operation)
                }
                Feature::Rib { .. } => {
                    let (body, _) = part.as_ref().ok_or_else(|| {
                        String::from("there is no body to add a rib to; add an extrude first")
                    })?;
                    let (tool, names) =
                        rib_tool(document, kernel, entry.id, &entry.feature, &frame, body)?;
                    (tool, names, Operation::Join)
                }
                Feature::SheetMetal { sheet, .. } => {
                    let (tool, names) =
                        sheet_tool(kernel, entry.id, &record.sketch, sheet, &frame)?;
                    (tool, names, Operation::Join)
                }
                Feature::Revolve { operation, .. } => {
                    let (tool, names) =
                        revolve_tool(document, kernel, entry.id, &entry.feature, &frame)?;
                    (tool, names, *operation)
                }
                Feature::Hole { .. } => {
                    let (body, _) = part.as_ref().ok_or_else(|| {
                        String::from("there is no body to drill yet; add an extrude first")
                    })?;
                    let (tool, names) =
                        hole_tool(document, kernel, entry.id, &entry.feature, &frame, body)?;
                    (tool, names, Operation::Cut)
                }
                Feature::Chamfer { .. }
                | Feature::Fillet { .. }
                | Feature::Pattern { .. }
                | Feature::CircularPattern { .. }
                | Feature::Mirror { .. }
                | Feature::Shell { .. }
                | Feature::PressPull { .. }
                | Feature::DeleteFaces { .. }
                | Feature::Draft { .. }
                | Feature::Combine { .. }
                | Feature::Surface { .. }
                | Feature::Import { .. }
                | Feature::Reference { .. } => {
                    return Err(String::from("this feature has no sketch"));
                }
            };
            if let Some(target) = target {
                elsewhere.insert(entry.id);
                match target {
                    None => others.push((entry.id, tool, names)),
                    Some(index) => {
                        if let Some(other) = others.get_mut(index) {
                            let (body, faces) = apply_tool(
                                kernel,
                                Some(&(other.1.clone(), other.2.clone())),
                                &tool,
                                &names,
                                operation,
                            )?;
                            other.1 = body;
                            other.2 = faces;
                        }
                    }
                }
                return Ok(part.clone());
            }
            tools.insert(
                entry.id,
                Tool {
                    body: tool.clone(),
                    names: names.clone(),
                    operation,
                    frame,
                    sketch,
                },
            );
            apply_tool(kernel, part.as_ref(), &tool, &names, operation).map(Some)
        })();
        match outcome {
            Ok(next) => {
                if part.is_none() && next.is_some() {
                    first = Some(entry.id);
                }
                part = next;
                status.insert(entry.id, FeatureStatus::Ok);
            }
            Err(reason) => {
                status.insert(entry.id, FeatureStatus::Failed { reason });
            }
        }
    }
    // Sketches no feature uses yet sit on the finished part.
    for (id, record) in document.sketches() {
        frames.entry(*id).or_insert_with(|| {
            match resolve(document, &record.plane, part.as_ref(), kernel) {
                Ok(frame) => FrameStatus::Ok { frame },
                Err(reason) => FrameStatus::Failed { reason },
            }
        });
    }
    // Surfaces left standing are shown as reference meshes are.
    for (id, body) in &surfaces {
        match kernel.mesh(body, 0.05).map(shown) {
            Ok(Some(mesh)) => {
                references.insert(*id, mesh);
            }
            _ => {
                status.insert(
                    *id,
                    FeatureStatus::Failed {
                        reason: String::from("the surface cannot be drawn"),
                    },
                );
            }
        }
    }
    let properties = part
        .as_ref()
        .and_then(|(body, _)| kernel.properties(body).ok());
    let (body, faces) = match part {
        Some((body, names)) => (Some(body), names),
        None => (None, Vec::new()),
    };
    Some(Rebuilt {
        body,
        faces,
        status,
        properties,
        first,
        others: others
            .into_iter()
            .map(|(feature, body, faces)| OtherBody {
                feature,
                properties: kernel.properties(&body).ok(),
                body,
                faces,
            })
            .collect(),
        frames,
        references,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]
    use super::*;
    use cndt_kernel::OpenCascade;
    use cndt_sketch::{Constraint, Point2, SolveOptions};

    fn rectangle(s: &mut Sketch, x: f64, y: f64, w: f64, h: f64) -> Vec<EntityId> {
        let p: Vec<EntityId> = [(x, y), (x + w, y), (x + w, y + h), (x, y + h)]
            .iter()
            .map(|&(px, py)| s.add_point(Point2::new(px, py)).unwrap())
            .collect();
        (0..4)
            .map(|i| s.add_line(p[i], p[(i + 1) % 4]).unwrap())
            .collect()
    }

    fn extrude(
        name: &str,
        sketch: SketchId,
        profiles: Vec<ProfileKey>,
        distance: f64,
        operation: Operation,
    ) -> Feature {
        Feature::Extrude {
            name: name.into(),
            sketch,
            profiles,
            distance,
            distance_expression: None,
            operation,
            body: None,
        }
    }

    /// The test block's body, pocket and a hole (decision 0010).
    fn block() -> (Document, SketchId, Vec<EntityId>) {
        let mut d = Document::new("Test block");
        let base = d.add_sketch("", Plane::Xy).unwrap();
        let outline = d
            .edit_sketch(base, |s| Ok(rectangle(s, 0.0, 0.0, 96.0, 56.0)))
            .unwrap();
        let profiles = default_profiles(&d.sketch(base).unwrap().sketch);
        d.add_feature(extrude("Extrude1", base, profiles, 20.0, Operation::Join))
            .unwrap();
        (d, base, outline)
    }

    #[test]
    fn a_block_with_named_faces() {
        let (d, _, outline) = block();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(r.status.get(&FeatureId(0)), Some(&FeatureStatus::Ok));
        let p = r.properties.unwrap();
        assert!((p.volume - 96.0 * 56.0 * 20.0).abs() < 1e-6);
        assert_eq!(r.faces.len(), 6);
        let tokens: BTreeSet<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        for line in &outline {
            assert!(
                tokens.contains(&format!("f0/side/e{}", line.0)),
                "{tokens:?}"
            );
        }
        assert!(tokens.iter().any(|t| t.starts_with("f0/start/")));
        assert!(tokens.iter().any(|t| t.starts_with("f0/end/")));
    }

    #[test]
    fn a_pocket_cut_keeps_the_block_names_and_adds_its_own() {
        let (mut d, _, outline) = block();
        let top = d.add_sketch("Pocket", Plane::Xy).unwrap();
        d.edit_sketch(top, |s| Ok(rectangle(s, 28.0, 18.0, 40.0, 20.0)))
            .unwrap();
        let profiles = default_profiles(&d.sketch(top).unwrap().sketch);
        // The pocket sketch is on Z = 0 for now (sketches on faces come
        // later), so the cut goes up into the block from below.
        d.add_feature(extrude("Pocket", top, profiles, 8.0, Operation::Cut))
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&FeatureId(1)),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let v = r.properties.unwrap().volume;
        assert!(
            (v - (96.0 * 56.0 * 20.0 - 40.0 * 20.0 * 8.0)).abs() < 1e-6,
            "{v}"
        );
        let tokens: BTreeSet<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        for line in &outline {
            assert!(tokens.contains(&format!("f0/side/e{}", line.0)));
        }
        assert_eq!(
            tokens.iter().filter(|t| t.starts_with("f1/side/")).count(),
            4,
            "pocket walls"
        );
        assert!(
            tokens.iter().any(|t| t.starts_with("f1/end/")),
            "pocket floor"
        );
        // Every face is named, and each name is on exactly one face.
        assert!(r.faces.iter().all(|n| !n.is_empty()));
        for t in &tokens {
            let on = r
                .faces
                .iter()
                .filter(|n| n.iter().any(|x| &x.to_string() == t))
                .count();
            assert_eq!(on, 1, "{t}");
        }
    }

    /// The test block's pocket, drawn on the block's top face and cut down
    /// into it (decision 0010, feature 3).
    #[test]
    fn a_pocket_sketched_on_the_top_face() {
        let (mut d, _, _) = block();
        let r = rebuild(&d, &OpenCascade);
        let top = r
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|t| t.starts_with("f0/end/"))
            .unwrap();
        let s = d.add_sketch("Pocket", Plane::Face(top.clone())).unwrap();
        d.edit_sketch(s, |k| Ok(rectangle(k, 28.0, 18.0, 40.0, 20.0)))
            .unwrap();
        let profiles = default_profiles(&d.sketch(s).unwrap().sketch);
        d.add_feature(extrude("Pocket", s, profiles, -8.0, Operation::Cut))
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&FeatureId(1)),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let unused = d.add_sketch("Later", Plane::Face(top.clone())).unwrap();
        let later = rebuild(&d, &OpenCascade);
        assert!(
            matches!(later.frames.get(&unused), Some(FrameStatus::Ok { .. })),
            "a sketch no feature uses yet is placed on the finished part"
        );
        let Some(FrameStatus::Ok { frame }) = r.frames.get(&s) else {
            panic!("{:?}", r.frames)
        };
        assert_eq!(
            frame.at(28.0, 18.0),
            Point3::new(28.0, 18.0, 20.0),
            "top-face coordinates are model X and Y"
        );
        let p = r.properties.unwrap();
        assert!((p.volume - (96.0 * 56.0 * 20.0 - 40.0 * 20.0 * 8.0)).abs() < 1e-6);
        assert!(
            (p.bounds.max.z - 20.0).abs() < 1e-9,
            "cut down from the top, not up from below"
        );
        // The top face, now with the pocket opening in it, keeps its name,
        // so the sketch still finds it after an edit to the block.
        assert!(r.faces.iter().flatten().any(|n| n.to_string() == top));
        let mut taller = d.features()[0].feature.clone();
        let Feature::Extrude { distance: dd, .. } = &mut taller else {
            panic!()
        };
        *dd += 5.0;
        d.replace_feature(FeatureId(0), taller).unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(r.status.get(&FeatureId(1)), Some(&FeatureStatus::Ok));
        assert!((r.properties.unwrap().bounds.max.z - 25.0).abs() < 1e-9);
    }

    fn top_face(d: &Document) -> String {
        rebuild(d, &OpenCascade)
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|t| t.starts_with("f0/end/"))
            .unwrap()
    }

    /// Points on a new sketch on the block's top face.
    fn top_points(d: &mut Document, at: &[(f64, f64)]) -> (SketchId, Vec<EntityId>) {
        let face = top_face(d);
        let s = d.add_sketch("", Plane::Face(face)).unwrap();
        let points = d
            .edit_sketch(s, |k| {
                at.iter()
                    .map(|&(x, y)| k.add_point(Point2::new(x, y)))
                    .collect()
            })
            .unwrap();
        (s, points)
    }

    fn hole(name: &str, sketch: SketchId, points: Vec<EntityId>, spec: HoleSpec) -> Feature {
        Feature::Hole {
            name: name.into(),
            sketch,
            points,
            spec,
        }
    }

    fn simple(diameter: f64, depth: HoleDepth) -> HoleSpec {
        HoleSpec {
            diameter,
            depth,
            tip_angle: 118.0,
            counterbore: None,
            thread: None,
            fit: None,
        }
    }

    /// The test block's holes (decision 0010, features 7 to 10).
    #[test]
    fn the_test_block_holes() {
        let pi = std::f64::consts::PI;
        let (mut d, _, _) = block();
        let block_volume = 96.0 * 56.0 * 20.0;
        // 4 × Ø6.6 clearance, through.
        let (s1, p1) = top_points(
            &mut d,
            &[(8.0, 8.0), (88.0, 8.0), (8.0, 48.0), (88.0, 48.0)],
        );
        d.add_feature(hole(
            "Clearance",
            s1,
            p1.clone(),
            simple(6.6, HoleDepth::Through),
        ))
        .unwrap();
        // 4 × M6 × 1.0 tapped, 12 mm thread in a 15 mm tap-drill hole.
        let (s2, p2) = top_points(
            &mut d,
            &[(20.0, 8.0), (76.0, 8.0), (20.0, 48.0), (76.0, 48.0)],
        );
        let tapped = HoleSpec {
            thread: Some(Thread {
                size: "M6x1.0".into(),
                depth: 12.0,
            }),
            ..simple(
                crate::threads::thread("M6").unwrap().tap_drill(),
                HoleDepth::Blind(15.0),
            )
        };
        d.add_feature(hole("Tapped", s2, p2.clone(), tapped))
            .unwrap();
        // 2 × counterbored for M5 cap screws.
        let (s3, p3) = top_points(&mut d, &[(30.0, 28.0), (66.0, 28.0)]);
        let counterbored = HoleSpec {
            counterbore: Some(Counterbore {
                diameter: 9.5,
                depth: 5.4,
            }),
            ..simple(5.5, HoleDepth::Through)
        };
        d.add_feature(hole("Counterbored", s3, p3.clone(), counterbored))
            .unwrap();
        // 1 × Ø8 H7 dowel, 12 deep with a flat-bottomed ream.
        let (s4, p4) = top_points(&mut d, &[(48.0, 40.0)]);
        let dowel = HoleSpec {
            fit: Some("H7".into()),
            tip_angle: 180.0,
            ..simple(8.0, HoleDepth::Blind(12.0))
        };
        d.add_feature(hole("Dowel", s4, p4.clone(), dowel)).unwrap();

        let r = rebuild(&d, &OpenCascade);
        assert!(
            r.status.values().all(|s| *s == FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let tip = |dia: f64, angle: f64| {
            pi * (dia / 2.0).powi(2) * (dia / 2.0 / (angle / 2.0f64).to_radians().tan()) / 3.0
        };
        let expected = block_volume
            - 4.0 * pi * 3.3 * 3.3 * 20.0
            - 4.0 * (pi * 2.5 * 2.5 * 15.0 + tip(5.0, 118.0))
            - 2.0 * (pi * 4.75 * 4.75 * 5.4 + pi * 2.75 * 2.75 * (20.0 - 5.4))
            - pi * 16.0 * 12.0;
        let v = r.properties.unwrap().volume;
        assert!((v - expected).abs() < 1e-3, "{v} vs {expected}");
        // Every hole surface is named, once.
        let tokens: Vec<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        for p in &p1 {
            assert!(
                tokens.contains(&format!("f1/hole/e{}/wall", p.0)),
                "{tokens:?}"
            );
        }
        for p in &p2 {
            assert!(tokens.contains(&format!("f2/hole/e{}/tip", p.0)));
        }
        for p in &p3 {
            assert!(tokens.contains(&format!("f3/hole/e{}/counterbore_wall", p.0)));
            assert!(tokens.contains(&format!("f3/hole/e{}/counterbore_floor", p.0)));
        }
        assert!(tokens.contains(&format!("f4/hole/e{}/floor", p4[0].0)));
        let mut sorted = tokens.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), tokens.len(), "no name on two faces");
    }

    /// 0.5 mm chamfers on the top outside edges and every hole (decision
    /// 0010, feature 11), and a filleted corner.
    #[test]
    fn chamfer_the_top_face_and_fillet_a_corner() {
        let (mut d, _, outline) = block();
        let (s, p) = top_points(&mut d, &[(20.0, 20.0), (70.0, 30.0)]);
        d.add_feature(hole("Holes", s, p.clone(), simple(6.6, HoleDepth::Through)))
            .unwrap();
        // Round the corner first, then chamfer, as a machinist would order them.
        let side = |e: EntityId| format!("f0/side/e{}", e.0);
        d.add_feature(Feature::Fillet {
            name: "Fillet1".into(),
            edges: vec![EdgeTarget::Between(side(outline[0]), side(outline[1]))],
            radius: 3.0,
        })
        .unwrap();
        let top = top_face(&d);
        d.add_feature(Feature::Chamfer {
            name: "Chamfer1".into(),
            edges: vec![EdgeTarget::Face(top.clone())],
            distance: 0.5,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert!(
            r.status.values().all(|s| *s == FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let tokens: Vec<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        assert!(
            tokens.iter().any(|t| t.starts_with("f2/blend/")),
            "the fillet face"
        );
        let chamfers = tokens.iter().filter(|t| t.starts_with("f3/blend/")).count();
        assert_eq!(
            chamfers, 7,
            "4 outside edges, the rounded corner and 2 hole rims: {tokens:?}"
        );
        // 6 block + 2 hole walls + 1 fillet + 7 chamfers.
        assert_eq!(r.faces.len(), 16);
        let mut sorted = tokens.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted.len(), tokens.len(), "no name on two faces");

        // An edge that no longer exists is flagged, not guessed.
        d.add_feature(Feature::Fillet {
            name: "Ghost".into(),
            edges: vec![EdgeTarget::Between(side(outline[0]), side(outline[2]))],
            radius: 1.0,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let Some(FeatureStatus::Failed { reason }) = r.status.get(&FeatureId(4)) else {
            panic!("{:?}", r.status)
        };
        assert!(reason.contains("no longer meet"), "{reason}");
    }

    /// A row of holes made by patterning one, and a grid of bosses.
    #[test]
    fn patterns_repeat_holes_and_bosses() {
        let pi = std::f64::consts::PI;
        let (mut d, _, _) = block();
        let (s, p) = top_points(&mut d, &[(10.0, 10.0)]);
        d.add_feature(hole("Hole", s, p.clone(), simple(5.0, HoleDepth::Through)))
            .unwrap();
        d.add_feature(Feature::Pattern {
            name: "Row".into(),
            feature: FeatureId(1),
            count_x: 4,
            spacing_x: 20.0,
            count_y: 2,
            spacing_y: 30.0,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert!(
            r.status.values().all(|s| *s == FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let v = r.properties.unwrap().volume;
        let expected = 96.0 * 56.0 * 20.0 - 8.0 * pi * 2.5 * 2.5 * 20.0;
        assert!((v - expected).abs() < 1e-3, "{v} vs {expected}");
        let tokens: Vec<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        let wall = format!("f1/hole/e{}/wall", p[0].0);
        assert!(tokens.contains(&wall));
        assert!(tokens.contains(&format!("f2/at3,1/{wall}")), "{tokens:?}");
        assert_eq!(
            tokens.iter().filter(|t| t.starts_with("f2/at")).count(),
            7,
            "7 copies, one wall each"
        );

        // A pattern of something that failed is flagged too.
        d.add_feature(Feature::Pattern {
            name: "Of nothing".into(),
            feature: FeatureId(9),
            count_x: 2,
            spacing_x: 5.0,
            count_y: 1,
            spacing_y: 0.0,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert!(matches!(
            r.status.get(&FeatureId(3)),
            Some(FeatureStatus::Failed { .. })
        ));
        // Bad grids are refused.
        let bad = Feature::Pattern {
            name: "Bad".into(),
            feature: FeatureId(1),
            count_x: 3,
            spacing_x: 0.0,
            count_y: 1,
            spacing_y: 0.0,
        };
        assert!(
            d.add_feature(bad)
                .unwrap_err()
                .to_string()
                .contains("spacing")
        );
    }

    #[test]
    fn bad_holes_are_refused_with_a_reason() {
        let (mut d, _, _) = block();
        let (s, p) = top_points(&mut d, &[(10.0, 10.0)]);
        let cases = [
            (
                HoleSpec {
                    counterbore: Some(Counterbore {
                        diameter: 4.0,
                        depth: 2.0,
                    }),
                    ..simple(5.5, HoleDepth::Through)
                },
                "wider",
            ),
            (
                HoleSpec {
                    thread: Some(Thread {
                        size: "M7".into(),
                        depth: 5.0,
                    }),
                    ..simple(5.0, HoleDepth::Blind(10.0))
                },
                "unknown thread",
            ),
            (
                HoleSpec {
                    thread: Some(Thread {
                        size: "M6".into(),
                        depth: 12.0,
                    }),
                    ..simple(5.0, HoleDepth::Blind(10.0))
                },
                "deeper than the hole",
            ),
            (
                HoleSpec {
                    thread: Some(Thread {
                        size: "M6".into(),
                        depth: 5.0,
                    }),
                    ..simple(6.0, HoleDepth::Blind(10.0))
                },
                "smaller than 6",
            ),
            (simple(-1.0, HoleDepth::Through), "more than zero"),
            (
                HoleSpec {
                    tip_angle: 0.0,
                    ..simple(5.0, HoleDepth::Through)
                },
                "point angle",
            ),
        ];
        for (spec, expected) in cases {
            let error = d.add_feature(hole("Bad", s, p.clone(), spec)).unwrap_err();
            assert!(error.to_string().contains(expected), "{error}");
        }
        // A hole before any body has nothing to drill.
        let mut empty = Document::default();
        let s = empty.add_sketch("", Plane::Xy).unwrap();
        let p = empty
            .edit_sketch(s, |k| k.add_point(Point2::new(0.0, 0.0)))
            .unwrap();
        empty
            .add_feature(hole("Early", s, vec![p], simple(5.0, HoleDepth::Through)))
            .unwrap();
        let r = rebuild(&empty, &OpenCascade);
        assert!(
            matches!(r.status.get(&FeatureId(0)), Some(FeatureStatus::Failed { reason }) if reason.contains("nothing") || reason.contains("no body"))
        );
    }

    #[test]
    fn a_sketch_on_a_missing_face_is_flagged() {
        let (mut d, _, _) = block();
        let s = d
            .add_sketch("Ghost", Plane::Face(String::from("f9/end/1-2-3-4")))
            .unwrap();
        d.edit_sketch(s, |k| Ok(rectangle(k, 0.0, 0.0, 5.0, 5.0)))
            .unwrap();
        let profiles = default_profiles(&d.sketch(s).unwrap().sketch);
        d.add_feature(extrude("Boss", s, profiles, 5.0, Operation::Join))
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let Some(FeatureStatus::Failed { reason }) = r.status.get(&FeatureId(1)) else {
            panic!()
        };
        assert!(reason.contains("no longer exists"), "{reason}");
        assert!(matches!(r.frames.get(&s), Some(FrameStatus::Failed { .. })));
    }

    #[test]
    fn names_survive_a_dimension_change() {
        let (mut d, base, outline) = block();
        let before: Vec<BTreeSet<String>> = rebuild(&d, &OpenCascade)
            .faces
            .iter()
            .map(|n| n.iter().map(ToString::to_string).collect())
            .collect();
        let opts = SolveOptions::default();
        d.edit_sketch(base, |s| {
            let c = s.add_constraint(
                Constraint::Length {
                    line: outline[0],
                    value: 96.0,
                },
                &opts,
            )?;
            s.set_dimension(c, 120.0, &opts)
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let after: Vec<BTreeSet<String>> = r
            .faces
            .iter()
            .map(|n| n.iter().map(ToString::to_string).collect())
            .collect();
        let mut a = before.clone();
        let mut b = after.clone();
        a.sort();
        b.sort();
        assert_eq!(a, b, "the same names, on a bigger block");
        assert!((r.properties.unwrap().bounds.size()[0] - 120.0).abs() < 1e-6);
    }

    #[test]
    fn a_plate_with_a_hole_by_default() {
        let mut d = Document::default();
        let s = d.add_sketch("", Plane::Xy).unwrap();
        d.edit_sketch(s, |k| {
            rectangle(k, 0.0, 0.0, 40.0, 30.0);
            let c = k.add_point(Point2::new(20.0, 15.0))?;
            k.add_circle(c, 3.3)
        })
        .unwrap();
        let profiles = default_profiles(&d.sketch(s).unwrap().sketch);
        assert_eq!(profiles.len(), 1, "the plate, not the disc in the hole");
        d.add_feature(extrude("Plate", s, profiles, 5.0, Operation::Join))
            .unwrap();
        let v = rebuild(&d, &OpenCascade).properties.unwrap().volume;
        let expected = 40.0 * 30.0 * 5.0 - std::f64::consts::PI * 3.3 * 3.3 * 5.0;
        assert!((v - expected).abs() < 1e-3, "{v} vs {expected}");
    }

    #[test]
    fn broken_features_are_flagged_and_the_rest_still_build() {
        let (mut d, base, outline) = block();
        // A cut first in a fresh document has nothing to cut.
        let mut empty = Document::default();
        let s = empty.add_sketch("", Plane::Xy).unwrap();
        empty
            .edit_sketch(s, |k| Ok(rectangle(k, 0.0, 0.0, 5.0, 5.0)))
            .unwrap();
        let p = default_profiles(&empty.sketch(s).unwrap().sketch);
        empty
            .add_feature(extrude("Cut", s, p, 1.0, Operation::Cut))
            .unwrap();
        let r = rebuild(&empty, &OpenCascade);
        assert!(
            matches!(r.status.get(&FeatureId(0)), Some(FeatureStatus::Failed { reason }) if reason.contains("no body"))
        );
        assert!(r.body.is_none());

        // Opening the outline breaks the block's profile: flagged, not guessed.
        let second = d.add_sketch("", Plane::Xz).unwrap();
        d.edit_sketch(second, |k| Ok(rectangle(k, 0.0, 0.0, 10.0, 10.0)))
            .unwrap();
        let p = default_profiles(&d.sketch(second).unwrap().sketch);
        d.add_feature(extrude("Fin", second, p, -5.0, Operation::Join))
            .unwrap();
        d.edit_sketch(base, |k| k.remove_entity(outline[0]).map(|_| ()))
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let Some(FeatureStatus::Failed { reason }) = r.status.get(&FeatureId(0)) else {
            panic!("{:?}", r.status)
        };
        assert!(reason.contains("no longer closed"), "{reason}");
        assert_eq!(
            r.status.get(&FeatureId(1)),
            Some(&FeatureStatus::Ok),
            "the fin still builds"
        );
        let size = r.properties.unwrap().bounds.size();
        assert!(
            (size[1] - 5.0).abs() < 1e-6,
            "the fin goes +Y from the XZ plane: {size:?}"
        );
    }

    fn import(name: &str, content: Vec<u8>, operation: Operation) -> Feature {
        let data = ImportData(std::sync::Arc::new(content));
        let (bytes, hash) = data.fingerprint();
        Feature::Import {
            name: name.into(),
            source: String::from("box-10x20x30.step"),
            format: ImportFormat::Step,
            operation,
            bytes,
            hash,
            data,
        }
    }

    fn box_step() -> Vec<u8> {
        std::fs::read(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/box-10x20x30.step"),
        )
        .unwrap()
    }

    #[test]
    fn an_imported_solid_names_its_faces_and_takes_later_features() {
        let mut d = Document::new("Imported");
        d.add_feature(import("Import1", box_step(), Operation::Join))
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(r.status.get(&FeatureId(0)), Some(&FeatureStatus::Ok));
        let tokens: Vec<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        assert_eq!(
            tokens,
            (0..6).map(|n| format!("f0/import/{n}")).collect::<Vec<_>>()
        );
        let volume = r.properties.unwrap().volume;
        assert!((volume - 6000.0).abs() < 1e-6, "{volume}");
        // A chamfer on an imported face's edges builds, and names its faces.
        d.add_feature(Feature::Chamfer {
            name: "Chamfer1".into(),
            edges: vec![EdgeTarget::Face(String::from("f0/import/0"))],
            distance: 1.0,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert!(
            r.status.values().all(|s| *s == FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        assert!(r.properties.unwrap().volume < 6000.0);
        assert_eq!(r.faces.len(), 10, "6 faces and 4 chamfers");
    }

    #[test]
    fn an_unreadable_import_is_flagged_and_the_rest_still_build() {
        let mut d = Document::new("Imported");
        d.add_feature(import("Import1", box_step(), Operation::Join))
            .unwrap();
        d.add_feature(import(
            "Import2",
            b"ISO-10303-21; nothing".to_vec(),
            Operation::Cut,
        ))
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(r.status.get(&FeatureId(0)), Some(&FeatureStatus::Ok));
        match r.status.get(&FeatureId(1)) {
            Some(FeatureStatus::Failed { reason }) => {
                assert!(reason.contains("cannot be read"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        assert!((r.properties.unwrap().volume - 6000.0).abs() < 1e-6);
    }

    #[test]
    fn a_reference_mesh_never_changes_the_part() {
        let stl = "solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 40 0 0\nvertex 0 30 5\nendloop\nendfacet\nendsolid t\n";
        let reference = |name: &str, content: &[u8]| {
            let data = ImportData(std::sync::Arc::new(content.to_vec()));
            let (bytes, hash) = data.fingerprint();
            Feature::Reference {
                name: name.into(),
                source: String::from("scan.stl"),
                bytes,
                hash,
                data,
            }
        };
        let mut d = Document::new("Mesh");
        d.add_feature(reference("Mesh1", stl.as_bytes())).unwrap();
        d.add_feature(import("Import1", box_step(), Operation::Join))
            .unwrap();
        d.add_feature(reference("Mesh2", b"not a mesh")).unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(r.status.get(&FeatureId(0)), Some(&FeatureStatus::Ok));
        assert_eq!(r.status.get(&FeatureId(1)), Some(&FeatureStatus::Ok));
        assert!(matches!(
            r.status.get(&FeatureId(2)),
            Some(FeatureStatus::Failed { reason }) if reason.contains("cannot be read")
        ));
        assert!((r.properties.unwrap().volume - 6000.0).abs() < 1e-6);
        assert_eq!(r.faces.len(), 6, "the mesh adds no faces");
        let mesh = &r.references[&FeatureId(0)];
        assert_eq!(mesh.mesh.triangle_count(), 1);
        assert_eq!(mesh.bounds.size(), [40.0, 30.0, 5.0]);
        assert_eq!(r.references.len(), 1);
        // Rolled back to before it, the mesh is not there.
        assert!(rebuild_to(&d, &OpenCascade, Some(0)).references.is_empty());
    }

    #[test]
    fn a_cancelled_rebuild_returns_nothing_and_leaves_the_document_alone() {
        let mut d = Document::new("t");
        d.add_feature(import("Import1", box_step(), Operation::Join))
            .unwrap();
        d.add_feature(import("Import2", box_step(), Operation::Join))
            .unwrap();
        let before = d.features().len();
        // Cancelled before the first feature.
        assert!(rebuild_to_with(&d, &OpenCascade, None, &|| true).is_none());
        // Cancelled between the two features: after one check passes.
        let checks = std::cell::Cell::new(0);
        let cancel = || {
            checks.set(checks.get() + 1);
            checks.get() > 1
        };
        assert!(rebuild_to_with(&d, &OpenCascade, None, &cancel).is_none());
        assert_eq!(checks.get(), 2, "it stopped at the second feature");
        assert_eq!(d.features().len(), before);
        // Not cancelled: the same result as `rebuild`.
        let full = rebuild_to_with(&d, &OpenCascade, None, &|| false).unwrap();
        assert_eq!(full.status, rebuild(&d, &OpenCascade).status);
    }

    /// A polygon through the given points (x, y), closed, in `s`.
    fn polygon(s: &mut Sketch, points: &[(f64, f64)]) -> Vec<EntityId> {
        let p: Vec<EntityId> = points
            .iter()
            .map(|&(x, y)| s.add_point(Point2::new(x, y)).unwrap())
            .collect();
        (0..p.len())
            .map(|i| s.add_line(p[i], p[(i + 1) % p.len()]).unwrap())
            .collect()
    }

    fn revolve(
        sketch: SketchId,
        d: &Document,
        axis: RevolveAxis,
        angle: f64,
        operation: Operation,
    ) -> Feature {
        Feature::Revolve {
            name: "Revolve1".into(),
            sketch,
            profiles: default_profiles(&d.sketch(sketch).unwrap().sketch),
            axis,
            angle,
            angle_expression: None,
            operation,
        }
    }

    fn tokens(r: &Rebuilt) -> BTreeSet<String> {
        r.faces.iter().flatten().map(ToString::to_string).collect()
    }

    #[test]
    fn a_stepped_shaft_by_revolving_its_half_section() {
        let mut d = Document::new("Shaft");
        let sk = d.add_sketch("Section", Plane::Xy).unwrap();
        let lines = d
            .edit_sketch(sk, |s| {
                Ok(polygon(
                    s,
                    &[
                        (0.0, 0.0),
                        (10.0, 0.0),
                        (10.0, 20.0),
                        (6.0, 20.0),
                        (6.0, 30.0),
                        (0.0, 30.0),
                    ],
                ))
            })
            .unwrap();
        let f = revolve(sk, &d, RevolveAxis::SketchY, 360.0, Operation::Join);
        d.add_feature(f).unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&FeatureId(0)),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let volume = std::f64::consts::PI * (100.0 * 20.0 + 36.0 * 10.0);
        assert!((r.properties.unwrap().volume - volume).abs() < 1e-6);
        // Two ends, two walls and the shoulder: each named by the sketch
        // line that swept it. The line on the axis swept nothing.
        assert_eq!(r.faces.len(), 5);
        let names = tokens(&r);
        for line in &lines[..4] {
            assert!(names.contains(&format!("f0/side/e{}", line.0)), "{names:?}");
        }
        assert!(
            !names
                .iter()
                .any(|n| n.contains("/start/") || n.contains("/end/"))
        );
    }

    #[test]
    fn a_revolved_arc_is_exact_and_a_line_of_the_sketch_can_be_the_axis() {
        // A half disc about its diameter: a sphere, one face.
        let mut d = Document::new("Ball");
        let sk = d.add_sketch("Half", Plane::Xy).unwrap();
        d.edit_sketch(sk, |s| {
            let c = s.add_point(Point2::new(0.0, 0.0))?;
            let a = s.add_point(Point2::new(0.0, -5.0))?;
            let b = s.add_point(Point2::new(0.0, 5.0))?;
            s.add_arc(c, a, b)?;
            s.add_line(b, a)?;
            Ok(())
        })
        .unwrap();
        d.add_feature(revolve(
            sk,
            &d,
            RevolveAxis::SketchY,
            360.0,
            Operation::Join,
        ))
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&FeatureId(0)),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let sphere = 4.0 / 3.0 * std::f64::consts::PI * 125.0;
        assert!((r.properties.unwrap().volume - sphere).abs() < 1e-6);
        assert_eq!(r.faces.len(), 1);

        // A tube: a rectangle beside a line of the same sketch, which turns it.
        let mut d = Document::new("Tube");
        let sk = d.add_sketch("Wall", Plane::Xy).unwrap();
        let axis = d
            .edit_sketch(sk, |s| {
                rectangle(s, 5.0, 0.0, 5.0, 12.0);
                let a = s.add_point(Point2::new(0.0, -3.0))?;
                let b = s.add_point(Point2::new(0.0, 15.0))?;
                s.add_line(a, b)
            })
            .unwrap();
        d.add_feature(revolve(
            sk,
            &d,
            RevolveAxis::Line { entity: axis },
            360.0,
            Operation::Join,
        ))
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&FeatureId(0)),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let tube = std::f64::consts::PI * (100.0 - 25.0) * 12.0;
        assert!((r.properties.unwrap().volume - tube).abs() < 1e-6);
        assert_eq!(r.faces.len(), 4);
    }

    #[test]
    fn a_partial_turn_has_caps_and_a_cut_revolve_removes_material() {
        let mut d = Document::new("Quarter");
        let sk = d.add_sketch("Section", Plane::Xy).unwrap();
        d.edit_sketch(sk, |s| Ok(rectangle(s, 0.0, 0.0, 5.0, 10.0)))
            .unwrap();
        d.add_feature(revolve(sk, &d, RevolveAxis::SketchY, 90.0, Operation::Join))
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&FeatureId(0)),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let quarter = std::f64::consts::PI * 25.0 * 10.0 / 4.0;
        assert!((r.properties.unwrap().volume - quarter).abs() < 1e-6);
        let names = tokens(&r);
        assert!(
            names.iter().any(|n| n.starts_with("f0/start/")),
            "{names:?}"
        );
        assert!(names.iter().any(|n| n.starts_with("f0/end/")), "{names:?}");

        // A full cylinder with a ring cut out of it by a revolve.
        let mut d = Document::new("Groove");
        let body = d.add_sketch("Body", Plane::Xy).unwrap();
        d.edit_sketch(body, |s| Ok(rectangle(s, 0.0, 0.0, 10.0, 20.0)))
            .unwrap();
        d.add_feature(revolve(
            body,
            &d,
            RevolveAxis::SketchY,
            360.0,
            Operation::Join,
        ))
        .unwrap();
        let groove = d.add_sketch("Groove", Plane::Xy).unwrap();
        d.edit_sketch(groove, |s| Ok(rectangle(s, 8.0, 8.0, 3.0, 4.0)))
            .unwrap();
        let mut cut = revolve(groove, &d, RevolveAxis::SketchY, 360.0, Operation::Cut);
        if let Feature::Revolve { name, .. } = &mut cut {
            *name = "Groove".into();
        }
        d.add_feature(cut).unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&FeatureId(1)),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        let groove_volume = std::f64::consts::PI * (100.0 - 64.0) * 4.0;
        let cylinder = std::f64::consts::PI * 100.0 * 20.0;
        assert!((r.properties.unwrap().volume - (cylinder - groove_volume)).abs() < 1e-6);
        // The groove's walls carry the cut feature's name; the cylinder's
        // keep the first feature's.
        let names = tokens(&r);
        assert!(names.iter().any(|n| n.starts_with("f1/side/")), "{names:?}");
        assert!(names.iter().any(|n| n.starts_with("f0/side/")), "{names:?}");
    }

    #[test]
    fn failures_say_why() {
        // A profile across the axis would fold into itself.
        let mut d = Document::new("Across");
        let sk = d.add_sketch("Section", Plane::Xy).unwrap();
        d.edit_sketch(sk, |s| Ok(rectangle(s, -2.0, 0.0, 5.0, 10.0)))
            .unwrap();
        d.add_feature(revolve(
            sk,
            &d,
            RevolveAxis::SketchY,
            360.0,
            Operation::Join,
        ))
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        match r.status.get(&FeatureId(0)) {
            Some(FeatureStatus::Failed { reason }) => {
                assert!(reason.contains("crosses the axis"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        // An axis that is not a line of the sketch.
        let mut d = Document::new("Bad axis");
        let sk = d.add_sketch("Section", Plane::Xy).unwrap();
        d.edit_sketch(sk, |s| Ok(rectangle(s, 1.0, 0.0, 5.0, 10.0)))
            .unwrap();
        d.add_feature(revolve(
            sk,
            &d,
            RevolveAxis::Line {
                entity: EntityId(999),
            },
            360.0,
            Operation::Join,
        ))
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        match r.status.get(&FeatureId(0)) {
            Some(FeatureStatus::Failed { reason }) => {
                assert!(reason.contains("not a line"), "{reason}");
            }
            other => panic!("{other:?}"),
        }
        // Angles outside 0 to 360 are refused when the feature is added.
        for angle in [0.0, -5.0, 361.0, f64::NAN] {
            let f = revolve(sk, &d, RevolveAxis::SketchY, angle, Operation::Join);
            assert!(f.check().is_err(), "{angle}");
        }
    }

    #[test]
    fn a_revolve_survives_saving_as_json() {
        let f = Feature::Revolve {
            name: "Revolve1".into(),
            sketch: SketchId(0),
            profiles: Vec::new(),
            axis: RevolveAxis::Line {
                entity: EntityId(4),
            },
            angle: 270.0,
            angle_expression: Some("sweep".into()),
            operation: Operation::Cut,
        };
        let text = serde_json::to_string(&f).unwrap();
        assert!(text.contains("\"type\":\"revolve\""), "{text}");
        assert!(
            text.contains("\"axis\":{\"type\":\"line\",\"entity\":4}"),
            "{text}"
        );
        assert_eq!(serde_json::from_str::<Feature>(&text).unwrap(), f);
    }

    #[test]
    fn a_new_body_is_separate_and_later_extrudes_can_name_it() {
        let (mut d, _, _) = block();
        let one = block().0;
        let side = d.add_sketch("Side", Plane::Xy).unwrap();
        d.edit_sketch(side, |s| Ok(rectangle(s, 200.0, 0.0, 10.0, 10.0)))
            .unwrap();
        let profiles = default_profiles(&d.sketch(side).unwrap().sketch);
        let mut second = extrude("Second", side, profiles.clone(), 5.0, Operation::Join);
        let Feature::Extrude { body, .. } = &mut second else {
            unreachable!()
        };
        *body = Some(BodyChoice::New);
        let id = d.add_feature(second).unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&id),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        assert_eq!(r.first, Some(FeatureId(0)));
        assert_eq!(r.others.len(), 1);
        assert_eq!(r.others[0].feature, id);
        // The first body is untouched.
        let first = rebuild(&one, &OpenCascade);
        assert_eq!(r.faces, first.faces);
        assert!((r.others[0].properties.unwrap().volume - 500.0).abs() < 1e-6);
        let names = r.others[0].faces.clone();

        // A cut that names the second body leaves the first alone, and the
        // second keeps its names through an edit of its distance.
        let mut cut = extrude("Notch", side, profiles, 2.0, Operation::Cut);
        let Feature::Extrude { body, .. } = &mut cut else {
            unreachable!()
        };
        *body = Some(BodyChoice::Body { feature: id });
        let notch = d.add_feature(cut).unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&notch),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        assert!((r.others[0].properties.unwrap().volume - 300.0).abs() < 1e-6);
        assert_eq!(r.faces, first.faces);
        let mut taller = d.feature(id).unwrap().clone();
        let Feature::Extrude { distance, .. } = &mut taller else {
            unreachable!()
        };
        *distance = 9.0;
        d.replace_feature(id, taller).unwrap();
        let r = rebuild(&d, &OpenCascade);
        for name in names
            .iter()
            .flatten()
            .filter(|n| n.to_string().contains("side"))
        {
            assert!(r.others[0].faces.iter().any(|f| f.contains(name)), "{name}");
        }

        // Without the body it names, the cut says so.
        d.remove_feature(id).unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert!(matches!(
            r.status.get(&notch),
            Some(FeatureStatus::Failed { .. })
        ));
    }

    /// The block and a second body, a cube of side `size` at `x`.
    fn two_bodies(x: f64) -> (Document, FeatureId) {
        let (mut d, _, _) = block();
        let side = d.add_sketch("Side", Plane::Xy).unwrap();
        d.edit_sketch(side, |s| Ok(rectangle(s, x, 0.0, 10.0, 10.0)))
            .unwrap();
        let profiles = default_profiles(&d.sketch(side).unwrap().sketch);
        let mut second = extrude("Second", side, profiles, 20.0, Operation::Join);
        let Feature::Extrude { body, .. } = &mut second else {
            unreachable!()
        };
        *body = Some(BodyChoice::New);
        let id = d.add_feature(second).unwrap();
        (d, id)
    }

    fn combined(x: f64, operation: CombineOperation, keep_tools: bool) -> (Rebuilt, FeatureId) {
        let (mut d, second) = two_bodies(x);
        let id = d
            .add_feature(Feature::Combine {
                name: "Combine1".into(),
                target: FeatureId(0),
                tools: vec![second],
                operation,
                keep_tools,
            })
            .unwrap();
        (rebuild(&d, &OpenCascade), id)
    }

    #[test]
    fn combine_joins_cuts_and_intersects() {
        // The cube overlaps the 96 x 56 x 20 block by half.
        let block = 96.0 * 56.0 * 20.0;
        for (operation, volume) in [
            (CombineOperation::Join, block + 1000.0),
            (CombineOperation::Cut, block - 1000.0),
            (CombineOperation::Intersect, 1000.0),
        ] {
            let (r, id) = combined(91.0, operation, false);
            assert_eq!(
                r.status.get(&id),
                Some(&FeatureStatus::Ok),
                "{:?}",
                r.status
            );
            let v = r.properties.unwrap().volume;
            assert!((v - volume).abs() < 1e-6, "{operation:?}: {v}");
            assert!(r.others.is_empty());
        }
        let (r, _) = combined(91.0, CombineOperation::Cut, true);
        assert_eq!(r.others.len(), 1);
    }

    #[test]
    fn a_combine_that_cannot_give_one_solid_says_why() {
        for (operation, word) in [
            (CombineOperation::Join, "separate solids"),
            (CombineOperation::Intersect, "overlap"),
        ] {
            let (r, id) = combined(200.0, operation, false);
            let Some(FeatureStatus::Failed { reason }) = r.status.get(&id) else {
                panic!("{:?}", r.status)
            };
            assert!(reason.contains(word), "{reason}");
            // Both bodies are left as they were.
            assert_eq!(r.others.len(), 1);
        }
    }

    /// A square of side `a` at Z0 and one of side `b` on a plane `h` above,
    /// both centred on the axis, lofted.
    fn lofted(a: f64, b: f64, h: f64) -> (Document, FeatureId, SketchId) {
        let mut d = Document::new("Loft");
        let low = d.add_sketch("Low", Plane::Xy).unwrap();
        d.edit_sketch(low, |s| Ok(rectangle(s, -a / 2.0, -a / 2.0, a, a)))
            .unwrap();
        let plane = d
            .add_reference(Reference::WorkPlane {
                name: "Up".into(),
                base: OriginPlane::Xy,
                offset: h,
            })
            .unwrap();
        let high = d.add_sketch("High", Plane::Work(plane)).unwrap();
        d.edit_sketch(high, |s| Ok(rectangle(s, -b / 2.0, -b / 2.0, b, b)))
            .unwrap();
        let profiles = [low, high]
            .iter()
            .flat_map(|s| default_profiles(&d.sketch(*s).unwrap().sketch))
            .collect();
        let id = d
            .add_feature(Feature::Loft {
                name: "Loft1".into(),
                sketches: vec![low, high],
                profiles,
                operation: Operation::Join,
            })
            .unwrap();
        (d, id, high)
    }

    #[test]
    fn a_loft_between_two_squares_is_a_frustum_with_every_face_named() {
        let (mut d, id, high) = lofted(20.0, 10.0, 12.0);
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            r.status.get(&id),
            Some(&FeatureStatus::Ok),
            "{:?}",
            r.status
        );
        // h/3 (A1 + A2 + sqrt(A1 A2))
        let v = r.properties.unwrap().volume;
        assert!(
            (v - 12.0 / 3.0 * (400.0 + 100.0 + 200.0)).abs() < 1e-6,
            "{v}"
        );
        assert_eq!(r.faces.len(), 6);
        assert!(
            r.faces.iter().all(|names| !names.is_empty()),
            "{:?}",
            r.faces
        );
        // Neither sketch may be deleted from under it.
        assert!(d.remove_sketch(high).is_err());
    }

    /// A square of side 4 about the origin in XY, and in XZ a path going up
    /// 20 mm, then, when `bend` is given, a quarter circle of that radius.
    fn swept(bend: Option<f64>, corner: bool) -> (Document, FeatureId) {
        let mut d = Document::new("Sweep");
        let outline = d.add_sketch("Outline", Plane::Xy).unwrap();
        d.edit_sketch(outline, |s| Ok(rectangle(s, -2.0, -2.0, 4.0, 4.0)))
            .unwrap();
        let path = d.add_sketch("Path", Plane::Xz).unwrap();
        d.edit_sketch(path, |s| {
            let a = s.add_point(Point2::new(0.0, 0.0)).unwrap();
            let b = s.add_point(Point2::new(0.0, 20.0)).unwrap();
            s.add_line(a, b).unwrap();
            if let Some(r) = bend {
                let centre = s.add_point(Point2::new(r, 20.0)).unwrap();
                let end = s.add_point(Point2::new(r, 20.0 + r)).unwrap();
                // Anticlockwise from the far end back to the line's top.
                s.add_arc(centre, end, b).unwrap();
            }
            if corner {
                let c = s.add_point(Point2::new(15.0, 20.0)).unwrap();
                s.add_line(b, c).unwrap();
            }
            Ok(())
        })
        .unwrap();
        let profiles = default_profiles(&d.sketch(outline).unwrap().sketch);
        let id = d
            .add_feature(Feature::Sweep {
                name: "Sweep1".into(),
                sketch: outline,
                profiles,
                path,
                operation: Operation::Join,
            })
            .unwrap();
        (d, id)
    }

    #[test]
    fn a_sweep_follows_a_line_and_a_tangent_arc() {
        for (bend, length) in [
            (None, 20.0),
            (Some(10.0), 20.0 + 10.0 * std::f64::consts::FRAC_PI_2),
        ] {
            let (d, id) = swept(bend, false);
            let r = rebuild(&d, &OpenCascade);
            assert_eq!(
                r.status.get(&id),
                Some(&FeatureStatus::Ok),
                "{:?}",
                r.status
            );
            // Area times the length of the path of its centre.
            let v = r.properties.unwrap().volume;
            assert!((v - 16.0 * length).abs() < 1e-3, "{v} {length}");
            assert!(
                r.faces.iter().all(|names| !names.is_empty()),
                "{:?}",
                r.faces
            );
        }
    }

    #[test]
    fn a_sweep_refuses_a_tight_bend_and_a_branch() {
        for (bend, corner, word) in [
            (Some(2.0), false, "too tight"),
            (None, true, "sharp corner"),
        ] {
            let (d, id) = swept(bend, corner);
            let r = rebuild(&d, &OpenCascade);
            let Some(FeatureStatus::Failed { reason }) = r.status.get(&id) else {
                panic!("{:?}", r.status)
            };
            assert!(reason.contains(word), "{reason}");
        }
    }
}
