// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a rebuild gives: face names, feature statuses and the bodies.

use super::*;

/// Where a face came from.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum FaceOrigin {
    /// Swept from a sketch curve.
    Side {
        /// The line, arc or circle.
        curve: EntityId,
    },
    /// The cap at the sketch plane.
    Start {
        /// The profile it closes.
        profile: ProfileKey,
    },
    /// The far cap.
    End {
        /// The profile it closes.
        profile: ProfileKey,
    },
    /// The face a chamfer or fillet made along an edge, named by the faces
    /// the edge joined.
    Blend {
        /// The two faces' names, in order.
        between: (String, String),
    },
    /// A side face made by pushing or pulling a face (decision 0051).
    Pushed {
        /// The name of the face beside the edge it was swept from.
        of: String,
    },
    /// The inner wall a shell made behind a face, named by that face.
    Inner {
        /// The face's name.
        of: String,
    },
    /// A face of a pattern's copy: the original face's name, and the copy's
    /// place in the grid.
    Copy {
        /// Column and row; the original is (0, 0).
        at: (u32, u32),
        /// The original face's name.
        original: String,
    },
    /// A surface of a hole.
    Hole {
        /// The sketch point at its centre.
        point: EntityId,
        /// Which surface.
        surface: HoleSurface,
    },
    /// A face of an imported solid, by its number in the file's solid.
    Imported {
        /// The face number, the same for the same file.
        face: u32,
    },
}

/// The surfaces of a hole, from the top down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleSurface {
    /// The counterbore's wall.
    CounterboreWall,
    /// The counterbore's floor.
    CounterboreFloor,
    /// The hole's wall.
    Wall,
    /// The cone left by the drill point.
    Tip,
    /// A flat bottom.
    Floor,
}

impl HoleSurface {
    const fn token(self) -> &'static str {
        match self {
            Self::CounterboreWall => "counterbore_wall",
            Self::CounterboreFloor => "counterbore_floor",
            Self::Wall => "wall",
            Self::Tip => "tip",
            Self::Floor => "floor",
        }
    }
}

/// A face's history name: the feature that made it and how.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct FaceName {
    /// The feature that created it.
    pub feature: FeatureId,
    /// How.
    #[serde(flatten)]
    pub origin: FaceOrigin,
}

impl fmt::Display for FaceName {
    /// The persistent token: `f<feature>/side/e<curve>`,
    /// `f<feature>/start/<profile>` or `f<feature>/end/<profile>`, where a
    /// profile is its curve ids joined by `-`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key = |k: &ProfileKey| {
            k.0.iter()
                .map(|e| e.0.to_string())
                .collect::<Vec<_>>()
                .join("-")
        };
        match &self.origin {
            FaceOrigin::Side { curve } => write!(f, "f{}/side/e{}", self.feature.0, curve.0),
            FaceOrigin::Start { profile } => {
                write!(f, "f{}/start/{}", self.feature.0, key(profile))
            }
            FaceOrigin::End { profile } => write!(f, "f{}/end/{}", self.feature.0, key(profile)),
            FaceOrigin::Copy { at, original } => {
                write!(f, "f{}/at{},{}/{original}", self.feature.0, at.0, at.1)
            }
            FaceOrigin::Inner { of } => write!(f, "f{}/inner/{of}", self.feature.0),
            FaceOrigin::Pushed { of } => write!(f, "f{}/pushed/{of}", self.feature.0),
            FaceOrigin::Blend { between } => {
                write!(f, "f{}/blend/{}+{}", self.feature.0, between.0, between.1)
            }
            FaceOrigin::Imported { face } => write!(f, "f{}/import/{face}", self.feature.0),
            FaceOrigin::Hole { point, surface } => {
                write!(
                    f,
                    "f{}/hole/e{}/{}",
                    self.feature.0,
                    point.0,
                    surface.token()
                )
            }
        }
    }
}

/// How a feature built.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum FeatureStatus {
    /// It built.
    Ok,
    /// It is suppressed: left out of the part on purpose (decision 0028).
    Suppressed,
    /// It could not be built and was skipped. Says why and what to do.
    Failed {
        /// The reason.
        reason: String,
    },
}

/// The part as rebuilt from the timeline.
#[derive(Debug, Clone, Default)]
pub struct Rebuilt {
    /// The solid, once any feature has made one.
    pub body: Option<Body>,
    /// The history names of each face of `body`, by face number. A face
    /// merged from several has several names.
    pub faces: Vec<BTreeSet<FaceName>>,
    /// Each feature's outcome.
    pub status: BTreeMap<FeatureId, FeatureStatus>,
    /// Size of the body.
    pub properties: Option<BodyProperties>,
    /// The feature that made `body`, which names it (decision 0036).
    pub first: Option<FeatureId>,
    /// The bodies after the first, in the order they were made. Planning,
    /// export and the viewport do not handle these yet.
    pub others: Vec<OtherBody>,
    /// Where each sketch sits: for a sketch a feature uses, as placed for
    /// the first such feature; otherwise on the finished part.
    pub frames: BTreeMap<SketchId, FrameStatus>,
    /// Each reference mesh that read, by its feature (decision 0018).
    pub references: BTreeMap<FeatureId, ReferenceMesh>,
}

/// A body after the first (decision 0036).
#[derive(Debug, Clone)]
pub struct OtherBody {
    /// The feature that made it, which names it.
    pub feature: FeatureId,
    /// The solid.
    pub body: Body,
    /// The history names of each face.
    pub faces: Vec<BTreeSet<FaceName>>,
    /// Its size.
    pub properties: Option<BodyProperties>,
}

/// A reference mesh as rebuilt: its triangles and its size.
#[derive(Debug, Clone)]
pub struct ReferenceMesh {
    /// The triangles, shared.
    pub mesh: std::sync::Arc<TriangleMesh>,
    /// The box around it.
    pub bounds: BoundingBox,
}

/// The last few meshes read, by the content they were read from (the same
/// shared buffer), so an edit elsewhere does not read a large file again.
pub(super) static MESHES: std::sync::Mutex<Vec<(std::sync::Arc<Vec<u8>>, ReferenceMesh)>> =
    std::sync::Mutex::new(Vec::new());

/// A mesh with the box round it.
pub(super) fn shown(mesh: TriangleMesh) -> Option<ReferenceMesh> {
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for p in mesh.positions.chunks(3) {
        for (axis, v) in p.iter().enumerate() {
            if let (Some(low), Some(high)) = (min.get_mut(axis), max.get_mut(axis)) {
                *low = low.min(f64::from(*v));
                *high = high.max(f64::from(*v));
            }
        }
    }
    min[0].is_finite().then(|| ReferenceMesh {
        mesh: std::sync::Arc::new(mesh),
        bounds: BoundingBox {
            min: Point3::new(min[0], min[1], min[2]),
            max: Point3::new(max[0], max[1], max[2]),
        },
    })
}

/// Reads a reference mesh, or takes it from [`MESHES`].
pub(super) fn reference_mesh(data: &ImportData) -> Result<ReferenceMesh, String> {
    if let Ok(cache) = MESHES.lock()
        && let Some((_, mesh)) = cache
            .iter()
            .find(|(bytes, _)| std::sync::Arc::ptr_eq(bytes, &data.0))
    {
        return Ok(mesh.clone());
    }
    let mesh = cndt_geom::stl::read(&data.0)?;
    let mut min = [f64::INFINITY; 3];
    let mut max = [f64::NEG_INFINITY; 3];
    for corner in mesh.positions.as_chunks::<3>().0 {
        for axis in 0..3 {
            min[axis] = min[axis].min(f64::from(corner[axis]));
            max[axis] = max[axis].max(f64::from(corner[axis]));
        }
    }
    let reference = ReferenceMesh {
        mesh: std::sync::Arc::new(mesh),
        bounds: BoundingBox {
            min: Point3::new(min[0], min[1], min[2]),
            max: Point3::new(max[0], max[1], max[2]),
        },
    };
    if let Ok(mut cache) = MESHES.lock() {
        if cache.len() >= 4 {
            cache.remove(0);
        }
        cache.push((data.0.clone(), reference.clone()));
    }
    Ok(reference)
}

/// Faces named after an operation: result face → names.
pub(super) type Names = Vec<BTreeSet<FaceName>>;

/// Carries names through an operation's history.
pub(super) fn carry(made: &Made, sources: &dyn Fn(u32) -> Option<BTreeSet<FaceName>>) -> Names {
    let count = made
        .history
        .iter()
        .map(|(_, f)| *f as usize + 1)
        .max()
        .unwrap_or(0);
    let mut names = vec![BTreeSet::new(); count];
    for &(source, face) in &made.history {
        if let (Some(slot), Some(set)) = (names.get_mut(face as usize), sources(source)) {
            slot.extend(set);
        }
    }
    names
}
