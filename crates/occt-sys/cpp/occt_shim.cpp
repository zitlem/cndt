// SPDX-License-Identifier: AGPL-3.0-or-later
//
// The C ABI wall between Rust and OpenCascade.
//
// Rules for every function in this file:
// - It is `extern "C"` and takes only plain C types.
// - It catches every C++ exception. Nothing may unwind into Rust.
// - It reports failure as a status code plus a NUL-terminated message.
// - It never writes past `err_len` bytes of `err`.
// - Memory it hands out is freed by a matching `cndt_occt_free_*` function.
//
// OpenCascade's data exchange code is not thread-safe; the Rust side holds a
// process-wide lock around every call (see src/lib.rs).

#include <BRepAdaptor_Curve.hxx>
#include <BRepAdaptor_Surface.hxx>
#include <GCPnts_QuasiUniformDeflection.hxx>
#include <BRepAlgoAPI_Common.hxx>
#include <BRepAlgoAPI_Defeaturing.hxx>
#include <BRepAlgoAPI_Cut.hxx>
#include <BRepAlgoAPI_Section.hxx>
#include <ShapeAnalysis_FreeBounds.hxx>
#include <TopTools_HSequenceOfShape.hxx>
#include <BRepAlgoAPI_Fuse.hxx>
#include <BRepBndLib.hxx>
#include <BRepBuilderAPI_MakeEdge.hxx>
#include <BRepBuilderAPI_MakeFace.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepBuilderAPI_MakeVertex.hxx>
#include <BRepBuilderAPI_MakeSolid.hxx>
#include <BRepBuilderAPI_Sewing.hxx>
#include <ShapeFix_Shape.hxx>
#include <TopoDS_Shell.hxx>
#include <TopoDS_Solid.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepOffsetAPI_MakeOffset.hxx>
#include <BRepOffsetAPI_MakePipe.hxx>
#include <BRepBuilderAPI_MakeWire.hxx>
#include <BRepClass3d_SolidClassifier.hxx>
#include <BRepOffsetAPI_DraftAngle.hxx>
#include <BRepLib.hxx>
#include <HLRAlgo_Projector.hxx>
#include <HLRBRep_Algo.hxx>
#include <HLRBRep_HLRToShape.hxx>
#include <BRepOffsetAPI_MakeThickSolid.hxx>
#include <gp_Cylinder.hxx>
#include <gp_Pln.hxx>
#include <BRepOffsetAPI_ThruSections.hxx>
#include <BRepTools.hxx>
#include <BRepTools_WireExplorer.hxx>
#include <GeomAPI_Interpolate.hxx>
#include <gp_Elips.hxx>
#include <utility>
#include <TColgp_HArray1OfPnt.hxx>
#include <GeomAbs_CurveType.hxx>
#include <GeomAbs_JoinType.hxx>
#include <BRepExtrema_DistShapeShape.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS_Vertex.hxx>
#include <BRepFilletAPI_MakeChamfer.hxx>
#include <BRepFilletAPI_MakeFillet.hxx>
#include <BRepGProp.hxx>
#include <TopTools_IndexedDataMapOfShapeListOfShape.hxx>
#include <BRepPrimAPI_MakePrism.hxx>
#include <BRepPrimAPI_MakeRevol.hxx>
#include <gp_Ax1.hxx>
#include <IntCurvesFace_ShapeIntersector.hxx>
#include <gp_Lin.hxx>
#include <limits>
#include <GProp_GProps.hxx>
#include <TopTools_ListOfShape.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Wire.hxx>
#include <GeomAbs_SurfaceType.hxx>
#include <gp_Ax2.hxx>
#include <gp_Circ.hxx>
#include <gp_Dir.hxx>
#include <gp_Cylinder.hxx>
#include <gp_Pln.hxx>
#include <gp_Vec.hxx>
#include <BRepMesh_IncrementalMesh.hxx>
#include <BRep_Tool.hxx>
#include <Bnd_Box.hxx>
#include <IFSelect_ReturnStatus.hxx>
#include <Interface_Static.hxx>
#include <Message.hxx>
#include <Message_Messenger.hxx>
#include <Message_PrinterOStream.hxx>
#include <Poly_Triangulation.hxx>
#include <STEPControl_Reader.hxx>
#include <IGESControl_Reader.hxx>
#include <STEPControl_Writer.hxx>
#include <ShapeAnalysis.hxx>
#include <Standard_Failure.hxx>
#include <Standard_Version.hxx>
#include <TopAbs_ShapeEnum.hxx>
#include <TopExp.hxx>
#include <TopLoc_Location.hxx>
#include <TopTools_IndexedMapOfShape.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Face.hxx>
#include <TopoDS_Shape.hxx>
#include <gp_Pnt.hxx>
#include <gp_Trsf.hxx>

#include <algorithm>
#include <atomic>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <exception>
#include <memory>
#include <mutex>
#include <sstream>
#include <string>
#include <system_error>
#include <thread>
#include <utility>
#include <vector>

namespace {

// Status codes. Keep in step with `status` in src/lib.rs.
constexpr int kOk = 0;
constexpr int kReadFailed = 1;
constexpr int kNoShapes = 2;
constexpr int kKernelError = 3;
constexpr int kBadArgument = 4;
constexpr int kMeshFailed = 5;
constexpr int kModelFailed = 6;

void set_error(char* err, std::size_t err_len, const char* message) {
    if (err == nullptr || err_len == 0) {
        return;
    }
    if (message == nullptr) {
        message = "unknown error";
    }
    std::strncpy(err, message, err_len - 1);
    err[err_len - 1] = '\0';
}

// OpenCascade prints warnings and errors to the console by default. A library
// must not write to the terminal behind the app's back, so the console
// printer is removed once. Failures still reach Rust as status codes.
void silence_console_output() {
    static std::once_flag once;
    std::call_once(once, [] {
        Message::DefaultMessenger()->RemovePrinters(STANDARD_TYPE(Message_PrinterOStream));
    });
}

std::uint32_t count_unique(const TopoDS_Shape& shape, TopAbs_ShapeEnum kind) {
    TopTools_IndexedMapOfShape map;
    TopExp::MapShapes(shape, kind, map);
    return static_cast<std::uint32_t>(map.Extent());
}

// Reads a STEP file into `shape`, in millimetres. Returns a status code.
// May throw; callers catch.
int read_step_shape(const char* path, TopoDS_Shape& shape, char* err, std::size_t err_len) {
    silence_console_output();
    STEPControl_Reader reader;
    // The core works in millimetres (architecture rule 10). Set after the
    // reader exists, because creating it registers this parameter.
    Interface_Static::SetCVal("xstep.cascade.unit", "MM");

    if (reader.ReadFile(path) != IFSelect_RetDone) {
        set_error(err, err_len, "the file could not be read as STEP");
        return kReadFailed;
    }
    reader.TransferRoots();
    if (reader.NbShapes() == 0) {
        set_error(err, err_len, "the file contains no shapes");
        return kNoShapes;
    }
    shape = reader.OneShape();
    return kOk;
}


}  // namespace

extern "C" {
// Owns a mesh's arrays. Opaque to Rust.
struct cndt_mesh {
    std::vector<float> positions;          // x, y, z per vertex
    std::vector<std::uint32_t> indices;    // three per triangle
    std::vector<std::uint32_t> triangle_faces;  // face index per triangle
    std::uint32_t face_count = 0;
};

// Read-only view of a mesh. Layout must match `RawMeshView` in src/lib.rs.
struct cndt_mesh_view {
    const float* positions;
    std::size_t positions_len;
    const std::uint32_t* indices;
    std::size_t indices_len;
    const std::uint32_t* triangle_faces;
    std::size_t triangle_faces_len;
    std::uint32_t face_count;
};
}

namespace {

// Triangulates every face of `shape` for display. May throw; callers catch.
int mesh_shape(
    const TopoDS_Shape& shape,
    double deflection,
    cndt_mesh** handle,
    cndt_mesh_view* view,
    char* err,
    std::size_t err_len) {
        // Sequential meshing keeps the result identical on every run.
        BRepMesh_IncrementalMesh mesher(shape, deflection, Standard_False, 0.35, Standard_False);
        if (!mesher.IsDone()) {
            set_error(err, err_len, "the shape could not be triangulated");
            return kMeshFailed;
        }

        // Owned here until success, so an exception cannot leak it.
        auto mesh = std::make_unique<cndt_mesh>();
        TopTools_IndexedMapOfShape faces;
        TopExp::MapShapes(shape, TopAbs_FACE, faces);
        mesh->face_count = static_cast<std::uint32_t>(faces.Extent());

        for (int face_index = 1; face_index <= faces.Extent(); ++face_index) {
            const TopoDS_Face& face = TopoDS::Face(faces(face_index));
            TopLoc_Location location;
            const Handle(Poly_Triangulation) triangulation = BRep_Tool::Triangulation(face, location);
            if (triangulation.IsNull()) {
                continue;  // A face without triangles is skipped, not fatal.
            }
            const gp_Trsf transform = location.Transformation();
            const auto base = static_cast<std::uint32_t>(mesh->positions.size() / 3);
            for (int node = 1; node <= triangulation->NbNodes(); ++node) {
                const gp_Pnt point = triangulation->Node(node).Transformed(transform);
                mesh->positions.push_back(static_cast<float>(point.X()));
                mesh->positions.push_back(static_cast<float>(point.Y()));
                mesh->positions.push_back(static_cast<float>(point.Z()));
            }
            // A reversed face lists its triangles the other way round; swap
            // two corners so every triangle faces outwards.
            const bool reversed = face.Orientation() == TopAbs_REVERSED;
            for (int triangle = 1; triangle <= triangulation->NbTriangles(); ++triangle) {
                int a = 0;
                int b = 0;
                int c = 0;
                triangulation->Triangle(triangle).Get(a, b, c);
                if (reversed) {
                    std::swap(b, c);
                }
                mesh->indices.push_back(base + static_cast<std::uint32_t>(a - 1));
                mesh->indices.push_back(base + static_cast<std::uint32_t>(b - 1));
                mesh->indices.push_back(base + static_cast<std::uint32_t>(c - 1));
                mesh->triangle_faces.push_back(static_cast<std::uint32_t>(face_index - 1));
            }
        }

        view->positions = mesh->positions.data();
        view->positions_len = mesh->positions.size();
        view->indices = mesh->indices.data();
        view->indices_len = mesh->indices.size();
        view->triangle_faces = mesh->triangle_faces.data();
        view->triangle_faces_len = mesh->triangle_faces.size();
        view->face_count = mesh->face_count;
        *handle = mesh.release();
        return kOk;
}
}  // namespace

extern "C" {

// Layout must match `RawSummary` in src/lib.rs.
struct cndt_shape_summary {
    std::uint32_t solids;
    std::uint32_t shells;
    std::uint32_t faces;
    std::uint32_t edges;
    std::uint32_t vertices;
    double min[3];
    double max[3];
    std::uint8_t has_bounds;
};

const char* cndt_occt_version(void) {
    return OCC_VERSION_COMPLETE;
}

int cndt_occt_read_step(const char* path, cndt_shape_summary* out, char* err, std::size_t err_len) {
    if (path == nullptr || out == nullptr) {
        set_error(err, err_len, "null argument");
        return kBadArgument;
    }
    try {
        TopoDS_Shape shape;
        const int status = read_step_shape(path, shape, err, err_len);
        if (status != kOk) {
            return status;
        }

        out->solids = count_unique(shape, TopAbs_SOLID);
        out->shells = count_unique(shape, TopAbs_SHELL);
        out->faces = count_unique(shape, TopAbs_FACE);
        out->edges = count_unique(shape, TopAbs_EDGE);
        out->vertices = count_unique(shape, TopAbs_VERTEX);

        Bnd_Box box;
        BRepBndLib::AddOptimal(shape, box, Standard_False, Standard_False);
        if (box.IsVoid()) {
            out->has_bounds = 0;
        } else {
            box.Get(out->min[0], out->min[1], out->min[2], out->max[0], out->max[1], out->max[2]);
            out->has_bounds = 1;
        }
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Reads a STEP file and triangulates every face for display.
//
// `deflection` is the largest allowed distance in millimetres between the
// triangles and the true surface. On success `*handle` owns the mesh and
// `*view` points into it; free it with `cndt_occt_free_mesh`. Faces are
// numbered in OpenCascade's deterministic map order, and each face has its
// own vertices, so normals stay sharp across face edges.
int cndt_occt_mesh_step(
    const char* path,
    double deflection,
    cndt_mesh** handle,
    cndt_mesh_view* view,
    char* err,
    std::size_t err_len) {
    if (path == nullptr || handle == nullptr || view == nullptr || !(deflection > 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *handle = nullptr;
    try {
        TopoDS_Shape shape;
        const int status = read_step_shape(path, shape, err, err_len);
        if (status != kOk) {
            return status;
        }

        return mesh_shape(shape, deflection, handle, view, err, err_len);
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

void cndt_occt_free_mesh(cndt_mesh* handle) {
    delete handle;
}

// ---- Solid modelling ----
//
// Shapes cross to Rust as owned `cndt_shape` handles. Every operation also
// returns its history as (source, face) pairs, so the Rust side can name each
// face by where it came from (decision 0012). Face numbers are positions in
// OpenCascade's face map of the result, which is deterministic.

// An owned shape. Opaque to Rust; free with `cndt_occt_free_shape`.
struct cndt_shape {
    TopoDS_Shape shape;
};

// Owned history pairs. Opaque to Rust; free with `cndt_occt_free_history`.
struct cndt_history {
    std::vector<std::uint32_t> pairs;  // source, face, source, face, ...
};

// One profile curve in model coordinates. Layout must match `RawCurve` in
// src/lib.rs.
//  kind 0: line from p0 to p1
//  kind 1: arc around p0, counter-clockwise about the normal, from p1 to p2
//  kind 2: full circle around p0 with `radius`
//  kind 3: smooth curve through `point_count` points at `points` (x, y, z
//          each); a closed loop if `closed`, the first point not repeated
struct cndt_curve {
    std::int32_t kind;
    double p0[3];
    double p1[3];
    double p2[3];
    double radius;
    const double* points;
    std::size_t point_count;
    std::int32_t closed;
};

// Volume and bounds of a shape. Layout must match `RawProperties`.
struct cndt_properties {
    double volume;
    double min[3];
    double max[3];
    std::uint32_t faces;
    std::uint32_t solids;
};

void cndt_occt_free_shape(cndt_shape* shape) {
    delete shape;
}

void cndt_occt_free_history(cndt_history* history) {
    delete history;
}

void cndt_occt_history_view(const cndt_history* history, const std::uint32_t** pairs, std::size_t* len) {
    if (history == nullptr || pairs == nullptr || len == nullptr) {
        return;
    }
    *pairs = history->pairs.data();
    *len = history->pairs.size();
}

}  // extern "C"

namespace {

gp_Pnt point(const double p[3]) {
    return gp_Pnt(p[0], p[1], p[2]);
}

TopoDS_Edge make_edge(const cndt_curve& curve, const gp_Dir& normal) {
    switch (curve.kind) {
        case 0:
            return BRepBuilderAPI_MakeEdge(point(curve.p0), point(curve.p1)).Edge();
        case 1: {
            const gp_Pnt center = point(curve.p0);
            const gp_Pnt start = point(curve.p1);
            const gp_Vec x(center, start);
            const gp_Circ circle(gp_Ax2(center, normal, gp_Dir(x)), x.Magnitude());
            return BRepBuilderAPI_MakeEdge(circle, start, point(curve.p2)).Edge();
        }
        case 2:
            return BRepBuilderAPI_MakeEdge(gp_Circ(gp_Ax2(point(curve.p0), normal), curve.radius)).Edge();
        case 4: {
            const gp_Pnt center = point(curve.p0);
            const gp_Vec first(center, point(curve.p1));
            double major = first.Magnitude();
            double minor = curve.radius;
            gp_Dir x(first);
            // The kernel wants the longer semi-axis first.
            if (minor > major) {
                x = gp_Dir(gp_Vec(normal).Crossed(first));
                std::swap(major, minor);
            }
            return BRepBuilderAPI_MakeEdge(gp_Elips(gp_Ax2(center, normal, x), major, minor)).Edge();
        }
        case 3: {
            if (curve.points == nullptr || curve.point_count < 3) {
                throw Standard_Failure("a spline needs at least three points");
            }
            Handle(TColgp_HArray1OfPnt) through = new TColgp_HArray1OfPnt(1, static_cast<Standard_Integer>(curve.point_count));
            for (std::size_t i = 0; i < curve.point_count; ++i) {
                through->SetValue(static_cast<Standard_Integer>(i + 1), point(curve.points + 3 * i));
            }
            GeomAPI_Interpolate interpolate(through, curve.closed != 0, 1e-7);
            if (curve.closed == 0) {
                // An open spline leaves its first and last points along the chord to the
                // neighbouring point, the end direction the sketch draws and its end
                // tangent constraint uses (decision 0034).
                const std::size_t n = curve.point_count;
                const gp_Vec first(point(curve.points), point(curve.points + 3));
                const gp_Vec last(point(curve.points + 3 * (n - 2)), point(curve.points + 3 * (n - 1)));
                if (first.Magnitude() > 1e-9 && last.Magnitude() > 1e-9) {
                    interpolate.Load(first, last, Standard_True);
                }
            }
            interpolate.Perform();
            if (!interpolate.IsDone()) {
                throw Standard_Failure("the spline could not be fitted through its points");
            }
            return BRepBuilderAPI_MakeEdge(interpolate.Curve()).Edge();
        }
        default:
            throw Standard_Failure("unknown curve kind");
    }
}

// The face map index (0-based) of each face, for history lookups.
std::vector<std::uint32_t> faces_of(const TopTools_ListOfShape& shapes, const TopTools_IndexedMapOfShape& map) {
    std::vector<std::uint32_t> out;
    for (const TopoDS_Shape& shape : shapes) {
        const int index = map.FindIndex(shape);
        if (index > 0) {
            out.push_back(static_cast<std::uint32_t>(index - 1));
        }
    }
    return out;
}

bool is_valid_solid(const TopoDS_Shape& shape, char* err, std::size_t err_len) {
    if (shape.IsNull() || count_unique(shape, TopAbs_SOLID) == 0) {
        set_error(err, err_len, "the operation produced no solid");
        return false;
    }
    BRepCheck_Analyzer check(shape);
    if (!check.IsValid()) {
        set_error(err, err_len, "the operation produced an invalid solid");
        return false;
    }
    return true;
}

}  // namespace

extern "C" {

// Builds the face of a planar profile: the loops of curves, the first the outer
// boundary and the rest holes, in the plane through the first curve with the
// given normal. `edges` receives the profile's edges in curve order, the very
// ones the face uses, so a sweep's history can find them. Returns `kOk`, or
// a status with `err` set.
static int make_profile_face(
    const cndt_curve* curves,
    std::size_t curve_count,
    const std::uint32_t* loop_sizes,
    std::size_t loop_count,
    const gp_Dir& normal,
    std::vector<TopoDS_Edge>& edges,
    TopoDS_Face& out_face,
    char* err,
    std::size_t err_len) {
    edges.assign(curve_count, TopoDS_Edge());
    std::vector<TopoDS_Wire> wires;
    std::size_t next = 0;
    for (std::size_t loop = 0; loop < loop_count; ++loop) {
        BRepBuilderAPI_MakeWire wire;
        for (std::uint32_t k = 0; k < loop_sizes[loop]; ++k, ++next) {
            if (next >= curve_count) {
                set_error(err, err_len, "loop sizes do not match the curves");
                return kBadArgument;
            }
            wire.Add(make_edge(curves[next], normal));
            if (!wire.IsDone()) {
                set_error(err, err_len, "a profile loop is not connected");
                return kModelFailed;
            }
            // The wire may copy an edge to join it; keep the copy, which
            // is the one the face and the sweep will use.
            edges[next] = wire.Edge();
        }
        if (!wire.Wire().Closed()) {
            set_error(err, err_len, "a profile loop is not closed");
            return kModelFailed;
        }
        wires.push_back(wire.Wire());
    }
    const double* origin = curves[0].kind == 3 ? curves[0].points : (curves[0].kind == 2 ? curves[0].p0 : curves[0].p1);
    const gp_Pln plane(point(origin), normal);
    // Orient the loops whichever way they were drawn: the outer boundary
    // runs counter-clockwise about the normal, holes clockwise. Reversing
    // a wire keeps its edges, so the history still finds them.
    for (std::size_t i = 0; i < wires.size(); ++i) {
        const TopoDS_Face alone = BRepBuilderAPI_MakeFace(plane, wires[i], Standard_True).Face();
        const bool outer = ShapeAnalysis::IsOuterBound(alone);
        if (outer != (i == 0)) {
            wires[i].Reverse();
        }
    }
    BRepBuilderAPI_MakeFace face(plane, wires[0], Standard_True);
    for (std::size_t i = 1; i < wires.size(); ++i) {
        face.Add(wires[i]);
    }
    if (!face.IsDone()) {
        set_error(err, err_len, "the profile does not make a face");
        return kModelFailed;
    }
    out_face = face.Face();
    return kOk;
}

// Sweeps a planar region along its normal. `curves` holds the loops one
// after another; `loop_sizes` says how many curves each has. The first loop
// is the outer boundary; the others are holes. Loops may run either way.
// Curves in a loop are in order, each starting where the last ended.
//
// History sources: curve index `i` for the side face it swept, `n` for the
// start cap and `n + 1` for the end cap, where `n` is the number of curves.
int cndt_occt_extrude(
    const cndt_curve* curves,
    std::size_t curve_count,
    const std::uint32_t* loop_sizes,
    std::size_t loop_count,
    const double normal_in[3],
    double distance,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (curves == nullptr || loop_sizes == nullptr || normal_in == nullptr || out == nullptr ||
        history == nullptr || loop_count == 0 || !(distance != 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        const gp_Dir normal(normal_in[0], normal_in[1], normal_in[2]);
        std::vector<TopoDS_Edge> edges;
        TopoDS_Face profile;
        const int made = make_profile_face(
            curves, curve_count, loop_sizes, loop_count, normal, edges, profile, err, err_len);
        if (made != kOk) {
            return made;
        }
        BRepPrimAPI_MakePrism prism(profile, gp_Vec(normal) * distance);
        if (!prism.IsDone()) {
            set_error(err, err_len, "the extrusion failed");
            return kModelFailed;
        }
        const TopoDS_Shape solid = prism.Shape();
        if (!is_valid_solid(solid, err, err_len)) {
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(solid, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        for (std::size_t i = 0; i < curve_count; ++i) {
            for (const std::uint32_t f : faces_of(prism.Generated(edges[i]), map)) {
                record->pairs.push_back(static_cast<std::uint32_t>(i));
                record->pairs.push_back(f);
            }
        }
        const int first = map.FindIndex(prism.FirstShape());
        const int last = map.FindIndex(prism.LastShape());
        if (first > 0) {
            record->pairs.push_back(static_cast<std::uint32_t>(curve_count));
            record->pairs.push_back(static_cast<std::uint32_t>(first - 1));
        }
        if (last > 0) {
            record->pairs.push_back(static_cast<std::uint32_t>(curve_count + 1));
            record->pairs.push_back(static_cast<std::uint32_t>(last - 1));
        }
        auto shape = std::make_unique<cndt_shape>();
        shape->shape = solid;
        *out = shape.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Sweeps a planar region along a path. The region's curves and loops are as
// for `cndt_occt_extrude`; the path's curves are in running order, with
// their plane's normal.
//
// History sources: curve index `i` of the region for the faces it swept
// (one per path curve), `n` for the start cap and `n + 1` for the end cap.
int cndt_occt_sweep(
    const cndt_curve* curves,
    std::size_t curve_count,
    const std::uint32_t* loop_sizes,
    std::size_t loop_count,
    const double normal_in[3],
    const cndt_curve* path,
    std::size_t path_count,
    const double path_normal_in[3],
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (curves == nullptr || loop_sizes == nullptr || normal_in == nullptr || path == nullptr ||
        path_normal_in == nullptr || out == nullptr || history == nullptr || loop_count == 0 ||
        path_count == 0) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        const gp_Dir normal(normal_in[0], normal_in[1], normal_in[2]);
        std::vector<TopoDS_Edge> edges;
        TopoDS_Face profile;
        int made = make_profile_face(
            curves, curve_count, loop_sizes, loop_count, normal, edges, profile, err, err_len);
        if (made != kOk) {
            return made;
        }
        const gp_Dir path_normal(path_normal_in[0], path_normal_in[1], path_normal_in[2]);
        BRepBuilderAPI_MakeWire wire;
        std::vector<TopoDS_Edge> spine_edges;
        for (std::size_t i = 0; i < path_count; ++i) {
            wire.Add(make_edge(path[i], path_normal));
            if (!wire.IsDone()) {
                set_error(err, err_len, "the path's curves do not join");
                return kModelFailed;
            }
        }
        BRepOffsetAPI_MakePipe pipe(wire.Wire(), profile);
        pipe.Build();
        if (!pipe.IsDone()) {
            set_error(err, err_len, "the sweep failed");
            return kModelFailed;
        }
        const TopoDS_Shape solid = pipe.Shape();
        if (!is_valid_solid(solid, err, err_len)) {
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(solid, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        for (TopExp_Explorer spine(wire.Wire(), TopAbs_EDGE); spine.More(); spine.Next()) {
            for (std::size_t i = 0; i < curve_count; ++i) {
                const TopoDS_Shape face = pipe.Generated(spine.Current(), edges[i]);
                const int index = face.IsNull() ? 0 : map.FindIndex(face);
                if (index > 0) {
                    record->pairs.push_back(static_cast<std::uint32_t>(i));
                    record->pairs.push_back(static_cast<std::uint32_t>(index - 1));
                }
            }
        }
        const int first = map.FindIndex(pipe.FirstShape());
        const int last = map.FindIndex(pipe.LastShape());
        if (first > 0) {
            record->pairs.push_back(static_cast<std::uint32_t>(curve_count));
            record->pairs.push_back(static_cast<std::uint32_t>(first - 1));
        }
        if (last > 0) {
            record->pairs.push_back(static_cast<std::uint32_t>(curve_count + 1));
            record->pairs.push_back(static_cast<std::uint32_t>(last - 1));
        }
        auto shape = std::make_unique<cndt_shape>();
        shape->shape = solid;
        *out = shape.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Lofts a solid through planar sections, one closed loop each, in order.
// `curves` holds the sections one after another, `section_sizes` how many
// curves each has, and `normals` three numbers for each section's plane.
//
// History sources: curve index `i` of the first section for the face it
// starts, `n` for the first cap and `n + 1` for the last, where `n` is the
// number of curves in the first section.
int cndt_occt_loft(
    const cndt_curve* curves,
    std::size_t curve_count,
    const std::uint32_t* section_sizes,
    std::size_t section_count,
    const double* normals,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (curves == nullptr || section_sizes == nullptr || normals == nullptr || out == nullptr ||
        history == nullptr || section_count < 2) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        BRepOffsetAPI_ThruSections loft(Standard_True, Standard_False);
        std::vector<TopoDS_Edge> first_edges;
        std::size_t offset = 0;
        for (std::size_t s = 0; s < section_count; ++s) {
            const std::size_t count = section_sizes[s];
            if (count == 0 || offset + count > curve_count) {
                set_error(err, err_len, "bad argument");
                return kBadArgument;
            }
            const gp_Dir normal(normals[3 * s], normals[3 * s + 1], normals[3 * s + 2]);
            std::vector<TopoDS_Edge> edges;
            TopoDS_Face profile;
            const int made = make_profile_face(
                curves + offset, count, section_sizes + s, 1, normal, edges, profile, err, err_len);
            if (made != kOk) {
                return made;
            }
            loft.AddWire(BRepTools::OuterWire(profile));
            if (s == 0) {
                first_edges = edges;
            }
            offset += count;
        }
        loft.CheckCompatibility(Standard_True);
        loft.Build();
        if (!loft.IsDone()) {
            set_error(err, err_len, "no solid can be made through these sections");
            return kModelFailed;
        }
        const TopoDS_Shape solid = loft.Shape();
        if (!is_valid_solid(solid, err, err_len)) {
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(solid, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        const std::size_t n = first_edges.size();
        for (std::size_t i = 0; i < n; ++i) {
            const TopoDS_Shape face = loft.GeneratedFace(first_edges[i]);
            const int index = face.IsNull() ? 0 : map.FindIndex(face);
            if (index > 0) {
                record->pairs.push_back(static_cast<std::uint32_t>(i));
                record->pairs.push_back(static_cast<std::uint32_t>(index - 1));
            }
        }
        const int first = map.FindIndex(loft.FirstShape());
        const int last = map.FindIndex(loft.LastShape());
        if (first > 0) {
            record->pairs.push_back(static_cast<std::uint32_t>(n));
            record->pairs.push_back(static_cast<std::uint32_t>(first - 1));
        }
        if (last > 0) {
            record->pairs.push_back(static_cast<std::uint32_t>(n + 1));
            record->pairs.push_back(static_cast<std::uint32_t>(last - 1));
        }
        auto shape = std::make_unique<cndt_shape>();
        shape->shape = solid;
        *out = shape.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Surface bodies (decision 0078). `kind`: 0 the curves, one wire, swept by
// v[0..3]; 1 the wire turned about the axis v[0..6] by v[6] degrees; 2 a skin
// through the sections' wires; 3 the flat face the loops bound; 4 the bodies
// sewn together; 5 bodies[0] cut by the loops' outline swept v[0] both ways
// along the first normal (v[1] not zero keeps what is inside); 6 bodies[0]
// thickened by v[0]. `solid` is set when the result is a solid.
int cndt_occt_surface(
    int kind,
    const cndt_curve* curves,
    std::size_t curve_count,
    const std::uint32_t* sizes,
    std::size_t size_count,
    const double* normals,
    const double* v,
    const cndt_shape* const* bodies,
    std::size_t body_count,
    cndt_shape** out,
    int* solid,
    char* err,
    std::size_t err_len) {
    if (v == nullptr || out == nullptr || solid == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *solid = 0;
    try {
        silence_console_output();
        // One open or closed wire from curves in running order.
        auto wire_of = [&](std::size_t from, std::size_t count, const gp_Dir& normal, TopoDS_Wire& wire) {
            BRepBuilderAPI_MakeWire make;
            for (std::size_t k = from; k < from + count && k < curve_count; ++k) {
                make.Add(make_edge(curves[k], normal));
                if (!make.IsDone()) {
                    return false;
                }
            }
            if (count == 0 || !make.IsDone()) {
                return false;
            }
            wire = make.Wire();
            return true;
        };
        auto direction = [&](std::size_t s) {
            return gp_Dir(normals[3 * s], normals[3 * s + 1], normals[3 * s + 2]);
        };
        const bool drawn = kind == 0 || kind == 1 || kind == 2 || kind == 3 || kind == 5;
        if (drawn && (curves == nullptr || sizes == nullptr || normals == nullptr || size_count == 0)) {
            set_error(err, err_len, "bad argument");
            return kBadArgument;
        }
        if (kind >= 4 && (bodies == nullptr || body_count == 0)) {
            set_error(err, err_len, "bad argument");
            return kBadArgument;
        }
        TopoDS_Shape result;
        if (kind == 0 || kind == 1) {
            TopoDS_Wire wire;
            if (!wire_of(0, curve_count, direction(0), wire)) {
                set_error(err, err_len, "the outline is not connected");
                return kModelFailed;
            }
            if (kind == 0) {
                result = BRepPrimAPI_MakePrism(wire, gp_Vec(v[0], v[1], v[2])).Shape();
            } else {
                const gp_Ax1 axis(gp_Pnt(v[0], v[1], v[2]), gp_Dir(v[3], v[4], v[5]));
                result = BRepPrimAPI_MakeRevol(wire, axis, v[6] * M_PI / 180.0).Shape();
            }
        } else if (kind == 2) {
            BRepOffsetAPI_ThruSections loft(Standard_False, Standard_False);
            std::size_t offset = 0;
            for (std::size_t s = 0; s < size_count; ++s) {
                TopoDS_Wire wire;
                if (!wire_of(offset, sizes[s], direction(s), wire)) {
                    set_error(err, err_len, "a section is not connected");
                    return kModelFailed;
                }
                loft.AddWire(wire);
                offset += sizes[s];
            }
            loft.CheckCompatibility(Standard_True);
            loft.Build();
            if (!loft.IsDone()) {
                set_error(err, err_len, "no surface can be made through these sections");
                return kModelFailed;
            }
            result = loft.Shape();
        } else if (kind == 3 || kind == 5) {
            std::vector<TopoDS_Edge> edges;
            TopoDS_Face face;
            const int made = make_profile_face(
                curves, curve_count, sizes, size_count, direction(0), edges, face, err, err_len);
            if (made != kOk) {
                return made;
            }
            if (kind == 3) {
                result = face;
            } else {
                const gp_Vec along = gp_Vec(direction(0)) * v[0];
                gp_Trsf back;
                back.SetTranslation(-along);
                const TopoDS_Shape start = BRepBuilderAPI_Transform(face, back, Standard_True).Shape();
                const TopoDS_Shape tool = BRepPrimAPI_MakePrism(start, along * 2.0).Shape();
                if (v[1] != 0.0) {
                    result = BRepAlgoAPI_Common(bodies[0]->shape, tool).Shape();
                } else {
                    result = BRepAlgoAPI_Cut(bodies[0]->shape, tool).Shape();
                }
            }
        } else if (kind == 4) {
            BRepBuilderAPI_Sewing sewing(1.0e-3);
            for (std::size_t i = 0; i < body_count; ++i) {
                sewing.Add(bodies[i]->shape);
            }
            sewing.Perform();
            result = sewing.SewedShape();
            if (sewing.NbFreeEdges() == 0 && !result.IsNull() && result.ShapeType() == TopAbs_SHELL) {
                TopoDS_Solid closed = BRepBuilderAPI_MakeSolid(TopoDS::Shell(result)).Solid();
                BRepLib::OrientClosedSolid(closed);
                result = closed;
                *solid = 1;
            } else if (result.IsNull() || result.ShapeType() == TopAbs_COMPOUND) {
                set_error(err, err_len, "these surfaces do not meet edge to edge");
                return kModelFailed;
            }
        } else if (kind == 6) {
            BRepOffsetAPI_MakeThickSolid thick;
            thick.MakeThickSolidBySimple(bodies[0]->shape, v[0]);
            if (!thick.IsDone()) {
                set_error(err, err_len, "the surface cannot be thickened by that much");
                return kModelFailed;
            }
            TopExp_Explorer found(thick.Shape(), TopAbs_SOLID);
            if (!found.More()) {
                set_error(err, err_len, "thickening made no solid");
                return kModelFailed;
            }
            TopoDS_Solid body = TopoDS::Solid(found.Current());
            BRepLib::OrientClosedSolid(body);
            result = body;
            *solid = 1;
        } else {
            set_error(err, err_len, "bad argument");
            return kBadArgument;
        }
        TopTools_IndexedMapOfShape faces;
        if (!result.IsNull()) {
            TopExp::MapShapes(result, TopAbs_FACE, faces);
        }
        if (faces.IsEmpty()) {
            set_error(err, err_len, "nothing is left of the surface");
            return kModelFailed;
        }
        if (!BRepCheck_Analyzer(result).IsValid()) {
            set_error(err, err_len, "the operation produced an invalid surface");
            return kModelFailed;
        }
        auto shape = std::make_unique<cndt_shape>();
        shape->shape = result;
        *out = shape.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Revolves a planar profile about an axis in its plane. The loops are as for
// `cndt_occt_extrude`; the axis is a point and a direction, and `angle` is in
// degrees, more than 0 up to 360 (a full turn leaves no caps).
//
// History sources: curve `i` for the face it swept (a curve on the axis
// sweeps none); `n` for the start cap and `n + 1` for the end cap of a
// partial turn, where `n` is the number of curves.
int cndt_occt_revolve_profile(
    const cndt_curve* curves,
    std::size_t curve_count,
    const std::uint32_t* loop_sizes,
    std::size_t loop_count,
    const double normal_in[3],
    const double axis_origin[3],
    const double axis_dir[3],
    double angle,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (curves == nullptr || loop_sizes == nullptr || normal_in == nullptr || axis_origin == nullptr ||
        axis_dir == nullptr || out == nullptr || history == nullptr || loop_count == 0 ||
        !(angle > 0.0 && angle <= 360.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        const gp_Dir normal(normal_in[0], normal_in[1], normal_in[2]);
        std::vector<TopoDS_Edge> edges;
        TopoDS_Face profile;
        const int made = make_profile_face(
            curves, curve_count, loop_sizes, loop_count, normal, edges, profile, err, err_len);
        if (made != kOk) {
            return made;
        }
        const gp_Ax1 axis(
            gp_Pnt(axis_origin[0], axis_origin[1], axis_origin[2]),
            gp_Dir(axis_dir[0], axis_dir[1], axis_dir[2]));
        const bool full = angle >= 360.0;
        constexpr double kPi = 3.14159265358979323846;
        const std::unique_ptr<BRepPrimAPI_MakeRevol> turned = full
            ? std::make_unique<BRepPrimAPI_MakeRevol>(profile, axis)
            : std::make_unique<BRepPrimAPI_MakeRevol>(profile, axis, angle * kPi / 180.0);
        BRepPrimAPI_MakeRevol& revol = *turned;
        if (!revol.IsDone()) {
            set_error(err, err_len, "the revolution failed");
            return kModelFailed;
        }
        const TopoDS_Shape solid = revol.Shape();
        if (!is_valid_solid(solid, err, err_len)) {
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(solid, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        std::vector<bool> named(static_cast<std::size_t>(map.Extent()), false);
        for (std::size_t i = 0; i < curve_count; ++i) {
            for (const std::uint32_t f : faces_of(revol.Generated(edges[i]), map)) {
                record->pairs.push_back(static_cast<std::uint32_t>(i));
                record->pairs.push_back(f);
                named[f] = true;
            }
        }
        if (!full) {
            const int first = map.FindIndex(revol.FirstShape());
            const int last = map.FindIndex(revol.LastShape());
            if (first > 0) {
                record->pairs.push_back(static_cast<std::uint32_t>(curve_count));
                record->pairs.push_back(static_cast<std::uint32_t>(first - 1));
                named[static_cast<std::size_t>(first - 1)] = true;
            }
            if (last > 0) {
                record->pairs.push_back(static_cast<std::uint32_t>(curve_count + 1));
                record->pairs.push_back(static_cast<std::uint32_t>(last - 1));
                named[static_cast<std::size_t>(last - 1)] = true;
            }
        }
        // OpenCascade does not report every swept face (a flat face square to
        // the axis is missed). A curve's midpoint lies on exactly the face it
        // swept, so find the source of any face left over that way. A curve on
        // the axis sweeps nothing and is skipped.
        const gp_Lin axis_line(axis);
        for (int f = 1; f <= map.Extent(); ++f) {
            if (named[static_cast<std::size_t>(f - 1)]) {
                continue;
            }
            for (std::size_t i = 0; i < curve_count; ++i) {
                const BRepAdaptor_Curve curve(edges[i]);
                const gp_Pnt mid = curve.Value((curve.FirstParameter() + curve.LastParameter()) / 2);
                if (axis_line.Distance(mid) < 1e-7) {
                    continue;
                }
                BRepExtrema_DistShapeShape distance(BRepBuilderAPI_MakeVertex(mid).Vertex(), map(f));
                if (distance.IsDone() && distance.Value() < 1e-7) {
                    record->pairs.push_back(static_cast<std::uint32_t>(i));
                    record->pairs.push_back(static_cast<std::uint32_t>(f - 1));
                    break;
                }
            }
        }
        auto shape = std::make_unique<cndt_shape>();
        shape->shape = solid;
        *out = shape.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Fuses (`op` 0) or cuts (`op` 1) `b` from `a`.
//
// History sources: face `i` of `a` is source `i`; face `j` of `b` is source
// `faces(a) + j`. A face carried over unchanged, or split or trimmed, maps to
// each result face it became; a deleted face maps to nothing.
int cndt_occt_boolean(
    const cndt_shape* a,
    const cndt_shape* b,
    std::int32_t op,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (a == nullptr || b == nullptr || out == nullptr || history == nullptr || op < 0 || op > 2) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        std::unique_ptr<BRepAlgoAPI_BooleanOperation> algo;
        if (op == 0) {
            algo = std::make_unique<BRepAlgoAPI_Fuse>(a->shape, b->shape);
        } else if (op == 1) {
            algo = std::make_unique<BRepAlgoAPI_Cut>(a->shape, b->shape);
        } else {
            algo = std::make_unique<BRepAlgoAPI_Common>(a->shape, b->shape);
        }
        if (algo->HasErrors() || !algo->IsDone()) {
            std::ostringstream report;
            algo->DumpErrors(report);
            const std::string text = report.str();
            set_error(err, err_len, text.empty() ? "the boolean operation failed" : text.c_str());
            return kModelFailed;
        }
        // Merge faces that now lie on one surface, as stacked extrusions do.
        // The history follows the merge.
        algo->SimplifyResult();
        const TopoDS_Shape result = algo->Shape();
        if (!is_valid_solid(result, err, err_len)) {
            if (op == 1 && count_unique(result, TopAbs_SOLID) == 0) {
                set_error(err, err_len, "the cut removes the whole body");
            }
            if (op == 2 && count_unique(result, TopAbs_SOLID) == 0) {
                set_error(err, err_len, "the bodies do not overlap");
            }
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(result, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        std::uint32_t source = 0;
        for (const TopoDS_Shape* input : {&a->shape, &b->shape}) {
            TopTools_IndexedMapOfShape inputs;
            TopExp::MapShapes(*input, TopAbs_FACE, inputs);
            for (int i = 1; i <= inputs.Extent(); ++i, ++source) {
                const TopoDS_Shape& face = inputs(i);
                std::vector<std::uint32_t> targets;
                const int same = map.FindIndex(face);
                if (same > 0) {
                    targets.push_back(static_cast<std::uint32_t>(same - 1));
                } else if (!algo->IsDeleted(face)) {
                    targets = faces_of(algo->Modified(face), map);
                }
                for (const std::uint32_t f : targets) {
                    record->pairs.push_back(source);
                    record->pairs.push_back(f);
                }
            }
        }
        auto shape = std::make_unique<cndt_shape>();
        shape->shape = result;
        *out = shape.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

int cndt_occt_properties(const cndt_shape* shape, cndt_properties* out, char* err, std::size_t err_len) {
    if (shape == nullptr || out == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    try {
        GProp_GProps props;
        BRepGProp::VolumeProperties(shape->shape, props);
        out->volume = props.Mass();
        Bnd_Box box;
        BRepBndLib::AddOptimal(shape->shape, box, Standard_False, Standard_False);
        if (!box.IsVoid()) {
            box.Get(out->min[0], out->min[1], out->min[2], out->max[0], out->max[1], out->max[2]);
        }
        out->faces = count_unique(shape->shape, TopAbs_FACE);
        out->solids = count_unique(shape->shape, TopAbs_SOLID);
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Triangulates a shape for display, as `cndt_occt_mesh_step` does for a file.
int cndt_occt_mesh_shape(
    const cndt_shape* shape,
    double deflection,
    cndt_mesh** handle,
    cndt_mesh_view* view,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || handle == nullptr || view == nullptr || !(deflection > 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *handle = nullptr;
    try {
        return mesh_shape(shape->shape, deflection, handle, view, err, err_len);
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// The plane of face `face` (0-based, in the face-map order the history
// uses): a point on it and its outward normal. Fails with kModelFailed if
// the face is not flat.
// The axis and radius of cylindrical face `face`: out is a point on the
// axis, the axis direction, and the radius.
int cndt_occt_face_cylinder(
    const cndt_shape* shape,
    std::uint32_t face,
    double out[7],
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    try {
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, map);
        const int index = static_cast<int>(face) + 1;
        if (index < 1 || index > map.Extent()) {
            set_error(err, err_len, "no such face");
            return kBadArgument;
        }
        const BRepAdaptor_Surface surface(TopoDS::Face(map(index)));
        if (surface.GetType() != GeomAbs_Cylinder) {
            set_error(err, err_len, "the face is not round");
            return kModelFailed;
        }
        const gp_Cylinder cylinder = surface.Cylinder();
        const gp_Pnt at = cylinder.Location();
        const gp_Dir axis = cylinder.Axis().Direction();
        out[0] = at.X();
        out[1] = at.Y();
        out[2] = at.Z();
        out[3] = axis.X();
        out[4] = axis.Y();
        out[5] = axis.Z();
        out[6] = cylinder.Radius();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

int cndt_occt_face_plane(
    const cndt_shape* shape,
    std::uint32_t face,
    double point_out[3],
    double normal_out[3],
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || point_out == nullptr || normal_out == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    try {
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, map);
        const int index = static_cast<int>(face) + 1;
        if (index < 1 || index > map.Extent()) {
            set_error(err, err_len, "no such face");
            return kBadArgument;
        }
        const TopoDS_Face& f = TopoDS::Face(map(index));
        const BRepAdaptor_Surface surface(f);
        if (surface.GetType() != GeomAbs_Plane) {
            set_error(err, err_len, "the face is not flat");
            return kModelFailed;
        }
        const gp_Pln plane = surface.Plane();
        gp_Dir normal = plane.Axis().Direction();
        // The surface's normal is X cross Y, which runs against the axis of
        // a left-handed frame (as a chamfer's plane can be).
        if (!plane.Position().Direct()) {
            normal.Reverse();
        }
        if (f.Orientation() == TopAbs_REVERSED) {
            normal.Reverse();
        }
        const gp_Pnt origin = plane.Location();
        point_out[0] = origin.X();
        point_out[1] = origin.Y();
        point_out[2] = origin.Z();
        normal_out[0] = normal.X();
        normal_out[1] = normal.Y();
        normal_out[2] = normal.Z();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Revolves a closed planar polygon `points` (model coordinates, in order,
// not repeating the first) a full turn about the axis through `axis_origin`
// along `axis_dir`. The polygon must lie in a plane containing the axis and
// may touch the axis along an edge.
//
// History sources: edge `i` (from point `i` to point `i + 1`) for the face
// it swept. Edges on the axis sweep no face.
int cndt_occt_revolve(
    const double* points,
    std::size_t point_count,
    const double axis_origin[3],
    const double axis_dir[3],
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (points == nullptr || point_count < 3 || axis_origin == nullptr || axis_dir == nullptr ||
        out == nullptr || history == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        std::vector<TopoDS_Edge> edges(point_count);
        BRepBuilderAPI_MakeWire wire;
        for (std::size_t i = 0; i < point_count; ++i) {
            const std::size_t j = (i + 1) % point_count;
            wire.Add(BRepBuilderAPI_MakeEdge(point(points + 3 * i), point(points + 3 * j)).Edge());
            if (!wire.IsDone()) {
                set_error(err, err_len, "the revolve profile is not a closed polygon");
                return kModelFailed;
            }
            edges[i] = wire.Edge();
        }
        BRepBuilderAPI_MakeFace face(wire.Wire(), Standard_True);
        if (!face.IsDone()) {
            set_error(err, err_len, "the revolve profile is not flat");
            return kModelFailed;
        }
        // Building the wire and face can replace edges with copies, so match
        // the finished face's edges to the segments by their end points.
        for (TopExp_Explorer it(face.Face(), TopAbs_EDGE); it.More(); it.Next()) {
            const TopoDS_Edge& edge = TopoDS::Edge(it.Current());
            TopoDS_Vertex a;
            TopoDS_Vertex b;
            TopExp::Vertices(edge, a, b);
            const gp_Pnt pa = BRep_Tool::Pnt(a);
            const gp_Pnt pb = BRep_Tool::Pnt(b);
            for (std::size_t i = 0; i < point_count; ++i) {
                const gp_Pnt p = point(points + 3 * i);
                const gp_Pnt q = point(points + 3 * ((i + 1) % point_count));
                if ((pa.Distance(p) < 1e-7 && pb.Distance(q) < 1e-7) ||
                    (pa.Distance(q) < 1e-7 && pb.Distance(p) < 1e-7)) {
                    edges[i] = edge;
                }
            }
        }
        const gp_Ax1 axis(point(axis_origin), gp_Dir(axis_dir[0], axis_dir[1], axis_dir[2]));
        BRepPrimAPI_MakeRevol revol(face.Face(), axis);
        if (!revol.IsDone()) {
            set_error(err, err_len, "the revolve failed");
            return kModelFailed;
        }
        const TopoDS_Shape solid = revol.Shape();
        if (!is_valid_solid(solid, err, err_len)) {
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(solid, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        std::vector<bool> named(static_cast<std::size_t>(map.Extent()), false);
        for (std::size_t i = 0; i < point_count; ++i) {
            for (const std::uint32_t f : faces_of(revol.Generated(edges[i]), map)) {
                record->pairs.push_back(static_cast<std::uint32_t>(i));
                record->pairs.push_back(f);
                named[f] = true;
            }
        }
        // OpenCascade does not report every swept face (a flat face square
        // to the axis is missed). Each segment's midpoint lies on exactly the
        // face it swept, so find the source of any face left over that way.
        for (int f = 1; f <= map.Extent(); ++f) {
            if (named[static_cast<std::size_t>(f - 1)]) {
                continue;
            }
            for (std::size_t i = 0; i < point_count; ++i) {
                const gp_Pnt p = point(points + 3 * i);
                const gp_Pnt q = point(points + 3 * ((i + 1) % point_count));
                const gp_Pnt mid((p.X() + q.X()) / 2, (p.Y() + q.Y()) / 2, (p.Z() + q.Z()) / 2);
                BRepExtrema_DistShapeShape distance(BRepBuilderAPI_MakeVertex(mid).Vertex(), map(f));
                if (distance.IsDone() && distance.Value() < 1e-7) {
                    record->pairs.push_back(static_cast<std::uint32_t>(i));
                    record->pairs.push_back(static_cast<std::uint32_t>(f - 1));
                    break;
                }
            }
        }
        auto shape = std::make_unique<cndt_shape>();
        shape->shape = solid;
        *out = shape.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// For every edge of `shape`, in edge-map order: the two faces it joins (face
// numbers as in the history). An edge on one face only (a seam) lists that
// face twice. Returned as history pairs (face_a, face_b), one per edge.
int cndt_occt_edges(const cndt_shape* shape, cndt_history** out, char* err, std::size_t err_len) {
    if (shape == nullptr || out == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        TopTools_IndexedMapOfShape faces;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, faces);
        TopTools_IndexedMapOfShape edges;
        TopExp::MapShapes(shape->shape, TopAbs_EDGE, edges);
        TopTools_IndexedDataMapOfShapeListOfShape owners;
        TopExp::MapShapesAndAncestors(shape->shape, TopAbs_EDGE, TopAbs_FACE, owners);
        auto record = std::make_unique<cndt_history>();
        for (int e = 1; e <= edges.Extent(); ++e) {
            std::vector<std::uint32_t> found;
            const int k = owners.FindIndex(edges(e));
            if (k > 0) {
                for (const TopoDS_Shape& face : owners(k)) {
                    const int f = faces.FindIndex(face);
                    if (f > 0 && found.size() < 2) {
                        const auto index = static_cast<std::uint32_t>(f - 1);
                        if (found.empty() || found[0] != index) {
                            found.push_back(index);
                        }
                    }
                }
            }
            if (found.empty()) {
                found.push_back(UINT32_MAX);
            }
            record->pairs.push_back(found[0]);
            record->pairs.push_back(found.size() > 1 ? found[1] : found[0]);
        }
        *out = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Chamfers (`kind` 0, equal distance `size`) or fillets (`kind` 1, radius
// `size`) the listed edges (edge-map numbers).
//
// History sources: face `i` of the input is `i`; the face made from listed
// edge `k` (its position in `edge_list`) is `faces + k`.
int cndt_occt_blend(
    const cndt_shape* shape,
    const std::uint32_t* edge_list,
    std::size_t edge_count,
    std::int32_t kind,
    double size,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || edge_list == nullptr || edge_count == 0 || out == nullptr ||
        history == nullptr || !(size > 0.0) || kind < 0 || kind > 1) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        TopTools_IndexedMapOfShape edges;
        TopExp::MapShapes(shape->shape, TopAbs_EDGE, edges);
        std::vector<TopoDS_Edge> picked;
        for (std::size_t k = 0; k < edge_count; ++k) {
            const int e = static_cast<int>(edge_list[k]) + 1;
            if (e < 1 || e > edges.Extent()) {
                set_error(err, err_len, "no such edge");
                return kBadArgument;
            }
            picked.push_back(TopoDS::Edge(edges(e)));
        }
        std::unique_ptr<BRepBuilderAPI_MakeShape> algo;
        if (kind == 0) {
            auto chamfer = std::make_unique<BRepFilletAPI_MakeChamfer>(shape->shape);
            for (const TopoDS_Edge& edge : picked) {
                chamfer->Add(size, edge);
            }
            chamfer->Build();
            algo = std::move(chamfer);
        } else {
            auto fillet = std::make_unique<BRepFilletAPI_MakeFillet>(shape->shape);
            for (const TopoDS_Edge& edge : picked) {
                fillet->Add(size, edge);
            }
            fillet->Build();
            algo = std::move(fillet);
        }
        if (!algo->IsDone()) {
            set_error(err, err_len,
                      kind == 0 ? "the chamfer could not be made; it may be larger than the faces it cuts into"
                                : "the fillet could not be made; it may be larger than the faces it rounds into");
            return kModelFailed;
        }
        const TopoDS_Shape result = algo->Shape();
        if (!is_valid_solid(result, err, err_len)) {
            set_error(err, err_len,
                      kind == 0 ? "the chamfer gave an invalid solid; try a smaller distance, or move it after other blends on these edges"
                                : "the fillet gave an invalid solid; try a smaller radius, or move it before chamfers on neighbouring edges");
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(result, TopAbs_FACE, map);
        TopTools_IndexedMapOfShape inputs;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, inputs);
        auto record = std::make_unique<cndt_history>();
        for (int i = 1; i <= inputs.Extent(); ++i) {
            const TopoDS_Shape& face = inputs(i);
            std::vector<std::uint32_t> targets;
            const int same = map.FindIndex(face);
            if (same > 0) {
                targets.push_back(static_cast<std::uint32_t>(same - 1));
            } else if (!algo->IsDeleted(face)) {
                targets = faces_of(algo->Modified(face), map);
            }
            for (const std::uint32_t f : targets) {
                record->pairs.push_back(static_cast<std::uint32_t>(i - 1));
                record->pairs.push_back(f);
            }
        }
        const auto base = static_cast<std::uint32_t>(inputs.Extent());
        for (std::size_t k = 0; k < picked.size(); ++k) {
            for (const std::uint32_t f : faces_of(algo->Generated(picked[k]), map)) {
                record->pairs.push_back(base + static_cast<std::uint32_t>(k));
                record->pairs.push_back(f);
            }
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = result;
        *out = made.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Hollows `shape` inward to a wall of `thickness`, leaving the listed faces
// (face-map numbers) open.
//
// History sources: face `i` of the input is `i`; the inner wall made from
// face `i` is `faces + i`; the rim that closes the wall at open face `i` is
// `2 * faces + i`.
int cndt_occt_shell(
    const cndt_shape* shape,
    const std::uint32_t* open_list,
    std::size_t open_count,
    double thickness,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || open_list == nullptr || open_count == 0 || out == nullptr ||
        history == nullptr || !(thickness > 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        TopTools_IndexedMapOfShape inputs;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, inputs);
        TopTools_ListOfShape closing;
        std::vector<TopoDS_Shape> opened;
        for (std::size_t k = 0; k < open_count; ++k) {
            const int f = static_cast<int>(open_list[k]) + 1;
            if (f < 1 || f > inputs.Extent()) {
                set_error(err, err_len, "no such face");
                return kBadArgument;
            }
            closing.Append(inputs(f));
            opened.push_back(inputs(f));
        }
        if (open_count >= static_cast<std::size_t>(inputs.Extent())) {
            set_error(err, err_len, "at least one face must stay closed");
            return kBadArgument;
        }
        BRepOffsetAPI_MakeThickSolid shell;
        shell.MakeThickSolidByJoin(shape->shape, closing, -thickness, 1e-4, BRepOffset_Skin,
                                   Standard_False, Standard_False, GeomAbs_Intersection);
        if (!shell.IsDone()) {
            set_error(err, err_len, "the wall could not be made; it may be thicker than the part allows");
            return kModelFailed;
        }
        const TopoDS_Shape result = shell.Shape();
        if (!is_valid_solid(result, err, err_len)) {
            set_error(err, err_len, "the shell gave an invalid solid; try a thinner wall, or open a different face");
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(result, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        const auto base = static_cast<std::uint32_t>(inputs.Extent());
        std::size_t inner_walls = 0;
        for (int i = 1; i <= inputs.Extent(); ++i) {
            const TopoDS_Shape& face = inputs(i);
            const auto id = static_cast<std::uint32_t>(i - 1);
            bool is_open = false;
            for (const TopoDS_Shape& o : opened) {
                is_open = is_open || o.IsSame(face);
            }
            // A kept face stays the outer wall; an open face stays as the rim
            // round the opening.
            std::vector<std::uint32_t> targets;
            const int same = map.FindIndex(face);
            if (same > 0) {
                targets.push_back(static_cast<std::uint32_t>(same - 1));
            } else if (!shell.IsDeleted(face)) {
                targets = faces_of(shell.Modified(face), map);
            }
            for (const std::uint32_t f : targets) {
                record->pairs.push_back((is_open ? 2 * base : 0) + id);
                record->pairs.push_back(f);
            }
            if (!is_open) {
                // A face whose inner wall vanished (a small chamfer inside a
                // thick wall) is fine; a part with no inner wall at all is not.
                const std::vector<std::uint32_t> inner = faces_of(shell.Generated(face), map);
                inner_walls += inner.size();
                for (const std::uint32_t f : inner) {
                    record->pairs.push_back(base + id);
                    record->pairs.push_back(f);
                }
            }
        }
        GProp_GProps before;
        GProp_GProps after;
        BRepGProp::VolumeProperties(shape->shape, before);
        BRepGProp::VolumeProperties(result, after);
        if (inner_walls == 0 || !(after.Mass() > 0.0) || !(after.Mass() < before.Mass())) {
            set_error(err, err_len, "the wall is thicker than the part allows");
            return kModelFailed;
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = result;
        *out = made.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// The prism swept by flat face `face` (face-map number) along its outward
// normal by `distance` (into the part when negative).
//
// History sources: 0 is the face at the far end; `1 + n` is the side face
// swept from the edge that `face` shares with input face `n`.
int cndt_occt_face_prism(
    const cndt_shape* shape,
    std::uint32_t face,
    double distance,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr || history == nullptr || !(distance != 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        TopTools_IndexedMapOfShape inputs;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, inputs);
        const int f = static_cast<int>(face) + 1;
        if (f < 1 || f > inputs.Extent()) {
            set_error(err, err_len, "no such face");
            return kBadArgument;
        }
        const TopoDS_Face picked = TopoDS::Face(inputs(f));
        const BRepAdaptor_Surface surface(picked);
        if (surface.GetType() != GeomAbs_Plane) {
            set_error(err, err_len, "only a flat face can be pushed or pulled");
            return kModelFailed;
        }
        gp_Dir outward = surface.Plane().Axis().Direction();
        // A left-handed plane's axis points the other way from its surface.
        if (!surface.Plane().Direct()) {
            outward.Reverse();
        }
        if (picked.Orientation() == TopAbs_REVERSED) {
            outward.Reverse();
        }
        BRepPrimAPI_MakePrism prism(picked, gp_Vec(outward) * distance);
        if (!prism.IsDone()) {
            set_error(err, err_len, "the face could not be moved");
            return kModelFailed;
        }
        TopoDS_Shape solid = prism.Shape();
        GProp_GProps props;
        BRepGProp::VolumeProperties(solid, props);
        if (props.Mass() < 0.0) {
            solid.Reverse();
        }
        if (!is_valid_solid(solid, err, err_len)) {
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(solid, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        const int at_end = map.FindIndex(prism.LastShape());
        if (at_end > 0) {
            record->pairs.push_back(0);
            record->pairs.push_back(static_cast<std::uint32_t>(at_end - 1));
        }
        TopTools_IndexedDataMapOfShapeListOfShape beside;
        TopExp::MapShapesAndAncestors(shape->shape, TopAbs_EDGE, TopAbs_FACE, beside);
        TopTools_IndexedMapOfShape edges;
        TopExp::MapShapes(picked, TopAbs_EDGE, edges);
        for (int e = 1; e <= edges.Extent(); ++e) {
            const int at = beside.FindIndex(edges(e));
            if (at == 0) {
                continue;
            }
            for (const TopoDS_Shape& other : beside(at)) {
                const int n = inputs.FindIndex(other);
                if (n == 0 || n == f) {
                    continue;
                }
                for (const std::uint32_t side : faces_of(prism.Generated(edges(e)), map)) {
                    record->pairs.push_back(static_cast<std::uint32_t>(n));
                    record->pairs.push_back(side);
                }
                break;
            }
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = solid;
        *out = made.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// The solid of `shape` that holds `point` strictly inside it. Returns
// kModelFailed with "no solid there" when none does.
//
// History sources: input face `i` is `i`.
int cndt_occt_solid_at(
    const cndt_shape* shape,
    const double* point_in,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || point_in == nullptr || out == nullptr || history == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        TopTools_IndexedMapOfShape inputs;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, inputs);
        for (TopExp_Explorer it(shape->shape, TopAbs_SOLID); it.More(); it.Next()) {
            BRepClass3d_SolidClassifier where(it.Current());
            where.Perform(point(point_in), 1e-7);
            if (where.State() != TopAbs_IN) {
                continue;
            }
            TopTools_IndexedMapOfShape map;
            TopExp::MapShapes(it.Current(), TopAbs_FACE, map);
            auto record = std::make_unique<cndt_history>();
            for (int i = 1; i <= inputs.Extent(); ++i) {
                const int same = map.FindIndex(inputs(i));
                if (same > 0) {
                    record->pairs.push_back(static_cast<std::uint32_t>(i - 1));
                    record->pairs.push_back(static_cast<std::uint32_t>(same - 1));
                }
            }
            auto made = std::make_unique<cndt_shape>();
            made->shape = it.Current();
            *out = made.release();
            *history = record.release();
            return kOk;
        }
        set_error(err, err_len, "no solid there");
        return kModelFailed;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Slopes the listed faces by `angle` radians about where each meets the
// neutral plane through `point` with unit normal `pull`. A positive angle
// takes material away on the side of the plane `pull` points to.
//
// History sources: input face `i` is `i`.
int cndt_occt_draft(
    const cndt_shape* shape,
    const std::uint32_t* list,
    std::size_t count,
    const double* point_in,
    const double* pull,
    double angle,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || list == nullptr || count == 0 || point_in == nullptr ||
        pull == nullptr || out == nullptr || history == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        TopTools_IndexedMapOfShape inputs;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, inputs);
        const gp_Dir direction(pull[0], pull[1], pull[2]);
        const gp_Pln neutral(point(point_in), direction);
        const char* refusal =
            "those faces could not be drafted: each must be flat or round about the pull "
            "direction, and the slope must not fold the part";
        BRepOffsetAPI_DraftAngle algo(shape->shape);
        for (std::size_t k = 0; k < count; ++k) {
            const int f = static_cast<int>(list[k]) + 1;
            if (f < 1 || f > inputs.Extent()) {
                set_error(err, err_len, "no such face");
                return kBadArgument;
            }
            algo.Add(TopoDS::Face(inputs(f)), direction, angle, neutral);
            if (!algo.AddDone()) {
                set_error(err, err_len, refusal);
                return kModelFailed;
            }
        }
        algo.Build();
        if (!algo.IsDone()) {
            set_error(err, err_len, refusal);
            return kModelFailed;
        }
        const TopoDS_Shape result = algo.Shape();
        if (!is_valid_solid(result, err, err_len)) {
            set_error(err, err_len, refusal);
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(result, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        for (int i = 1; i <= inputs.Extent(); ++i) {
            const TopoDS_Shape& face = inputs(i);
            const int same = map.FindIndex(face);
            std::vector<std::uint32_t> targets;
            if (same > 0) {
                targets.push_back(static_cast<std::uint32_t>(same - 1));
            } else {
                const int moved = map.FindIndex(algo.ModifiedShape(face));
                if (moved > 0) {
                    targets.push_back(static_cast<std::uint32_t>(moved - 1));
                }
            }
            for (const std::uint32_t t : targets) {
                record->pairs.push_back(static_cast<std::uint32_t>(i - 1));
                record->pairs.push_back(t);
            }
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = result;
        *out = made.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Removes the listed faces (face-map numbers) and extends their neighbours to
// close the gap.
//
// History sources: input face `i` is `i`.
int cndt_occt_defeature(
    const cndt_shape* shape,
    const std::uint32_t* list,
    std::size_t count,
    cndt_shape** out,
    cndt_history** history,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || list == nullptr || count == 0 || out == nullptr ||
        history == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    *history = nullptr;
    try {
        silence_console_output();
        TopTools_IndexedMapOfShape inputs;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, inputs);
        TopTools_ListOfShape remove;
        std::vector<int> removed;
        for (std::size_t k = 0; k < count; ++k) {
            const int f = static_cast<int>(list[k]) + 1;
            if (f < 1 || f > inputs.Extent()) {
                set_error(err, err_len, "no such face");
                return kBadArgument;
            }
            remove.Append(inputs(f));
            removed.push_back(f);
        }
        const char* refusal =
            "those faces could not be removed: the faces around them cannot be extended to close the gap";
        BRepAlgoAPI_Defeaturing algo;
        algo.SetShape(shape->shape);
        algo.AddFacesToRemove(remove);
        algo.SetRunParallel(Standard_False);
        algo.Build();
        if (!algo.IsDone() || algo.HasErrors() || algo.HasWarnings()) {
            set_error(err, err_len, refusal);
            return kModelFailed;
        }
        const TopoDS_Shape result = algo.Shape();
        if (!is_valid_solid(result, err, err_len)) {
            set_error(err, err_len, refusal);
            return kModelFailed;
        }
        TopTools_IndexedMapOfShape map;
        TopExp::MapShapes(result, TopAbs_FACE, map);
        auto record = std::make_unique<cndt_history>();
        for (int i = 1; i <= inputs.Extent(); ++i) {
            const TopoDS_Shape& face = inputs(i);
            std::vector<std::uint32_t> targets;
            const int same = map.FindIndex(face);
            if (same > 0) {
                targets.push_back(static_cast<std::uint32_t>(same - 1));
            } else if (!algo.IsDeleted(face)) {
                targets = faces_of(algo.Modified(face), map);
            }
            for (const int r : removed) {
                if (r == i && !targets.empty()) {
                    set_error(err, err_len, refusal);
                    return kModelFailed;
                }
            }
            for (const std::uint32_t t : targets) {
                record->pairs.push_back(static_cast<std::uint32_t>(i - 1));
                record->pairs.push_back(t);
            }
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = result;
        *out = made.release();
        *history = record.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (const std::exception& exception) {
        set_error(err, err_len, exception.what());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// A copy of `shape` moved by (dx, dy, dz). The copy's faces are in the same
// order as the original's, so face `i` of the copy is face `i` of `shape`.
int cndt_occt_translate(
    const cndt_shape* shape,
    double dx,
    double dy,
    double dz,
    cndt_shape** out,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        gp_Trsf move;
        move.SetTranslation(gp_Vec(dx, dy, dz));
        BRepBuilderAPI_Transform transform(shape->shape, move, Standard_True);
        if (!transform.IsDone()) {
            set_error(err, err_len, "the copy could not be moved");
            return kModelFailed;
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = transform.Shape();
        if (count_unique(made->shape, TopAbs_FACE) != count_unique(shape->shape, TopAbs_FACE)) {
            set_error(err, err_len, "the moved copy lost faces");
            return kModelFailed;
        }
        *out = made.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// A copy of `shape` turned about the origin by the rotation matrix `m`
// (row-major, 3 x 3, orthonormal with determinant 1). The copy's faces are
// in the same order as the original's.
int cndt_occt_rotate(const cndt_shape* shape, const double m[9], cndt_shape** out, char* err, std::size_t err_len) {
    if (shape == nullptr || m == nullptr || out == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        gp_Trsf turn;
        turn.SetValues(m[0], m[1], m[2], 0.0, m[3], m[4], m[5], 0.0, m[6], m[7], m[8], 0.0);
        BRepBuilderAPI_Transform transform(shape->shape, turn, Standard_True);
        if (!transform.IsDone()) {
            set_error(err, err_len, "the part could not be turned");
            return kModelFailed;
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = transform.Shape();
        if (count_unique(made->shape, TopAbs_FACE) != count_unique(shape->shape, TopAbs_FACE)) {
            set_error(err, err_len, "the turned copy lost faces");
            return kModelFailed;
        }
        *out = made.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// A mirror image of `shape` in the plane through `point` (3 values) with
// unit normal `normal` (3 values). The copy's faces are in the same order as
// the original's.
int cndt_occt_mirror(const cndt_shape* shape, const double point[3], const double normal[3], cndt_shape** out, char* err, std::size_t err_len) {
    if (shape == nullptr || point == nullptr || normal == nullptr || out == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        const double length = std::sqrt(normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]);
        if (!(length > 1e-9)) {
            set_error(err, err_len, "the mirror plane has no direction");
            return kBadArgument;
        }
        gp_Trsf flip;
        flip.SetMirror(gp_Ax2(gp_Pnt(point[0], point[1], point[2]), gp_Dir(normal[0], normal[1], normal[2])));
        BRepBuilderAPI_Transform transform(shape->shape, flip, Standard_True);
        if (!transform.IsDone()) {
            set_error(err, err_len, "the part could not be mirrored");
            return kModelFailed;
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = transform.Shape();
        if (count_unique(made->shape, TopAbs_FACE) != count_unique(shape->shape, TopAbs_FACE)) {
            set_error(err, err_len, "the mirrored copy lost faces");
            return kModelFailed;
        }
        *out = made.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Owned edge polylines. Opaque to Rust; free with `cndt_occt_free_polylines`.
struct cndt_polylines {
    std::vector<std::uint32_t> counts;  // points per edge, in edge-map order
    std::vector<float> points;          // x, y, z per point, edge after edge
};

void cndt_occt_free_polylines(cndt_polylines* lines) {
    delete lines;
}

void cndt_occt_polylines_view(
    const cndt_polylines* lines,
    const std::uint32_t** counts,
    std::size_t* counts_len,
    const float** points,
    std::size_t* points_len) {
    if (lines == nullptr || counts == nullptr || counts_len == nullptr || points == nullptr || points_len == nullptr) {
        return;
    }
    *counts = lines->counts.data();
    *counts_len = lines->counts.size();
    *points = lines->points.data();
    *points_len = lines->points.size();
}

// Every edge of `shape` as a polyline within `deflection` of the true curve,
// in edge-map order (the order `cndt_occt_edges` uses). A degenerate edge
// has no points.
// Samples every edge of `compound` (a hidden line result, flat in XY) into
// `lines`.
void append_flat_edges(const TopoDS_Shape& compound, double deflection, cndt_polylines& lines) {
    if (compound.IsNull()) {
        return;
    }
    BRepLib::BuildCurves3d(compound);
    for (TopExp_Explorer it(compound, TopAbs_EDGE); it.More(); it.Next()) {
        const TopoDS_Edge& edge = TopoDS::Edge(it.Current());
        if (BRep_Tool::Degenerated(edge)) {
            continue;
        }
        const BRepAdaptor_Curve curve(edge);
        GCPnts_QuasiUniformDeflection sample(curve, deflection);
        if (!sample.IsDone() || sample.NbPoints() < 2) {
            continue;
        }
        for (int k = 1; k <= sample.NbPoints(); ++k) {
            const gp_Pnt p = sample.Value(k);
            lines.points.push_back(static_cast<float>(p.X()));
            lines.points.push_back(static_cast<float>(p.Y()));
            lines.points.push_back(static_cast<float>(p.Z()));
        }
        lines.counts.push_back(static_cast<std::uint32_t>(sample.NbPoints()));
    }
}

// The edges of `shape` seen from the direction `toward` (from the part to the
// viewer), with `right` to the right: those in view and those behind.
int cndt_occt_hidden_lines(
    const cndt_shape* shape,
    const double* toward,
    const double* right,
    double deflection,
    cndt_polylines** visible,
    cndt_polylines** hidden,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || toward == nullptr || right == nullptr || visible == nullptr ||
        hidden == nullptr || !(deflection > 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *visible = nullptr;
    *hidden = nullptr;
    try {
        silence_console_output();
        const gp_Ax2 view(
            gp_Pnt(0.0, 0.0, 0.0),
            gp_Dir(toward[0], toward[1], toward[2]),
            gp_Dir(right[0], right[1], right[2]));
        Handle(HLRBRep_Algo) algo = new HLRBRep_Algo();
        algo->Add(shape->shape);
        algo->Projector(HLRAlgo_Projector(view));
        algo->Update();
        algo->Hide();
        HLRBRep_HLRToShape result(algo);
        auto seen = std::make_unique<cndt_polylines>();
        auto behind = std::make_unique<cndt_polylines>();
        append_flat_edges(result.VCompound(), deflection, *seen);
        append_flat_edges(result.Rg1LineVCompound(), deflection, *seen);
        append_flat_edges(result.OutLineVCompound(), deflection, *seen);
        append_flat_edges(result.HCompound(), deflection, *behind);
        append_flat_edges(result.OutLineHCompound(), deflection, *behind);
        *visible = seen.release();
        *hidden = behind.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

int cndt_occt_edge_polylines(
    const cndt_shape* shape,
    double deflection,
    cndt_polylines** out,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr || !(deflection > 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        TopTools_IndexedMapOfShape edges;
        TopExp::MapShapes(shape->shape, TopAbs_EDGE, edges);
        auto lines = std::make_unique<cndt_polylines>();
        for (int e = 1; e <= edges.Extent(); ++e) {
            const TopoDS_Edge& edge = TopoDS::Edge(edges(e));
            std::uint32_t count = 0;
            if (!BRep_Tool::Degenerated(edge)) {
                const BRepAdaptor_Curve curve(edge);
                GCPnts_QuasiUniformDeflection sample(curve, deflection);
                if (sample.IsDone() && sample.NbPoints() >= 2) {
                    for (int k = 1; k <= sample.NbPoints(); ++k) {
                        const gp_Pnt p = sample.Value(k);
                        lines->points.push_back(static_cast<float>(p.X()));
                        lines->points.push_back(static_cast<float>(p.Y()));
                        lines->points.push_back(static_cast<float>(p.Z()));
                        ++count;
                    }
                }
            }
            lines->counts.push_back(count);
        }
        *out = lines.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// One segment of an outline. Layout must match `RawSegment` in
// src/solid.rs. kind 0: line; kind 1: circular arc around `center`,
// counter-clockwise about +Z when `ccw` is 1.
struct cndt_segment {
    std::int32_t kind;
    double start[3];
    double end[3];
    double center[3];
    std::int32_t ccw;
    std::int32_t wire;  // which loop it belongs to, counting from 0
};

// Owned segments. Opaque to Rust; free with `cndt_occt_free_segments`.
struct cndt_segments {
    std::vector<cndt_segment> items;
};

void cndt_occt_free_segments(cndt_segments* segments) {
    delete segments;
}

void cndt_occt_segments_view(const cndt_segments* segments, const cndt_segment** items, std::size_t* len) {
    if (segments == nullptr || items == nullptr || len == nullptr) {
        return;
    }
    *items = segments->items.data();
    *len = segments->items.size();
}

}  // extern "C"

namespace {

double wire_area(const TopoDS_Wire& wire) {
    BRepBuilderAPI_MakeFace face(wire, Standard_True);
    if (!face.IsDone()) {
        return 0.0;
    }
    GProp_GProps props;
    BRepGProp::SurfaceProperties(face.Face(), props);
    return props.Mass();
}

void put(double out[3], const gp_Pnt& p) {
    out[0] = p.X();
    out[1] = p.Y();
    out[2] = p.Z();
}


// Appends a wire's edges, in running order, as segments of loop `index`.
bool append_wire(const TopoDS_Wire& wire, std::int32_t index, cndt_segments& out) {
        for (BRepTools_WireExplorer it(wire); it.More(); it.Next()) {
            const TopoDS_Edge& edge = it.Current();
            const bool reversed = edge.Orientation() == TopAbs_REVERSED;
            const BRepAdaptor_Curve curve(edge);
            const double first = curve.FirstParameter();
            const double last = curve.LastParameter();
            const gp_Pnt a = curve.Value(reversed ? last : first);
            const gp_Pnt b = curve.Value(reversed ? first : last);
            if (curve.GetType() == GeomAbs_Line) {
                cndt_segment s{};
                s.wire = index;
                s.kind = 0;
                put(s.start, a);
                put(s.end, b);
                out.items.push_back(s);
            } else if (curve.GetType() == GeomAbs_Circle) {
                const gp_Circ circle = curve.Circle();
                // The circle's parameter runs counter-clockwise about its
                // axis; traversal reverses it on a reversed edge.
                const bool axis_up = circle.Axis().Direction().Z() > 0.0;
                cndt_segment s{};
                s.wire = index;
                s.kind = 1;
                put(s.start, a);
                put(s.end, b);
                put(s.center, circle.Location());
                s.ccw = (axis_up != reversed) ? 1 : 0;
                out.items.push_back(s);
            } else {
                // Anything else as short straight lines.
                GCPnts_QuasiUniformDeflection sample(curve, 0.001);
                if (!sample.IsDone() || sample.NbPoints() < 2) {
                    return false;
                }
                const int n = sample.NbPoints();
                for (int k = 1; k < n; ++k) {
                    const int i = reversed ? n - k + 1 : k;
                    const int j = reversed ? n - k : k + 1;
                    cndt_segment s{};
                s.wire = index;
                    s.kind = 0;
                    put(s.start, sample.Value(i));
                    put(s.end, sample.Value(j));
                    out.items.push_back(s);
                }
            }
        }
    return true;
}
}  // namespace

extern "C" {

// The outer boundary of flat face `face` (face numbers as in the history),
// offset by `distance`: outwards when positive, inwards when negative, the
// boundary itself at 0. Lines and arcs in running order; outward corners
// grow as arcs. The face must be parallel to XY. Fails with kModelFailed if
// the offset outline is not one closed loop (inwards: it has vanished or
// split).
int cndt_occt_face_outline(
    const cndt_shape* shape,
    std::uint32_t face,
    double distance,
    cndt_segments** out,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr || !std::isfinite(distance)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        silence_console_output();
        const bool inwards = distance < 0.0;
        distance = std::fabs(distance);
        TopTools_IndexedMapOfShape faces;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, faces);
        const int index = static_cast<int>(face) + 1;
        if (index < 1 || index > faces.Extent()) {
            set_error(err, err_len, "no such face");
            return kBadArgument;
        }
        const TopoDS_Wire outer = BRepTools::OuterWire(TopoDS::Face(faces(index)));
        if (outer.IsNull()) {
            set_error(err, err_len, "the face has no outer boundary");
            return kModelFailed;
        }
        TopoDS_Wire path = outer;
        if (distance > 0.0) {
            const double original = wire_area(outer);
            TopoDS_Wire best;
            for (const double signed_distance : {distance, -distance}) {
                BRepOffsetAPI_MakeOffset offset(outer, GeomAbs_Arc, Standard_False);
                offset.Perform(signed_distance);
                if (!offset.IsDone()) {
                    continue;
                }
                std::vector<TopoDS_Wire> wires;
                for (TopExp_Explorer it(offset.Shape(), TopAbs_WIRE); it.More(); it.Next()) {
                    wires.push_back(TopoDS::Wire(it.Current()));
                }
                const double area = wires.size() == 1 ? wire_area(wires[0]) : 0.0;
                if (wires.size() == 1 && (inwards ? (area > 1e-9 && area < original) : area > original)) {
                    best = wires[0];
                    break;
                }
            }
            if (best.IsNull()) {
                set_error(err, err_len,
                          inwards ? "the outline vanishes or splits when offset this far inwards"
                                  : "the outline could not be offset into one closed loop");
                return kModelFailed;
            }
            path = best;
        }
        auto segments = std::make_unique<cndt_segments>();
        if (!append_wire(path, 0, *segments)) {
            set_error(err, err_len, "an outline edge could not be followed");
            return kModelFailed;
        }
        *out = segments.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Every boundary loop of flat face `face`, offset by `distance` with the
// face: positive grows the face (the outer loop outwards, holes inwards).
// One loop per wire, in no particular order; segments in running order.
int cndt_occt_face_loops(
    const cndt_shape* shape,
    std::uint32_t face,
    double distance,
    cndt_segments** out,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr || !std::isfinite(distance)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        silence_console_output();
        TopTools_IndexedMapOfShape faces;
        TopExp::MapShapes(shape->shape, TopAbs_FACE, faces);
        const int index = static_cast<int>(face) + 1;
        if (index < 1 || index > faces.Extent()) {
            set_error(err, err_len, "no such face");
            return kBadArgument;
        }
        const TopoDS_Face& f = TopoDS::Face(faces(index));
        const TopoDS_Wire outer = BRepTools::OuterWire(f);
        auto segments = std::make_unique<cndt_segments>();
        std::int32_t n = 0;
        for (TopExp_Explorer it(f, TopAbs_WIRE); it.More(); it.Next()) {
            const TopoDS_Wire wire = TopoDS::Wire(it.Current());
            const bool is_outer = wire.IsSame(outer);
            TopoDS_Wire path = wire;
            if (distance != 0.0) {
                // Each loop on its own, and the direction checked by area:
                // the outer loop must grow and openings must shrink, whatever
                // way OpenCascade orients them.
                const double original = wire_area(wire);
                const bool grow = is_outer == (distance > 0.0);
                TopoDS_Wire best;
                for (const double signed_distance : {distance, -distance}) {
                    BRepOffsetAPI_MakeOffset offset(wire, GeomAbs_Arc, Standard_False);
                    offset.Perform(signed_distance);
                    if (!offset.IsDone()) {
                        continue;
                    }
                    std::vector<TopoDS_Wire> wires;
                    for (TopExp_Explorer w(offset.Shape(), TopAbs_WIRE); w.More(); w.Next()) {
                        wires.push_back(TopoDS::Wire(w.Current()));
                    }
                    const double area = wires.size() == 1 ? wire_area(wires[0]) : 0.0;
                    if (wires.size() == 1 && (grow ? area > original : (area > 1e-9 && area < original))) {
                        best = wires[0];
                        break;
                    }
                }
                if (best.IsNull()) {
                    set_error(err, err_len,
                              is_outer ? "the face's outline could not be offset that far"
                                       : "an opening in the face is too small for that offset");
                    return kModelFailed;
                }
                path = best;
            }
            if (!append_wire(path, n, *segments)) {
                set_error(err, err_len, "a boundary edge could not be followed");
                return kModelFailed;
            }
            ++n;
        }
        *out = segments.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// The outline of a solid cut through at height `z` (a plane parallel to XY):
// the outer loop of the section, offset outwards by `distance` (0 for the
// section itself), as lines and arcs in running order. This is the true
// profile of vertical walls, whatever chamfers or fillets do at their ends.
int cndt_occt_section_outline(
    const cndt_shape* shape,
    double z,
    double distance,
    cndt_segments** out,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr || !std::isfinite(z) || !(distance >= 0.0)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        silence_console_output();
        BRepAlgoAPI_Section section(shape->shape, gp_Pln(gp_Pnt(0.0, 0.0, z), gp_Dir(0.0, 0.0, 1.0)), Standard_False);
        section.Build();
        if (!section.IsDone()) {
            set_error(err, err_len, "the part could not be cut through at that height");
            return kModelFailed;
        }
        Handle(TopTools_HSequenceOfShape) edges = new TopTools_HSequenceOfShape();
        for (TopExp_Explorer it(section.Shape(), TopAbs_EDGE); it.More(); it.Next()) {
            edges->Append(it.Current());
        }
        if (edges->IsEmpty()) {
            set_error(err, err_len, "the part has nothing at that height");
            return kModelFailed;
        }
        Handle(TopTools_HSequenceOfShape) wires;
        ShapeAnalysis_FreeBounds::ConnectEdgesToWires(edges, 1e-6, Standard_False, wires);
        TopoDS_Wire outer;
        double largest = 0.0;
        for (int i = 1; i <= wires->Length(); ++i) {
            const TopoDS_Wire wire = TopoDS::Wire(wires->Value(i));
            if (!wire.Closed()) {
                continue;
            }
            const double area = wire_area(wire);
            if (area > largest) {
                largest = area;
                outer = wire;
            }
        }
        if (outer.IsNull()) {
            set_error(err, err_len, "the section at that height has no closed outline");
            return kModelFailed;
        }
        TopoDS_Wire path = outer;
        if (distance > 0.0) {
            TopoDS_Wire best;
            for (const double signed_distance : {distance, -distance}) {
                BRepOffsetAPI_MakeOffset offset(outer, GeomAbs_Arc, Standard_False);
                offset.Perform(signed_distance);
                if (!offset.IsDone()) {
                    continue;
                }
                std::vector<TopoDS_Wire> found;
                for (TopExp_Explorer w(offset.Shape(), TopAbs_WIRE); w.More(); w.Next()) {
                    found.push_back(TopoDS::Wire(w.Current()));
                }
                if (found.size() == 1 && wire_area(found[0]) > largest) {
                    best = found[0];
                    break;
                }
            }
            if (best.IsNull()) {
                set_error(err, err_len, "the outline could not be offset into one closed loop");
                return kModelFailed;
            }
            path = best;
        }
        auto segments = std::make_unique<cndt_segments>();
        if (!append_wire(path, 0, *segments)) {
            set_error(err, err_len, "an outline edge could not be followed");
            return kModelFailed;
        }
        *out = segments.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// For each (x, y) in `xy` (n pairs), where a line along Z first meets the
// solid: coming down from above when `from_above` is nonzero, up from below
// otherwise. NaN where the line misses it. Used to compare simulated stock
// with the exact part, without tessellation error.
int cndt_occt_heights(
    const cndt_shape* shape,
    const double* xy,
    std::size_t n,
    int from_above,
    double* out,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || (n > 0 && (xy == nullptr || out == nullptr))) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    try {
        silence_console_output();
        Bnd_Box box;
        BRepBndLib::Add(shape->shape, box);
        if (box.IsVoid()) {
            set_error(err, err_len, "the part is empty");
            return kModelFailed;
        }
        double x0, y0, z0, x1, y1, z1;
        box.Get(x0, y0, z0, x1, y1, z1);
        const double start = from_above ? z1 + 1.0 : z0 - 1.0;
        const double reach = (z1 - z0) + 2.0;
        const gp_Dir dir(0.0, 0.0, from_above ? -1.0 : 1.0);
        // Each line is independent of the others and its answer goes to its
        // own place in `out`, so they are shared out among threads: the
        // result is the same however many there are and whatever order they
        // run in.
        const auto cast = [&](IntCurvesFace_ShapeIntersector& intersector, std::size_t i) {
            const double x = xy[2 * i];
            const double y = xy[2 * i + 1];
            out[i] = std::numeric_limits<double>::quiet_NaN();
            if (!std::isfinite(x) || !std::isfinite(y)) {
                return;
            }
            intersector.PerformNearest(gp_Lin(gp_Pnt(x, y, start), dir), 0.0, reach);
            if (intersector.IsDone() && intersector.NbPnt() > 0) {
                out[i] = intersector.Pnt(1).Z();
            }
        };
        const std::size_t block = 256;
        const std::size_t threads = std::max<std::size_t>(
            1,
            std::min<std::size_t>(std::thread::hardware_concurrency(), n / block));
        // One intersector per thread, loaded here, one after another.
        std::vector<std::unique_ptr<IntCurvesFace_ShapeIntersector>> intersectors;
        for (std::size_t t = 0; t < threads; ++t) {
            intersectors.push_back(std::make_unique<IntCurvesFace_ShapeIntersector>());
            intersectors.back()->Load(shape->shape, 1e-7);
        }
        std::atomic<std::size_t> next{0};
        // An exception must not leave a thread: keep it for this one.
        std::vector<std::exception_ptr> failures(threads);
        const auto work = [&](std::size_t t) {
            try {
                for (std::size_t first = next.fetch_add(block); first < n;
                     first = next.fetch_add(block)) {
                    for (std::size_t i = first; i < std::min(n, first + block); ++i) {
                        cast(*intersectors[t], i);
                    }
                }
            } catch (...) {
                failures[t] = std::current_exception();
            }
        };
        std::vector<std::thread> others;
        others.reserve(threads - 1);
        try {
            for (std::size_t t = 1; t < threads; ++t) {
                others.emplace_back(work, t);
            }
        } catch (const std::system_error&) {
            // No more threads to be had: those there are do all the work.
        }
        work(0);
        for (std::thread& other : others) {
            other.join();
        }
        for (const std::exception_ptr& failure : failures) {
            if (failure) {
                std::rethrow_exception(failure);
            }
        }
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Writes the shape to a STEP file (AP214), in millimetres.
// Reads STEP (`format` 0) or IGES (`format` 1) as one solid, in
// millimetres: from `path` when it is not null, else from the `len` bytes at
// `data` (not NUL-terminated; STEP only, since OpenCascade's IGES reader
// reads files only). Several solids are fused into one. A file of
// surfaces only is sewn, and each closed shell becomes a solid; a file
// with no closed solid at all is refused with how many faces it held.
// Face numbers of the result are its face map order, which is the same
// for the same data on every run.
int cndt_occt_read_solid(
    const std::uint8_t* data,
    std::size_t len,
    std::int32_t format,
    const char* path,
    cndt_shape** out,
    char* err,
    std::size_t err_len) {
    if (out == nullptr || format < 0 || format > 1 || (path == nullptr && (data == nullptr || len == 0 || format != 0))) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        silence_console_output();
        std::unique_ptr<XSControl_Reader> reader;
        if (format == 0) {
            reader = std::make_unique<STEPControl_Reader>();
        } else {
            reader = std::make_unique<IGESControl_Reader>();
        }
        // Set after the reader exists, because creating it registers this.
        Interface_Static::SetCVal("xstep.cascade.unit", "MM");
        IFSelect_ReturnStatus read = IFSelect_RetVoid;
        if (path != nullptr) {
            read = reader->ReadFile(path);
        } else {
            std::istringstream stream(std::string(reinterpret_cast<const char*>(data), len));
            read = reader->ReadStream("import.step", stream);
        }
        if (read != IFSelect_RetDone) {
            set_error(err, err_len, format == 0 ? "the file could not be read as STEP" : "the file could not be read as IGES");
            return kReadFailed;
        }
        reader->TransferRoots();
        if (reader->NbShapes() == 0) {
            set_error(err, err_len, "the file contains no shapes");
            return kNoShapes;
        }
        const TopoDS_Shape shape = reader->OneShape();
        std::vector<TopoDS_Shape> solids;
        for (TopExp_Explorer it(shape, TopAbs_SOLID); it.More(); it.Next()) {
            solids.push_back(it.Current());
        }
        if (solids.empty()) {
            // Surfaces only, as IGES and some STEP exports give: sew them,
            // and keep each closed shell as a solid.
            BRepBuilderAPI_Sewing sewing(1.0e-3);
            sewing.Add(shape);
            sewing.Perform();
            const TopoDS_Shape sewn = sewing.SewedShape();
            for (TopExp_Explorer it(sewn, TopAbs_SHELL); it.More(); it.Next()) {
                const TopoDS_Shell shell = TopoDS::Shell(it.Current());
                if (!BRep_Tool::IsClosed(shell)) {
                    continue;
                }
                BRepBuilderAPI_MakeSolid make(shell);
                if (make.IsDone()) {
                    solids.push_back(make.Solid());
                }
            }
            if (solids.empty()) {
                const std::string message = "the file holds " +
                    std::to_string(count_unique(shape, TopAbs_FACE)) +
                    " faces but no closed solid; close the surfaces into a solid in the program that made it";
                set_error(err, err_len, message.c_str());
                return kModelFailed;
            }
        }
        TopoDS_Shape result = solids.front();
        if (solids.size() > 1) {
            TopTools_ListOfShape arguments;
            TopTools_ListOfShape tools;
            arguments.Append(solids.front());
            for (std::size_t i = 1; i < solids.size(); ++i) {
                tools.Append(solids[i]);
            }
            BRepAlgoAPI_Fuse fuse;
            fuse.SetArguments(arguments);
            fuse.SetTools(tools);
            fuse.Build();
            if (fuse.HasErrors() || !fuse.IsDone()) {
                set_error(err, err_len, "the file's solids could not be joined into one");
                return kModelFailed;
            }
            result = fuse.Shape();
        }
        if (!BRepCheck_Analyzer(result).IsValid()) {
            ShapeFix_Shape fix(result);
            fix.Perform();
            result = fix.Shape();
        }
        if (!is_valid_solid(result, err, err_len)) {
            set_error(err, err_len, "the file's solid is not valid, even after repair");
            return kModelFailed;
        }
        auto made = std::make_unique<cndt_shape>();
        made->shape = result;
        *out = made.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

int cndt_occt_write_step(const cndt_shape* shape, const char* path, char* err, std::size_t err_len) {
    if (shape == nullptr || path == nullptr) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    try {
        silence_console_output();
        STEPControl_Writer writer;
        Interface_Static::SetCVal("write.step.unit", "MM");
        Interface_Static::SetCVal("write.step.schema", "AP214IS");
        if (writer.Transfer(shape->shape, STEPControl_AsIs) != IFSelect_RetDone) {
            set_error(err, err_len, "the part could not be converted to STEP");
            return kModelFailed;
        }
        if (writer.Write(path) != IFSelect_RetDone) {
            set_error(err, err_len, "the STEP file could not be written");
            return kKernelError;
        }
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

// Every closed loop where the plane at height z cuts the solid: the true
// walls there, outside and holes, as lines and arcs.
int cndt_occt_section_loops(
    const cndt_shape* shape,
    double z,
    cndt_segments** out,
    char* err,
    std::size_t err_len) {
    if (shape == nullptr || out == nullptr || !std::isfinite(z)) {
        set_error(err, err_len, "bad argument");
        return kBadArgument;
    }
    *out = nullptr;
    try {
        silence_console_output();
        BRepAlgoAPI_Section section(shape->shape, gp_Pln(gp_Pnt(0.0, 0.0, z), gp_Dir(0.0, 0.0, 1.0)), Standard_False);
        section.Build();
        if (!section.IsDone()) {
            set_error(err, err_len, "the part could not be cut through at that height");
            return kModelFailed;
        }
        Handle(TopTools_HSequenceOfShape) edges = new TopTools_HSequenceOfShape();
        for (TopExp_Explorer it(section.Shape(), TopAbs_EDGE); it.More(); it.Next()) {
            edges->Append(it.Current());
        }
        if (edges->IsEmpty()) {
            set_error(err, err_len, "the part has nothing at that height");
            return kModelFailed;
        }
        Handle(TopTools_HSequenceOfShape) wires;
        ShapeAnalysis_FreeBounds::ConnectEdgesToWires(edges, 1e-6, Standard_False, wires);
        auto segments = std::make_unique<cndt_segments>();
        std::int32_t n = 0;
        for (int i = 1; i <= wires->Length(); ++i) {
            const TopoDS_Wire wire = TopoDS::Wire(wires->Value(i));
            if (!wire.Closed()) {
                continue;
            }
            if (!append_wire(wire, n, *segments)) {
                set_error(err, err_len, "a section edge could not be followed");
                return kModelFailed;
            }
            ++n;
        }
        if (n == 0) {
            set_error(err, err_len, "the section at that height has no closed loop");
            return kModelFailed;
        }
        *out = segments.release();
        return kOk;
    } catch (const Standard_Failure& failure) {
        set_error(err, err_len, failure.GetMessageString());
        return kKernelError;
    } catch (...) {
        set_error(err, err_len, "unknown C++ exception");
        return kKernelError;
    }
}

}  // extern "C"
