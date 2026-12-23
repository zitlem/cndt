// SPDX-License-Identifier: AGPL-3.0-or-later
//! Dimensions, hole callouts and notes (decision 0069), in sheet
//! millimetres. Sizes are read from the part's named faces each time.

use std::collections::BTreeMap;

use cndt_geom::TriangleMesh;
use cndt_kernel::{Body, Kernel};
use cndt_model::drawing::{Annotation, ViewName};
use cndt_model::{Document, Feature, FeatureId, HoleDepth, LengthUnits};

use super::{Item, Placed, Style, cross, text};

/// The capital height of dimension text.
const HEIGHT: f64 = 2.8;
/// How far the first dimension line stands off its view, and the next ones.
const FIRST: f64 = 7.0;
const NEXT: f64 = 6.5;
const ARROW: [f64; 2] = [2.4, 0.5];

type P = [f64; 2];

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1]]
}

fn scaled(a: P, s: f64) -> P {
    [a[0] * s, a[1] * s]
}

fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

fn dot3(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A length as the sheet writes it.
pub(crate) fn length(units: LengthUnits, mm: f64) -> String {
    let (value, places) = match units {
        LengthUnits::Millimetre => (mm, 2),
        LengthUnits::Inch => (mm / 25.4, 3),
    };
    let text = format!("{value:.places$}");
    let trimmed = if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.')
    } else {
        &text
    };
    trimmed.to_owned()
}

/// What annotations are drawn from.
pub(crate) struct Sources<'a> {
    pub(crate) document: &'a Document,
    pub(crate) kernel: &'a dyn Kernel,
    pub(crate) body: &'a Body,
    /// The names of each face.
    pub(crate) faces: &'a [Vec<String>],
    pub(crate) mesh: &'a TriangleMesh,
    pub(crate) scale: f64,
}

impl Sources<'_> {
    fn face(&self, name: &str) -> Result<u32, String> {
        let mut found = self
            .faces
            .iter()
            .enumerate()
            .filter(|(_, names)| names.iter().any(|n| n == name));
        match (found.next(), found.next()) {
            (Some((i, _)), None) => u32::try_from(i).map_err(|_| String::from("too many faces")),
            (Some(_), Some(_)) => Err(format!("the face {name} is now split in several")),
            _ => Err(format!("the face {name} no longer exists")),
        }
    }

    /// The model points of a face's triangles.
    fn points(&self, face: u32) -> Vec<[f64; 3]> {
        self.mesh
            .triangle_faces
            .iter()
            .enumerate()
            .filter(|(_, f)| **f == face)
            .flat_map(|(t, _)| (0..3).map(move |k| 3 * t + k))
            .filter_map(|i| {
                let v = *self.mesh.indices.get(i)? as usize;
                let p = self.mesh.positions.get(3 * v..3 * v + 3)?;
                Some([f64::from(p[0]), f64::from(p[1]), f64::from(p[2])])
            })
            .collect()
    }
}

/// How many dimensions stand on each side of each view already.
#[derive(Default)]
pub(crate) struct Stacked(BTreeMap<(&'static str, bool), u32>);

fn on_sheet(view: &Placed, p: [f64; 3], scale: f64) -> P {
    let up = cross(view.view.toward, view.view.right);
    view.to_sheet([dot3(view.view.right, p), dot3(up, p)], scale)
}

fn line(items: &mut Vec<Item>, points: &[P]) {
    items.push(Item {
        style: Style::Thin,
        points: points.to_vec(),
    });
}

/// An arrow head with its tip at `tip`, pointing along the unit `way`.
fn arrow(items: &mut Vec<Item>, tip: P, way: P) {
    let back = add(tip, scaled(way, -ARROW[0]));
    let side = [-way[1] * ARROW[1], way[0] * ARROW[1]];
    line(
        items,
        &[tip, add(back, side), add(back, scaled(side, -1.0)), tip],
    );
}

/// A dimension between sheet points `p` and `q` measured along the unit
/// `along`, standing off the view on its lower or left side.
#[allow(clippy::too_many_arguments)]
fn linear(
    items: &mut Vec<Item>,
    stacked: &mut Stacked,
    view: &Placed,
    scale: f64,
    p: P,
    q: P,
    along: P,
    label: &str,
) {
    // Below a horizontal measure, to the left of an upright one.
    let mut out = [along[1], -along[0]];
    if out[1] > 1e-9 || out[1].abs() <= 1e-9 && out[0] > 0.0 {
        out = scaled(out, -1.0);
    }
    let size = view.size();
    let corners = [
        view.at,
        add(view.at, [size[0] * scale, 0.0]),
        add(view.at, [0.0, size[1] * scale]),
        add(view.at, [size[0] * scale, size[1] * scale]),
    ];
    let edge = corners
        .iter()
        .map(|&c| dot(c, out))
        .fold(f64::NEG_INFINITY, f64::max);
    let count = stacked
        .0
        .entry((view.view.name, along[0].abs() >= along[1].abs()))
        .or_default();
    let level = edge + FIRST + NEXT * f64::from(*count);
    *count += 1;
    let onto = |p: P| add(p, scaled(out, level - dot(p, out)));
    let (a, b) = (onto(p), onto(q));
    for (from, to) in [(p, a), (q, b)] {
        line(
            items,
            &[add(from, scaled(out, 1.0)), add(to, scaled(out, 1.5))],
        );
    }
    let way = if dot(add(b, scaled(a, -1.0)), along) >= 0.0 {
        along
    } else {
        scaled(along, -1.0)
    };
    // Read from the bottom or the right.
    let mut read = along;
    if read[0] < -1e-9 || read[0].abs() <= 1e-9 && read[1] < 0.0 {
        read = scaled(read, -1.0);
    }
    let above = [-read[1], read[0]];
    let wide = text::width(label, HEIGHT);
    let long = dot(add(b, scaled(a, -1.0)), way);
    let middle = scaled(add(a, b), 0.5);
    let start = if long >= wide + 2.0 * ARROW[0] {
        line(items, &[a, b]);
        arrow(items, a, scaled(way, -1.0));
        arrow(items, b, way);
        add(middle, scaled(read, -wide / 2.0))
    } else {
        // Too short: the arrows come from outside and the words stand past
        // the end they are read towards.
        let tail = ARROW[0] + 1.5;
        let (first, last) = (add(a, scaled(way, -tail)), add(b, scaled(way, tail)));
        line(items, &[first, last]);
        arrow(items, a, way);
        arrow(items, b, scaled(way, -1.0));
        let end = if dot(way, read) >= 0.0 { last } else { first };
        add(end, scaled(read, 0.8))
    };
    text::turned(
        items,
        label,
        add(start, scaled(above, 0.9)),
        HEIGHT,
        read[1].atan2(read[0]).to_degrees(),
    );
}

/// A leader from the circle of radius `r` about `center` to some words.
fn leader(items: &mut Vec<Item>, center: P, r: f64, lines: &[String]) {
    let way = [std::f64::consts::FRAC_1_SQRT_2; 2];
    let tip = add(center, scaled(way, r));
    let elbow = add(tip, scaled(way, 7.0));
    let end = add(elbow, [3.0, 0.0]);
    line(items, &[tip, elbow, end]);
    arrow(items, tip, scaled(way, -1.0));
    let mut at = add(end, [1.0, -HEIGHT / 2.0]);
    for words in lines {
        text::turned(items, words, at, HEIGHT, 0.0);
        at[1] -= HEIGHT * 1.6;
    }
}

/// The words of a hole's callout.
fn callout(units: LengthUnits, feature: &Feature, count: usize) -> Option<Vec<String>> {
    let Feature::Hole { spec, .. } = feature else {
        return None;
    };
    let many = if count > 1 {
        format!("{count}X ")
    } else {
        String::new()
    };
    let deep = match spec.depth {
        HoleDepth::Through => String::from("THRU"),
        HoleDepth::Blind(d) => format!("\u{21a7}{}", length(units, d)),
    };
    let mut lines = vec![format!(
        "{many}\u{d8}{} {deep}",
        length(units, spec.diameter)
    )];
    if let Some(thread) = &spec.thread {
        lines.push(format!(
            "{} \u{21a7}{}",
            thread.size,
            length(units, thread.depth)
        ));
    }
    if let Some(bore) = spec.counterbore {
        lines.push(format!(
            "\u{2334}\u{d8}{} \u{21a7}{}",
            length(units, bore.diameter),
            length(units, bore.depth)
        ));
    }
    if let Some(fit) = &spec.fit {
        lines.push(fit.clone());
    }
    Some(lines)
}

/// Draws one annotation, or says why it cannot be shown.
pub(crate) fn draw(
    items: &mut Vec<Item>,
    stacked: &mut Stacked,
    views: &[Placed],
    from: &Sources<'_>,
    annotation: &Annotation,
) -> Result<(), String> {
    let units = from.document.length_units();
    let scale = from.scale;
    let view = |name: ViewName| {
        let wanted = match name {
            ViewName::Front => "front",
            ViewName::Top => "top",
            ViewName::Right => "right",
            ViewName::Section => "section",
        };
        views
            .iter()
            .find(|v| v.view.name == wanted)
            .ok_or_else(|| format!("there is no {wanted} view"))
    };
    match annotation {
        Annotation::Note { x, y, text: words } => {
            text::turned(items, words, [*x, *y], HEIGHT, 0.0);
        }
        Annotation::Overall {
            view: name,
            vertical,
        } => {
            let view = view(*name)?;
            let size = view.size();
            let p = view.at;
            let (q, along, value) = if *vertical {
                (add(p, [0.0, size[1] * scale]), [0.0, 1.0], size[1])
            } else {
                (add(p, [size[0] * scale, 0.0]), [1.0, 0.0], size[0])
            };
            linear(
                items,
                stacked,
                view,
                scale,
                p,
                q,
                along,
                &length(units, value),
            );
        }
        Annotation::Distance {
            view: name,
            from: first,
            to: second,
        } => {
            let view = view(*name)?;
            let (a, b) = (from.face(first)?, from.face(second)?);
            let flat = |f| {
                from.kernel
                    .face_plane(from.body, f)
                    .map_err(|_| String::from("a distance is between flat faces"))
            };
            let ((pa, na), (pb, nb)) = (flat(a)?, flat(b)?);
            if dot3(na, nb).abs() < 1.0 - 1e-6 {
                return Err(String::from("a distance is between parallel faces"));
            }
            if dot3(na, view.view.toward).abs() > 1e-6 {
                return Err(String::from(
                    "those faces are not seen edge on in that view",
                ));
            }
            let up = cross(view.view.toward, view.view.right);
            let along = [dot3(na, view.view.right), dot3(na, up)];
            let value = dot3([pb.x - pa.x, pb.y - pa.y, pb.z - pa.z], na).abs();
            let mut out = [along[1], -along[0]];
            if out[1] > 1e-9 || out[1].abs() <= 1e-9 && out[0] > 0.0 {
                out = scaled(out, -1.0);
            }
            // The corner of each face nearest where the dimension goes.
            let nearest = |face| {
                from.points(face)
                    .into_iter()
                    .map(|p| on_sheet(view, p, scale))
                    .max_by(|p, q| dot(*p, out).total_cmp(&dot(*q, out)))
                    .ok_or_else(|| String::from("a face has no extent"))
            };
            let (p, q) = (nearest(a)?, nearest(b)?);
            linear(
                items,
                stacked,
                view,
                scale,
                p,
                q,
                along,
                &length(units, value),
            );
        }
        Annotation::Diameter { view: name, face }
        | Annotation::HoleCallout { view: name, face } => {
            let view = view(*name)?;
            let index = from.face(face)?;
            let round = from
                .kernel
                .face_cylinder(from.body, index)
                .map_err(|_| format!("the face {face} is not round"))?;
            let toward = view.view.toward;
            let end_on = dot3(round.axis, toward).abs() > 1.0 - 1e-6;
            let p = round.point;
            let center = on_sheet(view, [p.x, p.y, p.z], scale);
            let diameter = format!("\u{d8}{}", length(units, 2.0 * round.radius));
            if matches!(annotation, Annotation::HoleCallout { .. }) {
                if !end_on {
                    return Err(String::from(
                        "a hole is called out where it is seen as a circle",
                    ));
                }
                let id = face
                    .strip_prefix('f')
                    .and_then(|rest| rest.split('/').next())
                    .and_then(|n| n.parse::<u32>().ok())
                    .ok_or_else(|| format!("the face {face} is not a hole's"))?;
                let feature = from
                    .document
                    .feature(FeatureId(id))
                    .ok_or_else(|| format!("the face {face} is not a hole's"))?;
                // The holes of the same feature seen the same way.
                let prefix = format!("f{id}/");
                let count = from
                    .faces
                    .iter()
                    .enumerate()
                    .filter(|(_, names)| names.iter().any(|n| n.starts_with(&prefix)))
                    .filter_map(|(i, _)| {
                        let i = u32::try_from(i).ok()?;
                        from.kernel.face_cylinder(from.body, i).ok()
                    })
                    .filter(|c| (c.radius - round.radius).abs() < 1e-6)
                    .count();
                let lines = callout(units, feature, count)
                    .ok_or_else(|| format!("the face {face} is not a hole's"))?;
                leader(items, center, round.radius * scale, &lines);
            } else if end_on {
                leader(items, center, round.radius * scale, &[diameter]);
            } else if dot3(round.axis, toward).abs() < 1e-6 {
                let up = cross(toward, view.view.right);
                let axis = [dot3(round.axis, view.view.right), dot3(round.axis, up)];
                let along = [-axis[1], axis[0]];
                // The middle of the face's length, on the axis.
                let spread: Vec<f64> = from
                    .points(index)
                    .into_iter()
                    .map(|q| dot(add(on_sheet(view, q, scale), scaled(center, -1.0)), axis))
                    .collect();
                let low = spread.iter().copied().fold(f64::INFINITY, f64::min);
                let high = spread.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                if !(low.is_finite() && high.is_finite()) {
                    return Err(String::from("a face has no extent"));
                }
                let middle = add(center, scaled(axis, (low + high) / 2.0));
                let r = round.radius * scale;
                linear(
                    items,
                    stacked,
                    view,
                    scale,
                    add(middle, scaled(along, -r)),
                    add(middle, scaled(along, r)),
                    along,
                    &diameter,
                );
            } else {
                return Err(String::from("a diameter needs the face seen square on"));
            }
        }
    }
    Ok(())
}
