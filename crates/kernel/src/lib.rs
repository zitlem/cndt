// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 1 boundary to the B-rep geometry kernel.
//!
//! This is the only crate allowed to use OpenCascade. Every other crate uses
//! the [`Kernel`] trait and the types defined here, so the kernel can be
//! replaced later (decision 0007, architecture rule 3). No OpenCascade type
//! appears in this crate's public API.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cndt_geom::{BoundingBox, Point3, TriangleMesh};
use serde::Serialize;

/// Topology counts and size of an imported shape.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImportSummary {
    /// Number of distinct solids.
    pub solids: u32,
    /// Number of distinct shells.
    pub shells: u32,
    /// Number of distinct faces.
    pub faces: u32,
    /// Number of distinct edges.
    pub edges: u32,
    /// Number of distinct vertices.
    pub vertices: u32,
    /// Axis-aligned bounds, or `None` for an empty shape.
    pub bounds: Option<BoundingBox>,
}

/// Why a kernel operation failed. Every variant carries a readable cause
/// (architecture rule 14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KernelError {
    /// The file could not be read.
    Unreadable {
        /// The file that was requested.
        path: PathBuf,
        /// What went wrong, in words a user can act on.
        reason: String,
    },
    /// The file was read but contained no geometry.
    Empty {
        /// The file that was requested.
        path: PathBuf,
    },
    /// The kernel failed while working on valid input.
    Internal(String),
    /// A modelling operation could not make a valid solid. Says why, in
    /// words a user can act on.
    Modelling(String),
}

impl fmt::Display for KernelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unreadable { path, reason } => {
                write!(f, "cannot read {}: {reason}", path.display())
            }
            Self::Empty { path } => write!(f, "{} contains no geometry", path.display()),
            Self::Internal(reason) => write!(f, "geometry kernel error: {reason}"),
            Self::Modelling(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for KernelError {}

/// What makes a surface body, or a solid from surface bodies (decision 0078).
#[derive(Debug)]
pub enum SurfaceShape<'a> {
    /// A chain or outline swept by a vector.
    Extrude {
        /// In running order.
        curves: Vec<Curve>,
        /// The curves' plane.
        normal: [f64; 3],
        /// How far and which way.
        by: [f64; 3],
    },
    /// A chain or outline turned about an axis.
    Revolve {
        /// In running order.
        curves: Vec<Curve>,
        /// The curves' plane.
        normal: [f64; 3],
        /// A point of the axis.
        origin: Point3,
        /// Its direction.
        axis: [f64; 3],
        /// Degrees, more than 0 up to 360.
        angle: f64,
    },
    /// A skin through chains or outlines, each with its plane's normal.
    Loft(Vec<(Vec<Curve>, [f64; 3])>),
    /// The flat face that loops bound: the outline, then openings.
    Patch {
        /// Closed loops.
        loops: Vec<Vec<Curve>>,
        /// Their plane.
        normal: [f64; 3],
    },
    /// Surfaces sewn along the edges they share; a solid if nothing is open.
    Stitch(Vec<&'a Body>),
    /// A surface cut by an outline swept along its normal both ways.
    Trim {
        /// The surface.
        body: &'a Body,
        /// The outline, then openings.
        loops: Vec<Vec<Curve>>,
        /// Their plane.
        normal: [f64; 3],
        /// Keep what is inside the outline rather than outside.
        keep_inside: bool,
    },
    /// A surface given a thickness, towards the side of its normal when
    /// positive.
    Thicken {
        /// The surface.
        body: &'a Body,
        /// Millimetres.
        thickness: f64,
    },
}

/// The operations CNDT needs from a geometry kernel.
pub trait Kernel: fmt::Debug + Send + Sync {
    /// The kernel's name and version, such as `OpenCascade 7.9.3`.
    fn description(&self) -> String;

    /// Imports a STEP file and summarises its topology and size.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError`] if the file cannot be read, holds no geometry,
    /// or the kernel fails while processing it.
    fn import_step(&self, path: &Path) -> Result<ImportSummary, KernelError>;

    /// Triangulates a STEP file for display. `deflection` is the largest
    /// allowed distance, in millimetres, between triangles and the surface.
    ///
    /// # Errors
    ///
    /// Returns [`KernelError`] if the file cannot be read, holds no geometry,
    /// or cannot be triangulated.
    fn mesh_step(&self, path: &Path, deflection: f64) -> Result<TriangleMesh, KernelError>;

    /// Sweeps a planar region along `normal` by `distance` millimetres
    /// (negative sweeps backwards). The first loop is the outer boundary, the
    /// rest are holes; loops may run either way round, but each must be in
    /// order, every curve starting where the last ended.
    ///
    /// History sources: curve `i`, counting through all loops, for the side
    /// face it swept; `n` for the start cap and `n + 1` for the end cap.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] when the profile or sweep is not valid.
    fn extrude(
        &self,
        loops: &[Vec<Curve>],
        normal: [f64; 3],
        distance: f64,
    ) -> Result<Made, KernelError>;

    /// Sweeps a planar region (loops as for [`Kernel::extrude`]) along a
    /// path of curves in running order.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] when no valid solid results.
    fn sweep(
        &self,
        loops: &[Vec<Curve>],
        normal: [f64; 3],
        path: &[Curve],
        path_normal: [f64; 3],
    ) -> Result<Made, KernelError>;

    /// Makes a surface body, saying whether the result is a solid.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] when nothing valid results.
    fn surface(&self, shape: SurfaceShape<'_>) -> Result<(Body, bool), KernelError>;

    /// Lofts a solid through planar sections, one closed loop each with its
    /// plane's normal, in order. The history numbers the first section's
    /// curves, then the first and last caps.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] when no valid solid results.
    fn loft(&self, sections: &[(Vec<Curve>, [f64; 3])]) -> Result<Made, KernelError>;

    /// Revolves a planar region about an axis in its plane, through `angle`
    /// degrees (more than 0 up to 360). Loops are as for
    /// [`Kernel::extrude`]; the region may touch the axis but not cross it.
    /// Arcs stay exact: a revolved arc is a true torus, sphere or cone.
    ///
    /// History sources: curve `i`, counting through all loops, for the face
    /// it swept (a curve on the axis sweeps none); for a partial turn `n`
    /// for the start cap and `n + 1` for the end cap.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] when the profile or the turn is not valid.
    fn revolve_profile(
        &self,
        loops: &[Vec<Curve>],
        normal: [f64; 3],
        axis_origin: Point3,
        axis_dir: [f64; 3],
        angle: f64,
    ) -> Result<Made, KernelError>;

    /// Revolves a closed polygon a full turn about an axis. The polygon lies
    /// in a plane through the axis and may touch it along an edge.
    ///
    /// History sources: edge `i`, from point `i` to the next, for the face it
    /// swept; edges on the axis sweep none.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] when the profile is not valid.
    fn revolve(
        &self,
        points: &[Point3],
        axis_origin: Point3,
        axis_dir: [f64; 3],
    ) -> Result<Made, KernelError>;

    /// For every edge of a body: the two faces it joins (face numbers as in
    /// the history; a seam lists its one face twice). Edge numbers are the
    /// positions in this list.
    ///
    /// # Errors
    ///
    /// [`KernelError::Internal`] if the kernel fails.
    fn edges(&self, body: &Body) -> Result<Vec<(u32, u32)>, KernelError>;

    /// Every edge of a body as a polyline (x, y, z per point) within
    /// `deflection` of the curve, in the order [`Kernel::edges`] uses.
    ///
    /// # Errors
    ///
    /// [`KernelError::Internal`] if the kernel fails.
    fn edge_polylines(&self, body: &Body, deflection: f64) -> Result<Vec<Vec<f32>>, KernelError>;

    /// The outer boundary of flat face `face` (parallel to XY), offset by
    /// `distance`: outwards when positive, inwards when negative, the
    /// boundary itself at 0. Lines and arcs in running order.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the offset is not one closed loop
    /// (inwards: the outline has vanished or split).
    fn face_outline(
        &self,
        body: &Body,
        face: u32,
        distance: f64,
    ) -> Result<Vec<OutlineSegment>, KernelError>;

    /// The outline of the body cut through at height `z` by a plane parallel
    /// to XY: the section's outer loop, offset outwards by `distance`. Lines
    /// and arcs in running order. Unlike a face's outline, this is the true
    /// wall whatever chamfers or fillets do at the faces above and below.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if there is no closed outline at `z`, or it
    /// cannot be offset into one loop.
    fn section_outline(
        &self,
        body: &Body,
        z: f64,
        distance: f64,
    ) -> Result<Vec<OutlineSegment>, KernelError>;

    /// Where a line along Z through each `(x, y)` first meets the solid:
    /// coming down from above when `from_above`, else up from below. `None`
    /// where the line misses. Exact, from the B-rep, so simulation can
    /// compare stock with the part without tessellation error.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] for an empty body; a kernel error.
    fn heights(
        &self,
        body: &Body,
        points: &[[f64; 2]],
        from_above: bool,
    ) -> Result<Vec<Option<f64>>, KernelError>;

    /// Every closed loop where the plane at height `z` cuts the body: its
    /// true walls there, outside and holes, in model coordinates.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if nothing closed is there.
    fn section_loops(&self, body: &Body, z: f64) -> Result<Vec<Vec<OutlineSegment>>, KernelError>;

    /// Writes the body to a STEP file, in millimetres.
    ///
    /// # Errors
    ///
    /// A kernel error if the file cannot be written.
    fn write_step(&self, body: &Body, path: &Path) -> Result<(), KernelError>;

    /// Reads STEP or IGES data held in memory as one solid, in millimetres.
    /// Several solids are fused into one; closed surface shells are made
    /// solid. Face numbers are the same for the same data on every run.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] when the data is not in that format or
    /// holds no valid closed solid, saying which.
    fn read_solid(&self, data: &[u8], format: SolidFormat) -> Result<Body, KernelError>;

    /// Every boundary loop of flat face `face` (parallel to XY), offset with
    /// the face by `distance`: positive grows the face, so the outer loop
    /// moves outwards and holes shrink.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the offset fails.
    fn face_loops(
        &self,
        body: &Body,
        face: u32,
        distance: f64,
    ) -> Result<Vec<Vec<OutlineSegment>>, KernelError>;

    /// Chamfers or fillets edges of a body.
    ///
    /// History sources: input face `i` is `i`; the face made from the `k`-th
    /// listed edge is `faces + k`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] with a reason, such as a blend too large
    /// for the faces around it.
    fn blend(&self, body: &Body, edges: &[u32], blend: Blend) -> Result<Made, KernelError>;

    /// Hollows a body inward to a wall of `thickness` millimetres, leaving
    /// the faces in `open_faces` open.
    ///
    /// History sources: input face `i` is `i`; the inner wall made from face
    /// `i` is `faces + i`; the rim closing the wall at open face `i` is
    /// `2 * faces + i`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] with a reason, such as a wall too thick
    /// for the part.
    fn shell(&self, body: &Body, open_faces: &[u32], thickness: f64) -> Result<Made, KernelError>;

    /// The prism a flat face sweeps along its outward normal by `distance`
    /// (into the part when negative). History source 0 is the far face;
    /// `1 + n` is the side swept from the edge shared with face `n`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the face is not flat.
    fn face_prism(&self, body: &Body, face: u32, distance: f64) -> Result<Made, KernelError>;

    /// The solid of `body` with `point` inside it, or `None` when no solid
    /// holds it. History source `i` is input face `i`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the body cannot be examined.
    fn solid_at(&self, body: &Body, point: Point3) -> Result<Option<Made>, KernelError>;

    /// The axis and radius of round face `face`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the face is not a cylinder.
    fn face_cylinder(&self, body: &Body, face: u32) -> Result<Cylinder, KernelError>;

    /// The body's edges seen from `toward` (the direction from the part to
    /// the viewer) with `right` to the right, hidden ones apart.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the view cannot be computed.
    fn hidden_lines(
        &self,
        body: &Body,
        toward: [f64; 3],
        right: [f64; 3],
    ) -> Result<HiddenLines, KernelError>;

    /// Slopes faces by `angle` radians about where they meet the neutral
    /// plane through `point` with unit normal `pull`; a positive angle takes
    /// material away on the side `pull` points to. History source `i` is
    /// input face `i`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the faces cannot be drafted.
    fn draft(
        &self,
        body: &Body,
        faces: &[u32],
        point: Point3,
        pull: [f64; 3],
        angle: f64,
    ) -> Result<Made, KernelError>;

    /// Removes faces and extends their neighbours to close the gap. History
    /// source `i` is input face `i`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the neighbours cannot close it.
    fn delete_faces(&self, body: &Body, faces: &[u32]) -> Result<Made, KernelError>;

    /// A copy of a body moved by `offset` millimetres. Its faces are
    /// numbered as the original's.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the copy cannot be made.
    fn translate(&self, body: &Body, offset: [f64; 3]) -> Result<Body, KernelError>;

    /// A copy of a body turned about the origin by a rotation matrix, given
    /// by rows. Its faces are numbered as the original's.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the copy cannot be made.
    fn rotate(&self, body: &Body, rows: [[f64; 3]; 3]) -> Result<Body, KernelError>;

    /// A mirror image of a body in the plane through `point` with the unit
    /// normal `normal`. Its faces are numbered as the original's.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the copy cannot be made.
    fn mirror(&self, body: &Body, point: [f64; 3], normal: [f64; 3]) -> Result<Body, KernelError>;

    /// Fuses or cuts two bodies.
    ///
    /// History sources: face `i` of `a` is `i`; face `j` of `b` is
    /// `a.faces + j`.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`], for example when a cut removes everything.
    fn boolean(&self, a: &Body, b: &Body, op: BooleanOp) -> Result<Made, KernelError>;

    /// Volume, bounds and face count of a body.
    ///
    /// # Errors
    ///
    /// [`KernelError::Internal`] if the kernel fails.
    fn properties(&self, body: &Body) -> Result<BodyProperties, KernelError>;

    /// Triangulates a body for display. Face numbers match the history.
    ///
    /// # Errors
    ///
    /// [`KernelError::Internal`] if triangulation fails.
    fn mesh(&self, body: &Body, deflection: f64) -> Result<TriangleMesh, KernelError>;

    /// A point on flat face `face` of a body (numbered as in the history)
    /// and its outward unit normal.
    ///
    /// # Errors
    ///
    /// [`KernelError::Modelling`] if the face is not flat.
    fn face_plane(&self, body: &Body, face: u32) -> Result<(Point3, [f64; 3]), KernelError>;
}

/// A profile curve in model coordinates, millimetres.
#[derive(Debug, Clone, PartialEq)]
pub enum Curve {
    /// A straight line.
    Line {
        /// Start.
        start: Point3,
        /// End.
        end: Point3,
    },
    /// An arc, counter-clockwise about the extrusion normal.
    Arc {
        /// Centre.
        center: Point3,
        /// Start; sets the radius.
        start: Point3,
        /// End.
        end: Point3,
    },
    /// A full circle in the plane normal to the extrusion.
    Circle {
        /// Centre.
        center: Point3,
        /// Radius.
        radius: f64,
    },
    /// A full ellipse in the plane normal to the extrusion.
    Ellipse {
        /// Centre.
        center: Point3,
        /// The end of one semi-axis.
        major: Point3,
        /// The length of the other, square to it.
        minor: f64,
    },
    /// A smooth curve through three or more points (a cubic B-spline fitted
    /// through them). If `closed` it runs from the last point back to the
    /// first, which is not repeated.
    Spline {
        /// The points it passes through, in order.
        points: Vec<Point3>,
        /// Whether it closes on itself.
        closed: bool,
    },
}

/// A round face: a point on its axis, the axis and the radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cylinder {
    /// A point on the axis.
    pub point: Point3,
    /// The unit direction of the axis.
    pub axis: [f64; 3],
    /// Millimetres.
    pub radius: f64,
}

/// A part's edges flattened into one view: each line as its points, right
/// and up from the view's origin in millimetres.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct HiddenLines {
    /// Edges in view.
    pub visible: Vec<Vec<[f64; 2]>>,
    /// Edges behind the part.
    pub hidden: Vec<Vec<[f64; 2]>>,
}

/// What a blend does to an edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Blend {
    /// Bevels it, the same distance back on both faces (a 45° chamfer).
    Chamfer(f64),
    /// Rounds it to a radius.
    Fillet(f64),
}

/// One piece of an outline, in model coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum OutlineSegment {
    /// A straight line.
    Line {
        /// Start.
        start: Point3,
        /// End.
        end: Point3,
    },
    /// A circular arc.
    Arc {
        /// Start.
        start: Point3,
        /// End.
        end: Point3,
        /// Centre.
        center: Point3,
        /// Counter-clockwise about +Z.
        ccw: bool,
    },
}

/// How a boolean combines two bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BooleanOp {
    /// Union.
    Fuse,
    /// The first minus the second.
    Cut,
    /// What the two share.
    Common,
}

/// A file format solids are exchanged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SolidFormat {
    /// STEP, ISO 10303-21.
    Step,
    /// IGES 5.3.
    Iges,
}

/// How many imported solids [`OpenCascade::read_solid`] keeps.
const IMPORT_CACHE: usize = 4;

/// Recently imported solids: `((format, length, hash), (data, body))`,
/// oldest first.
type ImportCache = Vec<((SolidFormat, usize, u64), (Vec<u8>, Body))>;

static IMPORTED: std::sync::Mutex<ImportCache> = std::sync::Mutex::new(Vec::new());

/// 64-bit FNV-1a: a quick key for the cache, checked by a full compare.
fn fnv1a(data: &[u8]) -> u64 {
    data.iter().fold(0xcbf2_9ce4_8422_2325, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// A solid body held by the kernel. Cheap to clone; the geometry is shared.
#[derive(Debug, Clone)]
pub struct Body(Arc<cndt_occt_sys::Shape>);

/// The result of a modelling operation.
#[derive(Debug, Clone)]
pub struct Made {
    /// The new body.
    pub body: Body,
    /// `(source, face)` pairs: which result face each source became. What a
    /// source is depends on the operation.
    pub history: Vec<(u32, u32)>,
}

/// Size and topology of a body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BodyProperties {
    /// Cubic millimetres.
    pub volume: f64,
    /// Bounding box.
    pub bounds: BoundingBox,
    /// Number of faces.
    pub faces: u32,
    /// Number of separate solids.
    pub solids: u32,
}

fn xyz(p: Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

fn modelling(error: cndt_occt_sys::OcctError) -> KernelError {
    match error {
        cndt_occt_sys::OcctError::ModelFailed(reason) => KernelError::Modelling(reason),
        other => KernelError::Internal(other.to_string()),
    }
}

fn made(made: cndt_occt_sys::Made) -> Made {
    Made {
        body: Body(Arc::new(made.shape)),
        history: made.history,
    }
}

/// The OpenCascade implementation of [`Kernel`].
#[derive(Debug, Default, Clone, Copy)]
pub struct OpenCascade;

/// The profile loops in the bridge's own curve type.
fn occt_loops(loops: &[Vec<Curve>]) -> Vec<Vec<cndt_occt_sys::Curve>> {
    use cndt_occt_sys::Curve as C;
    loops
        .iter()
        .map(|curves| {
            curves
                .iter()
                .map(|c| match c.clone() {
                    Curve::Spline { points, closed } => C::Spline {
                        points: points.into_iter().map(xyz).collect(),
                        closed,
                    },
                    Curve::Line { start, end } => C::Line {
                        start: xyz(start),
                        end: xyz(end),
                    },
                    Curve::Arc { center, start, end } => C::Arc {
                        center: xyz(center),
                        start: xyz(start),
                        end: xyz(end),
                    },
                    Curve::Circle { center, radius } => C::Circle {
                        center: xyz(center),
                        radius,
                    },
                    Curve::Ellipse {
                        center,
                        major,
                        minor,
                    } => C::Ellipse {
                        center: xyz(center),
                        major: xyz(major),
                        minor,
                    },
                })
                .collect()
        })
        .collect()
}

impl Kernel for OpenCascade {
    fn description(&self) -> String {
        format!("OpenCascade {}", cndt_occt_sys::version())
    }

    fn import_step(&self, path: &Path) -> Result<ImportSummary, KernelError> {
        let summary = cndt_occt_sys::read_step(path).map_err(|error| kernel_error(path, error))?;

        Ok(ImportSummary {
            solids: summary.solids,
            shells: summary.shells,
            faces: summary.faces,
            edges: summary.edges,
            vertices: summary.vertices,
            bounds: summary.bounds.map(|(min, max)| BoundingBox {
                min: Point3::new(min[0], min[1], min[2]),
                max: Point3::new(max[0], max[1], max[2]),
            }),
        })
    }

    fn mesh_step(&self, path: &Path, deflection: f64) -> Result<TriangleMesh, KernelError> {
        let mesh = cndt_occt_sys::mesh_step(path, deflection)
            .map_err(|error| kernel_error(path, error))?;
        Ok(TriangleMesh {
            positions: mesh.positions,
            indices: mesh.indices,
            triangle_faces: mesh.triangle_faces,
            face_count: mesh.face_count,
        })
    }

    fn extrude(
        &self,
        loops: &[Vec<Curve>],
        normal: [f64; 3],
        distance: f64,
    ) -> Result<Made, KernelError> {
        cndt_occt_sys::extrude(&occt_loops(loops), normal, distance)
            .map(made)
            .map_err(modelling)
    }

    fn sweep(
        &self,
        loops: &[Vec<Curve>],
        normal: [f64; 3],
        path: &[Curve],
        path_normal: [f64; 3],
    ) -> Result<Made, KernelError> {
        let along: Vec<_> = occt_loops(&[path.to_vec()]).into_iter().flatten().collect();
        cndt_occt_sys::sweep(&occt_loops(loops), normal, &along, path_normal)
            .map(made)
            .map_err(modelling)
    }

    fn surface(&self, shape: SurfaceShape<'_>) -> Result<(Body, bool), KernelError> {
        let one = |curves: &[Curve]| -> Vec<_> {
            occt_loops(std::slice::from_ref(&curves.to_vec()))
                .into_iter()
                .flatten()
                .collect()
        };
        let mut v = [0.0; 7];
        let (mut loops, mut normals, mut bodies) = (Vec::new(), Vec::new(), Vec::new());
        let kind = match &shape {
            SurfaceShape::Extrude { curves, normal, by } => {
                loops.push(one(curves));
                normals.push(*normal);
                v[..3].copy_from_slice(by);
                0
            }
            SurfaceShape::Revolve {
                curves,
                normal,
                origin,
                axis,
                angle,
            } => {
                loops.push(one(curves));
                normals.push(*normal);
                v = [
                    origin.x, origin.y, origin.z, axis[0], axis[1], axis[2], *angle,
                ];
                1
            }
            SurfaceShape::Loft(sections) => {
                for (curves, normal) in sections {
                    loops.push(one(curves));
                    normals.push(*normal);
                }
                2
            }
            SurfaceShape::Patch {
                loops: given,
                normal,
            } => {
                loops = occt_loops(given);
                normals.push(*normal);
                3
            }
            SurfaceShape::Stitch(given) => {
                for body in given {
                    bodies.push(&*body.0);
                }
                4
            }
            SurfaceShape::Trim {
                body,
                loops: given,
                normal,
                keep_inside,
            } => {
                loops = occt_loops(given);
                normals.push(*normal);
                bodies.push(&*body.0);
                // Far enough either side of the outline for any part.
                v[0] = 100_000.0;
                v[1] = if *keep_inside { 1.0 } else { 0.0 };
                5
            }
            SurfaceShape::Thicken { body, thickness } => {
                bodies.push(&*body.0);
                v[0] = *thickness;
                6
            }
        };
        let (made, solid) =
            cndt_occt_sys::surface(kind, &loops, &normals, v, &bodies).map_err(modelling)?;
        Ok((Body(Arc::new(made)), solid))
    }

    fn loft(&self, sections: &[(Vec<Curve>, [f64; 3])]) -> Result<Made, KernelError> {
        let sections: Vec<_> = sections
            .iter()
            .map(|(curves, normal)| {
                let one = occt_loops(std::slice::from_ref(curves));
                (one.into_iter().flatten().collect(), *normal)
            })
            .collect();
        cndt_occt_sys::loft(&sections).map(made).map_err(modelling)
    }

    fn revolve_profile(
        &self,
        loops: &[Vec<Curve>],
        normal: [f64; 3],
        axis_origin: Point3,
        axis_dir: [f64; 3],
        angle: f64,
    ) -> Result<Made, KernelError> {
        cndt_occt_sys::revolve_profile(
            &occt_loops(loops),
            normal,
            xyz(axis_origin),
            axis_dir,
            angle,
        )
        .map(made)
        .map_err(modelling)
    }

    fn revolve(
        &self,
        points: &[Point3],
        axis_origin: Point3,
        axis_dir: [f64; 3],
    ) -> Result<Made, KernelError> {
        let points: Vec<[f64; 3]> = points.iter().copied().map(xyz).collect();
        cndt_occt_sys::revolve(&points, xyz(axis_origin), axis_dir)
            .map(made)
            .map_err(modelling)
    }

    fn translate(&self, body: &Body, offset: [f64; 3]) -> Result<Body, KernelError> {
        cndt_occt_sys::translate(&body.0, offset)
            .map(|s| Body(Arc::new(s)))
            .map_err(modelling)
    }

    fn rotate(&self, body: &Body, rows: [[f64; 3]; 3]) -> Result<Body, KernelError> {
        cndt_occt_sys::rotate(&body.0, rows)
            .map(|s| Body(Arc::new(s)))
            .map_err(modelling)
    }

    fn mirror(&self, body: &Body, point: [f64; 3], normal: [f64; 3]) -> Result<Body, KernelError> {
        cndt_occt_sys::mirror(&body.0, point, normal)
            .map(|s| Body(Arc::new(s)))
            .map_err(modelling)
    }

    fn edge_polylines(&self, body: &Body, deflection: f64) -> Result<Vec<Vec<f32>>, KernelError> {
        cndt_occt_sys::edge_polylines(&body.0, deflection).map_err(modelling)
    }

    fn face_outline(
        &self,
        body: &Body,
        face: u32,
        distance: f64,
    ) -> Result<Vec<OutlineSegment>, KernelError> {
        Ok(outline_segments(
            cndt_occt_sys::face_outline(&body.0, face, distance).map_err(modelling)?,
        ))
    }

    fn section_outline(
        &self,
        body: &Body,
        z: f64,
        distance: f64,
    ) -> Result<Vec<OutlineSegment>, KernelError> {
        Ok(outline_segments(
            cndt_occt_sys::section_outline(&body.0, z, distance).map_err(modelling)?,
        ))
    }

    fn heights(
        &self,
        body: &Body,
        points: &[[f64; 2]],
        from_above: bool,
    ) -> Result<Vec<Option<f64>>, KernelError> {
        cndt_occt_sys::heights(&body.0, points, from_above).map_err(modelling)
    }

    fn section_loops(&self, body: &Body, z: f64) -> Result<Vec<Vec<OutlineSegment>>, KernelError> {
        Ok(cndt_occt_sys::section_loops(&body.0, z)
            .map_err(modelling)?
            .into_iter()
            .map(outline_segments)
            .collect())
    }

    fn write_step(&self, body: &Body, path: &Path) -> Result<(), KernelError> {
        cndt_occt_sys::write_step(&body.0, path).map_err(modelling)
    }

    fn read_solid(&self, data: &[u8], format: SolidFormat) -> Result<Body, KernelError> {
        // Every rebuild reads the imported file again, and a large one takes
        // seconds, so the last few are kept. The key is the whole content,
        // compared in full, so a hit is always the same data.
        let key = (format, data.len(), fnv1a(data));
        if let Ok(cache) = IMPORTED.lock()
            && let Some((_, (_, body))) = cache
                .iter()
                .find(|(k, (bytes, _))| *k == key && bytes.as_slice() == data)
        {
            return Ok(body.clone());
        }
        let body = Body(Arc::new(
            cndt_occt_sys::read_solid(
                data,
                match format {
                    SolidFormat::Step => cndt_occt_sys::Exchange::Step,
                    SolidFormat::Iges => cndt_occt_sys::Exchange::Iges,
                },
            )
            .map_err(|error| match error {
                cndt_occt_sys::OcctError::ModelFailed(reason)
                | cndt_occt_sys::OcctError::Kernel(reason) => KernelError::Modelling(reason),
                other => KernelError::Modelling(other.to_string()),
            })?,
        ));
        if let Ok(mut cache) = IMPORTED.lock() {
            if cache.len() >= IMPORT_CACHE {
                cache.remove(0);
            }
            cache.push((key, (data.to_vec(), body.clone())));
        }
        Ok(body)
    }
    fn face_loops(
        &self,
        body: &Body,
        face: u32,
        distance: f64,
    ) -> Result<Vec<Vec<OutlineSegment>>, KernelError> {
        let p = |a: [f64; 3]| Point3::new(a[0], a[1], a[2]);
        Ok(cndt_occt_sys::face_loops(&body.0, face, distance)
            .map_err(modelling)?
            .into_iter()
            .map(|l| {
                l.into_iter()
                    .map(|s| match s {
                        cndt_occt_sys::Segment::Line { start, end } => OutlineSegment::Line {
                            start: p(start),
                            end: p(end),
                        },
                        cndt_occt_sys::Segment::Arc {
                            start,
                            end,
                            center,
                            ccw,
                        } => OutlineSegment::Arc {
                            start: p(start),
                            end: p(end),
                            center: p(center),
                            ccw,
                        },
                    })
                    .collect()
            })
            .collect())
    }

    fn edges(&self, body: &Body) -> Result<Vec<(u32, u32)>, KernelError> {
        cndt_occt_sys::edges(&body.0).map_err(modelling)
    }

    fn blend(&self, body: &Body, edges: &[u32], blend: Blend) -> Result<Made, KernelError> {
        let blend = match blend {
            Blend::Chamfer(d) => cndt_occt_sys::Blend::Chamfer(d),
            Blend::Fillet(r) => cndt_occt_sys::Blend::Fillet(r),
        };
        cndt_occt_sys::blend(&body.0, edges, blend)
            .map(made)
            .map_err(modelling)
    }

    fn shell(&self, body: &Body, open_faces: &[u32], thickness: f64) -> Result<Made, KernelError> {
        cndt_occt_sys::shell(&body.0, open_faces, thickness)
            .map(made)
            .map_err(modelling)
    }

    fn face_prism(&self, body: &Body, face: u32, distance: f64) -> Result<Made, KernelError> {
        cndt_occt_sys::face_prism(&body.0, face, distance)
            .map(made)
            .map_err(modelling)
    }

    fn face_cylinder(&self, body: &Body, face: u32) -> Result<Cylinder, KernelError> {
        let v = cndt_occt_sys::face_cylinder(&body.0, face).map_err(modelling)?;
        Ok(Cylinder {
            point: Point3::new(v[0], v[1], v[2]),
            axis: [v[3], v[4], v[5]],
            radius: v[6],
        })
    }

    fn hidden_lines(
        &self,
        body: &Body,
        toward: [f64; 3],
        right: [f64; 3],
    ) -> Result<HiddenLines, KernelError> {
        let flat = |lines: Vec<Vec<f32>>| {
            lines
                .into_iter()
                .map(|line| {
                    line.chunks(3)
                        .filter_map(|p| Some([f64::from(*p.first()?), f64::from(*p.get(1)?)]))
                        .collect()
                })
                .collect()
        };
        let (visible, hidden) =
            cndt_occt_sys::hidden_lines(&body.0, toward, right, 0.01).map_err(modelling)?;
        Ok(HiddenLines {
            visible: flat(visible),
            hidden: flat(hidden),
        })
    }

    fn solid_at(&self, body: &Body, point: Point3) -> Result<Option<Made>, KernelError> {
        match cndt_occt_sys::solid_at(&body.0, xyz(point)) {
            Ok(found) => Ok(Some(made(found))),
            Err(e) if e.to_string().contains("no solid there") => Ok(None),
            Err(e) => Err(modelling(e)),
        }
    }

    fn draft(
        &self,
        body: &Body,
        faces: &[u32],
        point: Point3,
        pull: [f64; 3],
        angle: f64,
    ) -> Result<Made, KernelError> {
        cndt_occt_sys::draft(&body.0, faces, xyz(point), pull, angle)
            .map(made)
            .map_err(modelling)
    }

    fn delete_faces(&self, body: &Body, faces: &[u32]) -> Result<Made, KernelError> {
        cndt_occt_sys::defeature(&body.0, faces)
            .map(made)
            .map_err(modelling)
    }

    fn boolean(&self, a: &Body, b: &Body, op: BooleanOp) -> Result<Made, KernelError> {
        let op = match op {
            BooleanOp::Fuse => cndt_occt_sys::BooleanOp::Fuse,
            BooleanOp::Cut => cndt_occt_sys::BooleanOp::Cut,
            BooleanOp::Common => cndt_occt_sys::BooleanOp::Common,
        };
        cndt_occt_sys::boolean(&a.0, &b.0, op)
            .map(made)
            .map_err(modelling)
    }

    fn properties(&self, body: &Body) -> Result<BodyProperties, KernelError> {
        let p = cndt_occt_sys::properties(&body.0).map_err(modelling)?;
        Ok(BodyProperties {
            volume: p.volume,
            bounds: BoundingBox {
                min: Point3::new(p.min[0], p.min[1], p.min[2]),
                max: Point3::new(p.max[0], p.max[1], p.max[2]),
            },
            faces: p.faces,
            solids: p.solids,
        })
    }

    fn face_plane(&self, body: &Body, face: u32) -> Result<(Point3, [f64; 3]), KernelError> {
        let (p, n) = cndt_occt_sys::face_plane(&body.0, face).map_err(modelling)?;
        Ok((Point3::new(p[0], p[1], p[2]), n))
    }

    fn mesh(&self, body: &Body, deflection: f64) -> Result<TriangleMesh, KernelError> {
        let mesh = cndt_occt_sys::mesh(&body.0, deflection).map_err(modelling)?;
        Ok(TriangleMesh {
            positions: mesh.positions,
            indices: mesh.indices,
            triangle_faces: mesh.triangle_faces,
            face_count: mesh.face_count,
        })
    }
}

fn kernel_error(path: &Path, error: cndt_occt_sys::OcctError) -> KernelError {
    use cndt_occt_sys::OcctError;
    match error {
        OcctError::InvalidPath(_) => KernelError::Unreadable {
            path: path.to_path_buf(),
            reason: String::from("the path is not valid UTF-8"),
        },
        OcctError::ReadFailed(reason) => KernelError::Unreadable {
            path: path.to_path_buf(),
            reason,
        },
        OcctError::NoShapes => KernelError::Empty {
            path: path.to_path_buf(),
        },
        OcctError::Kernel(reason) => KernelError::Internal(reason),
        OcctError::MeshFailed(reason) => {
            KernelError::Internal(format!("triangulation failed: {reason}"))
        }
        OcctError::ModelFailed(reason) => KernelError::Modelling(reason),
    }
}

/// Kernel outline segments from the shim's.
fn outline_segments(segments: Vec<cndt_occt_sys::Segment>) -> Vec<OutlineSegment> {
    let p = |a: [f64; 3]| Point3::new(a[0], a[1], a[2]);
    segments
        .into_iter()
        .map(|s| match s {
            cndt_occt_sys::Segment::Line { start, end } => OutlineSegment::Line {
                start: p(start),
                end: p(end),
            },
            cndt_occt_sys::Segment::Arc {
                start,
                end,
                center,
                ccw,
            } => OutlineSegment::Arc {
                start: p(start),
                end: p(end),
                center: p(center),
                ccw,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures")
            .join(name)
    }

    #[test]
    fn reads_a_step_solid_from_memory() {
        let data = std::fs::read(fixture("box-10x20x30.step")).unwrap();
        let body = OpenCascade.read_solid(&data, SolidFormat::Step).unwrap();
        let properties = OpenCascade.properties(&body).unwrap();
        assert!((properties.volume - 6000.0).abs() < 1e-6, "{properties:?}");
        assert_eq!((properties.faces, properties.solids), (6, 1));
        // Read again: the same face order, served from the cache.
        let again = OpenCascade.read_solid(&data, SolidFormat::Step).unwrap();
        assert_eq!(OpenCascade.properties(&again).unwrap(), properties);
        let error = OpenCascade
            .read_solid(b"not a step file", SolidFormat::Step)
            .unwrap_err();
        assert!(matches!(error, KernelError::Modelling(_)), "{error}");
    }

    #[test]
    fn reads_an_iges_file_of_surfaces_as_a_solid() {
        // Written by OpenCascade's IGES writer in faces-only mode, so the
        // reader has to sew the six faces into a solid.
        let data = std::fs::read(fixture("box-10x20x30-surfaces.igs")).unwrap();
        let body = OpenCascade.read_solid(&data, SolidFormat::Iges).unwrap();
        let properties = OpenCascade.properties(&body).unwrap();
        assert!((properties.volume - 6000.0).abs() < 1e-3, "{properties:?}");
        assert_eq!((properties.faces, properties.solids), (6, 1));
        let error = OpenCascade
            .read_solid(b"not an iges file", SolidFormat::Iges)
            .unwrap_err();
        assert!(matches!(error, KernelError::Modelling(_)), "{error}");
    }

    #[test]
    fn imports_the_box_through_the_trait() {
        let kernel: &dyn Kernel = &OpenCascade;
        let summary = kernel.import_step(&fixture("box-10x20x30.step")).unwrap();
        assert_eq!(summary.solids, 1);
        assert_eq!(summary.faces, 6);
        let size = summary.bounds.unwrap().size();
        let expected = [10.0, 20.0, 30.0];
        for axis in 0..3 {
            assert!((size[axis] - expected[axis]).abs() < 1e-6, "{size:?}");
        }
    }

    #[test]
    fn a_missing_file_names_the_file() {
        let path = fixture("missing.step");
        let error = OpenCascade.import_step(&path).unwrap_err();
        assert!(matches!(error, KernelError::Unreadable { .. }), "{error:?}");
        assert!(error.to_string().contains("missing.step"), "{error}");
    }

    #[test]
    fn meshes_the_box_through_the_trait() {
        let kernel: &dyn Kernel = &OpenCascade;
        let mesh = kernel
            .mesh_step(&fixture("box-10x20x30.step"), 0.05)
            .unwrap();
        assert_eq!(mesh.face_count, 6);
        assert_eq!(mesh.triangle_count(), 12);
    }

    #[test]
    fn describes_itself() {
        assert!(OpenCascade.description().starts_with("OpenCascade 7"));
    }

    fn square(side: f64) -> Vec<Vec<Curve>> {
        let p = |x: f64, y: f64| Point3::new(x, y, 0.0);
        let corners = [p(0.0, 0.0), p(side, 0.0), p(side, side), p(0.0, side)];
        vec![
            (0..4)
                .map(|i| Curve::Line {
                    start: corners[i],
                    end: corners[(i + 1) % 4],
                })
                .collect(),
        ]
    }

    fn volume(body: &Body) -> f64 {
        OpenCascade.properties(body).unwrap().volume
    }

    #[test]
    fn extrudes_a_square_to_the_closed_form_volume() {
        let made = OpenCascade
            .extrude(&square(10.0), [0.0, 0.0, 1.0], 5.0)
            .unwrap();
        assert!((volume(&made.body) - 500.0).abs() < 1e-6);
        assert_eq!(OpenCascade.properties(&made.body).unwrap().faces, 6);
    }

    #[test]
    fn a_zero_distance_extrude_is_refused() {
        let error = OpenCascade
            .extrude(&square(10.0), [0.0, 0.0, 1.0], 0.0)
            .unwrap_err();
        assert!(!error.to_string().is_empty(), "{error:?}");
    }

    #[test]
    fn revolves_a_square_about_an_edge_into_a_cylinder() {
        let made = OpenCascade
            .revolve_profile(
                &square(2.0),
                [0.0, 0.0, 1.0],
                Point3::new(0.0, 0.0, 0.0),
                [0.0, 1.0, 0.0],
                360.0,
            )
            .unwrap();
        let expected = std::f64::consts::PI * 4.0 * 2.0;
        assert!(
            (volume(&made.body) - expected).abs() < 1e-6,
            "{} vs {expected}",
            volume(&made.body)
        );
    }

    #[test]
    fn fuse_and_cut_change_the_volume_by_the_overlap() {
        let a = OpenCascade
            .extrude(&square(10.0), [0.0, 0.0, 1.0], 10.0)
            .unwrap()
            .body;
        let b = OpenCascade
            .translate(
                &OpenCascade
                    .extrude(&square(10.0), [0.0, 0.0, 1.0], 10.0)
                    .unwrap()
                    .body,
                [5.0, 0.0, 0.0],
            )
            .unwrap();
        let fused = OpenCascade.boolean(&a, &b, BooleanOp::Fuse).unwrap();
        assert!((volume(&fused.body) - 1500.0).abs() < 1e-6);
        let cut = OpenCascade.boolean(&a, &b, BooleanOp::Cut).unwrap();
        assert!((volume(&cut.body) - 500.0).abs() < 1e-6);
    }

    #[test]
    fn translate_and_rotate_move_the_body_without_changing_its_volume() {
        let body = OpenCascade
            .extrude(&square(10.0), [0.0, 0.0, 1.0], 5.0)
            .unwrap()
            .body;
        let moved = OpenCascade.translate(&body, [100.0, 0.0, 0.0]).unwrap();
        let bounds = OpenCascade.properties(&moved).unwrap().bounds;
        assert!((bounds.min.x - 100.0).abs() < 1e-6, "{bounds:?}");
        // A quarter turn about Z: x becomes y.
        let turned = OpenCascade
            .rotate(&body, [[0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]])
            .unwrap();
        assert!((volume(&turned) - 500.0).abs() < 1e-6);
        let bounds = OpenCascade.properties(&turned).unwrap().bounds;
        assert!((bounds.max.x - 0.0).abs() < 1e-6 && (bounds.min.x + 10.0).abs() < 1e-6);
    }

    #[test]
    fn a_fillet_too_large_for_the_edge_is_refused_with_a_reason() {
        let body = OpenCascade
            .extrude(&square(10.0), [0.0, 0.0, 1.0], 10.0)
            .unwrap()
            .body;
        let edges = OpenCascade.edges(&body).unwrap();
        let first = edges.first().unwrap().0;
        let rounded = OpenCascade
            .blend(&body, &[first], Blend::Fillet(1.0))
            .unwrap();
        assert!(volume(&rounded.body) < 1000.0);
        let error = OpenCascade
            .blend(&body, &[first], Blend::Fillet(500.0))
            .unwrap_err();
        assert!(matches!(error, KernelError::Modelling(_)), "{error:?}");
    }
}
