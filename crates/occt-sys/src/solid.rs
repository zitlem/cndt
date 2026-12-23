// SPDX-License-Identifier: AGPL-3.0-or-later
//! Solid modelling: owned shapes, extrusion, booleans, and the face history
//! each operation reports (decision 0012).

use std::ffi::{c_char, c_int};
use std::ptr::NonNull;

use super::{
    ERROR_BUFFER, Mesh, MeshHandle, OcctError, RawMeshView, copy_array, error_text, lock, status,
};

#[repr(C)]
struct ShapeHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct HistoryHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct SegmentsHandle {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct RawSegment {
    kind: i32,
    start: [f64; 3],
    end: [f64; 3],
    center: [f64; 3],
    ccw: i32,
    wire: i32,
}

#[repr(C)]
struct PolylinesHandle {
    _private: [u8; 0],
}

#[repr(C)]
struct RawCurve {
    kind: i32,
    p0: [f64; 3],
    p1: [f64; 3],
    p2: [f64; 3],
    radius: f64,
    points: *const f64,
    point_count: usize,
    closed: i32,
}

#[repr(C)]
#[derive(Default)]
struct RawProperties {
    volume: f64,
    min: [f64; 3],
    max: [f64; 3],
    faces: u32,
    solids: u32,
}

unsafe extern "C" {
    fn cndt_occt_free_shape(shape: *mut ShapeHandle);
    fn cndt_occt_free_history(history: *mut HistoryHandle);
    fn cndt_occt_history_view(
        history: *const HistoryHandle,
        pairs: *mut *const u32,
        len: *mut usize,
    );
    fn cndt_occt_extrude(
        curves: *const RawCurve,
        curve_count: usize,
        loop_sizes: *const u32,
        loop_count: usize,
        normal: *const f64,
        distance: f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_sweep(
        curves: *const RawCurve,
        curve_count: usize,
        loop_sizes: *const u32,
        loop_count: usize,
        normal: *const f64,
        path: *const RawCurve,
        path_count: usize,
        path_normal: *const f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_loft(
        curves: *const RawCurve,
        curve_count: usize,
        section_sizes: *const u32,
        section_count: usize,
        normals: *const f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_surface(
        kind: c_int,
        curves: *const RawCurve,
        curve_count: usize,
        sizes: *const u32,
        size_count: usize,
        normals: *const f64,
        v: *const f64,
        bodies: *const *const ShapeHandle,
        body_count: usize,
        out: *mut *mut ShapeHandle,
        solid: *mut c_int,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_revolve_profile(
        curves: *const RawCurve,
        curve_count: usize,
        loop_sizes: *const u32,
        loop_count: usize,
        normal: *const f64,
        axis_origin: *const f64,
        axis_dir: *const f64,
        angle: f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_boolean(
        a: *const ShapeHandle,
        b: *const ShapeHandle,
        op: i32,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_properties(
        shape: *const ShapeHandle,
        out: *mut RawProperties,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_mesh_shape(
        shape: *const ShapeHandle,
        deflection: f64,
        handle: *mut *mut MeshHandle,
        view: *mut RawMeshView,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_free_mesh(handle: *mut MeshHandle);
    fn cndt_occt_revolve(
        points: *const f64,
        point_count: usize,
        axis_origin: *const f64,
        axis_dir: *const f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_edges(
        shape: *const ShapeHandle,
        out: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_blend(
        shape: *const ShapeHandle,
        edges: *const u32,
        edge_count: usize,
        kind: i32,
        size: f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_shell(
        shape: *const ShapeHandle,
        open_faces: *const u32,
        open_count: usize,
        thickness: f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_face_prism(
        shape: *const ShapeHandle,
        face: u32,
        distance: f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_solid_at(
        shape: *const ShapeHandle,
        point_in: *const f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_draft(
        shape: *const ShapeHandle,
        list: *const u32,
        count: usize,
        point_in: *const f64,
        pull: *const f64,
        angle: f64,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_defeature(
        shape: *const ShapeHandle,
        list: *const u32,
        count: usize,
        out: *mut *mut ShapeHandle,
        history: *mut *mut HistoryHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_translate(
        shape: *const ShapeHandle,
        dx: f64,
        dy: f64,
        dz: f64,
        out: *mut *mut ShapeHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_rotate(
        shape: *const ShapeHandle,
        m: *const f64,
        out: *mut *mut ShapeHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_mirror(
        shape: *const ShapeHandle,
        point: *const f64,
        normal: *const f64,
        out: *mut *mut ShapeHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_face_cylinder(
        shape: *const ShapeHandle,
        face: u32,
        out: *mut f64,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_hidden_lines(
        shape: *const ShapeHandle,
        toward: *const f64,
        right: *const f64,
        deflection: f64,
        visible: *mut *mut PolylinesHandle,
        hidden: *mut *mut PolylinesHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_edge_polylines(
        shape: *const ShapeHandle,
        deflection: f64,
        out: *mut *mut PolylinesHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_polylines_view(
        lines: *const PolylinesHandle,
        counts: *mut *const u32,
        counts_len: *mut usize,
        points: *mut *const f32,
        points_len: *mut usize,
    );
    fn cndt_occt_free_polylines(lines: *mut PolylinesHandle);
    fn cndt_occt_face_outline(
        shape: *const ShapeHandle,
        face: u32,
        distance: f64,
        out: *mut *mut SegmentsHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_face_loops(
        shape: *const ShapeHandle,
        face: u32,
        distance: f64,
        out: *mut *mut SegmentsHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_section_loops(
        shape: *const ShapeHandle,
        z: f64,
        out: *mut *mut SegmentsHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_read_solid(
        data: *const u8,
        len: usize,
        format: c_int,
        path: *const c_char,
        out: *mut *mut ShapeHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_write_step(
        shape: *const ShapeHandle,
        path: *const c_char,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_heights(
        shape: *const ShapeHandle,
        xy: *const f64,
        n: usize,
        from_above: c_int,
        out: *mut f64,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_section_outline(
        shape: *const ShapeHandle,
        z: f64,
        distance: f64,
        out: *mut *mut SegmentsHandle,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
    fn cndt_occt_segments_view(
        segments: *const SegmentsHandle,
        items: *mut *const RawSegment,
        len: *mut usize,
    );
    fn cndt_occt_free_segments(segments: *mut SegmentsHandle);
    fn cndt_occt_face_plane(
        shape: *const ShapeHandle,
        face: u32,
        point: *mut f64,
        normal: *mut f64,
        err: *mut c_char,
        err_len: usize,
    ) -> c_int;
}

const MODEL_FAILED: i32 = 6;

/// A profile curve in model coordinates (millimetres).
#[derive(Debug, Clone, PartialEq)]
pub enum Curve {
    /// A straight line.
    Line {
        /// Start point.
        start: [f64; 3],
        /// End point.
        end: [f64; 3],
    },
    /// A circular arc, counter-clockwise about the extrusion normal.
    Arc {
        /// Centre.
        center: [f64; 3],
        /// Start point; sets the radius.
        start: [f64; 3],
        /// End point.
        end: [f64; 3],
    },
    /// A full circle in the plane normal to the extrusion.
    Circle {
        /// Centre.
        center: [f64; 3],
        /// Radius.
        radius: f64,
    },
    /// A full ellipse in the plane of the profile.
    Ellipse {
        /// Centre.
        center: [f64; 3],
        /// The end of one semi-axis.
        major: [f64; 3],
        /// The length of the other, square to it.
        minor: f64,
    },
    /// A smooth curve through three or more points. If `closed` it runs from
    /// the last point back to the first, which is not repeated.
    Spline {
        /// The points it passes through, in order.
        points: Vec<[f64; 3]>,
        /// Whether it closes on itself.
        closed: bool,
    },
}

impl Curve {
    /// The bridge's view of the curve. A spline's raw form points into the
    /// curve's own points, so the curve must outlive the raw one.
    fn raw(&self) -> RawCurve {
        let zero = [0.0; 3];
        let plain = |kind, p0, p1, p2, radius| RawCurve {
            kind,
            p0,
            p1,
            p2,
            radius,
            points: std::ptr::null(),
            point_count: 0,
            closed: 0,
        };
        match self {
            Self::Line { start, end } => plain(0, *start, *end, zero, 0.0),
            Self::Arc { center, start, end } => plain(1, *center, *start, *end, 0.0),
            Self::Circle { center, radius } => plain(2, *center, zero, zero, *radius),
            Self::Ellipse {
                center,
                major,
                minor,
            } => plain(4, *center, *major, zero, *minor),
            Self::Spline { points, closed } => RawCurve {
                points: points.as_ptr().cast::<f64>(),
                point_count: points.len(),
                closed: i32::from(*closed),
                ..plain(3, zero, zero, zero, 0.0)
            },
        }
    }
}

/// A shape owned by OpenCascade, freed when dropped.
#[derive(Debug)]
pub struct Shape {
    ptr: NonNull<ShapeHandle>,
}

// SAFETY: a `cndt_shape` is a plain C++ value with no thread affinity, and
// every access to it, including the free in `Drop`, holds the global
// OpenCascade lock.
unsafe impl Send for Shape {}
// SAFETY: as above; shared references only pass the pointer to shim calls
// made under the global lock, which never mutate the shape.
unsafe impl Sync for Shape {}

impl Drop for Shape {
    fn drop(&mut self) {
        let _guard = lock();
        // SAFETY: `ptr` came from a successful shim call that handed over
        // ownership, and `Shape` frees it exactly once.
        unsafe { cndt_occt_free_shape(self.ptr.as_ptr()) };
    }
}

/// How a boolean combines two shapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BooleanOp {
    /// Union.
    Fuse,
    /// The first minus the second.
    Cut,
    /// What the two share.
    Common,
}

/// What an operation made: the shape, and its history as `(source, face)`
/// pairs. See `cndt_occt_extrude` and `cndt_occt_boolean` for what the
/// sources mean.
#[derive(Debug)]
pub struct Made {
    /// The result.
    pub shape: Shape,
    /// Which result face (0-based) each source became.
    pub history: Vec<(u32, u32)>,
}

/// Volume and size of a shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Properties {
    /// Cubic millimetres.
    pub volume: f64,
    /// The corner with the smallest coordinates.
    pub min: [f64; 3],
    /// The corner with the largest coordinates.
    pub max: [f64; 3],
    /// Number of faces.
    pub faces: u32,
    /// Number of solids.
    pub solids: u32,
}

fn status_error(code: c_int, err: &[u8]) -> OcctError {
    match code {
        MODEL_FAILED => OcctError::ModelFailed(error_text(err)),
        status::MESH_FAILED => OcctError::MeshFailed(error_text(err)),
        _ => OcctError::Kernel(error_text(err)),
    }
}

/// Takes ownership of a shape and history the shim handed out.
///
/// # Safety
///
/// `shape` and `history` must come from one successful shim call, and the
/// caller must hold the OpenCascade lock.
unsafe fn take(shape: *mut ShapeHandle, history: *mut HistoryHandle) -> Result<Made, OcctError> {
    let Some(ptr) = NonNull::new(shape) else {
        return Err(OcctError::Kernel(String::from(
            "the kernel returned no shape",
        )));
    };
    let shape = Shape { ptr };
    let mut pairs: *const u32 = std::ptr::null();
    let mut len = 0_usize;
    if !history.is_null() {
        // SAFETY: `history` is a live history handle (caller's guarantee);
        // the out-pointers are valid locals.
        unsafe { cndt_occt_history_view(history, &mut pairs, &mut len) };
    }
    // SAFETY: the view points into `history`'s vector, of exactly `len`
    // values, and `history` is freed only after this copy.
    let flat = unsafe { copy_array(pairs, len) };
    if !history.is_null() {
        // SAFETY: `history` is owned here and freed exactly once.
        unsafe { cndt_occt_free_history(history) };
    }
    let history = flat
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[source, face]| (source, face))
        .collect();
    Ok(Made { shape, history })
}

/// Sweeps a planar region along `normal` by `distance` millimetres (negative
/// sweeps the other way). The first loop is the outer boundary and the rest
/// are holes; each loop may run either way round.
///
/// History sources: curve `i` (counting through all loops in order) for the
/// side face it swept; `n` for the start cap and `n + 1` for the end cap.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason when the profile or the sweep is
/// not valid.
pub fn extrude(loops: &[Vec<Curve>], normal: [f64; 3], distance: f64) -> Result<Made, OcctError> {
    let curves: Vec<RawCurve> = loops.iter().flatten().map(|c| c.raw()).collect();
    let sizes: Vec<u32> = loops
        .iter()
        .map(|l| u32::try_from(l.len()).unwrap_or(u32::MAX))
        .collect();
    let mut shape: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `curves`, `sizes` and `normal` are live arrays of the stated
    // lengths whose element layouts match the C declarations. The out-
    // pointers are valid locals. `err` is writable for `err.len()` bytes.
    // The shim catches every C++ exception.
    let code = unsafe {
        cndt_occt_extrude(
            curves.as_ptr(),
            curves.len(),
            sizes.as_ptr(),
            sizes.len(),
            normal.as_ptr(),
            distance,
            &mut shape,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(shape, history) }
}

/// Sweeps a planar region (loops as for [`extrude`]) along a path whose
/// curves are in running order in the plane with `path_normal`.
///
/// History sources: curve `i` of the region for the faces it swept, `n` for
/// the start cap and `n + 1` for the end cap.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason when no valid solid results.
pub fn sweep(
    loops: &[Vec<Curve>],
    normal: [f64; 3],
    path: &[Curve],
    path_normal: [f64; 3],
) -> Result<Made, OcctError> {
    let curves: Vec<RawCurve> = loops.iter().flatten().map(|c| c.raw()).collect();
    let sizes: Vec<u32> = loops
        .iter()
        .map(|l| u32::try_from(l.len()).unwrap_or(u32::MAX))
        .collect();
    let along: Vec<RawCurve> = path.iter().map(Curve::raw).collect();
    let mut shape: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `curves`, `sizes`, `along` and both normals are live arrays of
    // the stated lengths whose element layouts match the C declarations. The
    // out-pointers are valid locals. `err` is writable for `err.len()`
    // bytes. The shim catches every C++ exception.
    let code = unsafe {
        cndt_occt_sweep(
            curves.as_ptr(),
            curves.len(),
            sizes.as_ptr(),
            sizes.len(),
            normal.as_ptr(),
            along.as_ptr(),
            along.len(),
            path_normal.as_ptr(),
            &mut shape,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(shape, history) }
}

/// Lofts a solid through planar sections, one closed loop each with its
/// plane's normal, in order.
///
/// History sources: curve `i` of the first section for the face it starts,
/// `n` for the first cap and `n + 1` for the last.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason when no valid solid results.
pub fn loft(sections: &[(Vec<Curve>, [f64; 3])]) -> Result<Made, OcctError> {
    let curves: Vec<RawCurve> = sections
        .iter()
        .flat_map(|(l, _)| l)
        .map(|c| c.raw())
        .collect();
    let sizes: Vec<u32> = sections
        .iter()
        .map(|(l, _)| u32::try_from(l.len()).unwrap_or(u32::MAX))
        .collect();
    let normals: Vec<f64> = sections.iter().flat_map(|(_, n)| *n).collect();
    let mut shape: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `curves` and `sizes` are live arrays of the stated lengths and
    // `normals` holds three numbers per section, with layouts matching the C
    // declarations. The out-pointers are valid locals. `err` is writable for
    // `err.len()` bytes. The shim catches every C++ exception.
    let code = unsafe {
        cndt_occt_loft(
            curves.as_ptr(),
            curves.len(),
            sizes.as_ptr(),
            sizes.len(),
            normals.as_ptr(),
            &mut shape,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(shape, history) }
}

/// Makes a surface body, or a solid from surfaces: see the shim for `kind`
/// and `values`. Returns the shape and whether it is a solid.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason when nothing valid results.
pub fn surface(
    kind: i32,
    loops: &[Vec<Curve>],
    normals: &[[f64; 3]],
    values: [f64; 7],
    bodies: &[&Shape],
) -> Result<(Shape, bool), OcctError> {
    let curves: Vec<RawCurve> = loops.iter().flatten().map(|c| c.raw()).collect();
    let sizes: Vec<u32> = loops
        .iter()
        .map(|l| u32::try_from(l.len()).unwrap_or(u32::MAX))
        .collect();
    let normals: Vec<f64> = normals.iter().flatten().copied().collect();
    let handles: Vec<*const ShapeHandle> =
        bodies.iter().map(|b| b.ptr.as_ptr().cast_const()).collect();
    let mut shape: *mut ShapeHandle = std::ptr::null_mut();
    let mut solid: c_int = 0;
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: the arrays are live and of the stated lengths (the caller gives
    // a normal for each loop it reads), `values` holds seven numbers and the
    // handles are borrowed from live shapes. The out-pointers are valid
    // locals and `err` is writable for its length. The shim catches every
    // C++ exception.
    let code = unsafe {
        cndt_occt_surface(
            kind,
            curves.as_ptr(),
            curves.len(),
            sizes.as_ptr(),
            sizes.len(),
            normals.as_ptr(),
            values.as_ptr(),
            handles.as_ptr(),
            handles.len(),
            &mut shape,
            &mut solid,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    let ptr = NonNull::new(shape)
        .ok_or_else(|| OcctError::Kernel(String::from("the kernel returned no shape")))?;
    Ok((Shape { ptr }, solid != 0))
}

/// Revolves a planar region about an axis in its plane, through `angle`
/// degrees (more than 0 up to 360). The loops are as for [`extrude`]: the
/// first is the outer boundary, the rest are holes, curves in order. The
/// region may touch the axis but not cross it.
///
/// History sources: curve `i` (counting through all loops in order) for the
/// face it swept, none for a curve on the axis; for a partial turn `n` for
/// the start cap and `n + 1` for the end cap.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason when the profile or the turn is
/// not valid.
pub fn revolve_profile(
    loops: &[Vec<Curve>],
    normal: [f64; 3],
    axis_origin: [f64; 3],
    axis_dir: [f64; 3],
    angle: f64,
) -> Result<Made, OcctError> {
    let curves: Vec<RawCurve> = loops.iter().flatten().map(|c| c.raw()).collect();
    let sizes: Vec<u32> = loops
        .iter()
        .map(|l| u32::try_from(l.len()).unwrap_or(u32::MAX))
        .collect();
    let mut shape: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `curves`, `sizes` and the three-double arrays are live and of
    // the stated lengths, their layouts matching the C declarations. The
    // out-pointers are valid locals. `err` is writable for `err.len()`
    // bytes. The shim catches every C++ exception.
    let code = unsafe {
        cndt_occt_revolve_profile(
            curves.as_ptr(),
            curves.len(),
            sizes.as_ptr(),
            sizes.len(),
            normal.as_ptr(),
            axis_origin.as_ptr(),
            axis_dir.as_ptr(),
            angle,
            &mut shape,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(shape, history) }
}

/// Revolves a closed polygon a full turn about an axis. The polygon lies in a
/// plane through the axis and may touch it along an edge.
///
/// History sources: edge `i`, from point `i` to the next, for the face it
/// swept; edges on the axis sweep none.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason when the profile is not valid.
pub fn revolve(
    points: &[[f64; 3]],
    axis_origin: [f64; 3],
    axis_dir: [f64; 3],
) -> Result<Made, OcctError> {
    let flat: Vec<f64> = points.iter().flatten().copied().collect();
    let mut shape: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `flat` holds `points.len()` points of three doubles; the axis
    // arrays hold three doubles each; the out-pointers are valid locals;
    // `err` is writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_revolve(
            flat.as_ptr(),
            points.len(),
            axis_origin.as_ptr(),
            axis_dir.as_ptr(),
            &mut shape,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(shape, history) }
}

/// For every edge, in edge-map order: the two faces it joins (a seam lists
/// its one face twice).
///
/// # Errors
///
/// [`OcctError::Kernel`] if OpenCascade fails.
pub fn edges(shape: &Shape) -> Result<Vec<(u32, u32)>, OcctError> {
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `history` is a valid out-pointer; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_edges(
            shape.ptr.as_ptr(),
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || history.is_null() {
        return Err(status_error(code, &err));
    }
    let mut pairs: *const u32 = std::ptr::null();
    let mut len = 0_usize;
    // SAFETY: `history` is a live handle the call handed over; the
    // out-pointers are valid locals.
    unsafe { cndt_occt_history_view(history, &mut pairs, &mut len) };
    // SAFETY: the view points into `history`'s vector of `len` values, which
    // is freed only after this copy.
    let flat = unsafe { copy_array(pairs, len) };
    // SAFETY: `history` is owned here and freed exactly once.
    unsafe { cndt_occt_free_history(history) };
    Ok(flat
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&[a, b]| (a, b))
        .collect())
}

/// What a blend does to an edge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Blend {
    /// Bevels it, the same distance back on both faces.
    Chamfer(f64),
    /// Rounds it to a radius.
    Fillet(f64),
}

/// Chamfers or fillets edges (edge-map numbers).
///
/// History sources: input face `i` is `i`; the face made from the `k`-th
/// listed edge is `faces + k`.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason, such as a blend too big for
/// its faces.
pub fn blend(shape: &Shape, edges: &[u32], blend: Blend) -> Result<Made, OcctError> {
    let (kind, size) = match blend {
        Blend::Chamfer(d) => (0, d),
        Blend::Fillet(r) => (1, r),
    };
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `edges` holds `edges.len()` values; the
    // out-pointers are valid locals; `err` is writable for `err.len()`
    // bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_blend(
            shape.ptr.as_ptr(),
            edges.as_ptr(),
            edges.len(),
            kind,
            size,
            &mut out,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(out, history) }
}

/// Hollows a solid inward to a wall of `thickness`, leaving the faces in
/// `open_faces` (face numbers) open.
///
/// History sources: face `i` of the input is `i`; the inner wall made from
/// face `i` is `faces + i`; the rim closing the wall at open face `i` is
/// `2 * faces + i`.
///
/// # Errors
///
/// [`OcctError::BadArgument`] for no open face, every face open, or an
/// unknown face; [`OcctError::ModelFailed`] if the wall cannot be made.
pub fn shell(shape: &Shape, open_faces: &[u32], thickness: f64) -> Result<Made, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `open_faces` holds `open_faces.len()` values;
    // the out-pointers are valid locals; `err` is writable for `err.len()`
    // bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_shell(
            shape.ptr.as_ptr(),
            open_faces.as_ptr(),
            open_faces.len(),
            thickness,
            &mut out,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(out, history) }
}

/// The prism swept by flat face `face` along its outward normal by
/// `distance`. History source 0 is the far face; `1 + n` the side swept from
/// the edge shared with face `n`.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if the face is not flat or the sweep fails.
pub fn face_prism(shape: &Shape, face: u32, distance: f64) -> Result<Made, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; the out-pointers are valid locals; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_face_prism(
            shape.ptr.as_ptr(),
            face,
            distance,
            &mut out,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(out, history) }
}

/// The solid of `shape` with `point` inside it. History source `i` is input
/// face `i`.
///
/// # Errors
///
/// "no solid there" when none holds the point.
pub fn solid_at(shape: &Shape, point: [f64; 3]) -> Result<Made, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `point` holds three numbers; the out-pointers
    // are valid locals; `err` is writable for `err.len()` bytes; the shim
    // catches exceptions.
    let code = unsafe {
        cndt_occt_solid_at(
            shape.ptr.as_ptr(),
            point.as_ptr(),
            &mut out,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(out, history) }
}

/// Slopes `faces` by `angle` radians about the neutral plane through `point`
/// with unit normal `pull`. History source `i` is input face `i`.
///
/// # Errors
///
/// The kernel's reason when the faces cannot be drafted.
pub fn draft(
    shape: &Shape,
    faces: &[u32],
    point: [f64; 3],
    pull: [f64; 3],
    angle: f64,
) -> Result<Made, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `faces` holds `faces.len()` numbers and
    // `point` and `pull` three each; the out-pointers are valid locals; `err`
    // is writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_draft(
            shape.ptr.as_ptr(),
            faces.as_ptr(),
            faces.len(),
            point.as_ptr(),
            pull.as_ptr(),
            angle,
            &mut out,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(out, history) }
}

/// Removes `faces` and extends their neighbours over the gap. History source
/// `i` is input face `i`.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if the neighbours cannot close the gap.
pub fn defeature(shape: &Shape, faces: &[u32]) -> Result<Made, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `faces` holds `faces.len()` values; the
    // out-pointers are valid locals; `err` is writable for `err.len()`
    // bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_defeature(
            shape.ptr.as_ptr(),
            faces.as_ptr(),
            faces.len(),
            &mut out,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(out, history) }
}

/// A copy of a shape moved by `offset`. Its faces are numbered as the
/// original's.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if the copy cannot be made.
pub fn translate(shape: &Shape, offset: [f64; 3]) -> Result<Shape, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `out` is a valid out-pointer; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_translate(
            shape.ptr.as_ptr(),
            offset[0],
            offset[1],
            offset[2],
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    NonNull::new(out)
        .map(|ptr| Shape { ptr })
        .ok_or_else(|| OcctError::Kernel(String::from("the kernel returned no shape")))
}

/// A copy of `shape` turned about the origin by a rotation matrix (rows).
/// Its faces are numbered as the original's.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if the matrix is not a rotation or the copy
/// cannot be made.
pub fn rotate(shape: &Shape, rows: [[f64; 3]; 3]) -> Result<Shape, OcctError> {
    let m: Vec<f64> = rows.iter().flatten().copied().collect();
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `m` holds 9 values for the call; `out` is a
    // valid out-pointer; `err` is writable for its length; the shim catches
    // exceptions.
    let code = unsafe {
        cndt_occt_rotate(
            shape.ptr.as_ptr(),
            m.as_ptr(),
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    NonNull::new(out)
        .map(|ptr| Shape { ptr })
        .ok_or_else(|| OcctError::Kernel(String::from("the kernel returned no shape")))
}

/// A mirror image of `shape` in the plane through `point` with the normal
/// `normal`. Its faces are numbered as the original's.
///
/// # Errors
///
/// [`OcctError::BadArgument`] if the normal has no direction;
/// [`OcctError::ModelFailed`] if the copy cannot be made.
pub fn mirror(shape: &Shape, point: [f64; 3], normal: [f64; 3]) -> Result<Shape, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `point` and `normal` hold 3 values for the
    // call; `out` is a valid out-pointer; `err` is writable for its length;
    // the shim catches exceptions.
    let code = unsafe {
        cndt_occt_mirror(
            shape.ptr.as_ptr(),
            point.as_ptr(),
            normal.as_ptr(),
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    NonNull::new(out)
        .map(|ptr| Shape { ptr })
        .ok_or_else(|| OcctError::Kernel(String::from("the kernel returned no shape")))
}

/// Every edge as a polyline (x, y, z per point) within `deflection` of the
/// true curve, in the order [`edges`] uses. A degenerate edge is empty.
///
/// # Errors
///
/// [`OcctError::Kernel`] if OpenCascade fails.
pub fn edge_polylines(shape: &Shape, deflection: f64) -> Result<Vec<Vec<f32>>, OcctError> {
    let mut out: *mut PolylinesHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `out` is a valid out-pointer; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_edge_polylines(
            shape.ptr.as_ptr(),
            deflection,
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || out.is_null() {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so `out` is ours; the lock is held.
    Ok(unsafe { take_polylines(out) })
}

/// Copies the polylines out of a handle and frees it.
///
/// # Safety
///
/// `out` must be a live polylines handle that nothing else frees, and the
/// OpenCascade lock must be held.
unsafe fn take_polylines(out: *mut PolylinesHandle) -> Vec<Vec<f32>> {
    let (mut counts, mut counts_len, mut points, mut points_len) =
        (std::ptr::null(), 0_usize, std::ptr::null(), 0_usize);
    // SAFETY: `out` is a live handle; the out-pointers are valid locals.
    unsafe {
        cndt_occt_polylines_view(
            out,
            &mut counts,
            &mut counts_len,
            &mut points,
            &mut points_len,
        )
    };
    // SAFETY: the views point into `out`'s vectors with these lengths, and
    // `out` is freed only after the copies.
    let (counts, points) = unsafe {
        (
            copy_array(counts, counts_len),
            copy_array(points, points_len),
        )
    };
    // SAFETY: `out` is owned here and freed exactly once.
    unsafe { cndt_occt_free_polylines(out) };
    let mut lines = Vec::with_capacity(counts.len());
    let mut at = 0_usize;
    for count in counts {
        let end = at + 3 * count as usize;
        lines.push(points.get(at..end).map(<[f32]>::to_vec).unwrap_or_default());
        at = end;
    }
    lines
}

/// A point on the axis of round face `face`, the axis direction and the
/// radius.
///
/// # Errors
///
/// The kernel's reason when the face is not a cylinder.
pub fn face_cylinder(shape: &Shape, face: u32) -> Result<[f64; 7], OcctError> {
    let mut out = [0.0; 7];
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `out` is a writable array of seven doubles;
    // `err` is writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_face_cylinder(
            shape.ptr.as_ptr(),
            face,
            out.as_mut_ptr(),
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    Ok(out)
}

/// Each line as the points it runs through, three numbers each.
pub type FlatLines = Vec<Vec<f32>>;

/// The edges of `shape` as seen from `toward` (the direction from the part to
/// the viewer) with `right` to the right: `(visible, hidden)`, each point
/// `(right, up, towards)`.
///
/// # Errors
///
/// The kernel's reason when the view cannot be computed.
pub fn hidden_lines(
    shape: &Shape,
    toward: [f64; 3],
    right: [f64; 3],
    deflection: f64,
) -> Result<(FlatLines, FlatLines), OcctError> {
    let mut visible: *mut PolylinesHandle = std::ptr::null_mut();
    let mut hidden: *mut PolylinesHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `toward` and `right` hold three numbers each;
    // the out-pointers are valid locals; `err` is writable for `err.len()`
    // bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_hidden_lines(
            shape.ptr.as_ptr(),
            toward.as_ptr(),
            right.as_ptr(),
            deflection,
            &mut visible,
            &mut hidden,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || visible.is_null() || hidden.is_null() {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    Ok(unsafe { (take_polylines(visible), take_polylines(hidden)) })
}

/// One piece of an outline, in running order.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    /// A straight line.
    Line {
        /// Start.
        start: [f64; 3],
        /// End.
        end: [f64; 3],
    },
    /// A circular arc.
    Arc {
        /// Start.
        start: [f64; 3],
        /// End.
        end: [f64; 3],
        /// Centre.
        center: [f64; 3],
        /// Counter-clockwise about +Z.
        ccw: bool,
    },
}

/// The outer boundary of a flat face parallel to XY, offset by `distance`
/// (outwards when positive, inwards when negative, the boundary itself at
/// 0), as lines and arcs in running order. Outward corners grow as arcs.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if the offset is not one closed loop.
pub fn face_outline(shape: &Shape, face: u32, distance: f64) -> Result<Vec<Segment>, OcctError> {
    let mut out: *mut SegmentsHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `out` is a valid out-pointer; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_face_outline(
            shape.ptr.as_ptr(),
            face,
            distance,
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || out.is_null() {
        return Err(status_error(code, &err));
    }
    let mut items: *const RawSegment = std::ptr::null();
    let mut len = 0_usize;
    // SAFETY: `out` is a live handle; the out-pointers are valid locals.
    unsafe { cndt_occt_segments_view(out, &mut items, &mut len) };
    // SAFETY: the view points into `out`'s vector of `len` segments, which is
    // freed only after this copy.
    let raw = unsafe { copy_array(items, len) };
    // SAFETY: `out` is owned here and freed exactly once.
    unsafe { cndt_occt_free_segments(out) };
    Ok(raw
        .into_iter()
        .map(|s| match s.kind {
            1 => Segment::Arc {
                start: s.start,
                end: s.end,
                center: s.center,
                ccw: s.ccw != 0,
            },
            _ => Segment::Line {
                start: s.start,
                end: s.end,
            },
        })
        .collect())
}

/// Writes the shape to a STEP file, in millimetres.
///
/// # Errors
///
/// [`OcctError::InvalidPath`] for a path OpenCascade cannot take; a kernel
/// error if the file cannot be written.
pub fn write_step(shape: &Shape, path: &std::path::Path) -> Result<(), OcctError> {
    let c_path = super::c_path(path)?;
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `c_path` is a NUL-terminated string that
    // outlives the call; `err` is writable for its length; the shim catches
    // exceptions.
    let code = unsafe {
        cndt_occt_write_step(
            shape.ptr.as_ptr(),
            c_path.as_ptr(),
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    Ok(())
}

/// An exchange format a solid can be read from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exchange {
    /// ISO 10303-21.
    Step,
    /// IGES 5.3.
    Iges,
}

/// Reads STEP or IGES data held in memory as one solid, in millimetres:
/// several solids are fused, and closed surface shells are made solid.
/// Face numbers follow OpenCascade's face map, the same for the same data.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] when the data holds no closed solid or an
/// invalid one; a kernel error when it is not in that format.
pub fn read_solid(data: &[u8], format: Exchange) -> Result<Shape, OcctError> {
    if format == Exchange::Iges {
        // OpenCascade reads IGES from files only: a private temporary copy,
        // removed whatever happens.
        let file = TemporaryFile::new("igs", data)?;
        return read_solid_from(data, format, Some(&super::c_path(&file.0)?));
    }
    read_solid_from(data, format, None)
}

/// A file in the system's temporary folder, removed when dropped.
struct TemporaryFile(std::path::PathBuf);

impl TemporaryFile {
    fn new(extension: &str, data: &[u8]) -> Result<Self, OcctError> {
        use std::io::Write;
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "cndt-import-{}-{n}.{extension}",
            std::process::id()
        ));
        let io = |e: std::io::Error| OcctError::Kernel(format!("cannot stage the file: {e}"));
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .map_err(io)?;
        let staged = Self(path);
        file.write_all(data).map_err(io)?;
        Ok(staged)
    }
}

impl Drop for TemporaryFile {
    fn drop(&mut self) {
        // Best effort: a leftover file in the temporary folder is harmless.
        let _ignored = std::fs::remove_file(&self.0);
    }
}

fn read_solid_from(
    data: &[u8],
    format: Exchange,
    path: Option<&std::ffi::CStr>,
) -> Result<Shape, OcctError> {
    let mut out: *mut ShapeHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `data` is valid for `data.len()` bytes for the whole call;
    // `path` is null or a NUL-terminated string outliving the call; `out` is
    // a valid out-pointer; `err` is writable for its length; the shim
    // catches exceptions.
    let code = unsafe {
        cndt_occt_read_solid(
            data.as_ptr(),
            data.len(),
            match format {
                Exchange::Step => 0,
                Exchange::Iges => 1,
            },
            path.map_or(std::ptr::null(), std::ffi::CStr::as_ptr),
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    NonNull::new(out)
        .map(|ptr| Shape { ptr })
        .ok_or_else(|| OcctError::Kernel(String::from("the kernel returned no shape")))
}

/// Where lines along Z through each `(x, y)` first meet the solid: coming
/// down from above when `from_above`, else up from below. `None` where a
/// line misses it. Exact, from the B-rep, not a mesh.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] for an empty shape; a kernel error.
pub fn heights(
    shape: &Shape,
    points: &[[f64; 2]],
    from_above: bool,
) -> Result<Vec<Option<f64>>, OcctError> {
    let xy: Vec<f64> = points.iter().flatten().copied().collect();
    let mut out = vec![0.0_f64; points.len()];
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `xy` holds 2 * len values and `out` len
    // values, both live for the call; `err` is writable for its length; the
    // shim catches exceptions.
    let code = unsafe {
        cndt_occt_heights(
            shape.ptr.as_ptr(),
            xy.as_ptr(),
            points.len(),
            c_int::from(from_above),
            out.as_mut_ptr(),
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    Ok(out
        .into_iter()
        .map(|z| if z.is_finite() { Some(z) } else { None })
        .collect())
}

/// The outline of the solid cut through at height `z`: the section's outer
/// loop, offset outwards by `distance`, as lines and arcs in running order.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if there is no closed outline there, or it
/// cannot be offset.
pub fn section_outline(shape: &Shape, z: f64, distance: f64) -> Result<Vec<Segment>, OcctError> {
    let mut out: *mut SegmentsHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `out` is a valid out-pointer; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_section_outline(
            shape.ptr.as_ptr(),
            z,
            distance,
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || out.is_null() {
        return Err(status_error(code, &err));
    }
    let mut items: *const RawSegment = std::ptr::null();
    let mut len = 0_usize;
    // SAFETY: `out` is a live handle; the out-pointers are valid locals.
    unsafe { cndt_occt_segments_view(out, &mut items, &mut len) };
    // SAFETY: the view points into `out`'s vector of `len` segments, which is
    // freed only after this copy.
    let raw = unsafe { copy_array(items, len) };
    // SAFETY: `out` is owned here and freed exactly once.
    unsafe { cndt_occt_free_segments(out) };
    Ok(raw
        .into_iter()
        .map(|s| match s.kind {
            1 => Segment::Arc {
                start: s.start,
                end: s.end,
                center: s.center,
                ccw: s.ccw != 0,
            },
            _ => Segment::Line {
                start: s.start,
                end: s.end,
            },
        })
        .collect())
}

/// Every boundary loop of a flat face parallel to XY, offset with the face
/// by `distance`: positive grows the face (the outer loop outwards, holes
/// inwards). Each loop's segments are in running order.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if the offset fails.
pub fn face_loops(shape: &Shape, face: u32, distance: f64) -> Result<Vec<Vec<Segment>>, OcctError> {
    let mut out: *mut SegmentsHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `out` is a valid out-pointer; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_face_loops(
            shape.ptr.as_ptr(),
            face,
            distance,
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || out.is_null() {
        return Err(status_error(code, &err));
    }
    Ok(take_loops(out))
}

/// Every closed loop where the plane at height `z` cuts the solid: its true
/// walls there, outside and holes.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if nothing closed is there.
pub fn section_loops(shape: &Shape, z: f64) -> Result<Vec<Vec<Segment>>, OcctError> {
    let mut out: *mut SegmentsHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `out` is a valid out-pointer; `err` is
    // writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_section_loops(
            shape.ptr.as_ptr(),
            z,
            &mut out,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || out.is_null() {
        return Err(status_error(code, &err));
    }
    Ok(take_loops(out))
}

/// Copies segments the shim handed out, grouped by loop, and frees them.
fn take_loops(out: *mut SegmentsHandle) -> Vec<Vec<Segment>> {
    let mut items: *const RawSegment = std::ptr::null();
    let mut len = 0_usize;
    // SAFETY: `out` is a live handle from a successful shim call; the
    // out-pointers are valid locals.
    unsafe { cndt_occt_segments_view(out, &mut items, &mut len) };
    // SAFETY: the view points into `out`'s vector of `len` segments, which is
    // freed only after this copy.
    let raw = unsafe { copy_array(items, len) };
    // SAFETY: `out` is owned here and freed exactly once.
    unsafe { cndt_occt_free_segments(out) };
    let mut loops: Vec<Vec<Segment>> = Vec::new();
    for s in raw {
        let index = usize::try_from(s.wire).unwrap_or(0);
        while loops.len() <= index {
            loops.push(Vec::new());
        }
        let segment = match s.kind {
            1 => Segment::Arc {
                start: s.start,
                end: s.end,
                center: s.center,
                ccw: s.ccw != 0,
            },
            _ => Segment::Line {
                start: s.start,
                end: s.end,
            },
        };
        if let Some(l) = loops.get_mut(index) {
            l.push(segment);
        }
    }
    loops
}

/// Fuses or cuts two shapes.
///
/// History sources: face `i` of `a` is `i`; face `j` of `b` is
/// `faces(a) + j`.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] with a reason, such as a cut that removes
/// everything.
pub fn boolean(a: &Shape, b: &Shape, op: BooleanOp) -> Result<Made, OcctError> {
    let mut shape: *mut ShapeHandle = std::ptr::null_mut();
    let mut history: *mut HistoryHandle = std::ptr::null_mut();
    let mut err = [0_u8; ERROR_BUFFER];
    let op = match op {
        BooleanOp::Fuse => 0,
        BooleanOp::Cut => 1,
        BooleanOp::Common => 2,
    };
    let _guard = lock();
    // SAFETY: `a` and `b` are live shapes; the out-pointers are valid locals;
    // `err` is writable for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_boolean(
            a.ptr.as_ptr(),
            b.ptr.as_ptr(),
            op,
            &mut shape,
            &mut history,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    // SAFETY: the call succeeded, so both handles are ours; the lock is held.
    unsafe { take(shape, history) }
}

/// Volume, bounds and counts of a shape.
///
/// # Errors
///
/// [`OcctError::Kernel`] if OpenCascade fails.
pub fn properties(shape: &Shape) -> Result<Properties, OcctError> {
    let mut raw = RawProperties::default();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `raw` matches the C layout; `err` is writable
    // for `err.len()` bytes; the shim catches exceptions.
    let code = unsafe {
        cndt_occt_properties(
            shape.ptr.as_ptr(),
            &mut raw,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    Ok(Properties {
        volume: raw.volume,
        min: raw.min,
        max: raw.max,
        faces: raw.faces,
        solids: raw.solids,
    })
}

/// Triangulates a shape for display. Faces are numbered as in the history.
///
/// # Errors
///
/// [`OcctError::MeshFailed`] if triangulation fails.
pub fn mesh(shape: &Shape, deflection: f64) -> Result<Mesh, OcctError> {
    let mut handle: *mut MeshHandle = std::ptr::null_mut();
    let mut view = RawMeshView::default();
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `handle` and `view` are valid out-pointers
    // matching the C layouts; `err` is writable for `err.len()` bytes; the
    // shim catches exceptions.
    let code = unsafe {
        cndt_occt_mesh_shape(
            shape.ptr.as_ptr(),
            deflection,
            &mut handle,
            &mut view,
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK || handle.is_null() {
        return Err(status_error(code, &err));
    }
    // SAFETY: on success `view` points into arrays owned by `handle`, with
    // their exact lengths; `handle` is freed only after the copies.
    let mesh = unsafe {
        Mesh {
            positions: copy_array(view.positions, view.positions_len),
            indices: copy_array(view.indices, view.indices_len),
            triangle_faces: copy_array(view.triangle_faces, view.triangle_faces_len),
            face_count: view.face_count,
        }
    };
    // SAFETY: `handle` is owned here and freed exactly once.
    unsafe { cndt_occt_free_mesh(handle) };
    Ok(mesh)
}

/// A point on a flat face, and its outward normal.
///
/// # Errors
///
/// [`OcctError::ModelFailed`] if the face is not flat; [`OcctError::Kernel`]
/// if there is no such face.
pub fn face_plane(shape: &Shape, face: u32) -> Result<([f64; 3], [f64; 3]), OcctError> {
    let mut point = [0.0; 3];
    let mut normal = [0.0; 3];
    let mut err = [0_u8; ERROR_BUFFER];
    let _guard = lock();
    // SAFETY: `shape` is live; `point` and `normal` are writable arrays of
    // three doubles; `err` is writable for `err.len()` bytes; the shim
    // catches every C++ exception.
    let code = unsafe {
        cndt_occt_face_plane(
            shape.ptr.as_ptr(),
            face,
            point.as_mut_ptr(),
            normal.as_mut_ptr(),
            err.as_mut_ptr().cast::<c_char>(),
            err.len(),
        )
    };
    if code != status::OK {
        return Err(status_error(code, &err));
    }
    Ok((point, normal))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]
    use super::*;

    fn rectangle(w: f64, h: f64) -> Vec<Curve> {
        let p = [[0.0, 0.0, 0.0], [w, 0.0, 0.0], [w, h, 0.0], [0.0, h, 0.0]];
        (0..4)
            .map(|i| Curve::Line {
                start: p[i],
                end: p[(i + 1) % 4],
            })
            .collect()
    }

    fn circle(x: f64, y: f64, r: f64) -> Vec<Curve> {
        vec![Curve::Circle {
            center: [x, y, 0.0],
            radius: r,
        }]
    }

    const Z: [f64; 3] = [0.0, 0.0, 1.0];

    #[test]
    fn extrude_a_block_and_name_every_face() {
        let made = extrude(&[rectangle(96.0, 56.0)], Z, 20.0).unwrap();
        let props = properties(&made.shape).unwrap();
        assert!(
            (props.volume - 96.0 * 56.0 * 20.0).abs() < 1e-6,
            "{props:?}"
        );
        assert_eq!((props.faces, props.solids), (6, 1));
        // Four sides from four lines, plus two caps: every face once.
        let mut faces: Vec<u32> = made.history.iter().map(|p| p.1).collect();
        faces.sort_unstable();
        assert_eq!(faces, [0, 1, 2, 3, 4, 5]);
        let sources: Vec<u32> = made.history.iter().map(|p| p.0).collect();
        assert_eq!(sources, [0, 1, 2, 3, 4, 5]);
    }

    const AXIS_ORIGIN: [f64; 3] = [0.0; 3];
    const Y: [f64; 3] = [0.0, 1.0, 0.0];

    #[test]
    fn revolve_a_rectangle_into_a_cylinder() {
        let made = revolve_profile(&[rectangle(5.0, 10.0)], Z, AXIS_ORIGIN, Y, 360.0).unwrap();
        let props = properties(&made.shape).unwrap();
        let expected = std::f64::consts::PI * 25.0 * 10.0;
        assert!((props.volume - expected).abs() < 1e-6, "{props:?}");
        // The two ends and the wall; the line on the axis sweeps nothing.
        assert_eq!((props.faces, props.solids), (3, 1));
        let mut sources: Vec<u32> = made.history.iter().map(|p| p.0).collect();
        sources.sort_unstable();
        assert_eq!(sources, [0, 1, 2], "{:?}", made.history);
    }

    #[test]
    fn a_revolved_arc_is_a_true_sphere() {
        // A half disc, its diameter on the axis: counter-clockwise from the
        // bottom of the axis round through +X to the top, then back along it.
        let profile = vec![
            Curve::Arc {
                center: [0.0, 0.0, 0.0],
                start: [0.0, -5.0, 0.0],
                end: [0.0, 5.0, 0.0],
            },
            Curve::Line {
                start: [0.0, 5.0, 0.0],
                end: [0.0, -5.0, 0.0],
            },
        ];
        let made = revolve_profile(&[profile], Z, AXIS_ORIGIN, Y, 360.0).unwrap();
        let props = properties(&made.shape).unwrap();
        let expected = 4.0 / 3.0 * std::f64::consts::PI * 125.0;
        assert!((props.volume - expected).abs() < 1e-6, "{props:?}");
        assert_eq!(props.faces, 1);
        assert_eq!(made.history, [(0, 0)]);
    }

    #[test]
    fn a_partial_turn_has_a_start_and_an_end_cap() {
        let made = revolve_profile(&[rectangle(5.0, 10.0)], Z, AXIS_ORIGIN, Y, 90.0).unwrap();
        let props = properties(&made.shape).unwrap();
        let expected = std::f64::consts::PI * 25.0 * 10.0 / 4.0;
        assert!((props.volume - expected).abs() < 1e-6, "{props:?}");
        assert_eq!(props.faces, 5);
        // Four curves, so the caps are sources 4 and 5.
        let mut sources: Vec<u32> = made.history.iter().map(|p| p.0).collect();
        sources.sort_unstable();
        assert_eq!(sources, [0, 1, 2, 4, 5], "{:?}", made.history);
    }

    #[test]
    fn a_profile_that_crosses_the_axis_or_a_bad_angle_is_refused() {
        let crossing: Vec<Curve> = {
            let p = [
                [-2.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
                [3.0, 10.0, 0.0],
                [-2.0, 10.0, 0.0],
            ];
            (0..4)
                .map(|i| Curve::Line {
                    start: p[i],
                    end: p[(i + 1) % 4],
                })
                .collect()
        };
        assert!(revolve_profile(&[crossing], Z, AXIS_ORIGIN, Y, 360.0).is_err());
        for angle in [0.0, -10.0, 361.0, f64::NAN] {
            assert!(
                revolve_profile(&[rectangle(5.0, 10.0)], Z, AXIS_ORIGIN, Y, angle).is_err(),
                "{angle}"
            );
        }
    }

    #[test]
    fn a_hole_and_an_arc_profile() {
        // A plate with a through hole: rectangle, then a clockwise hole.
        let made = extrude(&[rectangle(40.0, 30.0), circle(20.0, 15.0, 5.0)], Z, 10.0).unwrap();
        let props = properties(&made.shape).unwrap();
        let expected = 40.0 * 30.0 * 10.0 - std::f64::consts::PI * 25.0 * 10.0;
        assert!(
            (props.volume - expected).abs() < 1e-3,
            "{} vs {expected}",
            props.volume
        );
        // A half-disc: line and arc.
        let half = vec![
            Curve::Line {
                start: [-5.0, 0.0, 0.0],
                end: [5.0, 0.0, 0.0],
            },
            Curve::Arc {
                center: [0.0, 0.0, 0.0],
                start: [5.0, 0.0, 0.0],
                end: [-5.0, 0.0, 0.0],
            },
        ];
        let made = extrude(&[half], Z, 2.0).unwrap();
        let v = properties(&made.shape).unwrap().volume;
        assert!((v - std::f64::consts::PI * 25.0).abs() < 1e-3, "{v}");
    }

    #[test]
    fn cut_a_pocket_and_follow_the_faces() {
        let block = extrude(&[rectangle(96.0, 56.0)], Z, 20.0).unwrap();
        let pocket = vec![
            Curve::Line {
                start: [28.0, 18.0, 20.0],
                end: [68.0, 18.0, 20.0],
            },
            Curve::Line {
                start: [68.0, 18.0, 20.0],
                end: [68.0, 38.0, 20.0],
            },
            Curve::Line {
                start: [68.0, 38.0, 20.0],
                end: [28.0, 38.0, 20.0],
            },
            Curve::Line {
                start: [28.0, 38.0, 20.0],
                end: [28.0, 18.0, 20.0],
            },
        ];
        let tool = extrude(&[pocket], Z, -8.0).unwrap();
        let cut = boolean(&block.shape, &tool.shape, BooleanOp::Cut).unwrap();
        let props = properties(&cut.shape).unwrap();
        assert!((props.volume - (96.0 * 56.0 * 20.0 - 40.0 * 20.0 * 8.0)).abs() < 1e-6);
        // 6 block faces + 4 pocket walls + pocket floor.
        assert_eq!(props.faces, 11);
        // The block's four sides and bottom carry over; its top becomes the
        // top with a hole; the tool's top cap is gone.
        let from_block = cut.history.iter().filter(|p| p.0 < 6).count();
        assert_eq!(from_block, 6, "{:?}", cut.history);
        let mesh = mesh(&cut.shape, 0.1).unwrap();
        assert_eq!(mesh.face_count, 11);
        assert!(!mesh.indices.is_empty());
    }

    #[test]
    fn revolve_a_drilled_hole_shape() {
        // Half-section of a Ø10 × 20 hole with a 118° point, axis along -Z.
        let r = 5.0;
        let tip = r / (59f64.to_radians()).tan();
        let profile = [
            [0.0, 0.0, 0.0],
            [r, 0.0, 0.0],
            [r, 0.0, -20.0],
            [0.0, 0.0, -20.0 - tip],
        ];
        let made = revolve(&profile, [0.0; 3], [0.0, 0.0, -1.0]).unwrap();
        let props = properties(&made.shape).unwrap();
        let expected = std::f64::consts::PI * r * r * (20.0 + tip / 3.0);
        assert!(
            (props.volume - expected).abs() < 1e-6,
            "{} vs {expected}",
            props.volume
        );
        // Top, wall and tip faces from edges 0, 1, 2; the axis edge sweeps none.
        let mut sources: Vec<u32> = made.history.iter().map(|p| p.0).collect();
        sources.sort_unstable();
        assert_eq!(sources, [0, 1, 2], "{:?}", made.history);
        assert_eq!(props.faces, 3);
    }

    #[test]
    fn shell_a_block_open_at_the_top() {
        let block = extrude(&[rectangle(20.0, 10.0)], Z, 5.0).unwrap();
        let (_, top) = *block.history.iter().find(|p| p.0 == 5).unwrap();
        let hollow = shell(&block.shape, &[top], 1.0).unwrap();
        let p = properties(&hollow.shape).unwrap();
        // A box 20 × 10 × 5 less the cavity 18 × 8 × 4 open at the top.
        assert!(
            (p.volume - (1000.0 - 18.0 * 8.0 * 4.0)).abs() < 1e-3,
            "{}",
            p.volume
        );
        // 5 outer faces, 5 inner faces and the rim round the opening.
        assert_eq!(p.faces, 11, "{:?}", hollow.history);
        assert_eq!(hollow.history.len(), 11);
        println!("{:?}", hollow.history);
        // Face `top` of 6 is the rim, traced as source `2 * 6 + top`.
        assert!(
            hollow.history.contains(&(12 + top, top)),
            "{:?}",
            hollow.history
        );
        let error = shell(&block.shape, &[top], 6.0).unwrap_err();
        assert!(error.to_string().contains("thicker"), "{error}");
        assert!(shell(&block.shape, &[], 1.0).is_err());
    }

    #[test]
    fn chamfer_and_fillet_the_top_edges() {
        let block = extrude(&[rectangle(20.0, 10.0)], Z, 5.0).unwrap();
        let (_, top) = *block.history.iter().find(|p| p.0 == 5).unwrap();
        let joins = edges(&block.shape).unwrap();
        assert_eq!(joins.len(), 12);
        let around_top: Vec<u32> = joins
            .iter()
            .enumerate()
            .filter(|(_, (a, b))| *a == top || *b == top)
            .map(|(i, _)| u32::try_from(i).unwrap())
            .collect();
        assert_eq!(around_top.len(), 4);
        let chamfered = blend(&block.shape, &around_top, Blend::Chamfer(0.5)).unwrap();
        let p = properties(&chamfered.shape).unwrap();
        // Each chamfer removes a 0.5 × 0.5 right triangle along its edge;
        // where two meet at a corner they overlap in a pyramid of d³/3.
        let removed = 0.125 * (2.0 * 20.0 + 2.0 * 10.0) - 4.0 * 0.5f64.powi(3) / 3.0;
        assert!((p.volume - (1000.0 - removed)).abs() < 1e-3, "{}", p.volume);
        assert_eq!(p.faces, 10, "6 faces plus 4 chamfers");
        let made: Vec<u32> = chamfered
            .history
            .iter()
            .filter(|s| s.0 >= 6)
            .map(|s| s.0)
            .collect();
        assert_eq!(
            made.len(),
            4,
            "each chamfer face traced to its edge: {:?}",
            chamfered.history
        );
        let filleted = blend(&block.shape, &around_top, Blend::Fillet(1.0)).unwrap();
        assert_eq!(properties(&filleted.shape).unwrap().faces, 10);
        let error = blend(&block.shape, &around_top, Blend::Fillet(8.0)).unwrap_err();
        assert!(error.to_string().contains("fillet"), "{error}");
    }

    #[test]
    fn a_moved_copy_keeps_its_faces_in_order() {
        let block = extrude(&[rectangle(10.0, 10.0)], Z, 5.0).unwrap();
        let moved = translate(&block.shape, [20.0, 0.0, 0.0]).unwrap();
        let p = properties(&moved).unwrap();
        assert!((p.min[0] - 20.0).abs() < 1e-9 && (p.volume - 500.0).abs() < 1e-9);
        let (_, top) = *block.history.iter().find(|s| s.0 == 5).unwrap();
        let (point, normal) = face_plane(&moved, top).unwrap();
        assert!(
            (point[2] - 5.0).abs() < 1e-9 && (normal[2] - 1.0).abs() < 1e-12,
            "the same face, moved"
        );
    }

    #[test]
    fn edges_as_polylines() {
        let disc = extrude(&[circle(0.0, 0.0, 5.0)], Z, 2.0).unwrap();
        let lines = edge_polylines(&disc.shape, 0.01).unwrap();
        assert_eq!(lines.len(), edges(&disc.shape).unwrap().len());
        // The two circles are finely sampled; every point lies on radius 5.
        let circles: Vec<&Vec<f32>> = lines.iter().filter(|l| l.len() > 30).collect();
        assert_eq!(circles.len(), 2);
        for p in circles[0].chunks(3) {
            assert!((f64::from(p[0]).hypot(f64::from(p[1])) - 5.0).abs() < 0.02);
        }
    }

    #[test]
    fn outlines_offset_outwards_with_round_corners() {
        let block = extrude(&[rectangle(20.0, 10.0)], Z, 5.0).unwrap();
        let (_, top) = *block.history.iter().find(|s| s.0 == 5).unwrap();
        let exact = face_outline(&block.shape, top, 0.0).unwrap();
        assert_eq!(exact.len(), 4);
        let grown = face_outline(&block.shape, top, 3.0).unwrap();
        // Four sides pushed out by 3, joined by four R3 corner arcs.
        let arcs: Vec<_> = grown
            .iter()
            .filter(|s| matches!(s, Segment::Arc { .. }))
            .collect();
        assert_eq!((grown.len(), arcs.len()), (8, 4), "{grown:?}");
        for s in &grown {
            if let Segment::Arc { start, center, .. } = s {
                assert!(((start[0] - center[0]).hypot(start[1] - center[1]) - 3.0).abs() < 1e-7);
            }
        }
        // Connected end to end, and closed.
        let ends = |s: &Segment| match *s {
            Segment::Line { start, end } | Segment::Arc { start, end, .. } => (start, end),
        };
        for pair in grown.windows(2) {
            let ((_, a), (b, _)) = (ends(&pair[0]), ends(&pair[1]));
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-7);
        }
        let x: Vec<f64> = grown.iter().map(|s| ends(s).0[0]).collect();
        assert!(x.iter().copied().fold(f64::MAX, f64::min) < -2.999);
        assert!(x.iter().copied().fold(f64::MIN, f64::max) > 22.999);
        // Inwards: a 20 × 10 face shrinks to 14 × 4 at 3 mm, and vanishes
        // at 5 mm.
        let shrunk = face_outline(&block.shape, top, -3.0).unwrap();
        let xs: Vec<f64> = shrunk.iter().map(|s| ends(s).0[0]).collect();
        assert!(
            (xs.iter().copied().fold(f64::MAX, f64::min) - 3.0).abs() < 1e-7,
            "{shrunk:?}"
        );
        assert!(matches!(
            face_outline(&block.shape, top, -5.0),
            Err(OcctError::ModelFailed(_))
        ));
    }

    #[test]
    fn a_face_with_a_hole_offsets_both_loops() {
        let plate = extrude(&[rectangle(40.0, 30.0), circle(20.0, 15.0, 5.0)], Z, 10.0).unwrap();
        let (_, top) = *plate.history.iter().find(|p| p.0 == 6).unwrap();
        let loops = face_loops(&plate.shape, top, 1.0).unwrap();
        assert_eq!(loops.len(), 2, "{loops:?}");
        let radii: Vec<f64> = loops
            .iter()
            .flatten()
            .filter_map(|s| match s {
                Segment::Arc { start, center, .. } => {
                    Some((start[0] - center[0]).hypot(start[1] - center[1]))
                }
                Segment::Line { .. } => None,
            })
            .collect();
        // The hole shrinks to R4 and nothing grows past R5; the outer
        // corners grow R1 arcs.
        assert!(radii.iter().any(|r| (r - 4.0).abs() < 1e-7), "{radii:?}");
        assert!(radii.iter().all(|r| *r < 5.0), "a hole grew: {radii:?}");
        assert!(radii.iter().any(|r| (r - 1.0).abs() < 1e-7), "{radii:?}");
    }

    #[test]
    fn a_section_has_every_loop() {
        // A 20 x 10 block with a hole is two loops at mid-height.
        let block = extrude(&[rectangle(20.0, 10.0)], Z, 5.0).unwrap();
        let hole = vec![Curve::Circle {
            center: [10.0, 5.0, -1.0],
            radius: 2.0,
        }];
        let pin = extrude(&[hole], Z, 7.0).unwrap();
        let holed = boolean(&block.shape, &pin.shape, BooleanOp::Cut).unwrap();
        let loops = section_loops(&holed.shape, 2.5).unwrap();
        assert_eq!(loops.len(), 2, "{loops:?}");
        assert!(matches!(
            section_loops(&holed.shape, 50.0),
            Err(OcctError::ModelFailed(_))
        ));
    }

    #[test]
    fn heights_follow_the_exact_solid() {
        let block = extrude(&[rectangle(20.0, 10.0)], Z, 5.0).unwrap();
        let (_, top) = *block.history.iter().find(|p| p.0 == 5).unwrap();
        let joins = edges(&block.shape).unwrap();
        let around: Vec<u32> = joins
            .iter()
            .enumerate()
            .filter(|(_, (a, b))| *a == top || *b == top)
            .map(|(i, _)| u32::try_from(i).unwrap())
            .collect();
        let chamfered = blend(&block.shape, &around, Blend::Chamfer(0.5)).unwrap();
        let points = [[10.0, 5.0], [0.2, 5.0], [25.0, 5.0]];
        let above = heights(&chamfered.shape, &points, true).unwrap();
        assert!((above[0].unwrap() - 5.0).abs() < 1e-7, "{above:?}");
        // On the chamfer, 0.2 mm in from the edge: 0.5 − 0.2 mm below the top.
        assert!((above[1].unwrap() - 4.7).abs() < 1e-7, "{above:?}");
        assert_eq!(above[2], None);
        let below = heights(&chamfered.shape, &points, false).unwrap();
        assert!(below[0].unwrap().abs() < 1e-7, "{below:?}");
    }

    #[test]
    fn a_section_ignores_chamfered_edges() {
        let block = extrude(&[rectangle(20.0, 10.0)], Z, 5.0).unwrap();
        let (_, top) = *block.history.iter().find(|p| p.0 == 5).unwrap();
        let joins = edges(&block.shape).unwrap();
        let around: Vec<u32> = joins
            .iter()
            .enumerate()
            .filter(|(_, (a, b))| *a == top || *b == top)
            .map(|(i, _)| u32::try_from(i).unwrap())
            .collect();
        let chamfered = blend(&block.shape, &around, Blend::Chamfer(0.5)).unwrap();
        // The top face is inset by the chamfer; the wall at mid-height is not.
        let top_now = chamfered.history.iter().find(|p| p.0 == top).unwrap().1;
        let face = face_outline(&chamfered.shape, top_now, 0.0).unwrap();
        let xs = |loop_: &[Segment]| {
            loop_
                .iter()
                .map(|s| match s {
                    Segment::Line { start, .. } | Segment::Arc { start, .. } => start[0],
                })
                .fold(f64::MIN, f64::max)
        };
        assert!((xs(&face) - 19.5).abs() < 1e-7);
        let wall = section_outline(&chamfered.shape, 2.5, 0.0).unwrap();
        assert!((xs(&wall) - 20.0).abs() < 1e-7, "{wall:?}");
        let offset = section_outline(&chamfered.shape, 2.5, 3.0).unwrap();
        assert!((xs(&offset) - 23.0).abs() < 1e-7);
        assert!(matches!(
            section_outline(&chamfered.shape, 50.0, 0.0),
            Err(OcctError::ModelFailed(_))
        ));
    }

    #[test]
    fn face_planes_point_outwards() {
        let made = extrude(&[rectangle(10.0, 10.0)], Z, 5.0).unwrap();
        let (_, end) = *made.history.iter().find(|p| p.0 == 5).unwrap();
        let (point, normal) = face_plane(&made.shape, end).unwrap();
        assert!(
            (point[2] - 5.0).abs() < 1e-9 && (normal[2] - 1.0).abs() < 1e-12,
            "{point:?} {normal:?}"
        );
        let (_, start) = *made.history.iter().find(|p| p.0 == 4).unwrap();
        let (_, normal) = face_plane(&made.shape, start).unwrap();
        assert!(
            (normal[2] + 1.0).abs() < 1e-12,
            "the bottom faces down: {normal:?}"
        );
        let disc = extrude(&[circle(0.0, 0.0, 3.0)], Z, 2.0).unwrap();
        let (_, side) = *disc.history.iter().find(|p| p.0 == 0).unwrap();
        assert!(matches!(
            face_plane(&disc.shape, side),
            Err(OcctError::ModelFailed(_))
        ));
        assert!(face_plane(&disc.shape, 99).is_err());
    }

    #[test]
    fn failures_explain_themselves() {
        let open = vec![Curve::Line {
            start: [0.0; 3],
            end: [1.0, 0.0, 0.0],
        }];
        let error = extrude(&[open], Z, 1.0).unwrap_err();
        assert!(
            matches!(error, OcctError::ModelFailed(_) | OcctError::Kernel(_)),
            "{error:?}"
        );
        let a = extrude(&[rectangle(10.0, 10.0)], Z, 5.0).unwrap();
        let b = extrude(&[rectangle(10.0, 10.0)], Z, 5.0).unwrap();
        let error = boolean(&a.shape, &b.shape, BooleanOp::Cut).unwrap_err();
        assert!(
            error.to_string().contains("whole body") || error.to_string().contains("no solid"),
            "{error}"
        );
    }

    #[test]
    fn stacked_extrusions_merge_into_one_clean_solid() {
        let low = extrude(&[rectangle(20.0, 20.0)], Z, 5.0).unwrap();
        let high: Vec<Curve> = rectangle(20.0, 20.0)
            .into_iter()
            .map(|c| match c {
                Curve::Line { start, end } => Curve::Line {
                    start: [start[0], start[1], 5.0],
                    end: [end[0], end[1], 5.0],
                },
                other => other,
            })
            .collect();
        let high = extrude(&[high], Z, 5.0).unwrap();
        let fused = boolean(&low.shape, &high.shape, BooleanOp::Fuse).unwrap();
        let props = properties(&fused.shape).unwrap();
        assert!((props.volume - 4000.0).abs() < 1e-6);
        assert_eq!(props.faces, 6, "coplanar sides merge");
    }
}
