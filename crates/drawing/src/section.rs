// SPDX-License-Identifier: AGPL-3.0-or-later
//! The section view (decision 0069): the part with what is in front of a
//! plane cut away, and the cut hatched.

use cndt_geom::Point3;
use cndt_kernel::{Body, BooleanOp, Curve, Kernel};
use cndt_model::drawing::{Axis, Section};

use super::{Item, Placed, Style, cross};

/// The spacing of the hatching on the sheet.
const SPACING: f64 = 2.5;

/// The cut part and which of its faces the plane made.
pub(crate) struct Cut {
    pub(crate) body: Body,
    made: Vec<u32>,
    mesh: cndt_geom::TriangleMesh,
}

/// Which of the sheet's views looks along an axis: front, top or right.
pub(crate) const fn view_of(axis: Axis) -> usize {
    match axis {
        Axis::X => 2,
        Axis::Y => 0,
        Axis::Z => 1,
    }
}

/// Removes what lies between the plane and the viewer.
pub(crate) fn cut(kernel: &dyn Kernel, body: &Body, section: Section) -> Result<Cut, String> {
    let properties = kernel.properties(body).map_err(|e| e.to_string())?;
    let (low, high) = (properties.bounds.min, properties.bounds.max);
    let low = [low.x, low.y, low.z];
    let high = [high.x, high.y, high.z];
    let axis = match section.axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    };
    if !(section.at > low[axis] + 1e-6 && section.at < high[axis] - 1e-6) {
        return Err(format!(
            "the cut at {} does not pass through the part",
            section.at
        ));
    }
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    let corner = |du: f64, dv: f64| {
        let mut p = [0.0; 3];
        p[axis] = section.at;
        p[u] = du;
        p[v] = dv;
        Point3::new(p[0], p[1], p[2])
    };
    let (a, b) = (low[u] - 1.0, high[u] + 1.0);
    let (c, d) = (low[v] - 1.0, high[v] + 1.0);
    let corners = [corner(a, c), corner(b, c), corner(b, d), corner(a, d)];
    let outline: Vec<Curve> = (0..4)
        .map(|i| Curve::Line {
            start: corners[i],
            end: corners[(i + 1) % 4],
        })
        .collect();
    // Toward the viewer: +X for the right view, −Y the front, +Z the top.
    let mut toward = [0.0; 3];
    toward[axis] = if axis == 1 { -1.0 } else { 1.0 };
    let reach = high[axis] - low[axis] + 2.0;
    let block = kernel
        .extrude(&[outline], toward, reach)
        .map_err(|e| e.to_string())?;
    let made = kernel
        .boolean(body, &block.body, BooleanOp::Cut)
        .map_err(|e| e.to_string())?;
    // Faces that came from the block are the cut itself.
    let faces = |source: u32| source >= properties.faces;
    let cut_faces = made
        .history
        .iter()
        .filter(|(source, _)| faces(*source))
        .map(|(_, face)| *face)
        .collect();
    let mesh = kernel.mesh(&made.body, 0.05).map_err(|e| e.to_string())?;
    Ok(Cut {
        body: made.body,
        made: cut_faces,
        mesh,
    })
}

/// Lines at 45° across the cut faces.
pub(crate) fn hatch(items: &mut Vec<Item>, cut: &Cut, view: &Placed, scale: f64) {
    let up = cross(view.view.toward, view.view.right);
    let mesh = &cut.mesh;
    for (t, face) in mesh.triangle_faces.iter().enumerate() {
        if !cut.made.contains(face) {
            continue;
        }
        let corner = |k: usize| -> Option<[f64; 2]> {
            let v = *mesh.indices.get(3 * t + k)? as usize;
            let p = mesh.positions.get(3 * v..3 * v + 3)?;
            let p = [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])];
            let along = |a: [f64; 3]| a[0] * p[0] + a[1] * p[1] + a[2] * p[2];
            Some(view.to_sheet([along(view.view.right), along(up)], scale))
        };
        let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) else {
            continue;
        };
        // Each line is where x − y is a whole number of spacings.
        let across = |p: [f64; 2]| p[0] - p[1];
        let values = [across(a), across(b), across(c)];
        let low = values.into_iter().fold(f64::INFINITY, f64::min);
        let high = values.into_iter().fold(f64::NEG_INFINITY, f64::max);
        let mut k = (low / SPACING).ceil();
        while k * SPACING <= high {
            let level = k * SPACING;
            let mut ends: Vec<[f64; 2]> = Vec::new();
            for (p, q) in [(a, b), (b, c), (c, a)] {
                let (fp, fq) = (across(p) - level, across(q) - level);
                // Half open, so a corner on the line counts once.
                if (fp < 0.0) != (fq < 0.0) {
                    let s = fp / (fp - fq);
                    ends.push([p[0] + (q[0] - p[0]) * s, p[1] + (q[1] - p[1]) * s]);
                }
            }
            if let [p, q] = ends[..] {
                items.push(Item {
                    style: Style::Thin,
                    points: vec![p, q],
                });
            }
            k += 1.0;
        }
    }
}
