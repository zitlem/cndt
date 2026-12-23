// SPDX-License-Identifier: AGPL-3.0-or-later
//! The solids made from sketches: extrude, sweep, loft, revolve and holes.

use super::*;

/// The profiles a new extrusion uses when none are picked: every region
/// that is material when the sketch is read as a part outline.
#[must_use]
pub fn default_profiles(sketch: &Sketch) -> Vec<ProfileKey> {
    sketch
        .profiles()
        .profiles
        .into_iter()
        .filter(|p| p.depth % 2 == 0)
        .map(|p| p.key)
        .collect()
}

/// Builds one extrude's tool body and its face names.
pub(super) fn extrude_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    frame: &Frame,
) -> Result<(Body, Names), String> {
    let Feature::Extrude {
        sketch,
        profiles,
        distance,
        ..
    } = feature
    else {
        return Err(String::from("not an extrusion"));
    };
    let record = document
        .sketch(*sketch)
        .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
    let found = record.sketch.profiles();
    let mut tool: Option<(Body, Names)> = None;
    for key in profiles {
        let profile = found.get(key).ok_or_else(|| {
            format!(
                "a profile it uses is no longer closed in {}; edit the extrude and pick the profiles again",
                record.name
            )
        })?;
        let mut loops = Vec::new();
        let mut origins = Vec::new();
        for l in std::iter::once(&profile.outer).chain(&profile.holes) {
            let curves = loop_curves(&record.sketch, frame, l)?;
            origins.extend(curves.iter().map(|(_, e)| *e));
            loops.push(curves.into_iter().map(|(c, _)| c).collect::<Vec<_>>());
        }
        let n = u32::try_from(origins.len()).unwrap_or(u32::MAX);
        let made = kernel
            .extrude(&loops, frame.normal, *distance)
            .map_err(|e| format!("the extrusion failed: {e}"))?;
        let name = |origin| {
            BTreeSet::from([FaceName {
                feature: id,
                origin,
            }])
        };
        let names = carry(&made, &|source| {
            let origin = if source < n {
                FaceOrigin::Side {
                    curve: *origins.get(source as usize)?,
                }
            } else if source == n {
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
        tool = Some(match tool {
            None => (made.body, names),
            Some((body, before)) => {
                combine(kernel, &body, &before, &made.body, &names, BooleanOp::Fuse)?
            }
        });
    }
    tool.ok_or_else(|| String::from("pick at least one profile to extrude"))
}

/// Where a path joint is taken as touching, and as smooth.
pub(super) const PATH_TOLERANCE: f64 = 1e-6;

/// The path of a sweep: the sketch's lines and arcs (construction geometry
/// left out) as one open chain, running from the end on the outline's plane.
pub(super) fn sweep_path(
    sketch: &Sketch,
    frame: &Frame,
    outline: &Frame,
) -> Result<Vec<Curve>, String> {
    let at = |id: EntityId| {
        sketch
            .point(id)
            .map(|p| frame.at(p.x, p.y))
            .ok_or_else(|| format!("{id} is missing"))
    };
    let near = |a: Point3, b: Point3| {
        (a.x - b.x).abs() + (a.y - b.y).abs() + (a.z - b.z).abs() < PATH_TOLERANCE
    };
    // Each curve with its two ends, in its own direction.
    let mut left = Vec::new();
    for (_, entity) in sketch.entities() {
        if entity.construction {
            continue;
        }
        match entity.geometry {
            Geometry::Line { start, end } => {
                let (start, end) = (at(start)?, at(end)?);
                left.push((start, end, None));
            }
            Geometry::Arc { center, start, end } => {
                left.push((at(start)?, at(end)?, Some(at(center)?)));
            }
            Geometry::Point { .. } => {}
            _ => return Err(String::from("a path is made of lines and arcs only")),
        }
    }
    let n = frame.normal;
    // The direction of travel at an end of a curve, running start to end.
    let tangent = |from: Point3, to: Point3, center: Option<Point3>, at_end: bool| {
        let v = match center {
            None => [to.x - from.x, to.y - from.y, to.z - from.z],
            Some(c) => {
                let p = if at_end { to } else { from };
                let r = [p.x - c.x, p.y - c.y, p.z - c.z];
                // Arcs run anticlockwise about the sketch's normal.
                [
                    n[1] * r[2] - n[2] * r[1],
                    n[2] * r[0] - n[0] * r[2],
                    n[0] * r[1] - n[1] * r[0],
                ]
            }
        };
        let length = v[0].hypot(v[1]).hypot(v[2]);
        v.map(|c| c / length)
    };
    let on_outline = |p: Point3| {
        let d = [
            p.x - outline.origin.x,
            p.y - outline.origin.y,
            p.z - outline.origin.z,
        ];
        d.iter()
            .zip(outline.normal)
            .map(|(a, b)| a * b)
            .sum::<f64>()
            .abs()
            < PATH_TOLERANCE
    };
    let ends: Vec<Point3> = left.iter().flat_map(|c| [c.0, c.1]).collect();
    let open: Vec<Point3> = ends
        .iter()
        .copied()
        .filter(|p| ends.iter().filter(|q| near(*p, **q)).count() == 1)
        .collect();
    if open.len() != 2 {
        return Err(String::from(
            "the path must be one open chain of lines and arcs",
        ));
    }
    let mut here = *open
        .iter()
        .find(|p| on_outline(**p))
        .ok_or("the path must start on the outline's plane")?;
    let mut heading: Option<[f64; 3]> = None;
    let mut path = Vec::new();
    while !left.is_empty() {
        let next = left
            .iter()
            .position(|c| near(c.0, here) || near(c.1, here))
            .ok_or("the path must be one open chain of lines and arcs")?;
        let (start, end, center) = left.remove(next);
        let forward = near(start, here);
        let (mut into, mut out) = (
            tangent(start, end, center, !forward),
            tangent(start, end, center, forward),
        );
        if !forward {
            into = into.map(|c| -c);
            out = out.map(|c| -c);
            if center.is_none() {
                // A line's direction is from its far end.
                into = tangent(end, start, None, false);
                out = into;
            }
        }
        if let Some(last) = heading {
            let dot: f64 = last.iter().zip(into).map(|(a, b)| a * b).sum();
            if dot < 1.0 - PATH_TOLERANCE {
                return Err(String::from(
                    "the path has a sharp corner; join its curves tangentially",
                ));
            }
        }
        heading = Some(out);
        path.push(match center {
            // The kernel reads an arc anticlockwise from its start.
            Some(center) => Curve::Arc { center, start, end },
            None if forward => Curve::Line { start, end },
            None => Curve::Line {
                start: end,
                end: start,
            },
        });
        here = if forward { end } else { start };
    }
    Ok(path)
}

/// Refuses a bend tighter than the outline reaches from the path's start: the
/// sweep would fold into itself.
pub(super) fn check_bends(path: &[Curve], outline: &[Curve]) -> Result<(), String> {
    let distance = |a: Point3, b: Point3| (a.x - b.x).hypot(a.y - b.y).hypot(a.z - b.z);
    let Some(from) = path.first().map(|c| match c {
        Curve::Line { start, .. } | Curve::Arc { start, .. } => *start,
        Curve::Circle { center, .. } | Curve::Ellipse { center, .. } => *center,
        Curve::Spline { points, .. } => points
            .first()
            .copied()
            .unwrap_or(Point3::new(0.0, 0.0, 0.0)),
    }) else {
        return Ok(());
    };
    let reach = outline
        .iter()
        .map(|c| match c {
            Curve::Line { start, end } => distance(from, *start).max(distance(from, *end)),
            Curve::Arc { center, start, .. } => distance(from, *center) + distance(*center, *start),
            Curve::Circle { center, radius } => distance(from, *center) + radius,
            Curve::Ellipse {
                center,
                major,
                minor,
            } => distance(from, *center) + distance(*center, *major).max(*minor),
            Curve::Spline { points, .. } => points
                .iter()
                .map(|p| distance(from, *p))
                .fold(0.0, f64::max),
        })
        .fold(0.0, f64::max);
    for curve in path {
        if let Curve::Arc { center, start, .. } = curve {
            let radius = distance(*center, *start);
            if radius <= reach {
                return Err(format!(
                    "a bend of radius {radius:.3} mm is too tight for an outline reaching {reach:.3} mm from the path"
                ));
            }
        }
    }
    Ok(())
}

/// Builds a sweep's body and its face names.
pub(super) fn sweep_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    frame: &Frame,
    part: Option<&(Body, Names)>,
) -> Result<(Body, Names), String> {
    let Feature::Sweep {
        sketch,
        profiles,
        path,
        ..
    } = feature
    else {
        return Err(String::from("not a sweep"));
    };
    let record = document
        .sketch(*sketch)
        .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
    let drawn = document
        .sketch(*path)
        .ok_or_else(|| format!("its path's sketch ({path}) has been deleted"))?;
    let placed = resolve(document, &drawn.plane, part, kernel)
        .map_err(|reason| format!("{} cannot be placed: {reason}", drawn.name))?;
    check_projections(drawn, &placed, part, kernel)?;
    let found = record.sketch.profiles();
    let key = profiles.first().ok_or("pick an outline to sweep")?;
    let profile = found
        .get(key)
        .ok_or_else(|| format!("the outline it uses is no longer closed in {}", record.name))?;
    let mut loops = Vec::new();
    let mut origins = Vec::new();
    for l in std::iter::once(&profile.outer).chain(&profile.holes) {
        let curves = loop_curves(&record.sketch, frame, l)?;
        origins.extend(curves.iter().map(|(_, e)| *e));
        loops.push(curves.into_iter().map(|(c, _)| c).collect::<Vec<_>>());
    }
    let along = sweep_path(&drawn.sketch, &placed, frame)?;
    check_bends(&along, loops.first().map_or(&[], Vec::as_slice))?;
    let n = u32::try_from(origins.len()).unwrap_or(u32::MAX);
    let made = kernel
        .sweep(&loops, frame.normal, &along, placed.normal)
        .map_err(|e| format!("the sweep failed: {e}"))?;
    let names = carry(&made, &|source| {
        let origin = if source < n {
            FaceOrigin::Side {
                curve: *origins.get(source as usize)?,
            }
        } else if source == n {
            FaceOrigin::Start {
                profile: key.clone(),
            }
        } else {
            FaceOrigin::End {
                profile: key.clone(),
            }
        };
        Some(BTreeSet::from([FaceName {
            feature: id,
            origin,
        }]))
    });
    Ok((made.body, names))
}

/// Builds a loft's body and its face names: the sides after the first
/// sketch's curves, the ends after their outlines.
pub(super) fn loft_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    part: Option<&(Body, Names)>,
) -> Result<(Body, Names), String> {
    let Feature::Loft {
        sketches, profiles, ..
    } = feature
    else {
        return Err(String::from("not a loft"));
    };
    let mut sections = Vec::new();
    let mut origins = Vec::new();
    for (index, (sketch, key)) in sketches.iter().zip(profiles).enumerate() {
        let record = document
            .sketch(*sketch)
            .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
        let frame = resolve(document, &record.plane, part, kernel)
            .map_err(|reason| format!("{} cannot be placed: {reason}", record.name))?;
        check_projections(record, &frame, part, kernel)?;
        let found = record.sketch.profiles();
        let profile = found
            .get(key)
            .ok_or_else(|| format!("the outline it uses is no longer closed in {}", record.name))?;
        if !profile.holes.is_empty() {
            return Err(format!(
                "the outline in {} has openings, which a loft cannot go through",
                record.name
            ));
        }
        let curves = loop_curves(&record.sketch, &frame, &profile.outer)?;
        if index == 0 {
            origins.extend(curves.iter().map(|(_, e)| *e));
        }
        sections.push((
            curves.into_iter().map(|(c, _)| c).collect::<Vec<_>>(),
            frame.normal,
        ));
    }
    let n = u32::try_from(origins.len()).unwrap_or(u32::MAX);
    let made = kernel
        .loft(&sections)
        .map_err(|e| format!("the loft failed: {e}"))?;
    let (Some(start), Some(end)) = (profiles.first(), profiles.last()) else {
        return Err(String::from("a loft needs two sketches"));
    };
    let names = carry(&made, &|source| {
        let origin = if source < n {
            FaceOrigin::Side {
                curve: *origins.get(source as usize)?,
            }
        } else if source == n {
            FaceOrigin::Start {
                profile: start.clone(),
            }
        } else {
            FaceOrigin::End {
                profile: end.clone(),
            }
        };
        Some(BTreeSet::from([FaceName {
            feature: id,
            origin,
        }]))
    });
    Ok((made.body, names))
}

/// The axis in sketch coordinates: a point on it and its direction.
pub(super) fn axis_in_sketch(
    document: &Document,
    sketch: &Sketch,
    frame: &Frame,
    axis: RevolveAxis,
) -> Result<([f64; 2], [f64; 2]), String> {
    match axis {
        RevolveAxis::Work { reference } => {
            let Some(Reference::WorkAxis {
                name,
                through,
                direction,
            }) = document.reference(reference)
            else {
                return Err(format!("the work axis ({reference}) does not exist"));
            };
            let length = dot(*direction, *direction).sqrt();
            let d = [
                direction[0] / length,
                direction[1] / length,
                direction[2] / length,
            ];
            let o = frame.origin;
            let from_origin = [through[0] - o.x, through[1] - o.y, through[2] - o.z];
            if dot(d, frame.normal).abs() > 1e-9 || dot(from_origin, frame.normal).abs() > 1e-6 {
                return Err(format!(
                    "the work axis {name} does not lie in the sketch's plane, so a profile there cannot turn about it; \
                     move the axis into the plane or sketch on a plane that holds it"
                ));
            }
            Ok((
                [dot(from_origin, frame.x), dot(from_origin, frame.y)],
                [dot(d, frame.x), dot(d, frame.y)],
            ))
        }
        RevolveAxis::SketchX => Ok(([0.0, 0.0], [1.0, 0.0])),
        RevolveAxis::SketchY => Ok(([0.0, 0.0], [0.0, 1.0])),
        RevolveAxis::Line { entity } => {
            let Some(Geometry::Line { start, end }) = sketch.entity(entity).map(|e| &e.geometry)
            else {
                return Err(format!("{entity} is not a line, so it cannot be the axis"));
            };
            let (a, b) = match (sketch.point(*start), sketch.point(*end)) {
                (Some(a), Some(b)) => (a, b),
                _ => return Err(format!("the axis {entity} has lost an end point")),
            };
            let d = [b.x - a.x, b.y - a.y];
            if d[0].hypot(d[1]) < 1e-9 {
                return Err(format!("the axis {entity} has no length"));
            }
            Ok(([a.x, a.y], d))
        }
    }
}

/// Points along a sketch curve, enough to tell which side of a line it is on.
pub(super) fn curve_points(sketch: &Sketch, entity: EntityId) -> Vec<[f64; 2]> {
    match sketch.entity(entity).map(|e| &e.geometry) {
        Some(Geometry::Line { start, end }) => [start, end]
            .iter()
            .filter_map(|p| sketch.point(**p))
            .map(|p| [p.x, p.y])
            .collect(),
        Some(Geometry::Arc { center, start, end }) => {
            let (Some(c), Some(s), Some(e)) = (
                sketch.point(*center),
                sketch.point(*start),
                sketch.point(*end),
            ) else {
                return Vec::new();
            };
            let r = c.distance(s);
            let from = (s.y - c.y).atan2(s.x - c.x);
            let to = (e.y - c.y).atan2(e.x - c.x);
            let sweep = (to - from).rem_euclid(std::f64::consts::TAU);
            (0..=64)
                .map(|k| {
                    let a = from + sweep * f64::from(k) / 64.0;
                    [c.x + r * a.cos(), c.y + r * a.sin()]
                })
                .collect()
        }
        Some(Geometry::Circle { center, radius }) => sketch
            .point(*center)
            .map(|c| {
                (0..64)
                    .map(|k| {
                        let a = std::f64::consts::TAU * f64::from(k) / 64.0;
                        [c.x + radius * a.cos(), c.y + radius * a.sin()]
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Some(Geometry::Ellipse {
            center,
            major,
            minor,
        }) => match (sketch.point(*center), sketch.point(*major)) {
            (Some(c), Some(m)) => cndt_sketch::ellipse_samples(c, m, *minor, 64)
                .into_iter()
                .map(|p| [p.x, p.y])
                .collect(),
            _ => Vec::new(),
        },
        Some(Geometry::Spline { through, closed }) => {
            let points: Vec<_> = through.iter().filter_map(|p| sketch.point(*p)).collect();
            cndt_sketch::spline_samples(&points, *closed, 16)
                .into_iter()
                .map(|p| [p.x, p.y])
                .collect()
        }
        _ => Vec::new(),
    }
}

/// Builds one revolve's tool body and its face names. The faces are named as
/// an extrude's are: by the feature and the sketch curve that swept them,
/// with start and end caps for a partial turn.
pub(super) fn revolve_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    frame: &Frame,
) -> Result<(Body, Names), String> {
    let Feature::Revolve {
        sketch,
        profiles,
        axis,
        angle,
        ..
    } = feature
    else {
        return Err(String::from("not a revolve"));
    };
    let record = document
        .sketch(*sketch)
        .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
    let (through, direction) = axis_in_sketch(document, &record.sketch, frame, *axis)?;
    let length = direction[0].hypot(direction[1]);
    let side = |p: [f64; 2]| {
        (direction[0] * (p[1] - through[1]) - direction[1] * (p[0] - through[0])) / length
    };
    let origin = frame.at(through[0], through[1]);
    let world_direction = [
        frame.x[0] * direction[0] + frame.y[0] * direction[1],
        frame.x[1] * direction[0] + frame.y[1] * direction[1],
        frame.x[2] * direction[0] + frame.y[2] * direction[1],
    ];
    let found = record.sketch.profiles();
    let mut tool: Option<(Body, Names)> = None;
    for key in profiles {
        let profile = found.get(key).ok_or_else(|| {
            format!(
                "a profile it uses is no longer closed in {}; edit the revolve and pick the profiles again",
                record.name
            )
        })?;
        let mut loops = Vec::new();
        let mut origins = Vec::new();
        let (mut low, mut high) = (0.0_f64, 0.0_f64);
        for l in std::iter::once(&profile.outer).chain(&profile.holes) {
            let curves = loop_curves(&record.sketch, frame, l)?;
            for (_, entity) in &curves {
                for p in curve_points(&record.sketch, *entity) {
                    let d = side(p);
                    low = low.min(d);
                    high = high.max(d);
                }
            }
            origins.extend(curves.iter().map(|(_, e)| *e));
            loops.push(curves.into_iter().map(|(c, _)| c).collect::<Vec<_>>());
        }
        if low < -1e-6 && high > 1e-6 {
            return Err(format!(
                "a profile in {} crosses the axis, which would fold the solid into itself; \
                 move the profile or the axis so the profile stays on one side",
                record.name
            ));
        }
        let n = u32::try_from(origins.len()).unwrap_or(u32::MAX);
        let made = kernel
            .revolve_profile(&loops, frame.normal, origin, world_direction, *angle)
            .map_err(|e| format!("the revolve failed: {e}"))?;
        let name = |origin| {
            BTreeSet::from([FaceName {
                feature: id,
                origin,
            }])
        };
        let names = carry(&made, &|source| {
            let origin = if source < n {
                FaceOrigin::Side {
                    curve: *origins.get(source as usize)?,
                }
            } else if source == n {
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
        tool = Some(match tool {
            None => (made.body, names),
            Some((body, before)) => {
                combine(kernel, &body, &before, &made.body, &names, BooleanOp::Fuse)?
            }
        });
    }
    tool.ok_or_else(|| String::from("pick at least one profile to revolve"))
}

/// How far a through hole must reach: past any point of the part.
pub(super) fn reach(kernel: &dyn Kernel, part: &Body) -> f64 {
    kernel.properties(part).map_or(10_000.0, |p| {
        let [x, y, z] = p.bounds.size();
        let far = [p.bounds.min, p.bounds.max]
            .iter()
            .map(|c| c.x.abs().max(c.y.abs()).max(c.z.abs()))
            .fold(0.0, f64::max);
        2.0 * (x.hypot(y).hypot(z) + far) + 1.0
    })
}

/// Builds the cutting tool for a hole feature: one revolved half-section per
/// point, fused, with every face named.
pub(super) fn hole_tool(
    document: &Document,
    kernel: &dyn Kernel,
    id: FeatureId,
    feature: &Feature,
    frame: &Frame,
    part: &Body,
) -> Result<(Body, Names), String> {
    let Feature::Hole {
        sketch,
        points,
        spec,
        ..
    } = feature
    else {
        return Err(String::from("not a hole"));
    };
    let record = document
        .sketch(*sketch)
        .ok_or_else(|| format!("its sketch ({sketch}) has been deleted"))?;
    let r = spec.diameter / 2.0;
    let depth = match spec.depth {
        HoleDepth::Blind(d) => d,
        HoleDepth::Through => reach(kernel, part),
    };
    // The half-section, as (radius, depth into the part), from the axis at
    // the top, round the outside, back up the axis; with each edge's face.
    let mut section: Vec<(f64, f64)> = vec![(0.0, 0.0)];
    let mut surfaces: Vec<Option<HoleSurface>> = Vec::new();
    if let Some(cb) = spec.counterbore {
        let rc = cb.diameter / 2.0;
        section.extend([(rc, 0.0), (rc, cb.depth), (r, cb.depth)]);
        surfaces.extend([
            None,
            Some(HoleSurface::CounterboreWall),
            Some(HoleSurface::CounterboreFloor),
        ]);
    } else {
        section.push((r, 0.0));
        surfaces.push(None);
    }
    section.push((r, depth));
    surfaces.push(Some(HoleSurface::Wall));
    let pointed = matches!(spec.depth, HoleDepth::Blind(_)) && spec.tip_angle < 180.0 - 1e-9;
    if pointed {
        section.push((0.0, depth + r / (spec.tip_angle.to_radians() / 2.0).tan()));
        surfaces.push(Some(HoleSurface::Tip));
    } else {
        section.push((0.0, depth));
        surfaces.push(Some(HoleSurface::Floor));
    }
    // The closing edge runs up the axis and sweeps nothing.
    surfaces.push(None);
    let n = frame.normal;
    let mut tool: Option<(Body, Names)> = None;
    for &point in points {
        let at = record
            .sketch
            .point(point)
            .ok_or_else(|| format!("hole point {point} is no longer in {}", record.name))?;
        let c = frame.at(at.x, at.y);
        let model = |(radius, down): (f64, f64)| {
            Point3::new(
                c.x + radius * frame.x[0] - down * n[0],
                c.y + radius * frame.x[1] - down * n[1],
                c.z + radius * frame.x[2] - down * n[2],
            )
        };
        let profile: Vec<Point3> = section.iter().copied().map(model).collect();
        let made = kernel
            .revolve(&profile, c, [-n[0], -n[1], -n[2]])
            .map_err(|e| format!("the hole at {point} could not be made: {e}"))?;
        let names = carry(&made, &|source| {
            let surface = (*surfaces.get(source as usize)?)?;
            Some(BTreeSet::from([FaceName {
                feature: id,
                origin: FaceOrigin::Hole { point, surface },
            }]))
        });
        tool = Some(match tool {
            None => (made.body, names),
            Some((body, before)) => {
                combine(kernel, &body, &before, &made.body, &names, BooleanOp::Fuse)?
            }
        });
    }
    tool.ok_or_else(|| String::from("pick at least one point to put a hole at"))
}
