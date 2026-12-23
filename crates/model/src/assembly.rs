// SPDX-License-Identifier: AGPL-3.0-or-later
//! Components that place the project's bodies, joints between them, and the
//! check for parts that run into each other (decision 0072).

use std::collections::{BTreeMap, BTreeSet};

use cndt_geom::Point3;
use cndt_geom::trig::sin_cos_degrees;
use cndt_kernel::{Body, BooleanOp, Kernel};
use serde::{Deserialize, Serialize};

use crate::{FeatureId, Rebuilt};

/// A part of the assembly: bodies of the design, placed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Component {
    /// Stays with it while it exists.
    pub id: u32,
    /// Shown in the list.
    pub name: String,
    /// The bodies it is made of, by the features that made them.
    pub bodies: Vec<FeatureId>,
    /// Where it is moved to from where it was designed, in millimetres.
    #[serde(default)]
    pub translate: [f64; 3],
    /// Turned about X, then Y, then Z, through the origin, in degrees.
    #[serde(default)]
    pub rotate: [f64; 3],
}

/// How a joint lets its child move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    /// Not at all: it goes wherever its parent goes.
    Rigid,
    /// Turns about an axis.
    Revolute,
    /// Slides along a direction.
    Slider,
}

/// Ties a child component to a parent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Joint {
    /// Stays with it while it exists.
    pub id: u32,
    /// How it moves.
    pub kind: JointKind,
    /// The component it hangs from.
    pub parent: u32,
    /// The component that moves.
    pub child: u32,
    /// The parent's face the motion is about or along, by name: a round
    /// face's axis, or a flat face's normal through its middle. A rigid
    /// joint needs none.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub face: String,
    /// Degrees turned, or millimetres slid, from the designed position.
    #[serde(default)]
    pub value: f64,
    /// The least the value may be.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    /// The most.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

/// The project's components and joints.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Assembly {
    /// Every component.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
    /// Every joint.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<Joint>,
    /// The next component's or joint's number.
    #[serde(skip_serializing_if = "is_zero")]
    pub next: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes fields by reference
const fn is_zero(value: &u32) -> bool {
    *value == 0
}

impl Assembly {
    /// Whether nothing is defined.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.components.is_empty() && self.joints.is_empty() && self.next == 0
    }

    /// One component.
    #[must_use]
    pub fn component(&self, id: u32) -> Option<&Component> {
        self.components.iter().find(|c| c.id == id)
    }

    /// Checks every rule the edits keep.
    ///
    /// # Errors
    ///
    /// The first broken rule, in words.
    pub fn check(&self) -> Result<(), String> {
        if self.components.len() > 500 {
            return Err(String::from("an assembly holds at most 500 components"));
        }
        let mut ids = BTreeSet::new();
        for c in &self.components {
            if !ids.insert(c.id) {
                return Err(format!("two components share the number {}", c.id));
            }
            if c.name.trim().is_empty()
                || c.name.chars().count() > 60
                || c.name.chars().any(char::is_control)
            {
                return Err(String::from("a component's name is 1 to 60 characters"));
            }
            if c.bodies.is_empty() {
                return Err(format!("{} has no bodies", c.name));
            }
            if c.translate
                .iter()
                .chain(&c.rotate)
                .any(|v| !v.is_finite() || v.abs() > 1e6)
            {
                return Err(format!(
                    "{} is placed by a number that is not sensible",
                    c.name
                ));
            }
        }
        let mut children = BTreeMap::new();
        for j in &self.joints {
            if j.parent == j.child {
                return Err(String::from("a joint needs two different components"));
            }
            for end in [j.parent, j.child] {
                if !ids.contains(&end) {
                    return Err(format!("there is no component {end}"));
                }
            }
            if children.insert(j.child, j.parent).is_some() {
                return Err(format!("component {} already hangs from a joint", j.child));
            }
            if j.kind != JointKind::Rigid && j.face.is_empty() {
                return Err(String::from(
                    "a moving joint needs a face to move about or along",
                ));
            }
            if j.face.len() > 200 || j.face.chars().any(char::is_control) {
                return Err(String::from("a face is named by a damaged face name"));
            }
            let limits = [Some(j.value), j.min, j.max];
            if limits.iter().flatten().any(|v| !v.is_finite()) {
                return Err(String::from("a joint's values must be numbers"));
            }
            if j.min.is_some_and(|m| j.value < m - 1e-9)
                || j.max.is_some_and(|m| j.value > m + 1e-9)
            {
                return Err(format!("{} is outside the joint's limits", j.value));
            }
        }
        // Following parents must end.
        for &start in children.keys() {
            let mut at = start;
            for _ in 0..=children.len() {
                let Some(&up) = children.get(&at) else {
                    break;
                };
                at = up;
            }
            if children.contains_key(&at) {
                return Err(String::from("the joints make a loop"));
            }
        }
        Ok(())
    }
}

/// A turn about the origin followed by a move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    /// The rotation, by rows.
    pub rows: [[f64; 3]; 3],
    /// Then this much added.
    pub offset: [f64; 3],
}

impl Placement {
    /// Where it was designed.
    pub const DESIGNED: Self = Self {
        rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        offset: [0.0; 3],
    };

    /// A point after the placement.
    #[must_use]
    pub fn apply(&self, p: [f64; 3]) -> [f64; 3] {
        let turned = turn(&self.rows, p);
        [0, 1, 2].map(|i| turned[i] + self.offset[i])
    }

    /// `inner` first, then this.
    #[must_use]
    pub fn after(&self, inner: &Self) -> Self {
        let rows = [0, 1, 2]
            .map(|i| [0, 1, 2].map(|j| (0..3).map(|k| self.rows[i][k] * inner.rows[k][j]).sum()));
        Self {
            rows,
            offset: self.apply(inner.offset),
        }
    }

    /// Turned about X, then Y, then Z, then moved.
    #[must_use]
    pub fn of(translate: [f64; 3], rotate: [f64; 3]) -> Self {
        let mut all = Self::DESIGNED;
        for (axis, degrees) in rotate.into_iter().enumerate() {
            let mut unit = [0.0; 3];
            unit[axis] = 1.0;
            all = about([0.0; 3], unit, degrees).after(&all);
        }
        Self {
            offset: translate,
            ..all
        }
    }
}

fn turn(rows: &[[f64; 3]; 3], p: [f64; 3]) -> [f64; 3] {
    rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2])
}

/// A turn of `degrees` about the unit `axis` through `point` (Rodrigues).
#[must_use]
pub fn about(point: [f64; 3], axis: [f64; 3], degrees: f64) -> Placement {
    let (s, c) = sin_cos_degrees(degrees);
    let [x, y, z] = axis;
    let t = 1.0 - c;
    let rows = [
        [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
        [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
        [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
    ];
    let turned = turn(&rows, point);
    Placement {
        rows,
        offset: [0, 1, 2].map(|i| point[i] - turned[i]),
    }
}

/// The body a feature made, with its face names.
fn body_of(rebuilt: &Rebuilt, feature: FeatureId) -> Option<(&Body, Vec<Vec<String>>)> {
    let names = |faces: &[BTreeSet<crate::FaceName>]| {
        faces
            .iter()
            .map(|set| set.iter().map(ToString::to_string).collect())
            .collect()
    };
    if rebuilt.first == Some(feature) {
        return rebuilt.body.as_ref().map(|b| (b, names(&rebuilt.faces)));
    }
    rebuilt
        .others
        .iter()
        .find(|o| o.feature == feature)
        .map(|o| (&o.body, names(&o.faces)))
}

/// The point and unit direction a joint moves about or along.
fn joint_axis(
    assembly: &Assembly,
    rebuilt: &Rebuilt,
    kernel: &dyn Kernel,
    joint: &Joint,
) -> Result<([f64; 3], [f64; 3]), String> {
    let parent = assembly
        .component(joint.parent)
        .ok_or_else(|| format!("there is no component {}", joint.parent))?;
    for &feature in &parent.bodies {
        let Some((body, faces)) = body_of(rebuilt, feature) else {
            continue;
        };
        let Some(index) = faces
            .iter()
            .position(|names| names.contains(&joint.face))
            .and_then(|i| u32::try_from(i).ok())
        else {
            continue;
        };
        if let Ok(round) = kernel.face_cylinder(body, index) {
            let p = round.point;
            return Ok(([p.x, p.y, p.z], round.axis));
        }
        let (_, normal) = kernel
            .face_plane(body, index)
            .map_err(|_| String::from("a joint's face must be round or flat"))?;
        // The middle of the face, from its triangles.
        let mesh = kernel.mesh(body, 0.1).map_err(|e| e.to_string())?;
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for (t, f) in mesh.triangle_faces.iter().enumerate() {
            if *f != index {
                continue;
            }
            for k in 0..3 {
                let Some(&v) = mesh.indices.get(3 * t + k) else {
                    continue;
                };
                for a in 0..3 {
                    if let Some(&c) = mesh.positions.get(3 * v as usize + a) {
                        low[a] = low[a].min(f64::from(c));
                        high[a] = high[a].max(f64::from(c));
                    }
                }
            }
        }
        return Ok(([0, 1, 2].map(|a| (low[a] + high[a]) / 2.0), normal));
    }
    Err(format!(
        "the joint's face {} is not on {}",
        joint.face, parent.name
    ))
}

/// Where every component is: its own placement, carried along by its
/// parent's and the joint's motion.
///
/// # Errors
///
/// A reason when a joint's face no longer exists.
pub fn placements(
    assembly: &Assembly,
    rebuilt: &Rebuilt,
    kernel: &dyn Kernel,
) -> Result<BTreeMap<u32, Placement>, String> {
    assembly.check()?;
    let mut done: BTreeMap<u32, Placement> = BTreeMap::new();
    // Parents before children; the check above refuses loops.
    for _ in 0..=assembly.joints.len() {
        for c in &assembly.components {
            if done.contains_key(&c.id) {
                continue;
            }
            let own = Placement::of(c.translate, c.rotate);
            let Some(joint) = assembly.joints.iter().find(|j| j.child == c.id) else {
                done.insert(c.id, own);
                continue;
            };
            let Some(parent) = done.get(&joint.parent).copied() else {
                continue;
            };
            let motion = match joint.kind {
                JointKind::Rigid => Placement::DESIGNED,
                JointKind::Revolute => {
                    let (point, axis) = joint_axis(assembly, rebuilt, kernel, joint)?;
                    about(point, axis, joint.value)
                }
                JointKind::Slider => {
                    let (_, axis) = joint_axis(assembly, rebuilt, kernel, joint)?;
                    Placement {
                        offset: axis.map(|v| v * joint.value),
                        ..Placement::DESIGNED
                    }
                }
            };
            done.insert(c.id, parent.after(&motion).after(&own));
        }
    }
    Ok(done)
}

/// Every component's bodies where they are.
///
/// # Errors
///
/// A reason when a body or a joint's face no longer exists.
pub fn placed_bodies(
    assembly: &Assembly,
    rebuilt: &Rebuilt,
    kernel: &dyn Kernel,
) -> Result<Vec<(u32, Body)>, String> {
    let places = placements(assembly, rebuilt, kernel)?;
    let mut out = Vec::new();
    for c in &assembly.components {
        let place = places.get(&c.id).copied().unwrap_or(Placement::DESIGNED);
        for &feature in &c.bodies {
            let (body, _) = body_of(rebuilt, feature)
                .ok_or_else(|| format!("a body of {} no longer exists", c.name))?;
            let turned = kernel.rotate(body, place.rows).map_err(|e| e.to_string())?;
            let moved = kernel
                .translate(&turned, place.offset)
                .map_err(|e| e.to_string())?;
            out.push((c.id, moved));
        }
    }
    Ok(out)
}

/// Two components that share material.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Clash {
    /// One component.
    pub first: u32,
    /// The other.
    pub second: u32,
    /// How much they share, in cubic millimetres.
    pub volume: f64,
}

/// The least shared volume that counts: less is touching faces.
const TOUCHING: f64 = 1e-3;

/// Every pair of components that run into each other.
///
/// # Errors
///
/// A reason when the placed bodies cannot be made or compared.
pub fn interference(
    assembly: &Assembly,
    rebuilt: &Rebuilt,
    kernel: &dyn Kernel,
) -> Result<Vec<Clash>, String> {
    let bodies = placed_bodies(assembly, rebuilt, kernel)?;
    let boxes: Vec<_> = bodies
        .iter()
        .map(|(_, b)| kernel.properties(b).map(|p| p.bounds))
        .collect::<Result<_, _>>()
        .map_err(|e| e.to_string())?;
    let apart = |a: Point3, b: Point3| a.x > b.x || a.y > b.y || a.z > b.z;
    let mut shared: BTreeMap<(u32, u32), f64> = BTreeMap::new();
    for i in 0..bodies.len() {
        for j in i + 1..bodies.len() {
            let (first, second) = (bodies[i].0, bodies[j].0);
            if first == second
                || apart(boxes[i].min, boxes[j].max)
                || apart(boxes[j].min, boxes[i].max)
            {
                continue;
            }
            // Nothing in common is not a failure.
            let Ok(common) = kernel.boolean(&bodies[i].1, &bodies[j].1, BooleanOp::Common) else {
                continue;
            };
            let volume = kernel
                .properties(&common.body)
                .map_err(|e| e.to_string())?
                .volume;
            if volume > TOUCHING {
                *shared
                    .entry((first.min(second), first.max(second)))
                    .or_default() += volume;
            }
        }
    }
    Ok(shared
        .into_iter()
        .map(|((first, second), volume)| Clash {
            first,
            second,
            volume,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f64; 3], b: [f64; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-9)
    }

    #[test]
    fn turns_happen_about_x_then_y_then_z_and_then_the_move() {
        let p = Placement::of([10.0, 0.0, 0.0], [90.0, 0.0, 90.0]);
        // Y goes to Z by the turn about X; the turn about Z leaves it.
        assert!(close(p.apply([0.0, 1.0, 0.0]), [10.0, 0.0, 1.0]));
        assert!(close(p.apply([1.0, 0.0, 0.0]), [10.0, 1.0, 0.0]));
    }

    #[test]
    fn a_turn_about_an_axis_leaves_the_axis_still() {
        let p = about([5.0, 0.0, 0.0], [0.0, 0.0, 1.0], 180.0);
        assert!(close(p.apply([5.0, 0.0, 7.0]), [5.0, 0.0, 7.0]));
        assert!(close(p.apply([6.0, 0.0, 0.0]), [4.0, 0.0, 0.0]));
    }

    #[test]
    fn loops_and_two_parents_are_refused() {
        let part = |id| Component {
            id,
            name: format!("part {id}"),
            bodies: vec![FeatureId(0)],
            translate: [0.0; 3],
            rotate: [0.0; 3],
        };
        let joint = |id, parent, child| Joint {
            id,
            kind: JointKind::Rigid,
            parent,
            child,
            face: String::new(),
            value: 0.0,
            min: None,
            max: None,
        };
        let mut assembly = Assembly {
            components: vec![part(1), part(2), part(3)],
            joints: vec![joint(4, 1, 2), joint(5, 2, 3)],
            next: 6,
        };
        assert_eq!(assembly.check(), Ok(()));
        assembly.joints.push(joint(6, 3, 1));
        assert!(assembly.check().is_err_and(|e| e.contains("loop")));
        assembly.joints.pop();
        assembly.joints.push(joint(6, 1, 3));
        assert!(assembly.check().is_err_and(|e| e.contains("already")));
    }
}
