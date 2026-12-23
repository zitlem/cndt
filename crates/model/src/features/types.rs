// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a feature is: the timeline's entries and their settings.

use super::*;

/// Identifies a feature. Never reused after deletion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct FeatureId(pub u32);

impl fmt::Display for FeatureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "feature {}", self.0)
    }
}

/// What an extrusion does to the part.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Operation {
    /// Adds material.
    Join,
    /// Removes material.
    Cut,
}

/// What a revolve turns about (decision 0020): a line of its own sketch, or
/// one of the sketch plane's two axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum RevolveAxis {
    /// A line of the sketch, usually construction geometry.
    Line {
        /// The line.
        entity: EntityId,
    },
    /// The sketch plane's X axis through its origin.
    SketchX,
    /// The sketch plane's Y axis through its origin.
    SketchY,
    /// A work axis (decision 0029); it must lie in the sketch's plane.
    Work {
        /// The work axis.
        reference: ReferenceId,
    },
}

/// How a combine puts bodies together (decision 0036).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombineOperation {
    /// Everything either has.
    Join,
    /// The target without the tools.
    Cut,
    /// What the target and each tool share.
    Intersect,
}

/// Which body an extrude adds to or cuts (decision 0036). A body is named
/// by the feature that made it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum BodyChoice {
    /// Starts a new body.
    New,
    /// Joins or cuts the body this feature made.
    Body {
        /// The feature that made it.
        feature: FeatureId,
    },
}

/// What a surface feature does (decision 0078). Surfaces are drawn and
/// measured but are not part of the solid until thickened or closed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum SurfaceOp {
    /// A sketch's chain or outline swept along its plane's normal.
    Extrude {
        /// The sketch.
        sketch: SketchId,
        /// Millimetres; negative goes the other way.
        distance: f64,
    },
    /// A sketch's chain or outline turned about an axis.
    Revolve {
        /// The sketch.
        sketch: SketchId,
        /// What it turns about.
        axis: RevolveAxis,
        /// Degrees.
        angle: f64,
    },
    /// A skin through the chains or outlines of sketches, in order.
    Loft {
        /// Two or more.
        sketches: Vec<SketchId>,
    },
    /// The flat face a sketch's closed outline bounds.
    Patch {
        /// The sketch.
        sketch: SketchId,
    },
    /// Cuts a surface with a sketch's outline, seen along its normal.
    Trim {
        /// The surface, by the feature that made it.
        surface: FeatureId,
        /// The sketch with the outline.
        sketch: SketchId,
        /// Keep the inside rather than the outside.
        #[serde(default)]
        keep_inside: bool,
    },
    /// Sews surfaces together; a closed result joins the part as a solid.
    Stitch {
        /// The surfaces, by the features that made them.
        surfaces: Vec<FeatureId>,
    },
    /// Gives a surface a thickness and joins it to the part.
    Thicken {
        /// The surface, by the feature that made it.
        surface: FeatureId,
        /// Millimetres; the sign picks the side.
        thickness: f64,
    },
}

impl SurfaceOp {
    /// The sketches it draws from.
    fn sketches(&self) -> Vec<SketchId> {
        match self {
            Self::Extrude { sketch, .. }
            | Self::Revolve { sketch, .. }
            | Self::Patch { sketch }
            | Self::Trim { sketch, .. } => vec![*sketch],
            Self::Loft { sketches } => sketches.clone(),
            Self::Stitch { .. } | Self::Thicken { .. } => Vec::new(),
        }
    }

    fn check(&self) -> Result<(), String> {
        let size = |v: f64, what: &str| {
            if v.is_finite() && v != 0.0 {
                Ok(())
            } else {
                Err(format!("the {what} must be a non-zero number, not {v}"))
            }
        };
        match self {
            Self::Extrude { distance, .. } => size(*distance, "distance"),
            Self::Thicken { thickness, .. } => size(*thickness, "thickness"),
            Self::Revolve { angle, .. } if !(*angle > 0.0 && *angle <= 360.0) => Err(format!(
                "a surface turns more than 0 up to 360 degrees, not {angle}"
            )),
            Self::Loft { sketches }
                if sketches.len() < 2
                    || sketches.iter().collect::<BTreeSet<_>>().len() != sketches.len() =>
            {
                Err(String::from(
                    "a loft goes through two or more different sketches",
                ))
            }
            Self::Stitch { surfaces }
                if surfaces.len() < 2
                    || surfaces.iter().collect::<BTreeSet<_>>().len() != surfaces.len() =>
            {
                Err(String::from(
                    "stitching takes two or more different surfaces",
                ))
            }
            _ => Ok(()),
        }
    }
}

/// A solid feature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Feature {
    /// A sheet-metal part: a flat blank and its folds (decision 0079).
    SheetMetal {
        /// Shown in the timeline, such as `Sheet1`.
        name: String,
        /// The sketch of the blank.
        sketch: SketchId,
        /// Thickness, bend radius and folds.
        sheet: SheetSpec,
    },
    /// Makes or changes a surface body (decision 0078).
    Surface {
        /// Shown in the timeline, such as `Surface1`.
        name: String,
        /// What it does.
        surface: SurfaceOp,
    },
    /// Turns sketch profiles about an axis in their plane (decision 0020).
    Revolve {
        /// Shown in the timeline, such as `Revolve1`.
        name: String,
        /// The sketch the profiles are in.
        sketch: SketchId,
        /// The regions to turn, by name.
        profiles: Vec<ProfileKey>,
        /// What they turn about.
        axis: RevolveAxis,
        /// Degrees, more than 0 up to 360.
        angle: f64,
        /// An expression the angle follows, such as `sweep / 2`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        angle_expression: Option<String>,
        /// Join or cut.
        operation: Operation,
    },
    /// A sketch outline carried along a path drawn in another sketch
    /// (decision 0047).
    Sweep {
        /// Shown in the timeline, such as `Sweep1`.
        name: String,
        /// The sketch of the outline.
        sketch: SketchId,
        /// The region, by name.
        profiles: Vec<ProfileKey>,
        /// The sketch whose lines and arcs are the path.
        path: SketchId,
        /// Join or cut.
        operation: Operation,
    },
    /// A solid through closed outlines of two or more sketches, in order
    /// (decision 0046).
    Loft {
        /// Shown in the timeline, such as `Loft1`.
        name: String,
        /// The sketches, first to last.
        sketches: Vec<SketchId>,
        /// The region of each, by name.
        profiles: Vec<ProfileKey>,
        /// Join or cut.
        operation: Operation,
    },
    /// Sweeps sketch profiles along the sketch plane's normal.
    Extrude {
        /// Shown in the timeline, such as `Extrude1`.
        name: String,
        /// The sketch the profiles are in.
        sketch: SketchId,
        /// The regions to sweep, by name.
        profiles: Vec<ProfileKey>,
        /// Millimetres along the plane's normal; negative goes the other way.
        distance: f64,
        /// An expression the distance follows, such as `-thickness / 2`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        distance_expression: Option<String>,
        /// Join or cut.
        operation: Operation,
        /// Which body; without it, the part's first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        body: Option<BodyChoice>,
    },
    /// Joins, cuts or intersects bodies (decision 0036).
    Combine {
        /// Shown in the timeline, such as `Combine1`.
        name: String,
        /// The body changed, by the feature that made it.
        target: FeatureId,
        /// The bodies put to it.
        tools: Vec<FeatureId>,
        /// What to do.
        operation: CombineOperation,
        /// Whether the tool bodies stay; otherwise they are used up.
        #[serde(default)]
        keep_tools: bool,
    },
    /// Drills holes at sketch points, into the part along the sketch's
    /// normal: simple, counterbored, and tapped (decision 0010).
    Hole {
        /// Shown in the timeline, such as `Hole1`.
        name: String,
        /// The sketch the points are in.
        sketch: SketchId,
        /// The hole centres: points of the sketch.
        points: Vec<EntityId>,
        /// Size and type.
        spec: HoleSpec,
    },
    /// Bevels edges at 45°.
    Chamfer {
        /// Shown in the timeline, such as `Chamfer1`.
        name: String,
        /// Which edges.
        edges: Vec<EdgeTarget>,
        /// Millimetres back from the edge on each face.
        distance: f64,
    },
    /// Repeats an earlier extrude or hole in a grid along its sketch's X
    /// and Y axes. Each copy joins or cuts as the original does.
    Pattern {
        /// Shown in the timeline, such as `Pattern1`.
        name: String,
        /// The feature it repeats.
        feature: FeatureId,
        /// Copies along sketch X, counting the original.
        count_x: u32,
        /// Millimetres between them; negative goes the other way.
        spacing_x: f64,
        /// Copies along sketch Y, counting the original.
        count_y: u32,
        /// Millimetres between them.
        spacing_y: f64,
    },
    /// Repeats an earlier extrude, hole or revolve turned about the normal of
    /// its sketch through a point (decision 0022). Each copy joins or cuts as
    /// the original does.
    CircularPattern {
        /// Shown in the timeline, such as `CircularPattern1`.
        name: String,
        /// The feature it repeats.
        feature: FeatureId,
        /// Copies, counting the original; at least 2.
        count: u32,
        /// Degrees the copies span: more than 0 up to 360. At 360 they are
        /// spaced evenly right round.
        angle: f64,
        /// The point of the source's sketch the axis passes through; the
        /// sketch origin when left out.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        center: Option<EntityId>,
        /// A work axis to turn about instead of the sketch normal through
        /// the centre (decision 0029). Not with a centre.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        axis: Option<ReferenceId>,
    },
    /// Adds the mirror image of an earlier extrude, hole or revolve (decision
    /// 0023). The copy joins or cuts as the original does.
    Mirror {
        /// Shown in the timeline, such as `Mirror1`.
        name: String,
        /// The feature it mirrors.
        feature: FeatureId,
        /// The plane it reflects in.
        plane: MirrorPlane,
    },
    /// Hollows the part inward, leaving the picked faces open (decision
    /// 0027).
    Shell {
        /// Shown in the timeline, such as `Shell1`.
        name: String,
        /// The faces left open, by name.
        faces: Vec<String>,
        /// The wall's thickness in millimetres.
        thickness: f64,
    },
    /// Moves a flat face out of the part, or into it (decision 0051).
    PressPull {
        /// Shown in the timeline, such as `PressPull1`.
        name: String,
        /// The face moved, by name.
        face: String,
        /// Millimetres along the face's outward normal; negative is inward.
        distance: f64,
    },
    /// A web from an open chain of lines and arcs to the part, `thickness`
    /// wide about the sketch's plane (decision 0067).
    Rib {
        /// Shown in the timeline, such as `Rib1`.
        name: String,
        /// The sketch holding the chain.
        sketch: SketchId,
        /// Millimetres, half each side of the sketch's plane.
        thickness: f64,
        /// Fill to the other side of the chain, when both sides could.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        flip: bool,
    },
    /// Slopes faces so a moulded or cast part comes free (decision 0066).
    Draft {
        /// Shown in the timeline, such as `Draft1`.
        name: String,
        /// The faces sloped, by name.
        faces: Vec<String>,
        /// The flat face whose plane stays as it is, by name.
        neutral: String,
        /// Degrees: positive narrows the part going away from the neutral
        /// face.
        angle: f64,
    },
    /// Removes faces and lets their neighbours close the gap (decision 0051).
    DeleteFaces {
        /// Shown in the timeline, such as `DeleteFaces1`.
        name: String,
        /// The faces removed, by name.
        faces: Vec<String>,
    },
    /// Rounds edges.
    Fillet {
        /// Shown in the timeline, such as `Fillet1`.
        name: String,
        /// Which edges.
        edges: Vec<EdgeTarget>,
        /// Millimetres.
        radius: f64,
    },
    /// A solid read from a STEP or IGES file, joined to the part or cut
    /// from it (decision 0017). The file's content is kept in the project, so the
    /// project opens without the original file.
    Import {
        /// Shown in the timeline, such as `Import1`.
        name: String,
        /// The original file's name, without its folder, for display.
        source: String,
        /// STEP or IGES. Left out for STEP.
        #[serde(default, skip_serializing_if = "ImportFormat::is_step")]
        format: ImportFormat,
        /// Join or cut.
        operation: Operation,
        /// The content's length in bytes, to check the stored copy.
        bytes: u64,
        /// The content's 64-bit FNV-1a hash in hex, to check the stored copy.
        hash: String,
        /// The file's content. Stored as its own entry in the project file,
        /// not in the document JSON.
        #[serde(skip)]
        data: ImportData,
    },
    /// A triangle mesh read from an STL file, shown beside the part for
    /// reference and measuring (decision 0018). It never joins the solid,
    /// and nothing machines to it. Its file is kept in the project.
    Reference {
        /// Shown in the timeline, such as `Mesh1`.
        name: String,
        /// The original file's name, without its folder, for display.
        source: String,
        /// The content's length in bytes, to check the stored copy.
        bytes: u64,
        /// The content's 64-bit FNV-1a hash in hex, to check the stored copy.
        hash: String,
        /// The file's content, stored as its own entry in the project file.
        #[serde(skip)]
        data: ImportData,
    },
}

/// The exchange format of an imported file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportFormat {
    /// STEP, ISO 10303-21.
    #[default]
    Step,
    /// IGES.
    Iges,
}

impl ImportFormat {
    #[allow(clippy::trivially_copy_pass_by_ref)] // serde passes fields by reference
    const fn is_step(&self) -> bool {
        matches!(self, Self::Step)
    }

    /// The file extension its stored copy takes.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Step => "step",
            Self::Iges => "igs",
        }
    }

    /// Recognises a file by its content: STEP starts `ISO-10303-21`, IGES
    /// has its fixed 80-column lines with the section letter `S` in column
    /// 73 of the first.
    #[must_use]
    pub fn sniff(content: &str) -> Option<Self> {
        if content.trim_start().starts_with("ISO-10303-21") {
            return Some(Self::Step);
        }
        let first = content.lines().next()?;
        (first.len() >= 73 && first.as_bytes().get(72) == Some(&b'S')).then_some(Self::Iges)
    }
}

/// An imported file's content: shared, so copying the document for undo
/// does not copy the file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ImportData(pub std::sync::Arc<Vec<u8>>);

impl ImportData {
    /// The content's length and hash, as an import feature records them.
    #[must_use]
    pub fn fingerprint(&self) -> (u64, String) {
        (self.0.len() as u64, format!("{:016x}", fnv1a(&self.0)))
    }
}

/// 64-bit FNV-1a.
pub(super) fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The most an imported file may hold: 200 MB.
pub const MAX_IMPORT_BYTES: u64 = 200 * 1024 * 1024;

/// Edges to chamfer or fillet, by the names of the faces around them
/// (decision 0012).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeTarget {
    /// Every edge around a face, as picking a face does in Fusion 360.
    Face(String),
    /// The one edge where two faces meet.
    Between(String, String),
}

/// How deep a hole goes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoleDepth {
    /// To this depth in millimetres, measured to the end of the full
    /// diameter (the drill point goes further).
    Blind(f64),
    /// Through the whole part.
    Through,
}

/// A counterbore at the top of a hole.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Counterbore {
    /// Millimetres; larger than the hole.
    pub diameter: f64,
    /// Millimetres.
    pub depth: f64,
}

/// A thread cut into a hole. The hole itself is modelled at its drill
/// diameter; the thread is carried to CAM, which picks the tap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thread {
    /// The thread size, such as `M6x1.0` (see [`crate::threads`]).
    pub size: String,
    /// Full-thread depth in millimetres.
    pub depth: f64,
}

/// The size and type of a hole.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HoleSpec {
    /// The drilled diameter in millimetres (the tap drill for a tapped hole).
    pub diameter: f64,
    /// Blind or through.
    pub depth: HoleDepth,
    /// The drill point's included angle in degrees; 180 is a flat bottom.
    pub tip_angle: f64,
    /// An optional counterbore.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counterbore: Option<Counterbore>,
    /// An optional thread.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<Thread>,
    /// An optional fit, such as `H7`, for CAM to finish to (for example by
    /// reaming).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<String>,
}

impl HoleSpec {
    fn check(&self) -> Result<(), String> {
        let positive = |what: &str, v: f64| {
            if v.is_finite() && v > 0.0 {
                Ok(())
            } else {
                Err(format!("the {what} must be more than zero, not {v}"))
            }
        };
        positive("hole diameter", self.diameter)?;
        if let HoleDepth::Blind(depth) = self.depth {
            positive("hole depth", depth)?;
        }
        if !(self.tip_angle.is_finite() && self.tip_angle > 0.0 && self.tip_angle <= 180.0) {
            return Err(format!(
                "the drill point angle must be more than 0° and at most 180°, not {}",
                self.tip_angle
            ));
        }
        if let Some(cb) = self.counterbore {
            positive("counterbore depth", cb.depth)?;
            if !(cb.diameter.is_finite() && cb.diameter > self.diameter) {
                return Err(format!(
                    "the counterbore ({} mm) must be wider than the hole ({} mm)",
                    cb.diameter, self.diameter
                ));
            }
            if let HoleDepth::Blind(depth) = self.depth
                && cb.depth >= depth
            {
                return Err(String::from(
                    "the counterbore must be shallower than the hole",
                ));
            }
        }
        if let Some(thread) = &self.thread {
            let size = crate::threads::thread(&thread.size).ok_or_else(|| {
                format!(
                    "unknown thread {:?}; use a size such as M6x1.0 or 1/4-20",
                    thread.size
                )
            })?;
            positive("thread depth", thread.depth)?;
            if size.major <= self.diameter {
                return Err(format!(
                    "a {} thread needs a hole smaller than {} mm",
                    size.designation, size.major
                ));
            }
            if let HoleDepth::Blind(depth) = self.depth
                && thread.depth > depth
            {
                return Err(format!(
                    "the thread ({} mm) is deeper than the hole ({depth} mm)",
                    thread.depth
                ));
            }
        }
        if let Some(fit) = &self.fit
            && (fit.is_empty() || fit.len() > 20 || fit.chars().any(char::is_control))
        {
            return Err(format!("{fit:?} is not a fit, such as H7"));
        }
        Ok(())
    }
}

impl Feature {
    /// The timeline name.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Extrude { name, .. }
            | Self::Revolve { name, .. }
            | Self::Surface { name, .. }
            | Self::SheetMetal { name, .. }
            | Self::Loft { name, .. }
            | Self::Sweep { name, .. }
            | Self::Combine { name, .. }
            | Self::Hole { name, .. }
            | Self::Chamfer { name, .. }
            | Self::Pattern { name, .. }
            | Self::CircularPattern { name, .. }
            | Self::Mirror { name, .. }
            | Self::Shell { name, .. }
            | Self::PressPull { name, .. }
            | Self::DeleteFaces { name, .. }
            | Self::Draft { name, .. }
            | Self::Rib { name, .. }
            | Self::Fillet { name, .. }
            | Self::Import { name, .. }
            | Self::Reference { name, .. } => name,
        }
    }

    /// The earlier feature this one repeats or mirrors, if any.
    #[must_use]
    pub const fn source(&self) -> Option<FeatureId> {
        match self {
            Self::Pattern { feature, .. }
            | Self::CircularPattern { feature, .. }
            | Self::Mirror { feature, .. } => Some(*feature),
            _ => None,
        }
    }

    /// The work axis it uses, if any (decision 0029).
    #[must_use]
    pub const fn reference(&self) -> Option<ReferenceId> {
        match self {
            Self::Revolve {
                axis: RevolveAxis::Work { reference },
                ..
            } => Some(*reference),
            Self::CircularPattern { axis, .. } => *axis,
            _ => None,
        }
    }

    /// The sketch it uses, if any.
    #[must_use]
    pub fn sketch(&self) -> Option<SketchId> {
        match self {
            Self::Extrude { sketch, .. }
            | Self::Revolve { sketch, .. }
            | Self::Hole { sketch, .. }
            | Self::Sweep { sketch, .. }
            | Self::Rib { sketch, .. }
            | Self::SheetMetal { sketch, .. } => Some(*sketch),
            Self::Loft { sketches, .. } => sketches.first().copied(),
            // Surfaces place their own sketches.
            Self::Surface { .. }
            | Self::Chamfer { .. }
            | Self::Fillet { .. }
            | Self::Pattern { .. }
            | Self::CircularPattern { .. }
            | Self::Mirror { .. }
            | Self::Shell { .. }
            | Self::PressPull { .. }
            | Self::DeleteFaces { .. }
            | Self::Draft { .. }
            | Self::Combine { .. }
            | Self::Import { .. }
            | Self::Reference { .. } => None,
        }
    }

    /// Every sketch it uses.
    #[must_use]
    pub fn sketches(&self) -> Vec<SketchId> {
        match self {
            Self::Loft { sketches, .. } => sketches.clone(),
            Self::Surface { surface, .. } => surface.sketches(),
            Self::Sweep { sketch, path, .. } => vec![*sketch, *path],
            _ => self.sketch().into_iter().collect(),
        }
    }

    /// Checks the values the editing commands must keep.
    pub(crate) fn check(&self) -> Result<(), String> {
        match self {
            Self::Surface { surface, .. } => surface.check(),
            Self::SheetMetal { sheet, .. } => sheet.check(),
            Self::Import {
                source,
                bytes,
                hash,
                data,
                ..
            }
            | Self::Reference {
                source,
                bytes,
                hash,
                data,
                ..
            } => {
                if data.0.is_empty() {
                    return Err(format!("the imported file {source} has no content"));
                }
                if *bytes > MAX_IMPORT_BYTES {
                    return Err(format!(
                        "{source} is {bytes} bytes; the most an import may be is {MAX_IMPORT_BYTES}"
                    ));
                }
                if data.fingerprint() != (*bytes, hash.clone()) {
                    return Err(format!(
                        "the stored copy of {source} does not match its recorded length and hash"
                    ));
                }
                Ok(())
            }
            Self::Extrude {
                distance,
                profiles,
                operation,
                body,
                ..
            } => {
                if *body == Some(BodyChoice::New) && *operation == Operation::Cut {
                    return Err(String::from("a cut cannot start a new body"));
                }
                if !(distance.is_finite() && distance.abs() > 1e-9) {
                    return Err(format!(
                        "the extrude distance must be a non-zero number, not {distance}"
                    ));
                }
                if profiles.is_empty() {
                    return Err(String::from("pick at least one profile to extrude"));
                }
                Ok(())
            }
            Self::Loft {
                sketches, profiles, ..
            } => {
                let distinct: BTreeSet<&SketchId> = sketches.iter().collect();
                if sketches.len() < 2 || distinct.len() != sketches.len() {
                    return Err(String::from(
                        "a loft goes through two or more different sketches",
                    ));
                }
                if profiles.len() != sketches.len() {
                    return Err(String::from("a loft takes one profile from each sketch"));
                }
                Ok(())
            }
            Self::Sweep {
                sketch,
                path,
                profiles,
                ..
            } => {
                if sketch == path {
                    return Err(String::from(
                        "the path is drawn in another sketch than the outline",
                    ));
                }
                if profiles.len() != 1 {
                    return Err(String::from("a sweep carries one outline"));
                }
                Ok(())
            }
            Self::Combine { target, tools, .. } => {
                if tools.is_empty() {
                    return Err(String::from("pick at least one tool body"));
                }
                let distinct: BTreeSet<&FeatureId> = tools.iter().collect();
                if distinct.len() != tools.len() || tools.contains(target) {
                    return Err(String::from("name each tool body once, and not the target"));
                }
                Ok(())
            }
            Self::Revolve {
                angle, profiles, ..
            } => {
                if !(angle.is_finite() && *angle > 0.0 && *angle <= 360.0) {
                    return Err(format!(
                        "the revolve angle must be more than 0° and at most 360°, not {angle}"
                    ));
                }
                if profiles.is_empty() {
                    return Err(String::from("pick at least one profile to revolve"));
                }
                Ok(())
            }
            Self::Hole { points, spec, .. } => {
                if points.is_empty() {
                    return Err(String::from("pick at least one point to put a hole at"));
                }
                spec.check()
            }
            Self::Pattern {
                count_x,
                spacing_x,
                count_y,
                spacing_y,
                ..
            } => {
                if *count_x == 0 || *count_y == 0 {
                    return Err(String::from(
                        "a pattern needs at least one copy in each direction",
                    ));
                }
                let total = u64::from(*count_x) * u64::from(*count_y);
                if total < 2 {
                    return Err(String::from("a pattern needs more than one copy"));
                }
                if total > 500 {
                    return Err(format!("{total} copies is too many; the most is 500"));
                }
                for (count, spacing, axis) in [(count_x, spacing_x, "X"), (count_y, spacing_y, "Y")]
                {
                    if *count > 1 && !(spacing.is_finite() && spacing.abs() > 1e-9) {
                        return Err(format!(
                            "the {axis} spacing must be a non-zero number, not {spacing}"
                        ));
                    }
                }
                Ok(())
            }
            Self::CircularPattern {
                count,
                angle,
                center,
                axis,
                ..
            } => {
                if center.is_some() && axis.is_some() {
                    return Err(String::from(
                        "give a centre point or a work axis to turn about, not both",
                    ));
                }
                if *count < 2 {
                    return Err(String::from("a circular pattern needs at least 2 copies"));
                }
                if *count > 500 {
                    return Err(format!("{count} copies is too many; the most is 500"));
                }
                if !(angle.is_finite() && *angle > 0.0 && *angle <= 360.0) {
                    return Err(format!(
                        "the pattern angle must be more than 0° and at most 360°, not {angle}"
                    ));
                }
                Ok(())
            }
            // The plane is an enum: nothing else to check.
            Self::Mirror { .. } => Ok(()),
            Self::Shell {
                faces, thickness, ..
            } => {
                if !(thickness.is_finite() && *thickness > 0.0) {
                    return Err(format!(
                        "the wall thickness must be more than zero, not {thickness}"
                    ));
                }
                if faces.is_empty() {
                    return Err(String::from("pick at least one face to leave open"));
                }
                if faces
                    .iter()
                    .any(|t| t.is_empty() || t.len() > 200 || t.chars().any(char::is_control))
                {
                    return Err(String::from("a face is named by a damaged face name"));
                }
                Ok(())
            }
            Self::PressPull { face, distance, .. } => {
                if !(distance.is_finite() && distance.abs() >= 0.001) {
                    return Err(format!(
                        "the distance must be at least 0.001 mm either way, not {distance}"
                    ));
                }
                if face.is_empty() || face.len() > 200 || face.chars().any(char::is_control) {
                    return Err(String::from("a face is named by a damaged face name"));
                }
                Ok(())
            }
            Self::Rib { thickness, .. } => {
                if !(thickness.is_finite() && *thickness >= 0.01) {
                    return Err(format!(
                        "a rib's thickness must be at least 0.01 mm, not {thickness}"
                    ));
                }
                Ok(())
            }
            Self::Draft {
                faces,
                neutral,
                angle,
                ..
            } => {
                if faces.is_empty() {
                    return Err(String::from("pick at least one face to draft"));
                }
                if faces
                    .iter()
                    .chain([neutral])
                    .any(|t| t.is_empty() || t.len() > 200 || t.chars().any(char::is_control))
                {
                    return Err(String::from("a face is named by a damaged face name"));
                }
                if !(angle.is_finite() && angle.abs() >= 0.01 && angle.abs() <= 45.0) {
                    return Err(format!(
                        "a draft angle is from 0.01 to 45 degrees either way, not {angle}"
                    ));
                }
                Ok(())
            }
            Self::DeleteFaces { faces, .. } => {
                if faces.is_empty() {
                    return Err(String::from("pick at least one face to delete"));
                }
                if faces
                    .iter()
                    .any(|t| t.is_empty() || t.len() > 200 || t.chars().any(char::is_control))
                {
                    return Err(String::from("a face is named by a damaged face name"));
                }
                Ok(())
            }
            Self::Chamfer {
                edges,
                distance: size,
                ..
            }
            | Self::Fillet {
                edges,
                radius: size,
                ..
            } => {
                let what = if matches!(self, Self::Chamfer { .. }) {
                    "chamfer distance"
                } else {
                    "fillet radius"
                };
                if !(size.is_finite() && *size > 0.0) {
                    return Err(format!("the {what} must be more than zero, not {size}"));
                }
                if edges.is_empty() {
                    return Err(String::from("pick at least one edge or face"));
                }
                let bad =
                    |t: &String| t.is_empty() || t.len() > 200 || t.chars().any(char::is_control);
                if edges.iter().any(|e| match e {
                    EdgeTarget::Face(f) => bad(f),
                    EdgeTarget::Between(a, b) => bad(a) || bad(b),
                }) {
                    return Err(String::from("an edge is named by a damaged face name"));
                }
                Ok(())
            }
        }
    }
}

/// A feature in the timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FeatureEntry {
    /// Its id.
    pub id: FeatureId,
    /// The feature.
    pub feature: Feature,
    /// Switched off: the part is built without it (decision 0028).
    #[serde(default, skip_serializing_if = "is_false")]
    pub suppressed: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes fields by reference
pub(super) const fn is_false(value: &bool) -> bool {
    !*value
}

/// The planes a mirror can reflect in (decision 0023). Each passes through
/// the origin of the source's sketch (`sketch_*`) or of the model
/// (`model_*`), with the normal along the named axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MirrorPlane {
    /// Normal along the sketch's X axis: x becomes -x.
    SketchX,
    /// Normal along the sketch's Y axis: y becomes -y.
    SketchY,
    /// The sketch plane itself.
    SketchZ,
    /// The model's YZ plane.
    ModelX,
    /// The model's XZ plane.
    ModelY,
    /// The model's XY plane.
    ModelZ,
}

impl MirrorPlane {
    /// The plane named `text` (`sketch_x`, ..., `model_z`).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "sketch_x" => Self::SketchX,
            "sketch_y" => Self::SketchY,
            "sketch_z" => Self::SketchZ,
            "model_x" => Self::ModelX,
            "model_y" => Self::ModelY,
            "model_z" => Self::ModelZ,
            _ => return None,
        })
    }
}
