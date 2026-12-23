// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3 milling process: plans milling operations and produces neutral
//! toolpaths (cam-core). The post never sees the model.
//!
//! First slice (decision 0013): the holes. From every hole feature of the
//! rebuilt part it plans, in this order, a spot drill for every hole, the
//! drills (pecking deep holes), rigid tapping for threaded holes, and
//! reaming for holes with a fit, using a tool library. Holes it cannot make
//! yet (counterbores, holes not facing the spindle) are reported, never
//! silently skipped.
//!
//! UNVERIFIED: these operations have not cut a real part (docs/safety.md).

mod adaptive;
mod engrave;
mod lead;
mod patterns;
mod probe;
mod repeat;
mod surface;
mod tabs;

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;

use cndt_cam_core::{
    ArcDirection, CompSide, Coolant, Cycle, CycleKind, Event, Move, Operation, Program,
    SpindleDirection, Step,
};
use cndt_geom::Point3;
use cndt_model::cam::{
    EntryStyle, FlipAxis, LeadStyle, OperationDef, SetupDef, Side, SurfacePattern, Tabs,
};
use cndt_model::{Document, Feature, FeatureId, FrameStatus, HoleDepth, Rebuilt, threads};

pub use cndt_model::cam::{Tool, ToolKind};

pub use repeat::repeated;

/// The program of a wrapped fourth-axis setup (decision 0076): planned flat,
/// Y being the distance round the cylinder.
///
/// # Errors
///
/// A reason when an operation is not an engraving or cannot be made.
pub fn plan_wrap(
    document: &Document,
    entry: &cndt_model::cam::SetupEntry,
) -> Result<Planned, CamError> {
    let wrap = entry
        .setup
        .wrap
        .ok_or_else(|| CamError::Contour(String::from("that is not a wrapped setup")))?;
    let library = ToolLibrary {
        tools: document.cam().tools.clone(),
    };
    let mut operations = Vec::new();
    for op in &entry.setup.operations {
        let OperationDef::Engrave {
            sketch,
            depth,
            tool,
        } = op.operation
        else {
            return Err(CamError::Contour(String::from(
                "a wrapped setup takes engravings only",
            )));
        };
        operations.push(engrave::wrapped(
            document,
            &library,
            sketch,
            depth,
            tool,
            wrap.radius,
        )?);
    }
    if operations.is_empty() {
        return Err(CamError::Nothing);
    }
    Ok(Planned {
        program: Program {
            name: format!("{} {}", document.name(), entry.setup.name),
            number: 1000 + entry.id,
            work_offset: entry.setup.work_offset,
            operations,
        },
        notes: vec![format!(
            "Hold the {} mm radius cylinder on the A axis centre line. Set Y0 on the axis, Z0 on \
             the surface and X0 where the sketch's X0 goes; check which way A turns.",
            wrap.radius
        )],
        setup: None,
    })
}

/// The tools a program may use, by number.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolLibrary {
    /// Every tool, by number (T and H).
    pub tools: BTreeMap<u32, Tool>,
}

impl ToolLibrary {
    /// The default library of decision 0013.
    #[must_use]
    pub fn default_aluminium() -> Self {
        Self {
            tools: cndt_model::cam::default_tools(),
        }
    }

    fn find(&self, wanted: impl Fn(&Tool) -> bool) -> Option<(u32, &Tool)> {
        self.tools
            .iter()
            .find(|(_, tool)| wanted(tool))
            .map(|(n, t)| (*n, t))
    }

    fn drill(&self, diameter: f64) -> Option<(u32, &Tool)> {
        // Hole sizes are grouped to 0.001 mm: match a drill as finely.
        self.find(|t| t.kind == ToolKind::Drill && (t.diameter - diameter).abs() <= 0.0005 + 1e-9)
    }
}

/// Where the part sits on the machine for one setup.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Setup {
    /// The work-offset origin in model coordinates. For the top side,
    /// program X, Y and Z are model coordinates minus this; for the bottom
    /// side turned about X, program Y and Z are mirrored; turned about Y,
    /// program X and Z.
    pub origin: Point3,
    /// Which side faces the spindle.
    pub side: Side,
    /// For the bottom side: the model axis the part was turned about.
    pub flip_about: FlipAxis,
    /// The B table's angle for this side, if the table turns it.
    pub index: Option<f64>,
    /// Work offset, 1 (G54) to 6 (G59).
    pub work_offset: u8,
    /// Height above the origin for moves between holes.
    pub safe_z: f64,
    /// Height above each hole where feeding starts (the R plane).
    pub clearance: f64,
    /// For a side reached by a quarter turn (decision 0019): the rotation
    /// from model coordinates to the turned part the setup is planned on.
    /// Program points map to the turned part; [`Setup::in_model`] maps them
    /// back to the model.
    pub turn: Option<Rows>,
}

/// A rotation matrix, by rows.
pub type Rows = [[f64; 3]; 3];

/// The rotation a setup's part is turned by before it is planned: its tilt
/// if it has one (decision 0075), else its side's.
#[must_use]
pub fn turn_for(def: &SetupDef) -> Option<Rows> {
    let Some(tilt) = def.tilt else {
        return turn_of(def.side, def.angle);
    };
    let (sa, ca) = cndt_geom::trig::sin_cos_degrees(tilt.a);
    let (sc, cc) = cndt_geom::trig::sin_cos_degrees(tilt.c);
    // About Z first, then about X.
    Some([
        [cc, -sc, 0.0],
        [ca * sc, ca * cc, -sa],
        [sa * sc, sa * cc, ca],
    ])
}

/// The A and C that bring a face with this outward `normal` to the spindle,
/// rounded to a millionth of a degree so the stored figures plan the same
/// everywhere.
#[must_use]
pub fn tilt_to(normal: [f64; 3]) -> (f64, f64) {
    let [x, y, z] = normal;
    let round = |v: f64| (v * 1e6).round() / 1e6;
    let across = x.hypot(y);
    if across < 1e-9 {
        return (if z >= 0.0 { 0.0 } else { 180.0 }, 0.0);
    }
    // C brings the normal over the −Y axis, A tilts it up.
    let c = (-90.0 - y.atan2(x).to_degrees()).rem_euclid(360.0);
    let a = -across.atan2(z).to_degrees();
    (round(a), round(c).rem_euclid(360.0))
}

/// The table turns that put a tilted setup to the spindle.
fn tilt_steps(tilt: cndt_model::cam::Tilt) -> [Step; 2] {
    let index = |axis: &str, angle: f64| {
        Step::Event(Event::Index {
            axis: axis.to_owned(),
            angle,
        })
    };
    [index("A", tilt.a), index("C", tilt.c)]
}

/// The rotation that turns `side` of the part to face the spindle, so the
/// spindle looks down −Z onto it as onto the top. `None` for the top and
/// the bottom, which keep their own mappings. A turned side (decision 0032)
/// is turned by `angle` degrees about model Y: (x, y, z) to
/// (x cos a − z sin a, y, x sin a + z cos a), so 90° is the right side and
/// 270° the left, exactly; its sine and cosine are the same on every
/// platform.
#[must_use]
pub fn turn_of(side: Side, angle: Option<f64>) -> Option<Rows> {
    match side {
        Side::Top | Side::Bottom => None,
        Side::Turned => {
            let (s, c) = cndt_geom::trig::sin_cos_degrees(angle.unwrap_or(0.0));
            Some([[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c]])
        }
        // About X: model (x, y, z) to (x, z, −y); the top towards +Y.
        Side::Front => Some([[1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, -1.0, 0.0]]),
        Side::Back => Some([[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]]),
        // About Y, as a B table turns it: (x, y, z) to (−z, y, x).
        Side::Right => Some([[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]]),
        Side::Left => Some([[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]]),
    }
}

fn apply(rows: &Rows, v: [f64; 3]) -> [f64; 3] {
    rows.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

fn apply_inverse(rows: &Rows, v: [f64; 3]) -> [f64; 3] {
    // A rotation's inverse is its transpose.
    [0, 1, 2].map(|c| rows[0][c] * v[0] + rows[1][c] * v[1] + rows[2][c] * v[2])
}

/// The part as a setup sees it: for a side setup, the document and part
/// turned so that side is on top (decision 0019); otherwise as they are.
#[derive(Debug, Clone)]
pub struct World<'a> {
    /// The document; for a side, with the stock allowances turned too.
    pub document: std::borrow::Cow<'a, Document>,
    /// The rebuilt part; for a side, turned, with its sketch frames.
    pub rebuilt: std::borrow::Cow<'a, Rebuilt>,
    /// The rotation used, if any.
    pub turn: Option<Rows>,
}

/// The stock allowances round a part turned by `rows`: the axis-aligned box
/// round the raw stock's eight corners turned, less the turned part's box.
fn angled_stock(
    rebuilt: &Rebuilt,
    turned: &Rebuilt,
    stock: &cndt_model::cam::Stock,
    rows: &Rows,
) -> Option<cndt_model::cam::Stock> {
    let b = rebuilt.properties?.bounds;
    let t = turned.properties?.bounds;
    let min = [
        b.min.x - stock.side,
        b.min.y - stock.side,
        b.min.z - stock.bottom,
    ];
    let max = [
        b.max.x + stock.side,
        b.max.y + stock.side,
        b.max.z + stock.top,
    ];
    let mut lo = [f64::INFINITY; 3];
    let mut hi = [f64::NEG_INFINITY; 3];
    for k in 0..8 {
        let p = [0, 1, 2].map(|a| if k & (1 << a) == 0 { min[a] } else { max[a] });
        let q = apply(rows, p);
        for a in 0..3 {
            lo[a] = lo[a].min(q[a]);
            hi[a] = hi[a].max(q[a]);
        }
    }
    let side = [
        t.min.x - lo[0],
        hi[0] - t.max.x,
        t.min.y - lo[1],
        hi[1] - t.max.y,
    ]
    .into_iter()
    .fold(0.0, f64::max);
    Some(cndt_model::cam::Stock {
        side: round3(side + 0.0005),
        top: round3((hi[2] - t.max.z).max(0.0) + 0.0005),
        bottom: round3((t.min.z - lo[2]).max(0.0) + 0.0005),
    })
}

/// Turns the part for a setup on `side` (decision 0019). Face names stay as
/// they are; the body, its size and the sketch frames are turned. The
/// stock's allowances are turned conservatively: one allowance stands for
/// every direction across the face, the largest of the side, top and
/// bottom allowances, and the side allowance is above and below the face.
///
/// # Errors
///
/// [`CamError::NoPart`] when there is no body or it cannot be turned.
pub fn world<'a>(
    document: &'a Document,
    rebuilt: &'a Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    turn: Option<Rows>,
) -> Result<World<'a>, CamError> {
    let Some(rows) = turn else {
        return Ok(World {
            document: std::borrow::Cow::Borrowed(document),
            rebuilt: std::borrow::Cow::Borrowed(rebuilt),
            turn: None,
        });
    };
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let turned = kernel.rotate(body, rows).map_err(|_| CamError::NoPart)?;
    let properties = kernel.properties(&turned).ok();
    let point = |p: Point3| {
        let [x, y, z] = apply(&rows, [p.x, p.y, p.z]);
        Point3::new(x, y, z)
    };
    let frames = rebuilt
        .frames
        .iter()
        .map(|(id, status)| {
            let status = match status {
                FrameStatus::Ok { frame } => FrameStatus::Ok {
                    frame: cndt_model::Frame {
                        origin: point(frame.origin),
                        x: apply(&rows, frame.x),
                        y: apply(&rows, frame.y),
                        normal: apply(&rows, frame.normal),
                    },
                },
                failed @ FrameStatus::Failed { .. } => failed.clone(),
            };
            (*id, status)
        })
        .collect();
    let turned_rebuilt = Rebuilt {
        body: Some(turned),
        faces: rebuilt.faces.clone(),
        status: rebuilt.status.clone(),
        properties,
        frames,
        references: BTreeMap::new(),
        first: rebuilt.first,
        others: Vec::new(),
    };
    let mut turned_document = document.clone();
    if let Some(stock) = document.cam().stock {
        let quarter = rows
            .iter()
            .flatten()
            .all(|v| v.abs() < 1e-12 || (v.abs() - 1.0).abs() < 1e-12);
        let turned_stock = if quarter {
            let across = stock.side.max(stock.top).max(stock.bottom);
            cndt_model::cam::Stock {
                side: across,
                top: stock.side,
                bottom: stock.side,
            }
        } else {
            // At any other angle (decision 0032): the box round the raw
            // stock turned, measured from the turned part's box. It holds
            // more than the stock, never less.
            angled_stock(rebuilt, &turned_rebuilt, &stock, &rows).ok_or(CamError::NoPart)?
        };
        turned_document
            .edit_cam(cndt_model::cam::CamEdit::SetStock(turned_stock))
            .map_err(|_| CamError::NoStock)?;
    }
    Ok(World {
        document: std::borrow::Cow::Owned(turned_document),
        rebuilt: std::borrow::Cow::Owned(turned_rebuilt),
        turn: Some(rows),
    })
}

impl Setup {
    /// The first setup of a part: G54 at its front-left corner, Z0 on its
    /// top face (decision 0013).
    #[must_use]
    pub fn top_of(rebuilt: &Rebuilt) -> Option<Self> {
        let bounds = rebuilt.properties?.bounds;
        Some(Self {
            origin: Point3::new(bounds.min.x, bounds.min.y, bounds.max.z),
            side: Side::Top,
            flip_about: FlipAxis::X,
            index: None,
            work_offset: 1,
            safe_z: 10.0,
            clearance: 2.0,
            turn: None,
        })
    }

    /// A stored setup on the rebuilt part: G-offset at the front-left corner
    /// of the side machined, Z0 on that face (decision 0014).
    #[must_use]
    pub fn from_def(def: &SetupDef, rebuilt: &Rebuilt) -> Option<Self> {
        let bounds = rebuilt.properties?.bounds;
        let origin = match (def.side, def.flip_about) {
            // A side is planned on the part turned so it is on top.
            (Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned, _) => {
                Point3::new(bounds.min.x, bounds.min.y, bounds.max.z)
            }
            // Turned about X: the old back edge is now at the front.
            (Side::Bottom, FlipAxis::X) => Point3::new(bounds.min.x, bounds.max.y, bounds.min.z),
            // Turned about Y: the old right edge is now on the left.
            (Side::Bottom, FlipAxis::Y) => Point3::new(bounds.max.x, bounds.min.y, bounds.min.z),
        };
        Some(Self {
            origin,
            side: def.side,
            flip_about: def.flip_about,
            index: def.index,
            work_offset: def.work_offset,
            safe_z: 10.0,
            clearance: 2.0,
            turn: turn_for(def),
        })
    }

    /// A program point in model coordinates (the inverse of
    /// [`Setup::program_point`]).
    #[must_use]
    pub fn model_point(&self, p: Point3) -> Point3 {
        let o = self.origin;
        match (self.side, self.flip_about) {
            (Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned, _) => {
                Point3::new(p.x + o.x, p.y + o.y, p.z + o.z)
            }
            (Side::Bottom, FlipAxis::X) => Point3::new(p.x + o.x, o.y - p.y, o.z - p.z),
            (Side::Bottom, FlipAxis::Y) => Point3::new(o.x - p.x, p.y + o.y, o.z - p.z),
        }
    }

    /// A model point in program coordinates.
    pub fn program_point(&self, p: Point3) -> Point3 {
        let o = self.origin;
        match (self.side, self.flip_about) {
            (Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned, _) => {
                Point3::new(round3(p.x - o.x), round3(p.y - o.y), round3(p.z - o.z))
            }
            (Side::Bottom, FlipAxis::X) => {
                Point3::new(round3(p.x - o.x), round3(o.y - p.y), round3(o.z - p.z))
            }
            (Side::Bottom, FlipAxis::Y) => {
                Point3::new(round3(o.x - p.x), round3(p.y - o.y), round3(o.z - p.z))
            }
        }
    }

    /// The model direction the spindle looks along, as the normal a hole's
    /// sketch must have to face it.
    const fn facing(&self) -> f64 {
        match self.side {
            Side::Bottom => -1.0,
            Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => 1.0,
        }
    }

    /// A program point in the model's own coordinates, for drawing: for a
    /// side setup, [`Setup::model_point`] gives the turned part's, so this
    /// turns it back.
    #[must_use]
    pub fn in_model(&self, p: Point3) -> Point3 {
        let m = self.model_point(p);
        match &self.turn {
            Some(rows) => {
                let [x, y, z] = apply_inverse(rows, [m.x, m.y, m.z]);
                Point3::new(x, y, z)
            }
            None => m,
        }
    }
}

/// The raw stock of a setup in its program coordinates: a box from
/// `min` to `max`, with Z0 on the finished face being machined.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StockBox {
    /// The low corner.
    pub min: Point3,
    /// The high corner.
    pub max: Point3,
}

/// Where the raw stock is in a setup's program coordinates (decision 0013's
/// allowances round the part's bounding box).
///
/// # Errors
///
/// [`CamError::NoStock`] or [`CamError::NoPart`].
pub fn stock_box(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
) -> Result<StockBox, CamError> {
    let stock = document.cam().stock.ok_or(CamError::NoStock)?;
    let bounds = rebuilt.properties.ok_or(CamError::NoPart)?.bounds;
    let [length, width, height] = bounds.size();
    let (near, far) = match setup.side {
        Side::Bottom => (stock.bottom, stock.top),
        Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => {
            (stock.top, stock.bottom)
        }
    };
    Ok(StockBox {
        min: Point3::new(-stock.side, -stock.side, -height - far),
        max: Point3::new(length + stock.side, width + stock.side, near),
    })
}

/// Why a program could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CamError {
    /// There is no part to machine.
    NoPart,
    /// No tool in the library fits; says which is needed.
    NoTool(String),
    /// Nothing to do.
    Nothing,
    /// No such setup.
    UnknownSetup(u32),
    /// The document has no setups yet.
    NoSetups,
    /// Facing needs the stock to be set.
    NoStock,
    /// A contour cannot be made; says why.
    Contour(String),
    /// Setups cannot be joined into one program; says why.
    Join(String),
    /// The planning was cancelled (decision 0035); nothing was changed.
    Cancelled,
    /// The part has more than one body, and the setup does not say which
    /// it machines (decision 0036).
    SeveralBodies,
    /// The setup names a body the part does not have.
    NoSuchBody(FeatureId),
}

impl fmt::Display for CamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoPart => write!(f, "there is no part to machine yet"),
            Self::NoTool(what) => write!(f, "the tool library has no {what}; add one"),
            Self::Nothing => write!(f, "the part has no holes this setup can make"),
            Self::UnknownSetup(id) => write!(f, "there is no setup {id}"),
            Self::Contour(reason) => write!(f, "the contour cannot be made: {reason}"),
            Self::Join(reason) => write!(f, "the setups cannot share one program: {reason}"),
            Self::Cancelled => write!(f, "the planning was cancelled"),
            Self::SeveralBodies => write!(
                f,
                "the part has several bodies; choose the one this setup machines (cam.set_setup_body)"
            ),
            Self::NoSuchBody(id) => write!(
                f,
                "the setup machines the body of feature {id}, which the part does not have"
            ),
            Self::NoStock => write!(f, "facing needs the stock; set it first (cam.set_stock)"),
            Self::NoSetups => write!(
                f,
                "the document has no setups yet; add one (cam.add_setup) and give it operations"
            ),
        }
    }
}

impl std::error::Error for CamError {}

/// A planned program and what it could not do.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// The program.
    pub program: Program,
    /// Where the setup puts the part, for previews.
    pub setup: Option<Setup>,
    /// Things left out, with reasons, for the user to see.
    pub notes: Vec<String>,
}

/// One hole to make, in program coordinates.
#[derive(Debug, Clone)]
struct Hole {
    at: Point3,
    /// Full-diameter depth below the hole's top; `None` for through.
    depth: Option<f64>,
    /// The finished diameter.
    diameter: f64,
    thread: Option<(&'static threads::ThreadSize, f64)>,
    reamed: bool,
    /// Counterbore diameter and depth.
    counterbore: Option<(f64, f64)>,
}

/// How far a drill's 118° point reaches below its full diameter.
fn point_length(diameter: f64) -> f64 {
    diameter / 2.0 / 59f64.to_radians().tan()
}

fn round3(value: f64) -> f64 {
    (value * 1000.0).round() / 1000.0
}

/// Plans the hole operations for one setup.
///
/// # Errors
///
/// [`CamError`] when there is no part, no holes, or a needed tool is
/// missing from the library.
pub fn hole_program(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    library: &ToolLibrary,
    name: &str,
    faced: bool,
) -> Result<Planned, CamError> {
    // Where milled holes (counterbores, bores) start: on their face when an
    // earlier operation in the setup faced the stock, else above the raw
    // stock, so the tool never rapids into it.
    let raw_top = raw_top(document, setup, faced);
    let bounds = rebuilt.properties.ok_or(CamError::NoPart)?.bounds;
    // The far side of the part, in program Z.
    let bottom = round3(-(bounds.max.z - bounds.min.z));
    let mut notes = Vec::new();
    let mut holes: Vec<Hole> = Vec::new();
    for entry in document.features() {
        let Feature::Hole {
            name,
            sketch,
            points,
            spec,
        } = &entry.feature
        else {
            continue;
        };
        if !matches!(
            rebuilt.status.get(&entry.id),
            Some(cndt_model::FeatureStatus::Ok)
        ) {
            notes.push(format!("{name}: skipped, it does not build"));
            continue;
        }
        let Some(FrameStatus::Ok { frame }) = rebuilt.frames.get(sketch) else {
            continue;
        };
        if (frame.normal[2] - setup.facing()).abs() > 1e-9 {
            notes.push(format!(
                "{name}: skipped, its holes do not face the spindle in this setup"
            ));
            continue;
        }
        if spec.tip_angle >= 180.0 - 1e-9 && matches!(spec.depth, HoleDepth::Blind(_)) {
            notes.push(format!(
                "{name}: the model has a flat bottom, but the drill's point goes deeper than the full-diameter depth; a flat bottom needs milling"
            ));
        }
        let Some(record) = document.sketch(*sketch) else {
            continue;
        };
        for point in points {
            let Some(p) = record.sketch.point(*point) else {
                continue;
            };
            let at = setup.program_point(frame.at(p.x, p.y));
            let thread = spec
                .thread
                .as_ref()
                .and_then(|t| threads::thread(&t.size).map(|size| (size, t.depth)));
            let depth = match spec.depth {
                HoleDepth::Blind(d) => Some(d),
                HoleDepth::Through => None,
            };
            holes.push(Hole {
                at,
                depth,
                diameter: spec.diameter,
                thread,
                reamed: spec.fit.is_some(),
                counterbore: spec.counterbore.map(|c| (c.diameter, c.depth)),
            });
        }
    }
    if holes.is_empty() {
        return Err(CamError::Nothing);
    }
    let mut operations = Vec::new();

    // Spot every hole: to a depth that leaves a small chamfer on the drill.
    // The largest drill there is: holes beyond it are bored.
    let largest_drill = library
        .tools
        .values()
        .filter(|t| t.kind == ToolKind::Drill)
        .map(|t| t.diameter)
        .fold(0.0, f64::max);
    let spot = library
        .find(|t| t.kind == ToolKind::SpotDrill)
        .ok_or_else(|| CamError::NoTool(String::from("spot drill")))?;
    let mut by_depth: BTreeMap<u64, Vec<Point3>> = BTreeMap::new();
    for hole in &holes {
        let drill = if hole.reamed {
            hole.diameter - 0.2
        } else {
            hole.diameter
        };
        // A hole too large for any drill is bored, and needs no spot.
        if drill > largest_drill + 1e-6 {
            continue;
        }
        // Never deeper than the spot drill's 90° point is long: past it,
        // its full width would plunge.
        let depth = round3((drill / 2.0 + 0.2).min(spot.1.diameter / 2.0));
        by_depth
            .entry((depth * 1000.0) as u64)
            .or_default()
            .push(hole.at);
    }
    let cycles = by_depth
        .into_iter()
        .map(|(depth, at)| (CycleKind::Drill, at, -(depth as f64) / 1000.0, spot.1.feed))
        .collect::<Vec<_>>();
    if !cycles.is_empty() {
        operations.push(operation("Spot drill", spot, setup, cycles));
    }

    // Drill each size, deepest-first within a size never matters: one cycle
    // per depth.
    let mut drills: BTreeMap<u64, Vec<&Hole>> = BTreeMap::new();
    for hole in &holes {
        let size = if hole.reamed {
            hole.diameter - 0.2
        } else {
            hole.diameter
        };
        drills
            .entry((size * 1000.0).round() as u64)
            .or_default()
            .push(hole);
    }
    for (size, group) in drills {
        let diameter = size as f64 / 1000.0;
        if library.drill(diameter).is_none() && diameter > largest_drill + 1e-6 {
            // Larger than any drill: bored with an end mill by helical
            // interpolation (decision 0030), one depth at a time.
            let tool = boring_mill(library, diameter)?;
            let mut by_depth: BTreeMap<u64, Vec<&Hole>> = BTreeMap::new();
            for hole in group {
                // Through: 1 mm past the bottom; blind: to the full
                // diameter's depth, flat (a drill point is not milled).
                let depth = match hole.depth {
                    Some(d) => d,
                    None => hole.at.z - bottom + 1.0,
                };
                by_depth
                    .entry((round3(depth) * 1000.0) as u64)
                    .or_default()
                    .push(hole);
            }
            for (depth, holes) in by_depth {
                let depth = depth as f64 / 1000.0;
                let mut op =
                    counterbore_op(tool.0, tool.1, setup, &holes, diameter, depth, raw_top);
                op.name = format!("Bore {diameter} mm x {depth} mm");
                operations.push(op);
            }
            continue;
        }
        let tool = library
            .drill(diameter)
            .ok_or_else(|| CamError::NoTool(format!("{diameter} mm drill")))?;
        let mut by_depth: BTreeMap<i64, Vec<Point3>> = BTreeMap::new();
        for hole in group {
            // Through: 1 mm past the bottom, plus the point.
            let z = match hole.depth {
                Some(d) => hole.at.z - d - point_length(diameter),
                None => bottom - 1.0 - point_length(diameter),
            };
            by_depth
                .entry((round3(z) * 1000.0) as i64)
                .or_default()
                .push(hole.at);
        }
        let cycles = by_depth
            .into_iter()
            .map(|(z, at)| {
                let z = z as f64 / 1000.0;
                let depth = at.first().map_or(0.0, |p| p.z) - z;
                // Peck holes deeper than three diameters, one diameter a peck.
                let kind = if depth > 3.0 * diameter {
                    CycleKind::Peck { step: diameter }
                } else {
                    CycleKind::Drill
                };
                (kind, at, z, tool.1.feed)
            })
            .collect();
        operations.push(operation(
            &format!("Drill {diameter} mm"),
            tool,
            setup,
            cycles,
        ));
    }

    // Counterbores: milled with a helix, after the through drill.
    let mut counterbores: BTreeMap<(u64, u64), Vec<&Hole>> = BTreeMap::new();
    for hole in &holes {
        if let Some((d, depth)) = hole.counterbore {
            counterbores
                .entry(((d * 1000.0).round() as u64, (depth * 1000.0).round() as u64))
                .or_default()
                .push(hole);
        }
    }
    for ((d, depth), group) in counterbores {
        let (diameter, depth) = (d as f64 / 1000.0, depth as f64 / 1000.0);
        // One circle must also clear the middle: at least half the bore.
        let (number, tool) = library
            .tools
            .iter()
            .filter(|(_, t)| {
                t.kind == ToolKind::EndMill
                    && t.diameter >= diameter / 2.0
                    && t.diameter < diameter - 0.2
            })
            .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| {
                CamError::NoTool(format!(
                    "end mill between {} and {} mm for the {diameter} mm counterbores",
                    diameter / 2.0,
                    diameter - 0.2
                ))
            })?;
        operations.push(counterbore_op(
            number, tool, setup, &group, diameter, depth, raw_top,
        ));
    }

    // Tap: rigid, feed = rpm × pitch.
    let mut taps: BTreeMap<&str, Vec<&Hole>> = BTreeMap::new();
    for hole in &holes {
        if let Some((size, _)) = hole.thread {
            taps.entry(size.designation).or_default().push(hole);
        }
    }
    for (designation, group) in taps {
        let tap = library.find(|t| {
            t.kind
                == ToolKind::Tap {
                    thread: designation.to_owned(),
                }
        });
        // Without the tap, a thread mill of the pitch that fits the drilled
        // hole, if there is one (decision 0045).
        let Some(tool) = tap else {
            let Some((size, _)) = group.first().and_then(|h| h.thread) else {
                continue;
            };
            let (number, mill) = library
                .tools
                .iter()
                .filter(|(_, t)| {
                    matches!(t.kind, ToolKind::ThreadMill { pitch } if (pitch - size.pitch).abs() < 1e-6)
                        && group.iter().all(|h| t.diameter <= h.diameter - 0.4)
                })
                .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
                .map(|(n, t)| (*n, t))
                .ok_or_else(|| {
                    CamError::NoTool(format!("{designation} tap or thread mill that fits"))
                })?;
            operations.push(thread_mill_op(
                number, mill, setup, &group, size, raw_top, bottom,
            )?);
            continue;
        };
        let pitch = group
            .first()
            .and_then(|h| h.thread)
            .map_or(1.0, |(s, _)| s.pitch);
        let mut by_depth: BTreeMap<i64, Vec<Point3>> = BTreeMap::new();
        for hole in group {
            let depth = hole.thread.map_or(0.0, |(_, d)| d);
            by_depth
                .entry((round3(hole.at.z - depth) * 1000.0) as i64)
                .or_default()
                .push(hole.at);
        }
        let mut tapping = tool.1.clone();
        tapping.feed = tapping.rpm * pitch;
        let cycles = by_depth
            .into_iter()
            .map(|(z, at)| {
                (
                    CycleKind::Tap { pitch },
                    at,
                    z as f64 / 1000.0,
                    tapping.feed,
                )
            })
            .collect();
        operations.push(operation(
            &format!("Tap {designation}"),
            (tool.0, &tapping),
            setup,
            cycles,
        ));
    }

    // Ream holes with a fit.
    let mut reams: BTreeMap<u64, Vec<&Hole>> = BTreeMap::new();
    for hole in holes.iter().filter(|h| h.reamed) {
        reams
            .entry((hole.diameter * 1000.0).round() as u64)
            .or_default()
            .push(hole);
    }
    for (size, group) in reams {
        let diameter = size as f64 / 1000.0;
        let tool = library
            .find(|t| t.kind == ToolKind::Reamer && (t.diameter - diameter).abs() < 1e-6)
            .ok_or_else(|| CamError::NoTool(format!("{diameter} mm reamer")))?;
        let mut by_depth: BTreeMap<i64, Vec<Point3>> = BTreeMap::new();
        for hole in group {
            let z = match hole.depth {
                Some(d) => hole.at.z - d,
                None => bottom - 1.0,
            };
            by_depth
                .entry((round3(z) * 1000.0) as i64)
                .or_default()
                .push(hole.at);
        }
        let cycles = by_depth
            .into_iter()
            .map(|(z, at)| (CycleKind::Ream, at, z as f64 / 1000.0, tool.1.feed))
            .collect();
        operations.push(operation(
            &format!("Ream {diameter} mm"),
            tool,
            setup,
            cycles,
        ));
    }

    let program = Program {
        name: name.to_owned(),
        number: 1000,
        work_offset: setup.work_offset,
        operations,
    };
    Ok(Planned {
        program,
        notes,
        setup: None,
    })
}

/// Most material a face mill takes in one pass, in millimetres.
const FACE_DEPTH_PER_PASS: f64 = 1.0;
/// Sideways step between passes, as a fraction of the cutter diameter.
const FACE_STEPOVER: f64 = 0.7;
/// How far past the stock every plunge and step-over happens.
const FACE_CLEAR: f64 = 2.0;

/// Faces the stock down to Z0 with zig-zag passes along X: each level is
/// plunged outside the stock, every row runs fully past it, and rows are
/// joined outside it, so the cutter never plunges into material.
fn face(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    library: &ToolLibrary,
    tool: Option<u32>,
) -> Result<Operation, CamError> {
    let stock = document.cam().stock.ok_or(CamError::NoStock)?;
    let bounds = rebuilt.properties.ok_or(CamError::NoPart)?.bounds;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .map(|t| (n, t))
            .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?,
        None => library
            .find(|t| t.kind == ToolKind::FaceMill)
            .ok_or_else(|| CamError::NoTool(String::from("face mill")))?,
    };
    let allowance = match setup.side {
        Side::Bottom => stock.bottom,
        Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => stock.top,
    };
    let [length, width, _] = bounds.size();
    // The stock outline in program coordinates (the same for both sides:
    // turning about X or Y maps the box onto itself).
    let (x_min, x_max) = (-stock.side, length + stock.side);
    let (y_min, y_max) = (-stock.side, width + stock.side);
    let r = cutter.diameter / 2.0;
    let step = cutter.diameter * FACE_STEPOVER;
    // Rows: the first overhangs the near edge by a tenth of the cutter, and
    // they continue until the far edge is covered.
    let mut rows = Vec::new();
    let mut y = y_min + r - 0.1 * cutter.diameter;
    loop {
        rows.push(round3(y));
        if y + r >= y_max + 0.1 * cutter.diameter || rows.len() > 1000 {
            break;
        }
        y += step;
    }
    let (left, right) = (
        round3(x_min - r - FACE_CLEAR),
        round3(x_max + r + FACE_CLEAR),
    );
    // Levels from the stock top down to Z0, equal and at most 1 mm each.
    let passes = ((allowance / FACE_DEPTH_PER_PASS).ceil() as usize).max(1);
    let levels: Vec<f64> = (1..=passes)
        .map(|k| round3(allowance - allowance * k as f64 / passes as f64))
        .collect();
    let top = round3(allowance);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    let plunge = cutter.feed / 3.0;
    for z in levels {
        let first = rows.first().copied().unwrap_or(0.0);
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(left, first, safe),
        }));
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(left, first, top + setup.clearance),
        }));
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(left, first, z),
            feed: plunge,
        }));
        for (i, &row) in rows.iter().enumerate() {
            let (from, to) = if i % 2 == 0 {
                (left, right)
            } else {
                (right, left)
            };
            if i > 0 {
                // Step over outside the stock.
                steps.push(Step::Move(Move::Linear {
                    to: Point3::new(from, row, z),
                    feed: cutter.feed,
                }));
            }
            steps.push(Step::Move(Move::Linear {
                to: Point3::new(to, row, z),
                feed: cutter.feed,
            }));
        }
        let end_x = if rows.len() % 2 == 1 { right } else { left };
        let last = rows.last().copied().unwrap_or(0.0);
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(end_x, last, safe),
        }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Face {} mm", round3(allowance)),
        steps,
    })
}

/// Depth per contour pass, as a multiple of the cutter diameter.
const CONTOUR_DEPTH_PER_PASS: f64 = 1.0;

/// One piece of a cutter path in program coordinates.
#[derive(Debug, Clone, Copy)]
enum Piece {
    Line {
        start: Point3,
        end: Point3,
    },
    Arc {
        start: Point3,
        end: Point3,
        center: Point3,
        ccw: bool,
    },
}

impl Piece {
    fn reversed(self) -> Self {
        match self {
            Self::Line { start, end } => Self::Line {
                start: end,
                end: start,
            },
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => Self::Arc {
                start: end,
                end: start,
                center,
                ccw: !ccw,
            },
        }
    }

    /// Points along it for area and length sums.
    fn samples(&self) -> Vec<Point3> {
        match *self {
            Self::Line { start, .. } => vec![start],
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                let a0 = (start.y - center.y).atan2(start.x - center.x);
                let a1 = (end.y - center.y).atan2(end.x - center.x);
                let tau = std::f64::consts::TAU;
                let sweep = if ccw {
                    (a1 - a0).rem_euclid(tau)
                } else {
                    -(a0 - a1).rem_euclid(tau)
                };
                let sweep = if sweep.abs() < 1e-12 {
                    if ccw { tau } else { -tau }
                } else {
                    sweep
                };
                (0..16)
                    .map(|k| {
                        let a = a0 + sweep * f64::from(k) / 16.0;
                        Point3::new(center.x + r * a.cos(), center.y + r * a.sin(), start.z)
                    })
                    .collect()
            }
        }
    }
}

/// The one face named `token`.
fn unique_face(rebuilt: &Rebuilt, token: &str) -> Result<u32, CamError> {
    let found: Vec<usize> = rebuilt
        .faces
        .iter()
        .enumerate()
        .filter(|(_, names)| names.iter().any(|n| n.to_string() == token))
        .map(|(i, _)| i)
        .collect();
    match found.as_slice() {
        [one] => u32::try_from(*one).map_err(|_| CamError::Contour(String::from("too many faces"))),
        [] => Err(CamError::Contour(format!(
            "the face {token} no longer exists; pick it again"
        ))),
        _ => Err(CamError::Contour(format!(
            "the face {token} is split into {} faces; pick one",
            found.len()
        ))),
    }
}

/// The outside profile: the outline of a flat face, offset by the cutter's
/// radius, climb-milled (clockwise) in equal levels no deeper than the
/// cutter diameter. Each level starts and ends at the middle of the longest
/// straight side, fed in square to the wall from a point outside the
/// stock, where the cutter also plunges.
#[allow(clippy::too_many_arguments)]
fn contour(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    face: &str,
    tool: Option<u32>,
    depth: Option<f64>,
    compensation: bool,
    approach: Approach,
    held: Option<Tabs>,
) -> Result<Operation, CamError> {
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .map(|t| (n, t))
            .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?,
        None => library
            .find(|t| t.kind == ToolKind::EndMill)
            .ok_or_else(|| CamError::NoTool(String::from("end mill")))?,
    };
    let r = cutter.diameter / 2.0;
    let index = unique_face(rebuilt, face)?;
    let (point, normal) = kernel
        .face_plane(body, index)
        .map_err(|e| CamError::Contour(e.to_string()))?;
    if normal[2].abs() < 1.0 - 1e-9 {
        return Err(CamError::Contour(String::from(
            "the face is not square to the spindle",
        )));
    }
    let face_z = setup.program_point(point).z;
    let total = depth.unwrap_or(-face_z);
    if !(total.is_finite() && total > 0.0) {
        return Err(CamError::Contour(format!(
            "the depth must be more than zero, not {total}"
        )));
    }
    // The cut runs from Z0 down to -total. Follow the wall half-way down it,
    // not the face's own edges: a chamfer or fillet along them would pull
    // the path into the part.
    let section = setup.model_point(Point3::new(0.0, 0.0, -total / 2.0)).z;
    let outline = kernel
        .section_outline(body, section, r)
        .map_err(|e| CamError::Contour(e.to_string()))?;
    let flip = setup.side == Side::Bottom;
    let mut path: Vec<Piece> = outline
        .into_iter()
        .map(|s| match s {
            cndt_kernel::OutlineSegment::Line { start, end } => Piece::Line {
                start: setup.program_point(start),
                end: setup.program_point(end),
            },
            // Turning the part over mirrors the arcs' sense.
            cndt_kernel::OutlineSegment::Arc {
                start,
                end,
                center,
                ccw,
            } => Piece::Arc {
                start: setup.program_point(start),
                end: setup.program_point(end),
                center: setup.program_point(center),
                ccw: ccw != flip,
            },
        })
        .collect();
    // Climb milling outside a part with a clockwise spindle: go clockwise.
    let samples: Vec<Point3> = path.iter().flat_map(Piece::samples).collect();
    let n = samples.len();
    let area: f64 = (0..n)
        .filter_map(|i| Some((samples.get(i)?, samples.get((i + 1) % n)?)))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum::<f64>()
        / 2.0;
    if area > 0.0 {
        path = path.into_iter().rev().map(Piece::reversed).collect();
    }
    // Start in the middle of the longest straight side.
    let longest = path
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match *p {
            Piece::Line { start, end } => Some((
                i,
                round3((end.x - start.x).hypot(end.y - start.y)),
                (start.y + end.y, -(start.x + end.x)),
            )),
            Piece::Arc { .. } => None,
        })
        // Equal sides tie-break to the back, then the left, so the start
        // does not depend on where the kernel happens to begin the loop.
        .max_by(|a, b| {
            a.1.total_cmp(&b.1)
                .then(a.2.0.total_cmp(&b.2.0))
                .then(a.2.1.total_cmp(&b.2.1))
        })
        .map(|(i, _, _)| i)
        .ok_or_else(|| {
            CamError::Contour(String::from(
                "the outline has no straight side to start from",
            ))
        })?;
    path.rotate_left(longest);
    let Some(Piece::Line { start, end }) = path.first().copied() else {
        return Err(CamError::Contour(String::from(
            "the outline has no straight side to start from",
        )));
    };
    let mid = Point3::new(
        round3((start.x + end.x) / 2.0),
        round3((start.y + end.y) / 2.0),
        0.0,
    );
    path.remove(0);
    path.insert(0, Piece::Line { start: mid, end });
    path.push(Piece::Line { start, end: mid });
    // Outward from a clockwise loop is to the left of travel.
    let length = (end.x - start.x).hypot(end.y - start.y);
    let (ux, uy) = ((end.x - start.x) / length, (end.y - start.y) / length);
    let side = document.cam().stock.map_or(0.0, |s| s.side);
    let size = approach.size()?;
    let (radius, lead_length) = match approach.lead {
        LeadStyle::Line => {
            let lead = size.unwrap_or(side + 2.0);
            if lead < side + 0.5 {
                return Err(CamError::Contour(format!(
                    "the lead must be at least {} mm to start outside the stock",
                    round3(side + 0.5)
                )));
            }
            (None, lead)
        }
        LeadStyle::Arc => {
            let radius = size.unwrap_or((cutter.diameter / 2.0).min(length / 2.0));
            if radius > length / 2.0 + 1e-9 {
                return Err(CamError::Contour(format!(
                    "the lead's radius must be at most {} mm, half the side it starts on",
                    round3(length / 2.0)
                )));
            }
            (Some(radius), side + 2.0)
        }
    };
    let lead_in = lead::lead_in(mid, [ux, uy], radius, lead_length);
    let lead_out = lead::lead_out(mid, [ux, uy], radius, lead_length);
    let entry = lead_in.first().map_or(mid, lead::start_of);
    let exit = lead_out.last().map_or(mid, lead::end_of);
    let mut moves_outside = lead_in.clone();
    moves_outside.extend(lead_out.iter().copied());
    moves_outside.push(Piece::Line {
        start: exit,
        end: entry,
    });
    if lead::gouges(&moves_outside, &path, true) {
        return Err(CamError::Contour(String::from(
            "the lead-in or lead-out would cut into the part; use a smaller lead",
        )));
    }
    let passes = ((total / (cutter.diameter * CONTOUR_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let levels: Vec<f64> = (1..=passes)
        .map(|k| round3(-total * k as f64 / passes as f64))
        .collect();
    let stock_top = document.cam().stock.map_or(0.0, |s| match setup.side {
        Side::Bottom => s.bottom,
        Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => s.top,
    });
    let safe = round3(setup.safe_z.max(stock_top + setup.clearance));
    let at = |p: Point3, z: f64| Point3::new(round3(p.x), round3(p.y), z);
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
        Step::Move(Move::Rapid {
            to: at(entry, safe),
        }),
        Step::Move(Move::Rapid {
            to: at(entry, round3(stock_top + setup.clearance)),
        }),
    ];
    let held = match held {
        Some(held) => tabs::place(held, &path, cutter.diameter, total)?,
        None => tabs::Placed::default(),
    };
    let plunge = cutter.feed / 3.0;
    let lap: f64 = path.iter().map(piece_length).sum();
    // Ramps and helices start from the level above, the first from the top
    // of the stock.
    let mut above = round3(stock_top.max(0.0));
    let mut height = round3(stock_top + setup.clearance);
    // Out in the air, further from the wall than the entry.
    let helix_radius = cutter.diameter / 4.0;
    let helix_center = at(
        Point3::new(
            entry.x - uy * helix_radius,
            entry.y + ux * helix_radius,
            0.0,
        ),
        0.0,
    );
    for z in levels {
        // The height the lead in is made at.
        let from = match approach.entry {
            EntryStyle::Ramp => above,
            _ => z,
        };
        // Down to where the entry starts, unless the tool is there already:
        // a move of no length would be left out of the posted program.
        let start = if approach.entry == EntryStyle::Helix {
            above
        } else {
            from
        };
        if height.total_cmp(&start).is_ne() {
            steps.push(Step::Move(Move::Linear {
                to: at(entry, start),
                feed: plunge,
            }));
        }
        if approach.entry == EntryStyle::Helix {
            steps.extend(lead::helix(
                entry,
                helix_center,
                above,
                z,
                RAMP_DEGREES,
                plunge,
            ));
        }
        height = z;
        if compensation {
            steps.push(compensation_on(number));
        }
        for piece in &lead_in {
            steps.push(Step::Move(piece_move(piece, from, cutter.feed)));
        }
        if approach.entry == EntryStyle::Ramp {
            // Down along the wall, then once round at the level.
            let per_lap = lap * RAMP_DEGREES.to_radians().tan();
            let laps = ((above - z) / per_lap).ceil().max(1.0) as usize;
            let total = lap * laps as f64;
            for turn in 0..laps {
                let base =
                    |s: f64| above - (above - z) * ((lap * turn as f64 + s) / total).min(1.0);
                for (piece, h) in held.along(&path, base) {
                    steps.push(Step::Move(piece_move(&piece, h, plunge)));
                }
            }
        }
        for (piece, h) in held.along(&path, |_| z) {
            steps.push(Step::Move(piece_move(&piece, h, cutter.feed)));
        }
        for (k, piece) in lead_out.iter().enumerate() {
            // Compensation ends over the straight line out.
            if compensation && k + 1 == lead_out.len() {
                steps.push(Step::Event(Event::CompensationOff));
            }
            steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
        }
        if at(exit, z) != at(entry, z) {
            steps.push(Step::Move(Move::Linear {
                to: at(entry, z),
                feed: cutter.feed,
            }));
        }
        above = z;
    }
    steps.push(Step::Move(Move::Rapid {
        to: at(entry, safe),
    }));
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Contour {} mm deep", round3(total)),
        steps,
    })
}

/// How an operation's finishing cut approaches the wall and gets down
/// (decision 0059).
#[derive(Debug, Clone, Copy, Default)]
struct Approach {
    lead: LeadStyle,
    size: Option<f64>,
    entry: EntryStyle,
}

impl Approach {
    fn is_default(self) -> bool {
        self.lead.is_line() && self.size.is_none() && self.entry.is_auto()
    }

    /// The lead's size, if one was given, checked.
    fn size(self) -> Result<Option<f64>, CamError> {
        match self.size {
            Some(size) if !(size.is_finite() && size >= COMPENSATION_LEAD) => {
                Err(CamError::Contour(format!(
                    "the lead's size must be at least {COMPENSATION_LEAD} mm, not {size}"
                )))
            }
            size => Ok(size),
        }
    }
}

/// Turns wear compensation on (decision 0058): climb milling with a
/// clockwise spindle keeps the tool to the left of the wall, and the
/// register is the tool's own number.
const fn compensation_on(tool: u32) -> Step {
    Step::Event(Event::CompensationOn {
        side: CompSide::Left,
        register: tool,
    })
}

/// The shortest finishing lap lead-in compensation may start over.
const COMPENSATION_LEAD: f64 = 0.1;

/// Sideways step between pocket loops, as a fraction of the cutter.
const POCKET_STEPOVER: f64 = 0.4;
/// Depth per pocket level, as a fraction of the cutter.
const POCKET_DEPTH_PER_PASS: f64 = 0.5;
/// Ramp angle into a pocket.
const RAMP_DEGREES: f64 = 3.0;

/// A flat face's outline offset inwards by `distance`, in program
/// coordinates, anticlockwise (climb milling inside a pocket), starting at
/// the middle of its longest straight side if it has one.
/// Whether a floor is open to the spindle: at each sample point (program
/// coordinates), the first material met coming down is the floor itself.
/// A wall inside the part that faces this side (a pocket's wall, seen from
/// the side) is covered, and pocketing it would cut through the part.
fn floor_open(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    samples: &[Point3],
    depth: f64,
) -> Result<(), CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let every = samples.len().div_ceil(200).max(1);
    let model: Vec<[f64; 2]> = samples
        .iter()
        .step_by(every)
        .map(|p| {
            let m = setup.model_point(Point3::new(p.x, p.y, -depth));
            [m.x, m.y]
        })
        .collect();
    let hits = kernel
        .heights(body, &model, setup.facing() > 0.0)
        .map_err(|e| bad(e.to_string()))?;
    for (hit, [x, y]) in hits.iter().zip(&model) {
        if let Some(z) = hit {
            let above = setup.program_point(Point3::new(*x, *y, *z)).z;
            if above > -depth + 0.01 {
                return Err(bad(format!(
                    "the pocket's floor is covered by material {:.3} mm above it; \
                     it cannot be reached from this side",
                    above + depth
                )));
            }
        }
    }
    Ok(())
}

/// Refuses a floor with material standing on it: the pocket's paths are
/// made from its outer boundary alone and would cut straight through. Each
/// inner boundary is looked at just inside itself: material there above the
/// floor is an island, none is a hole going down.
fn no_island(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    face: u32,
    depth: f64,
) -> Result<(), CamError> {
    // Growing the face moves its outer loop out and shrinks its holes.
    let loops = kernel
        .face_loops(body, face, ISLAND_PROBE)
        .map_err(|e| CamError::Contour(e.to_string()))?;
    let points = |l: &[cndt_kernel::OutlineSegment]| -> Vec<Point3> {
        l.iter()
            .map(|s| match s {
                cndt_kernel::OutlineSegment::Line { start, .. }
                | cndt_kernel::OutlineSegment::Arc { start, .. } => setup.program_point(*start),
            })
            .collect()
    };
    // The outer loop is the one whose box is largest.
    let area = |l: &Vec<Point3>| {
        let span = |f: fn(&Point3) -> f64| {
            let (lo, hi) = l
                .iter()
                .map(f)
                .fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
            hi - lo
        };
        span(|p| p.x) * span(|p| p.y) + span(|p| p.x) + span(|p| p.y)
    };
    let mut loops: Vec<Vec<Point3>> = loops.iter().map(|l| points(l)).collect();
    loops.sort_by(|a, b| area(b).total_cmp(&area(a)));
    for inner in loops.iter().skip(1) {
        floor_open(kernel, body, setup, inner, depth).map_err(|_| {
            CamError::Contour(String::from(
                "an island stands on the pocket's floor, and pocketing round one is not \
                 supported yet",
            ))
        })?;
    }
    Ok(())
}

/// How far inside an inner boundary the floor is looked at, in millimetres.
const ISLAND_PROBE: f64 = 0.05;

/// A floor shaped as a slot (two straight sides joined by two half-circle
/// ends of the same radius): the centres of its ends and its width, in
/// program coordinates.
fn slot_centreline(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    face: u32,
) -> Option<(Point3, Point3, f64)> {
    let outline = inner_loop(kernel, body, setup, face, 0.0)?;
    // The outline may start part way along a side, splitting it in two.
    let mut ends = Vec::new();
    let mut sides = Vec::new();
    for piece in &outline {
        match *piece {
            Piece::Arc {
                start, end, center, ..
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                // A half circle: its ends a diameter apart.
                if ((start.x - end.x).hypot(start.y - end.y) - 2.0 * r).abs() > 1e-6 {
                    return None;
                }
                ends.push((center, r));
            }
            Piece::Line { start, end } => sides.push((start, end)),
        }
    }
    let [(a, ra), (b, rb)] = ends[..] else {
        return None;
    };
    let length = (a.x - b.x).hypot(a.y - b.y);
    if (ra - rb).abs() > 1e-6 || length < 0.5 {
        return None;
    }
    let (ux, uy) = ((b.x - a.x) / length, (b.y - a.y) / length);
    let mut total = 0.0;
    for (start, end) in sides {
        let (dx, dy) = (end.x - start.x, end.y - start.y);
        // Every side runs along the centreline.
        if (dx * uy - dy * ux).abs() > 1e-6 {
            return None;
        }
        total += dx.hypot(dy);
    }
    if (total - 2.0 * length).abs() > 1e-6 {
        return None;
    }
    Some((a, b, round3(2.0 * ra)))
}

/// Mills a slot as wide as the cutter along its centreline from `a` to
/// `b`: each level is reached by ramping back and forth along it at most
/// 3° down, then one flat pass clears the ramp. Starts on the face, or
/// above the raw stock when nothing has faced it.
fn slot_op(
    number: u32,
    cutter: &Tool,
    setup: &Setup,
    a: Point3,
    b: Point3,
    depth: f64,
    raw_top: Option<f64>,
) -> Operation {
    // Full-width slotting takes half the depth of cut of a pocket.
    let passes = ((depth / (cutter.diameter * POCKET_DEPTH_PER_PASS / 2.0)).ceil() as usize).max(1);
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let at = |p: Point3, z: f64| Point3::new(round3(p.x), round3(p.y), round3(z));
    let length = (a.x - b.x).hypot(a.y - b.y);
    let per_pass = length * RAMP_DEGREES.to_radians().tan();
    let ramp_feed = cutter.feed / 2.0;
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
        Step::Move(Move::Rapid { to: at(a, safe) }),
        Step::Move(Move::Rapid {
            to: at(a, top + 0.5),
        }),
        Step::Move(Move::Linear {
            to: at(a, top),
            feed: ramp_feed,
        }),
    ];
    let (mut here, mut there) = (a, b);
    let mut above = top;
    for k in 1..=passes {
        let z = -depth * k as f64 / passes as f64;
        let drop = above - z;
        let ramps = (drop / per_pass).ceil().max(1.0) as usize;
        for r in 1..=ramps {
            let h = above - drop * r as f64 / ramps as f64;
            steps.push(Step::Move(Move::Linear {
                to: at(there, h),
                feed: ramp_feed,
            }));
            std::mem::swap(&mut here, &mut there);
        }
        // One flat pass at the level clears what the ramp left.
        steps.push(Step::Move(Move::Linear {
            to: at(there, z),
            feed: cutter.feed,
        }));
        std::mem::swap(&mut here, &mut there);
        above = z;
    }
    steps.push(Step::Move(Move::Rapid { to: at(here, safe) }));
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: format!("Slot {} mm", round3(cutter.diameter)),
        steps,
    }
}

fn inner_loop(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    face: u32,
    distance: f64,
) -> Option<Vec<Piece>> {
    let outline = kernel.face_outline(body, face, -distance).ok()?;
    let flip = setup.side == Side::Bottom;
    let mut path: Vec<Piece> = outline
        .into_iter()
        .map(|s| match s {
            cndt_kernel::OutlineSegment::Line { start, end } => Piece::Line {
                start: setup.program_point(start),
                end: setup.program_point(end),
            },
            cndt_kernel::OutlineSegment::Arc {
                start,
                end,
                center,
                ccw,
            } => Piece::Arc {
                start: setup.program_point(start),
                end: setup.program_point(end),
                center: setup.program_point(center),
                ccw: ccw != flip,
            },
        })
        .collect();
    let samples: Vec<Point3> = path.iter().flat_map(Piece::samples).collect();
    let n = samples.len();
    let area: f64 = (0..n)
        .filter_map(|i| Some((samples.get(i)?, samples.get((i + 1) % n)?)))
        .map(|(a, b)| a.x * b.y - b.x * a.y)
        .sum::<f64>();
    if area < 0.0 {
        path = path.into_iter().rev().map(Piece::reversed).collect();
    }
    let longest = path
        .iter()
        .enumerate()
        .filter_map(|(i, p)| match *p {
            Piece::Line { start, end } => Some((i, (end.x - start.x).hypot(end.y - start.y))),
            Piece::Arc { .. } => None,
        })
        .max_by(|a, b| a.1.total_cmp(&b.1));
    if let Some((i, length)) = longest
        && length > 1e-6
    {
        path.rotate_left(i);
        if let Some(Piece::Line { start, end }) = path.first().copied() {
            let mid = Point3::new(
                round3((start.x + end.x) / 2.0),
                round3((start.y + end.y) / 2.0),
                start.z,
            );
            path.remove(0);
            path.insert(0, Piece::Line { start: mid, end });
            path.push(Piece::Line { start, end: mid });
        }
    }
    Some(path)
}

fn piece_length(piece: &Piece) -> f64 {
    let samples = match piece {
        Piece::Line { start, end } => vec![*start, *end],
        Piece::Arc { end, .. } => {
            let mut s = piece.samples();
            s.push(*end);
            s
        }
    };
    samples
        .windows(2)
        .map(|w| (w[1].x - w[0].x).hypot(w[1].y - w[0].y))
        .sum()
}

/// The centre of a helix down to the start of the innermost loop: to the
/// left of travel, far enough from every wall that the whole circle stays
/// where the pocket is cleared.
fn pocket_helix(
    kernel: &dyn cndt_kernel::Kernel,
    body: &cndt_kernel::Body,
    setup: &Setup,
    floor: u32,
    innermost: &[Piece],
    r: f64,
    finish: f64,
) -> Result<Point3, CamError> {
    let no_room = || {
        CamError::Contour(String::from(
            "there is no room for a helix in this pocket; ramp in instead",
        ))
    };
    let first = innermost.first().ok_or_else(no_room)?;
    let (s, t) = (lead::start_of(first), tangent_at_start(first));
    let flip = setup.side == Side::Bottom;
    let walls: Vec<Piece> = kernel
        .face_outline(body, floor, 0.0)
        .map_err(|e| CamError::Contour(e.to_string()))?
        .into_iter()
        .map(|segment| match segment {
            cndt_kernel::OutlineSegment::Line { start, end } => Piece::Line {
                start: setup.program_point(start),
                end: setup.program_point(end),
            },
            cndt_kernel::OutlineSegment::Arc {
                start,
                end,
                center,
                ccw,
            } => Piece::Arc {
                start: setup.program_point(start),
                end: setup.program_point(end),
                center: setup.program_point(center),
                ccw: ccw != flip,
            },
        })
        .collect();
    [0.9, 0.6, 0.3]
        .into_iter()
        .map(|part| r * part)
        .map(|h| {
            (
                h,
                Point3::new(round3(s.x - t[1] * h), round3(s.y + t[0] * h), 0.0),
            )
        })
        .find(|&(h, center)| {
            walls
                .iter()
                .map(|w| w.distance(center))
                .fold(f64::INFINITY, f64::min)
                >= r + finish + h - 0.001
        })
        .map(|(_, center)| center)
        .ok_or_else(no_room)
}

/// The unit direction of travel at a piece's start.
fn tangent_at_start(piece: &Piece) -> [f64; 2] {
    let [x, y] = match *piece {
        Piece::Line { start, end } => [end.x - start.x, end.y - start.y],
        Piece::Arc {
            start, center, ccw, ..
        } => {
            let (rx, ry) = (start.x - center.x, start.y - center.y);
            if ccw { [-ry, rx] } else { [ry, -rx] }
        }
    };
    let length = x.hypot(y);
    if length > 0.0 {
        [x / length, y / length]
    } else {
        [1.0, 0.0]
    }
}

/// The move that cuts along a piece, ending at height `z`.
fn piece_move(piece: &Piece, z: f64, feed: f64) -> Move {
    let at = |p: Point3| Point3::new(round3(p.x), round3(p.y), round3(z));
    match *piece {
        Piece::Line { end, .. } => Move::Linear { to: at(end), feed },
        Piece::Arc {
            end, center, ccw, ..
        } => Move::Arc {
            to: at(end),
            center: at(center),
            direction: if ccw {
                ArcDirection::CounterClockwise
            } else {
                ArcDirection::Clockwise
            },
            feed,
        },
    }
}

/// Clears a pocket: offset loops from the middle outwards, the last one a
/// cutter radius from the wall, in levels of half the cutter. Each level is
/// entered by a 3° ramp along the innermost loop, never by plunging.
/// How a pocket is cut, beyond its floor.
#[derive(Debug, Clone, Copy, Default)]
struct PocketOptions {
    /// The tool; by default the largest end mill that fits.
    tool: Option<u32>,
    /// Left on the walls for one finishing lap, in millimetres.
    finish: f64,
    /// How high the unfaced stock stands above Z0, if nothing faced it.
    raw_top: Option<f64>,
    /// For rest machining: the diameter of the end mill that cleared the
    /// pocket before (decision 0048).
    after: Option<f64>,
    /// Trochoidal slotting, with each circle's advance if given (decision
    /// 0049).
    trochoidal: Option<Option<f64>>,
    /// Adaptive clearing, with the width to take if given (decision 0050).
    adaptive: Option<Option<f64>>,
    /// Wear compensation on the finishing lap (decision 0058).
    compensation: bool,
    /// Leads and the way down (decision 0059).
    approach: Approach,
}

/// Default width adaptive clearing takes, as a fraction of the cutter, and
/// the most that may be asked for.
const ADAPTIVE_STEP: f64 = 0.15;
const ADAPTIVE_STEP_MOST: f64 = 0.3;
/// The most of a pocket adaptive clearing may leave for the lap round the
/// wall, and the most that may stay standing after it.
const ADAPTIVE_LEFT: f64 = 0.02;
const ADAPTIVE_UNREACHED: f64 = 0.002;
/// Spacing of the points standing for an arc of the wall's path.
const ADAPTIVE_ARC_SPACING: f64 = 0.2;

/// Clears a pocket adaptively (decision 0050): a helix, then runs that hold
/// the width taken near `engagement`, then one lap round the wall, at each
/// level of at most one diameter.
#[allow(clippy::too_many_arguments)]
fn adaptive_op(
    number: u32,
    cutter: &Tool,
    rebuilt_body: &cndt_kernel::Body,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    face: u32,
    engagement: f64,
    depth: f64,
    raw_top: Option<f64>,
) -> Result<Operation, CamError> {
    let bad = |reason: &str| CamError::Contour(reason.to_owned());
    let r = cutter.diameter / 2.0;
    let wall = inner_loop(kernel, rebuilt_body, setup, face, r)
        .ok_or_else(|| bad("the cutter does not fit the pocket"))?;
    // The wall's path as a polygon, and where each of its pieces starts.
    let mut polygon = Vec::new();
    let mut starts = Vec::new();
    for piece in &wall {
        starts.push(polygon.len());
        let n = match piece {
            Piece::Line { .. } => 1,
            Piece::Arc { .. } => {
                (piece_length(piece) / ADAPTIVE_ARC_SPACING).ceil().max(8.0) as usize
            }
        };
        for k in 0..n {
            let p = piece.point_at(k as f64 / n as f64);
            // Rounded, so the last bits of a platform's sine cannot move
            // a wall across a grid point.
            polygon.push([round3(p.x), round3(p.y)]);
        }
    }
    let plan = adaptive::plan(&polygon, r, engagement).map_err(bad)?;
    if plan.left > ADAPTIVE_LEFT || plan.unreached > ADAPTIVE_UNREACHED {
        return Err(bad(
            "adaptive clearing cannot reach all of this pocket with this cutter: \
             pocket it the plain way",
        ));
    }
    // The lap starts where the cutter can be fed straight down.
    let first = starts
        .iter()
        .position(|&i| plan.clear.get(i) == Some(&true))
        .ok_or_else(|| bad("the lap round the wall has nowhere clear to start"))?;
    let [cx, cy] = plan.center;
    let samples: Vec<Point3> = plan
        .runs
        .iter()
        .flatten()
        .chain([&plan.center])
        .map(|p| Point3::new(p[0], p[1], 0.0))
        .collect();
    floor_open(kernel, rebuilt_body, setup, &samples, depth)?;
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let passes = ((depth / (cutter.diameter * TROCHOID_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let ramp_feed = cutter.feed / 2.0;
    let at = |x: f64, y: f64, z: f64| Point3::new(round3(x), round3(y), round3(z));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    let half = |x: f64, z: f64, feed: f64| {
        Step::Move(Move::Arc {
            to: at(x, cy, z),
            center: at(cx, cy, z),
            direction: ArcDirection::CounterClockwise,
            feed,
        })
    };
    let (east, west) = (cx + plan.radius, cx - plan.radius);
    let per_turn = std::f64::consts::TAU * plan.radius * RAMP_DEGREES.to_radians().tan();
    let mut above = top;
    for k in 1..=passes {
        let z = -depth * k as f64 / passes as f64;
        steps.push(Step::Move(Move::Rapid {
            to: at(east, cy, safe),
        }));
        steps.push(Step::Move(Move::Rapid {
            to: at(east, cy, top + 0.5),
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(east, cy, above),
            feed: ramp_feed,
        }));
        let turns = ((above - z) / per_turn).ceil().max(1.0) as usize;
        let drop = (above - z) / turns as f64;
        for t in 0..turns {
            let from = above - drop * t as f64;
            steps.push(half(west, from - drop / 2.0, ramp_feed));
            steps.push(half(east, from - drop, ramp_feed));
        }
        steps.push(half(west, z, cutter.feed));
        steps.push(half(east, z, cutter.feed));
        for (i, run) in plan.runs.iter().enumerate() {
            let Some(&[x, y]) = run.first() else { continue };
            // The first run goes on from the helix; the rest are reached
            // over the top and fed down in cleared space.
            if i > 0 || (x - east).hypot(y - cy) > 1e-6 {
                steps.push(Step::Move(Move::Rapid { to: at(x, y, safe) }));
                steps.push(Step::Move(Move::Rapid {
                    to: at(x, y, top + 0.5),
                }));
                steps.push(Step::Move(Move::Linear {
                    to: at(x, y, z),
                    feed: ramp_feed,
                }));
            }
            for &[x, y] in run.iter().skip(1) {
                steps.push(Step::Move(Move::Linear {
                    to: at(x, y, z),
                    feed: cutter.feed,
                }));
            }
            let end = run.last().copied().unwrap_or([x, y]);
            steps.push(Step::Move(Move::Rapid {
                to: at(end[0], end[1], safe),
            }));
        }
        if let Some(start) = wall.get(first).map(|p| p.point_at(0.0)) {
            steps.push(Step::Move(Move::Rapid {
                to: at(start.x, start.y, safe),
            }));
            steps.push(Step::Move(Move::Rapid {
                to: at(start.x, start.y, top + 0.5),
            }));
            steps.push(Step::Move(Move::Linear {
                to: at(start.x, start.y, z),
                feed: ramp_feed,
            }));
            for piece in wall.iter().cycle().skip(first).take(wall.len()) {
                steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
            }
            steps.push(Step::Move(Move::Rapid {
                to: at(start.x, start.y, safe),
            }));
        }
        above = z;
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Adaptive pocket {} mm deep", round3(depth)),
        steps,
    })
}

/// Default advance of a trochoidal circle, as a fraction of the cutter.
const TROCHOID_STEP: f64 = 0.1;
/// Depth per trochoidal level, as a fraction of the cutter.
const TROCHOID_DEPTH_PER_PASS: f64 = 1.0;
/// The least room between a trochoidal cutter and each slot's width.
const TROCHOID_CLEARANCE: f64 = 0.2;

/// Clears a slot wider than the cutter from the end `a` to the end `b` by
/// full circles that advance along it, each level entered by a 3° helix in
/// the round end (decision 0049). The cutter is at least half the slot's
/// width, so neither the helix nor a circle leaves a core.
#[allow(clippy::too_many_arguments)]
fn trochoid_op(
    number: u32,
    cutter: &Tool,
    setup: &Setup,
    a: Point3,
    b: Point3,
    width: f64,
    step: f64,
    depth: f64,
    raw_top: Option<f64>,
) -> Operation {
    let length = (b.x - a.x).hypot(b.y - a.y);
    let (ux, uy) = ((b.x - a.x) / length, (b.y - a.y) / length);
    let radius = width / 2.0 - cutter.diameter / 2.0;
    // The points of a circle about the centre `d` along the slot: to the
    // right of travel, and to the left.
    let side = |d: f64, turn: f64, z: f64| {
        Point3::new(
            round3(a.x + ux * d + uy * radius * turn),
            round3(a.y + uy * d - ux * radius * turn),
            round3(z),
        )
    };
    let centre =
        |d: f64, z: f64| Point3::new(round3(a.x + ux * d), round3(a.y + uy * d), round3(z));
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let passes = ((depth / (cutter.diameter * TROCHOID_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let advances = (length / step).ceil().max(1.0) as usize;
    let ramp_feed = cutter.feed / 2.0;
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    // Half a turn anticlockwise (climb milling inside the slot).
    let half = |to: Point3, d: f64, z: f64, feed: f64| {
        Step::Move(Move::Arc {
            to,
            center: centre(d, z),
            direction: ArcDirection::CounterClockwise,
            feed,
        })
    };
    let mut above = top;
    for k in 1..=passes {
        let z = -depth * k as f64 / passes as f64;
        let entry = side(0.0, 1.0, safe);
        steps.push(Step::Move(Move::Rapid { to: entry }));
        steps.push(Step::Move(Move::Rapid {
            to: side(0.0, 1.0, top + 0.5),
        }));
        steps.push(Step::Move(Move::Linear {
            to: side(0.0, 1.0, above),
            feed: ramp_feed,
        }));
        let per_turn = std::f64::consts::TAU * radius * RAMP_DEGREES.to_radians().tan();
        let turns = ((above - z) / per_turn).ceil().max(1.0) as usize;
        let drop = (above - z) / turns as f64;
        for t in 0..turns {
            let from = above - drop * t as f64;
            steps.push(half(
                side(0.0, -1.0, from - drop / 2.0),
                0.0,
                from - drop / 2.0,
                ramp_feed,
            ));
            steps.push(half(
                side(0.0, 1.0, from - drop),
                0.0,
                from - drop,
                ramp_feed,
            ));
        }
        // One flat circle clears what the helix left, then advance.
        for i in 0..=advances {
            let d = length * i as f64 / advances as f64;
            if i > 0 {
                steps.push(Step::Move(Move::Linear {
                    to: side(d, 1.0, z),
                    feed: cutter.feed,
                }));
            }
            steps.push(half(side(d, -1.0, z), d, z, cutter.feed));
            steps.push(half(side(d, 1.0, z), d, z, cutter.feed));
        }
        steps.push(Step::Move(Move::Rapid {
            to: side(length, 1.0, safe),
        }));
        above = z;
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: format!("Trochoidal slot {} mm", round3(width)),
        steps,
    }
}

/// How far the rest cutter may reach past the cleared area before a stretch
/// of its path counts as cutting something.
const REST_TOLERANCE: f64 = 0.01;
/// Spacing of the points at which a path is tested for rest material.
const REST_SAMPLE: f64 = 0.05;

impl Piece {
    /// The arc's start angle and signed sweep (anticlockwise positive).
    fn angles(start: Point3, end: Point3, center: Point3, ccw: bool) -> (f64, f64) {
        let tau = std::f64::consts::TAU;
        let a0 = (start.y - center.y).atan2(start.x - center.x);
        let a1 = (end.y - center.y).atan2(end.x - center.x);
        let sweep = if ccw {
            (a1 - a0).rem_euclid(tau)
        } else {
            -(a0 - a1).rem_euclid(tau)
        };
        if sweep.abs() < 1e-12 {
            (a0, if ccw { tau } else { -tau })
        } else {
            (a0, sweep)
        }
    }

    /// The point a fraction `t` of the way along.
    fn point_at(&self, t: f64) -> Point3 {
        match *self {
            Self::Line { start, end } => Point3::new(
                start.x + (end.x - start.x) * t,
                start.y + (end.y - start.y) * t,
                start.z,
            ),
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                let (a0, sweep) = Self::angles(start, end, center, ccw);
                let a = a0 + sweep * t;
                Point3::new(center.x + r * a.cos(), center.y + r * a.sin(), start.z)
            }
        }
    }

    /// The stretch from fraction `t0` to fraction `t1`.
    fn stretch(&self, t0: f64, t1: f64) -> Self {
        let round = |p: Point3| Point3::new(round3(p.x), round3(p.y), round3(p.z));
        let start = round(self.point_at(t0));
        let end = round(self.point_at(t1));
        match *self {
            Self::Line { .. } => Self::Line { start, end },
            Self::Arc { center, ccw, .. } => Self::Arc {
                start,
                end,
                center,
                ccw,
            },
        }
    }

    /// The distance from `p` to the nearest point of the piece, in plan.
    fn distance(&self, p: Point3) -> f64 {
        let to = |q: Point3| (p.x - q.x).hypot(p.y - q.y);
        match *self {
            Self::Line { start, end } => {
                let (dx, dy) = (end.x - start.x, end.y - start.y);
                let l2 = dx * dx + dy * dy;
                let t = if l2 > 1e-12 {
                    (((p.x - start.x) * dx + (p.y - start.y) * dy) / l2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                to(self.point_at(t))
            }
            Self::Arc {
                start,
                end,
                center,
                ccw,
            } => {
                let r = (start.x - center.x).hypot(start.y - center.y);
                let (a0, sweep) = Self::angles(start, end, center, ccw);
                let a = (p.y - center.y).atan2(p.x - center.x);
                let tau = std::f64::consts::TAU;
                let turned = if sweep > 0.0 {
                    (a - a0).rem_euclid(tau)
                } else {
                    (a0 - a).rem_euclid(tau)
                };
                if turned <= sweep.abs() {
                    ((p.x - center.x).hypot(p.y - center.y) - r).abs()
                } else {
                    to(start).min(to(end))
                }
            }
        }
    }
}

/// The stretches of the closed path `path` where a cutter reaches material
/// left by a larger one whose centre ran along `core` and inside it: those
/// further than `limit` from `core`. `None` if that is the whole path, which
/// then has no point where the cutter can start in cleared space.
fn rest_chains(path: &[Piece], core: &[Piece], limit: f64) -> Option<Vec<Vec<Piece>>> {
    let kept = |p: Point3| {
        core.iter()
            .map(|c| c.distance(p))
            .fold(f64::INFINITY, f64::min)
            > limit
    };
    let mut chains: Vec<Vec<Piece>> = Vec::new();
    // Whether the last chain runs on into the next stretch.
    let mut open = false;
    let mut whole = true;
    let starts_kept = path.first().is_some_and(|p| kept(p.point_at(0.0)));
    for piece in path {
        let n = (piece_length(piece) / REST_SAMPLE).ceil().max(1.0) as usize;
        let at = |k: usize| k as f64 / n as f64;
        // Where between two samples the answer changes.
        let change = |mut a: f64, mut b: f64, was: bool| {
            for _ in 0..30 {
                let m = (a + b) / 2.0;
                if kept(piece.point_at(m)) == was {
                    a = m;
                } else {
                    b = m;
                }
            }
            (a + b) / 2.0
        };
        let mut was = kept(piece.point_at(0.0));
        let mut from = 0.0;
        let mut push = |a: f64, b: f64, open: &mut bool| {
            if b - a > 1e-9 {
                let stretch = piece.stretch(a, b);
                match chains.last_mut() {
                    Some(chain) if *open => chain.push(stretch),
                    _ => chains.push(vec![stretch]),
                }
                *open = true;
            }
        };
        for k in 1..=n {
            let now = kept(piece.point_at(at(k)));
            if now != was {
                let t = change(at(k - 1), at(k), was);
                if was {
                    push(from, t, &mut open);
                    open = false;
                } else {
                    from = t;
                }
                was = now;
                whole = false;
            }
            whole &= now;
        }
        if was {
            push(from, 1.0, &mut open);
        } else {
            open = false;
            whole = false;
        }
    }
    if whole && starts_kept {
        return None;
    }
    // A chain across the path's start was found in two halves.
    if starts_kept
        && open
        && chains.len() > 1
        && let Some(mut last) = chains.pop()
        && let Some(first) = chains.first_mut()
    {
        last.append(first);
        *first = last;
    }
    Some(chains)
}

/// Cuts what the previous cutter left: the stretches of the small cutter's
/// offset loops that reach past what that one cleared, innermost first. Each
/// starts where the small cutter lies wholly in cleared space, so it is fed
/// straight down there (decision 0048).
#[allow(clippy::too_many_arguments)]
fn rest_op(
    number: u32,
    cutter: &Tool,
    previous: f64,
    rebuilt_body: &cndt_kernel::Body,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    face: u32,
    depth: f64,
    raw_top: Option<f64>,
) -> Result<Operation, CamError> {
    let bad = |reason: &str| CamError::Contour(reason.to_owned());
    let (r, big) = (cutter.diameter / 2.0, previous / 2.0);
    let core = inner_loop(kernel, rebuilt_body, setup, face, big)
        .ok_or_else(|| bad("rest machining needs the previous cutter's path to be one loop"))?;
    if inner_loop(kernel, rebuilt_body, setup, face, r).is_none() {
        return Err(bad("the rest cutter does not fit the pocket"));
    }
    let limit = big - r + REST_TOLERANCE;
    let mut offsets = Vec::new();
    let mut offset = r;
    while offset < big - REST_TOLERANCE && offsets.len() <= 500 {
        offsets.push(offset);
        offset += cutter.diameter * POCKET_STEPOVER;
    }
    let mut chains = Vec::new();
    for offset in offsets.into_iter().rev() {
        // An offset that splits the outline gives no loop: the ones nearer
        // the wall still follow it.
        let Some(path) = inner_loop(kernel, rebuilt_body, setup, face, offset) else {
            continue;
        };
        chains.extend(rest_chains(&path, &core, limit).ok_or_else(|| {
            bad("the previous cutter cleared nothing beside one of the loops: pocket it instead")
        })?);
    }
    if chains.is_empty() {
        return Err(bad("the previous cutter leaves nothing this one can reach"));
    }
    let samples: Vec<Point3> = chains
        .iter()
        .flatten()
        .map(|piece| piece.point_at(0.5))
        .collect();
    floor_open(kernel, rebuilt_body, setup, &samples, depth)?;
    // A narrow spot is cut full width, so take a slot's depth per pass.
    let passes = ((depth / (cutter.diameter * POCKET_DEPTH_PER_PASS / 2.0)).ceil() as usize).max(1);
    let top = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let ramp_feed = cutter.feed / 2.0;
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for chain in &chains {
        let Some(start) = chain.first().map(|p| p.point_at(0.0)) else {
            continue;
        };
        let at = |z: f64| Point3::new(round3(start.x), round3(start.y), round3(z));
        steps.push(Step::Move(Move::Rapid { to: at(safe) }));
        steps.push(Step::Move(Move::Rapid { to: at(top + 0.5) }));
        for k in 1..=passes {
            let z = round3(-depth * k as f64 / passes as f64);
            if k > 1 {
                steps.push(Step::Move(Move::Rapid { to: at(top + 0.5) }));
            }
            steps.push(Step::Move(Move::Linear {
                to: at(z),
                feed: ramp_feed,
            }));
            for piece in chain {
                steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
            }
            let end = chain.last().map_or(start, |p| p.point_at(1.0));
            steps.push(Step::Move(Move::Rapid {
                to: Point3::new(round3(end.x), round3(end.y), safe),
            }));
        }
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Rest pocket {} mm deep", round3(depth)),
        steps,
    })
}

fn pocket(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    floor: &str,
    options: PocketOptions,
) -> Result<Operation, CamError> {
    let PocketOptions {
        tool,
        finish,
        raw_top,
        after,
        trochoidal,
        adaptive,
        compensation,
        approach,
    } = options;
    let bad = |reason: String| CamError::Contour(reason);
    if !(finish.is_finite() && finish >= 0.0) {
        return Err(bad(format!(
            "the finishing allowance must be zero or more, not {finish}"
        )));
    }
    if compensation && finish < COMPENSATION_LEAD {
        return Err(bad(format!(
            "cutter compensation works on the finishing lap: set a finishing allowance of at \
             least {COMPENSATION_LEAD} mm"
        )));
    }
    let lead_size = approach.size()?;
    if finish <= 0.0 && (!approach.lead.is_line() || lead_size.is_some()) {
        return Err(bad(String::from(
            "a pocket's leads are on its finishing lap: set a finishing allowance",
        )));
    }
    if !approach.is_default() && (trochoidal.is_some() || adaptive.is_some() || after.is_some()) {
        return Err(bad(String::from(
            "trochoidal, adaptive and rest pockets choose their own leads and entry",
        )));
    }
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let index = unique_face(rebuilt, floor)?;
    let (point, normal) = kernel
        .face_plane(body, index)
        .map_err(|e| bad(e.to_string()))?;
    if (normal[2] - setup.facing()).abs() > 1e-9 {
        return Err(bad(String::from(
            "the pocket's floor does not face the spindle in this setup",
        )));
    }
    let depth = -setup.program_point(point).z;
    if depth.is_nan() || depth <= 1e-6 {
        return Err(bad(String::from("the pocket's floor is not below Z0")));
    }
    no_island(kernel, body, setup, index, depth)?;
    if adaptive.is_some() && (trochoidal.is_some() || after.is_some()) {
        return Err(bad(String::from(
            "a pocket is adaptive, trochoidal or rest machining, one of them",
        )));
    }
    if let Some(step) = trochoidal {
        if finish > 0.0 || after.is_some() {
            return Err(bad(String::from(
                "trochoidal slotting takes no finishing allowance and no rest machining",
            )));
        }
        let Some((a, b, width)) = slot_centreline(kernel, body, setup, index) else {
            return Err(bad(String::from(
                "trochoidal slotting needs a slot: two straight sides with round ends",
            )));
        };
        let fits = |t: &Tool| {
            t.kind == ToolKind::EndMill
                && t.diameter >= width / 2.0 - 1e-9
                && t.diameter <= width - TROCHOID_CLEARANCE
        };
        let chosen = match tool {
            Some(n) => library.tools.get(&n).filter(|t| fits(t)).map(|t| (n, t)),
            None => library
                .tools
                .iter()
                .filter(|(_, t)| fits(t))
                .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
                .map(|(n, t)| (*n, t)),
        };
        let Some((number, cutter)) = chosen else {
            return Err(bad(format!(
                "trochoidal slotting a {width} mm slot needs an end mill from {} to {} mm",
                round3(width / 2.0),
                round3(width - TROCHOID_CLEARANCE)
            )));
        };
        let step = step.unwrap_or(cutter.diameter * TROCHOID_STEP);
        if !(step.is_finite() && step >= 0.05 && step <= cutter.diameter * 0.25) {
            return Err(bad(format!(
                "the step must be from 0.05 to {} mm (a quarter of the cutter), not {step}",
                round3(cutter.diameter * 0.25)
            )));
        }
        let mid = Point3::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, 0.0);
        floor_open(kernel, body, setup, &[a, b, mid], depth)?;
        return Ok(trochoid_op(
            number, cutter, setup, a, b, width, step, depth, raw_top,
        ));
    }
    // A slot exactly as wide as an end mill: cut along its centreline in
    // one width (decision 0031), unless a finishing allowance asks for a
    // separate lap.
    if after.is_none()
        && adaptive.is_none()
        && finish <= 0.0
        && let Some((a, b, width)) = slot_centreline(kernel, body, setup, index)
    {
        let matches = |t: &Tool| t.kind == ToolKind::EndMill && (t.diameter - width).abs() < 0.01;
        let chosen = match tool {
            Some(n) => library.tools.get(&n).filter(|t| matches(t)).map(|t| (n, t)),
            None => library
                .tools
                .iter()
                .filter(|(_, t)| matches(t))
                .min_by_key(|(n, _)| **n)
                .map(|(n, t)| (*n, t)),
        };
        if let Some((number, cutter)) = chosen {
            if !approach.is_default() || compensation {
                return Err(bad(String::from(
                    "a slot as wide as the cutter has no leads or entry to choose",
                )));
            }
            let mid = Point3::new((a.x + b.x) / 2.0, (a.y + b.y) / 2.0, 0.0);
            floor_open(kernel, body, setup, &[a, b, mid], depth)?;
            return Ok(slot_op(number, cutter, setup, a, b, depth, raw_top));
        }
    }
    // The tightest corner the cutter must fit into.
    let outline = kernel
        .face_outline(body, index, 0.0)
        .map_err(|e| bad(e.to_string()))?;
    let tightest = outline
        .iter()
        .filter_map(|s| match s {
            cndt_kernel::OutlineSegment::Arc { start, center, .. } => {
                Some((start.x - center.x).hypot(start.y - center.y))
            }
            cndt_kernel::OutlineSegment::Line { .. } => None,
        })
        .fold(f64::INFINITY, f64::min);
    let fits = |t: &Tool| {
        after.is_none_or(|previous| t.diameter < previous - 0.01)
            && t.diameter / 2.0 <= tightest + 1e-9
            && inner_loop(kernel, body, setup, index, t.diameter / 2.0 + finish).is_some()
    };
    let (number, cutter) = match tool {
        Some(n) => {
            let t = library
                .tools
                .get(&n)
                .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?;
            if let Some(previous) = after
                && t.diameter >= previous - 0.01
            {
                return Err(bad(format!(
                    "rest machining needs a cutter smaller than the {previous} mm one before it"
                )));
            }
            if !fits(t) {
                return Err(bad(format!(
                    "tool {n} ({} mm) does not fit the pocket",
                    t.diameter
                )));
            }
            (n, t)
        }
        None => library
            .tools
            .iter()
            .filter(|(_, t)| t.kind == ToolKind::EndMill && fits(t))
            .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| {
                CamError::NoTool(String::from("end mill small enough for the pocket"))
            })?,
    };
    if let Some(previous) = after {
        if finish > 0.0 {
            return Err(bad(String::from(
                "a rest pocket takes no finishing allowance",
            )));
        }
        return rest_op(
            number, cutter, previous, body, kernel, setup, index, depth, raw_top,
        );
    }
    if let Some(engagement) = adaptive {
        if finish > 0.0 {
            return Err(bad(String::from(
                "adaptive clearing takes no finishing allowance yet",
            )));
        }
        let engagement = engagement.unwrap_or(cutter.diameter * ADAPTIVE_STEP);
        let most = cutter.diameter * ADAPTIVE_STEP_MOST;
        if !(engagement.is_finite() && engagement >= 0.1 && engagement <= most) {
            return Err(bad(format!(
                "the width adaptive clearing takes must be from 0.1 to {} mm, not {engagement}",
                round3(most)
            )));
        }
        return adaptive_op(
            number, cutter, body, kernel, setup, index, engagement, depth, raw_top,
        );
    }
    let r = cutter.diameter / 2.0;
    // Loops from the wall (less the finishing allowance) inwards, then cut
    // from the middle outwards.
    let wall = if finish > 0.0 {
        Some(
            inner_loop(kernel, body, setup, index, r)
                .ok_or_else(|| bad(String::from("the finishing lap cannot be made")))?,
        )
    } else {
        None
    };
    let mut loops = Vec::new();
    let mut offset = r + finish;
    while let Some(path) = inner_loop(kernel, body, setup, index, offset) {
        loops.push(path);
        offset += cutter.diameter * POCKET_STEPOVER;
        if loops.len() > 500 {
            break;
        }
    }
    loops.reverse();
    // The floor must be open to the spindle along the cutter's path.
    let samples: Vec<Point3> = loops
        .iter()
        .flatten()
        .map(|piece| match *piece {
            Piece::Line { start, .. } | Piece::Arc { start, .. } => start,
        })
        .collect();
    floor_open(kernel, body, setup, &samples, depth)?;
    let passes = ((depth / (cutter.diameter * POCKET_DEPTH_PER_PASS)).ceil() as usize).max(1);
    let levels: Vec<f64> = (1..=passes)
        .map(|k| round3(-depth * k as f64 / passes as f64))
        .collect();
    let safe = round3(setup.safe_z);
    let start = |path: &[Piece]| {
        path.first()
            .map_or(Point3::new(0.0, 0.0, 0.0), |p| match *p {
                Piece::Line { start, .. } | Piece::Arc { start, .. } => start,
            })
    };
    let innermost = loops.first().cloned().unwrap_or_default();
    let entry = start(&innermost);
    let lap: f64 = innermost.iter().map(piece_length).sum();
    let helix = if approach.entry == EntryStyle::Helix {
        Some(pocket_helix(
            kernel, body, setup, index, &innermost, r, finish,
        )?)
    } else {
        None
    };
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
        Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, safe),
        }),
    ];
    let ramp_feed = cutter.feed / 2.0;
    // From the face, or from above the raw stock when nothing has faced it.
    let mut above = raw_top.unwrap_or(0.0).max(0.0);
    let safe = round3(safe.max(above + setup.clearance));
    if let Some(Step::Move(Move::Rapid { to })) = steps.last_mut() {
        to.z = safe;
    }
    for z in levels {
        // Down to just above the last level (already cleared), then ramp.
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, round3(above + 0.5)),
        }));
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(entry.x, entry.y, round3(above)),
            feed: ramp_feed,
        }));
        let drop = above - z;
        let per_lap = lap * RAMP_DEGREES.to_radians().tan();
        if let Some(center) = helix {
            steps.extend(lead::helix(
                entry,
                center,
                round3(above),
                z,
                RAMP_DEGREES,
                ramp_feed,
            ));
        } else if approach.entry == EntryStyle::Plunge {
            steps.push(Step::Move(Move::Linear {
                to: Point3::new(entry.x, entry.y, z),
                feed: ramp_feed / 2.0,
            }));
        } else if per_lap > 1e-6 {
            let laps = (drop / per_lap).ceil().max(1.0) as usize;
            let total = lap * laps as f64;
            let mut travelled = 0.0;
            for _ in 0..laps {
                for piece in &innermost {
                    travelled += piece_length(piece);
                    let h = above - drop * (travelled / total).min(1.0);
                    steps.push(Step::Move(piece_move(piece, h, ramp_feed)));
                }
            }
        } else {
            // A loop too short to ramp along: feed straight down slowly.
            steps.push(Step::Move(Move::Linear {
                to: Point3::new(entry.x, entry.y, z),
                feed: ramp_feed / 2.0,
            }));
        }
        // One flat lap to clear the ramp, then each loop outwards.
        for (k, path) in loops.iter().enumerate() {
            if k > 0 {
                let s = start(path);
                steps.push(Step::Move(Move::Linear {
                    to: Point3::new(round3(s.x), round3(s.y), z),
                    feed: cutter.feed,
                }));
            }
            for piece in path {
                steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
            }
        }
        // Back to the middle for the next level.
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, round3(z + 0.5)),
        }));
        above = z;
    }
    // The finishing lap: from the middle, out to the wall at full depth and
    // once round it, climbing, then back off the wall to the middle.
    if let Some(wall) = wall {
        let bottom = round3(-depth);
        let s = start(&wall);
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(entry.x, entry.y, bottom),
            feed: ramp_feed,
        }));
        // Leads start and end inside the wall path, where roughing has
        // already cleared.
        let leads = match wall.first() {
            Some(first) if compensation || !approach.lead.is_line() || lead_size.is_some() => {
                let t = tangent_at_start(first);
                let (radius, length) = match approach.lead {
                    LeadStyle::Line => (None, lead_size.unwrap_or(finish)),
                    LeadStyle::Arc => (Some(lead_size.unwrap_or(r / 2.0)), finish),
                };
                let lead_in = lead::lead_in(s, t, radius, length);
                let lead_out = lead::lead_out(s, t, radius, length);
                let mut both = lead_in.clone();
                both.extend(lead_out.iter().copied());
                if lead::gouges(&both, &wall, false) {
                    return Err(bad(String::from(
                        "the lead-in or lead-out would cut into the wall; use a smaller lead",
                    )));
                }
                Some((lead_in, lead_out))
            }
            _ => None,
        };
        let at = |p: Point3| Point3::new(round3(p.x), round3(p.y), bottom);
        let from = leads
            .as_ref()
            .and_then(|(i, _)| i.first())
            .map_or(s, lead::start_of);
        steps.push(Step::Move(Move::Linear {
            to: at(from),
            feed: cutter.feed,
        }));
        if let Some((lead_in, _)) = &leads {
            if compensation {
                steps.push(compensation_on(number));
            }
            for piece in lead_in {
                steps.push(Step::Move(piece_move(piece, bottom, cutter.feed)));
            }
        }
        for piece in &wall {
            steps.push(Step::Move(piece_move(piece, bottom, cutter.feed)));
        }
        if let Some((_, lead_out)) = &leads {
            for (k, piece) in lead_out.iter().enumerate() {
                if compensation && k + 1 == lead_out.len() {
                    steps.push(Step::Event(Event::CompensationOff));
                }
                steps.push(Step::Move(piece_move(piece, bottom, cutter.feed)));
            }
        }
        steps.push(Step::Move(Move::Linear {
            to: Point3::new(entry.x, entry.y, bottom),
            feed: cutter.feed,
        }));
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(entry.x, entry.y, round3(bottom + 0.5)),
        }));
    }
    steps.push(Step::Move(Move::Rapid {
        to: Point3::new(entry.x, entry.y, safe),
    }));
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: if finish > 0.0 {
            format!(
                "Pocket {} mm deep, {} mm finish",
                round3(depth),
                round3(finish)
            )
        } else {
            format!("Pocket {} mm deep", round3(depth))
        },
        steps,
    })
}

/// Default spacing of surfacing passes, as a fraction of the cutter, and the
/// widest allowed.
const SURFACE_STEPOVER: f64 = 0.1;
const SURFACE_STEPOVER_MOST: f64 = 0.25;
/// The most a surfacing level takes, as a fraction of the cutter.
const SURFACE_DEPTH_PER_PASS: f64 = 0.25;
/// The spacing of the part's sampled heights, in millimetres, and the most
/// samples.
const SURFACE_SAMPLE: f64 = 0.1;
const SURFACE_SAMPLES_MOST: usize = 1_500_000;

/// Default spacing of roughing passes and the widest allowed, as fractions
/// of the cutter; the default and largest level; the material left on the
/// part; and how steeply a pass ramps into a level.
const ROUGH_STEPOVER: f64 = 0.4;
const ROUGH_STEPOVER_MOST: f64 = 0.75;
const ROUGH_DEPTH_PER_PASS: f64 = 0.5;
const ROUGH_ALLOWANCE: f64 = 0.5;
const ROUGH_RAMP_DEGREES: f64 = 5.0;
/// The shortest stretch roughing ramps into; shorter ones are left.
const ROUGH_SHORTEST: f64 = 0.5;

/// What a roughing operation adds to surfacing's choices.
struct Rough {
    stepdown: Option<f64>,
    allowance: Option<f64>,
}

/// The moves of a ramp from `above` down onto the start of `run`, going to
/// and fro along it, as the legs between its turns.
fn ramp_legs(run: &[[f64; 2]], above: f64) -> Vec<Vec<[f64; 2]>> {
    let slope = ROUGH_RAMP_DEGREES.to_radians().tan();
    let mut legs: Vec<Vec<[f64; 2]>> = Vec::new();
    let Some(&[x, z]) = run.first() else {
        return legs;
    };
    let mut height = above + 0.2;
    let mut last = [x, z.max(height)];
    let mut forward = true;
    let mut i = 0_usize;
    let mut leg = vec![last];
    // Back at the start with the ramp below the run there: done.
    while run.len() > 1 && !(i == 0 && height <= z) {
        if forward && i + 1 == run.len() || !forward && i == 0 {
            forward = !forward;
            legs.push(std::mem::replace(&mut leg, vec![last]));
        }
        i = if forward { i + 1 } else { i - 1 };
        let Some(&[x, z]) = run.get(i) else { break };
        height -= (x - last[0]).abs() * slope;
        last = [x, z.max(height)];
        leg.push(last);
    }
    legs.push(leg);
    legs
}

/// [`surface::simplify`] for a stretch running either way along X.
fn simplified(run: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let forward = run
        .first()
        .zip(run.last())
        .is_none_or(|(a, b)| a[0] <= b[0]);
    if forward {
        surface::simplify(run)
    } else {
        let mut ordered = run.to_vec();
        ordered.reverse();
        let mut kept = surface::simplify(&ordered);
        kept.reverse();
        kept
    }
}

/// The part's heights as a setup sees them, on a grid over its box and past
/// it by the cutter's reach.
struct Sampled {
    field: surface::Field,
    /// The first grid point.
    origin: [f64; 2],
    step: [f64; 2],
    /// The lowest and highest heights of the part.
    floor: f64,
    high: f64,
    /// Whether the part lies under each grid point.
    part: Vec<bool>,
}

fn sample_part(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    r: f64,
    allowance: f64,
) -> Result<Sampled, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    // The part's box as the program sees it.
    let bounds = kernel
        .properties(body)
        .map_err(|e| bad(e.to_string()))?
        .bounds;
    let (lo, hi) = (bounds.min, bounds.max);
    let corners = [
        setup.program_point(Point3::new(lo.x, lo.y, lo.z)),
        setup.program_point(Point3::new(hi.x, hi.y, hi.z)),
        setup.program_point(Point3::new(lo.x, hi.y, lo.z)),
        setup.program_point(Point3::new(hi.x, lo.y, hi.z)),
    ];
    let span = |f: fn(&Point3) -> f64| {
        corners
            .iter()
            .map(f)
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)))
    };
    let ((x0, x1), (y0, y1)) = (span(|p| p.x), span(|p| p.y));
    let spacing = SURFACE_SAMPLE.min(r / 20.0);
    let count = |width: f64| (width / spacing).ceil() as usize + 1;
    let thin = count(x1 - x0) < 2 || count(y1 - y0) < 2;
    // Past the box by the cutter's reach and a little, the part's sides too.
    let past = r + allowance + 3.0 * spacing;
    let inner = ((x0, x1), (y0, y1));
    let ((x0, x1), (y0, y1)) = ((x0 - past, x1 + past), (y0 - past, y1 + past));
    let (nx, ny) = (count(x1 - x0), count(y1 - y0));
    if thin || nx.saturating_mul(ny) > SURFACE_SAMPLES_MOST {
        return Err(bad(String::from(
            "the part is too large or too thin to surface with this cutter",
        )));
    }
    let step = [(x1 - x0) / (nx - 1) as f64, (y1 - y0) / (ny - 1) as f64];
    let at_x = |i: usize| x0 + step[0] * i as f64;
    let at_y = |j: usize| y0 + step[1] * j as f64;
    // Sample just inside the box, where its walls still count.
    let inward = |v: f64, lo: f64, hi: f64| v.clamp(lo + 1e-4, hi - 1e-4);
    let points: Vec<[f64; 2]> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| {
            let p = setup.model_point(Point3::new(
                inward(at_x(i), x0, x1),
                inward(at_y(j), y0, y1),
                0.0,
            ));
            [p.x, p.y]
        })
        .collect();
    let over: Vec<bool> = (0..ny)
        .flat_map(|j| (0..nx).map(move |i| (i, j)))
        .map(|(i, j)| {
            let ((a, b), (c, d)) = inner;
            let (x, y) = (at_x(i), at_y(j));
            x >= a - 1e-9 && x <= b + 1e-9 && y >= c - 1e-9 && y <= d + 1e-9
        })
        .collect();
    // Asking the kernel is the slow part: only where the part can be.
    let asked: Vec<[f64; 2]> = points
        .iter()
        .zip(&over)
        .filter_map(|(p, &over)| over.then_some(*p))
        .collect();
    let mut hits = kernel
        .heights(body, &asked, setup.facing() > 0.0)
        .map_err(|e| bad(e.to_string()))?
        .into_iter();
    let heights: Vec<Option<f64>> = points
        .iter()
        .zip(&over)
        .map(|([x, y], &over)| {
            let hit = if over { hits.next().flatten() } else { None };
            hit.map(|z| setup.program_point(Point3::new(*x, *y, z)).z)
        })
        .collect();
    let (floor, high) = heights
        .iter()
        .flatten()
        .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
    if high < floor {
        return Err(bad(String::from("the part cannot be seen from this side")));
    }
    let field = surface::Field {
        nx,
        ny,
        step,
        z: heights.iter().map(|h| h.unwrap_or(floor)).collect(),
    };
    Ok(Sampled {
        field,
        origin: [x0, y0],
        step,
        floor,
        high,
        part: heights.iter().map(Option::is_some).collect(),
    })
}

/// The ball end mill an operation names, or the library's largest or, for
/// pencil passes, its smallest.
fn ball_mill(
    library: &ToolLibrary,
    tool: Option<u32>,
    smallest: bool,
) -> Result<(u32, &Tool), CamError> {
    let ball = |t: &Tool| t.kind == ToolKind::BallMill;
    match tool {
        Some(n) => library
            .tools
            .get(&n)
            .filter(|t| ball(t))
            .map(|t| (n, t))
            .ok_or_else(|| CamError::Contour(format!("tool {n} is not a ball end mill"))),
        None => library
            .tools
            .iter()
            .filter(|(_, t)| ball(t))
            .max_by(|a, b| {
                let size = a.1.diameter.total_cmp(&b.1.diameter);
                let size = if smallest { size.reverse() } else { size };
                size.then(b.0.cmp(a.0))
            })
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| CamError::NoTool(String::from("ball end mill"))),
    }
}

/// Whether 3D roughing or surfacing is already in the program.
fn cleared_in_3d(operations: &[Operation]) -> bool {
    operations
        .iter()
        .any(|o| o.name.starts_with("Rough ") || o.name.starts_with("Surface "))
}

/// Level lines (`stepdown` given) or inside corners (none) with a ball end
/// mill, over a part an earlier operation has cleared (decision 0054).
#[allow(clippy::too_many_arguments)]
fn trace_op(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    tool: Option<u32>,
    stepdown: Option<Option<f64>>,
    raw_top: Option<f64>,
    cleared: bool,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let name = if stepdown.is_some() {
        "waterline"
    } else {
        "pencil passes"
    };
    if !cleared {
        return Err(bad(format!(
            "{name} need the stock cleared first: put 3D roughing or surfacing before them"
        )));
    }
    let (number, cutter) = ball_mill(library, tool, stepdown.is_none())?;
    let r = cutter.diameter / 2.0;
    let level_step = match stepdown {
        Some(given) => {
            let most = cutter.diameter * SURFACE_STEPOVER_MOST;
            let v = given.unwrap_or(cutter.diameter * SURFACE_STEPOVER);
            if !(v.is_finite() && v >= 0.05 && v <= most) {
                return Err(bad(format!(
                    "the depth between levels must be from 0.05 to {} mm, not {v}",
                    round3(most)
                )));
            }
            Some(v)
        }
        None => None,
    };
    let Sampled {
        field,
        origin,
        floor,
        high,
        part,
        ..
    } = sample_part(rebuilt, kernel, setup, r, 0.0)?;
    let (footprint, tops) = (field.footprint(r), field.tops(r));
    let drops: Vec<f64> = (0..field.ny)
        .flat_map(|j| (0..field.nx).map(move |i| (i, j)))
        .map(|(i, j)| field.drop(i, j, &footprint, tops.at(i, j)))
        .collect();
    let up = |v: f64| (v * 1000.0 - 1e-6).ceil() / 1000.0;
    let top = raw_top.unwrap_or(0.0).max(high).max(0.0);
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let paths: Vec<Vec<[f64; 3]>> = if let Some(step) = level_step {
        let count = ((high - floor) / step).ceil() as usize;
        let mut paths = Vec::new();
        let mut moves = 0_usize;
        for k in 1..=count {
            // The last level is a hair above the lowest floor, so the walls
            // standing on it are traced to their foot.
            let level = (high - step * k as f64).max(floor + 0.001);
            for line in field.waterline(&drops, level, r) {
                moves += line.len();
                paths.push(line.iter().map(|p| [p[0], p[1], level]).collect());
            }
            if moves > 200_000 {
                return Err(bad(String::from(
                    "this would take over 200000 moves: use a larger depth between levels",
                )));
            }
        }
        paths
    } else {
        field.pencil(&drops, &part, r)
    };
    if paths.is_empty() {
        return Err(bad(format!("there is nothing for {name} to follow")));
    }
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for path in paths {
        let at = |p: &[f64; 3], z: f64| {
            Point3::new(round3(origin[0] + p[0]), round3(origin[1] + p[1]), z)
        };
        let Some(first) = path.first() else { continue };
        steps.push(Step::Move(Move::Rapid {
            to: at(first, safe),
        }));
        steps.push(Step::Move(Move::Rapid {
            to: at(first, round3(top + 0.5)),
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(first, up(first[2])),
            feed: cutter.feed / 2.0,
        }));
        for p in path.iter().skip(1) {
            steps.push(Step::Move(Move::Linear {
                to: at(p, up(p[2])),
                feed: cutter.feed,
            }));
        }
        if let Some(last) = path.last() {
            steps.push(Step::Move(Move::Rapid { to: at(last, safe) }));
        }
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: match level_step {
            Some(v) => format!("Waterline {} mm levels", round3(v)),
            None => String::from("Pencil passes"),
        },
        steps,
    })
}

/// Parallel passes along X over the part's box, level by level, so that no
/// pass takes more than a level from the stock above the part: with a ball
/// end mill onto the surface (decision 0052), or, roughing, with a flat end
/// mill that leaves material on it (decision 0053).
#[allow(clippy::too_many_arguments)]
fn surface_op(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    tool: Option<u32>,
    stepover: Option<f64>,
    raw_top: Option<f64>,
    rough: Option<Rough>,
    shape: Option<Shape<'_>>,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let (kind, wanted) = if rough.is_some() {
        (ToolKind::EndMill, "end mill")
    } else {
        (ToolKind::BallMill, "ball end mill")
    };
    let ball = |t: &Tool| t.kind == kind;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .filter(|t| ball(t))
            .map(|t| (n, t))
            .ok_or_else(|| bad(format!("tool {n} is not a {wanted}")))?,
        None => library
            .tools
            .iter()
            .filter(|(_, t)| ball(t))
            .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
            .map(|(n, t)| (*n, t))
            .ok_or_else(|| CamError::NoTool(format!("{wanted}: add one to the tools")))?,
    };
    let r = cutter.diameter / 2.0;
    let (usual, widest) = if rough.is_some() {
        (ROUGH_STEPOVER, ROUGH_STEPOVER_MOST)
    } else {
        (SURFACE_STEPOVER, SURFACE_STEPOVER_MOST)
    };
    let stepover = stepover.unwrap_or(cutter.diameter * usual);
    let most = cutter.diameter * widest;
    if !(stepover.is_finite() && stepover >= 0.05 && stepover <= most) {
        return Err(bad(format!(
            "the stepover must be from 0.05 to {} mm, not {stepover}",
            round3(most)
        )));
    }
    let allowance = rough
        .as_ref()
        .map_or(0.0, |x| x.allowance.unwrap_or(ROUGH_ALLOWANCE));
    if !(allowance.is_finite() && (0.0..=r).contains(&allowance)) {
        return Err(bad(format!(
            "the material left must be from 0 to {} mm, not {allowance}",
            round3(r)
        )));
    }
    let level_most = cutter.diameter
        * if rough.is_some() {
            ROUGH_DEPTH_PER_PASS
        } else {
            SURFACE_DEPTH_PER_PASS
        };
    let stepdown = rough
        .as_ref()
        .and_then(|x| x.stepdown)
        .unwrap_or(level_most);
    if !(stepdown.is_finite() && stepdown >= 0.05 && stepdown <= cutter.diameter) {
        return Err(bad(format!(
            "the depth of a level must be from 0.05 to {} mm, not {stepdown}",
            round3(cutter.diameter)
        )));
    }
    // Far enough past the part's box for the cutter to reach down its sides.
    let Sampled {
        field,
        origin: [x0, y0],
        step,
        high,
        ..
    } = sample_part(rebuilt, kernel, setup, r, allowance)?;
    let (nx, ny) = (field.nx, field.ny);
    let at_x = |i: usize| x0 + step[0] * i as f64;
    let at_y = |j: usize| y0 + step[1] * j as f64;
    if let Some(shape) = shape {
        let spacing = step[0].min(step[1]);
        let paths = match shape {
            Shape::Spiral => patterns::spiral(&field, stepover),
            Shape::Radial => patterns::radial(&field, stepover),
            Shape::Scallop => patterns::scallop(&field, stepover, r),
            Shape::Morph { sketch, document } => {
                let [a, b] = morph_curves(document, rebuilt, setup, sketch, spacing)?;
                let from_origin = |p: Vec<[f64; 2]>| {
                    p.into_iter()
                        .map(|p| [p[0] - x0, p[1] - y0])
                        .collect::<Vec<_>>()
                };
                patterns::morph(&field, &from_origin(a), &from_origin(b), stepover)
            }
        }
        .map_err(bad)?;
        let name = match shape {
            Shape::Spiral => "Spiral",
            Shape::Radial => "Radial",
            Shape::Scallop => "Scallop",
            Shape::Morph { .. } => "Morph",
        };
        return surface_paths(
            number,
            cutter,
            setup,
            &field,
            [x0, y0],
            &paths,
            raw_top.unwrap_or(0.0).max(high).max(0.0),
            stepdown,
        )
        .map(|steps| Operation {
            name: format!("{name} {} mm stepover", round3(stepover)),
            steps,
        });
    }
    // A flat end rests on whatever is highest under it; roughing keeps it
    // the allowance away, to the side and below.
    let footprint = if rough.is_some() {
        field.disc(r + allowance)
    } else {
        field.footprint(r)
    };
    let tops = field.tops(r + allowance);
    let stride = ((stepover / step[1]).floor() as usize).max(1);
    let mut rows: Vec<usize> = (0..ny).step_by(stride).collect();
    if rows.last() != Some(&(ny - 1)) {
        rows.push(ny - 1);
    }
    // Rounded up, never down into the part.
    let up = |v: f64| (v * 1000.0 - 1e-6).ceil() / 1000.0;
    let drops: Vec<Vec<f64>> = rows
        .iter()
        .map(|&j| {
            (0..nx)
                .map(|i| up(field.drop(i, j, &footprint, tops.at(i, j)) + allowance))
                .collect()
        })
        .collect();
    let lowest = drops.iter().flatten().copied().fold(f64::MAX, f64::min);
    let top = raw_top.unwrap_or(0.0).max(high).max(0.0);
    let passes = ((top - lowest) / stepdown).ceil().max(1.0) as usize;
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let ramp_feed = cutter.feed / 2.0;
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    let mut above = top;
    let mut moves = 0_usize;
    for k in 1..=passes {
        let level = top - (top - lowest) * k as f64 / passes as f64;
        for (n, (&j, drop)) in rows.iter().zip(&drops).enumerate() {
            let y = round3(at_y(j));
            // The stretches with something left after the level above.
            let mut runs: Vec<Vec<[f64; 2]>> = Vec::new();
            let mut open = false;
            for (i, &d) in drop.iter().enumerate() {
                if d < above - 1e-6 {
                    let p = [at_x(i), d.max(up(level))];
                    match runs.last_mut() {
                        Some(run) if open => run.push(p),
                        _ => runs.push(vec![p]),
                    }
                    open = true;
                } else {
                    open = false;
                }
            }
            // Back and forth.
            if n % 2 == 1 {
                runs.reverse();
                runs.iter_mut().for_each(|run| run.reverse());
            }
            for run in runs {
                if rough.is_some()
                    && run
                        .first()
                        .zip(run.last())
                        .is_none_or(|(a, b)| (b[0] - a[0]).abs() < ROUGH_SHORTEST)
                {
                    continue;
                }
                let kept = simplified(&run);
                let Some(&[x, z]) = kept.first() else {
                    continue;
                };
                let at = |x: f64, z: f64| Point3::new(round3(x), y, z);
                let cut = |x: f64, z: f64, feed: f64| {
                    Step::Move(Move::Linear {
                        to: at(x, up(z)),
                        feed,
                    })
                };
                steps.push(Step::Move(Move::Rapid { to: at(x, safe) }));
                steps.push(Step::Move(Move::Rapid {
                    to: at(x, round3(top + 0.5)),
                }));
                if rough.is_some() {
                    // A flat end mill is not plunged: it ramps in.
                    let legs = ramp_legs(&run, above);
                    let start = legs.first().and_then(|l| l.first());
                    if let Some(&[x, z]) = start {
                        steps.push(cut(x, z, ramp_feed));
                    }
                    for leg in &legs {
                        for &[x, z] in simplified(leg).iter().skip(1) {
                            steps.push(cut(x, z, ramp_feed));
                            moves += 1;
                        }
                    }
                    steps.push(cut(x, z, ramp_feed));
                } else {
                    steps.push(cut(x, z, ramp_feed));
                }
                for &[x, z] in kept.iter().skip(1) {
                    steps.push(cut(x, z, cutter.feed));
                }
                moves += kept.len();
                if let Some(&[x, _]) = kept.last() {
                    steps.push(Step::Move(Move::Rapid { to: at(x, safe) }));
                }
            }
        }
        above = level;
        if moves > 200_000 {
            return Err(bad(String::from(
                "surfacing this would take over 200000 moves: use a larger stepover or cutter",
            )));
        }
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: if rough.is_some() {
            format!(
                "Rough {} mm levels, {} mm left",
                round3(stepdown),
                round3(allowance)
            )
        } else {
            format!("Surface {} mm stepover", round3(stepover))
        },
        steps,
    })
}

/// A finishing pattern other than parallel passes.
#[derive(Clone, Copy)]
enum Shape<'a> {
    Spiral,
    Radial,
    Scallop,
    Morph {
        sketch: Option<u32>,
        document: &'a Document,
    },
}

impl<'a> Shape<'a> {
    fn of(pattern: SurfacePattern, curves: Option<u32>, document: &'a Document) -> Option<Self> {
        match pattern {
            SurfacePattern::Parallel => None,
            SurfacePattern::Spiral => Some(Self::Spiral),
            SurfacePattern::Radial => Some(Self::Radial),
            SurfacePattern::Scallop => Some(Self::Scallop),
            SurfacePattern::Morph => Some(Self::Morph {
                sketch: curves,
                document,
            }),
        }
    }
}

/// Cuts along `paths` in levels, the ball dropped onto the part at every
/// point (decision 0070). `origin` is the grid's first point.
#[allow(clippy::too_many_arguments)]
fn surface_paths(
    number: u32,
    cutter: &Tool,
    setup: &Setup,
    field: &surface::Field,
    [x0, y0]: [f64; 2],
    paths: &[patterns::Path],
    top: f64,
    stepdown: f64,
) -> Result<Vec<Step>, CamError> {
    let r = cutter.diameter / 2.0;
    let too_many = || {
        CamError::Contour(String::from(
            "surfacing this would take over 200000 moves: use a larger stepover or cutter",
        ))
    };
    if paths.iter().map(Vec::len).sum::<usize>() > 2_000_000 {
        return Err(too_many());
    }
    // Rounded up, never down into the part.
    let up = |v: f64| (v * 1000.0 - 1e-6).ceil() / 1000.0;
    let dropped: Vec<Vec<[f64; 3]>> = paths
        .iter()
        .map(|path| {
            path.iter()
                .map(|&p| [x0 + p[0], y0 + p[1], up(field.drop_at(p, r))])
                .collect()
        })
        .collect();
    let lowest = dropped
        .iter()
        .flatten()
        .map(|p| p[2])
        .fold(f64::MAX, f64::min);
    if lowest > top + 1e-6 && lowest < f64::MAX {
        return Err(CamError::Contour(String::from(
            "there is nothing under these passes to cut",
        )));
    }
    let passes = ((top - lowest) / stepdown).ceil().max(1.0) as usize;
    let safe = round3(setup.safe_z.max(top + setup.clearance));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    let mut above = top;
    let mut moves = 0_usize;
    for k in 1..=passes {
        let level = top - (top - lowest) * k as f64 / passes as f64;
        for path in &dropped {
            // The stretches with something left after the level above.
            let mut runs: Vec<Vec<[f64; 3]>> = Vec::new();
            let mut open = false;
            for &[x, y, d] in path {
                if d < above - 1e-6 {
                    let p = [round3(x), round3(y), d.max(up(level))];
                    match runs.last_mut() {
                        Some(run) if open => run.push(p),
                        _ => runs.push(vec![p]),
                    }
                    open = true;
                } else {
                    open = false;
                }
            }
            for run in runs {
                let kept = surface::straightened(&run);
                let Some(&[x, y, z]) = kept.first() else {
                    continue;
                };
                let at = |x: f64, y: f64, z: f64| Point3::new(round3(x), round3(y), z);
                steps.push(Step::Move(Move::Rapid { to: at(x, y, safe) }));
                steps.push(Step::Move(Move::Rapid {
                    to: at(x, y, round3(top + 0.5)),
                }));
                steps.push(Step::Move(Move::Linear {
                    to: at(x, y, up(z)),
                    feed: cutter.feed / 2.0,
                }));
                for &[x, y, z] in kept.iter().skip(1) {
                    steps.push(Step::Move(Move::Linear {
                        to: at(x, y, up(z)),
                        feed: cutter.feed,
                    }));
                }
                moves += kept.len();
                if let Some(&[x, y, _]) = kept.last() {
                    steps.push(Step::Move(Move::Rapid { to: at(x, y, safe) }));
                }
            }
            if moves > 200_000 {
                return Err(too_many());
            }
        }
        above = level;
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(steps)
}

/// The two curves a morph runs between, as points in program X and Y.
fn morph_curves(
    document: &Document,
    rebuilt: &Rebuilt,
    setup: &Setup,
    sketch: Option<u32>,
    spacing: f64,
) -> Result<[Vec<[f64; 2]>; 2], CamError> {
    let bad = |reason: &str| CamError::Contour(reason.to_owned());
    let sketch = sketch.ok_or_else(|| bad("morph passes need a sketch holding two curves"))?;
    let chains = engrave::curves_in_program(document, rebuilt, setup, sketch, spacing)?;
    let [a, b] = <[_; 2]>::try_from(chains)
        .map_err(|_| bad("the morph sketch must hold exactly two curves or chains, apart"))?;
    Ok([a, b])
}

/// How far below a chamfer the 90° tool's tip goes, so it never rubs.
const CHAMFER_TIP_CLEARANCE: f64 = 1.0;

/// Mills 45° chamfers of `width` round every edge of a flat face with a 90°
/// chamfer mill. The face, as modelled, already has the chamfers, so its
/// loops are inset by `width`; with the tip `t` below the face, the
/// cutter's centre runs on those loops offset by `t` into the air. Outer
/// loops run clockwise and holes anticlockwise (climb). Each loop is
/// entered from the air: outside the part, or the middle of the opening.
fn chamfer_mill(
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup: &Setup,
    library: &ToolLibrary,
    face: &str,
    width: f64,
    tool: Option<u32>,
) -> Result<Operation, CamError> {
    let bad = |reason: String| CamError::Contour(reason);
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let (number, cutter) = match tool {
        Some(n) => library
            .tools
            .get(&n)
            .map(|t| (n, t))
            .ok_or_else(|| CamError::NoTool(format!("tool {n}")))?,
        None => library
            .find(|t| t.kind == ToolKind::ChamferMill)
            .ok_or_else(|| CamError::NoTool(String::from("chamfer mill")))?,
    };
    if !(width.is_finite() && width > 0.0) {
        return Err(bad(format!(
            "the chamfer width must be more than zero, not {width}"
        )));
    }
    let t = width + CHAMFER_TIP_CLEARANCE;
    if t > cutter.diameter / 2.0 {
        return Err(bad(format!(
            "a {width} mm chamfer is too wide for the {} mm chamfer mill",
            cutter.diameter
        )));
    }
    let index = unique_face(rebuilt, face)?;
    let (point, normal) = kernel
        .face_plane(body, index)
        .map_err(|e| bad(e.to_string()))?;
    if (normal[2] - setup.facing()).abs() > 1e-9 {
        return Err(bad(String::from(
            "the chamfered face does not face the spindle in this setup",
        )));
    }
    let face_z = setup.program_point(point).z;
    let z = round3(face_z - t);
    let flip = setup.side == Side::Bottom;
    let loops = kernel
        .face_loops(body, index, t)
        .map_err(|e| bad(e.to_string()))?;
    let mut paths: Vec<(f64, Vec<Piece>)> = loops
        .into_iter()
        .map(|l| {
            let path: Vec<Piece> = l
                .into_iter()
                .map(|s| match s {
                    cndt_kernel::OutlineSegment::Line { start, end } => Piece::Line {
                        start: setup.program_point(start),
                        end: setup.program_point(end),
                    },
                    cndt_kernel::OutlineSegment::Arc {
                        start,
                        end,
                        center,
                        ccw,
                    } => Piece::Arc {
                        start: setup.program_point(start),
                        end: setup.program_point(end),
                        center: setup.program_point(center),
                        ccw: ccw != flip,
                    },
                })
                .collect();
            let samples: Vec<Point3> = path.iter().flat_map(Piece::samples).collect();
            let n = samples.len();
            let area: f64 = (0..n)
                .filter_map(|i| Some((samples.get(i)?, samples.get((i + 1) % n)?)))
                .map(|(a, b)| a.x * b.y - b.x * a.y)
                .sum::<f64>()
                / 2.0;
            (area, path)
        })
        .collect();
    // The outer loop encloses the most.
    let outer = paths
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.0.abs().total_cmp(&b.1.0.abs()))
        .map(|(i, _)| i)
        .ok_or_else(|| bad(String::from("the face has no boundary")))?;
    let safe = round3(setup.safe_z);
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if cutter.description.is_empty() {
                format!("tool {number}")
            } else {
                cutter.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: cutter.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    // Outer loop first, then the openings in a fixed order.
    let order: Vec<usize> = std::iter::once(outer)
        .chain((0..paths.len()).filter(|i| *i != outer))
        .collect();
    for i in order {
        let Some((area, path)) = paths.get_mut(i) else {
            continue;
        };
        let is_outer = i == outer;
        // Clockwise outside, anticlockwise inside.
        if (is_outer && *area > 0.0) || (!is_outer && *area < 0.0) {
            *path = std::mem::take(path)
                .into_iter()
                .rev()
                .map(Piece::reversed)
                .collect();
        }
        // Start mid-way along the longest line, or at the first piece.
        if let Some((k, length)) = path
            .iter()
            .enumerate()
            .filter_map(|(k, p)| match *p {
                Piece::Line { start, end } => Some((k, (end.x - start.x).hypot(end.y - start.y))),
                Piece::Arc { .. } => None,
            })
            .max_by(|a, b| a.1.total_cmp(&b.1))
            && length > 1e-6
        {
            path.rotate_left(k);
            if let Some(Piece::Line { start, end }) = path.first().copied() {
                let mid = Point3::new((start.x + end.x) / 2.0, (start.y + end.y) / 2.0, start.z);
                path.remove(0);
                path.insert(0, Piece::Line { start: mid, end });
                path.push(Piece::Line { start, end: mid });
            }
        }
        let Some(first) = path.first().copied() else {
            continue;
        };
        // Travel direction at the start, and the lead into the air to its left.
        let (start, lead) = match first {
            Piece::Line { start, end } => {
                let length = (end.x - start.x).hypot(end.y - start.y).max(1e-12);
                let (dx, dy) = ((end.x - start.x) / length, (end.y - start.y) / length);
                (
                    start,
                    Point3::new(start.x - dy * 2.0, start.y + dx * 2.0, 0.0),
                )
            }
            // A round opening: lead from its centre.
            Piece::Arc { start, center, .. } => (start, center),
        };
        let at = |p: Point3, h: f64| Point3::new(round3(p.x), round3(p.y), h);
        steps.push(Step::Move(Move::Rapid { to: at(lead, safe) }));
        steps.push(Step::Move(Move::Rapid {
            to: at(lead, round3(face_z + setup.clearance)),
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(lead, z),
            feed: cutter.feed / 3.0,
        }));
        steps.push(Step::Move(Move::Linear {
            to: at(start, z),
            feed: cutter.feed,
        }));
        for piece in path.iter() {
            steps.push(Step::Move(piece_move(piece, z, cutter.feed)));
        }
        steps.push(Step::Move(Move::Linear {
            to: at(lead, z),
            feed: cutter.feed,
        }));
        steps.push(Step::Move(Move::Rapid { to: at(lead, safe) }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Chamfer {width} mm"),
        steps,
    })
}

/// One straight piece of a toolpath preview, in model coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PreviewSegment {
    /// A rapid move rather than a cut.
    pub rapid: bool,
    /// Where it starts.
    pub from: Point3,
    /// Where it ends.
    pub to: Point3,
}

/// A planned program as straight pieces in model coordinates, for drawing:
/// arcs are split into short chords, cycles into their rapids and feeds.
#[must_use]
pub fn preview(program: &Program, setup: &Setup) -> Vec<PreviewSegment> {
    preview_operations(program, setup).0
}

/// Like [`preview`], and also where each operation starts: its name and the
/// index of its first segment, in program order. An operation that draws
/// nothing starts where the next one does.
#[must_use]
pub fn preview_operations(
    program: &Program,
    setup: &Setup,
) -> (Vec<PreviewSegment>, Vec<(String, usize)>) {
    let mut out = Vec::new();
    let mut starts = Vec::new();
    let mut at: Option<Point3> = None;
    let push = |out: &mut Vec<PreviewSegment>, from: Option<Point3>, to: Point3, rapid: bool| {
        if let Some(from) = from {
            out.push(PreviewSegment {
                rapid,
                from: setup.in_model(from),
                to: setup.in_model(to),
            });
        }
    };
    for operation in &program.operations {
        starts.push((operation.name.clone(), out.len()));
        for step in &operation.steps {
            let Step::Move(motion) = step else { continue };
            match motion {
                Move::Rapid { to } => {
                    push(&mut out, at, *to, true);
                    at = Some(*to);
                }
                Move::Linear { to, .. } => {
                    push(&mut out, at, *to, false);
                    at = Some(*to);
                }
                Move::Arc {
                    to,
                    center,
                    direction,
                    ..
                } => {
                    let Some(start) = at else {
                        at = Some(*to);
                        continue;
                    };
                    let r = (start.x - center.x).hypot(start.y - center.y);
                    let a0 = (start.y - center.y).atan2(start.x - center.x);
                    let a1 = (to.y - center.y).atan2(to.x - center.x);
                    let tau = std::f64::consts::TAU;
                    let ccw = *direction == ArcDirection::CounterClockwise;
                    let mut sweep = if ccw {
                        (a1 - a0).rem_euclid(tau)
                    } else {
                        -(a0 - a1).rem_euclid(tau)
                    };
                    if sweep.abs() < 1e-9 {
                        sweep = if ccw { tau } else { -tau };
                    }
                    let n = ((sweep.abs() / tau) * 48.0).ceil().max(2.0) as usize;
                    let mut prev = start;
                    for k in 1..=n {
                        let f = k as f64 / n as f64;
                        let a = a0 + sweep * f;
                        let p = Point3::new(
                            center.x + r * a.cos(),
                            center.y + r * a.sin(),
                            start.z + (to.z - start.z) * f,
                        );
                        push(&mut out, Some(prev), p, false);
                        prev = p;
                    }
                    at = Some(*to);
                }
                Move::Cycle(cycle) => {
                    let Some(start) = at else { continue };
                    for hole in &cycle.holes {
                        let over = |z: f64| Point3::new(hole.x, hole.y, z);
                        push(&mut out, at, over(start.z), true);
                        push(&mut out, Some(over(start.z)), over(cycle.clearance), true);
                        push(
                            &mut out,
                            Some(over(cycle.clearance)),
                            over(cycle.bottom),
                            false,
                        );
                        push(&mut out, Some(over(cycle.bottom)), over(start.z), true);
                        at = Some(over(start.z));
                    }
                }
                Move::Dwell { .. } => {}
            }
        }
    }
    (out, starts)
}

/// Operations feature detection suggests for a setup, and why it left
/// anything out.
#[derive(Debug, Clone, PartialEq)]
pub struct Detected {
    /// In machining order: face, outside contour, pockets, holes, chamfers.
    pub operations: Vec<OperationDef>,
    /// What was found but not suggested, with the reason.
    pub notes: Vec<String>,
}

/// The part as a setup that chose `body` sees it: that body alone
/// (decision 0036).
///
/// # Errors
///
/// [`CamError::SeveralBodies`] when there are several and none is chosen,
/// and [`CamError::NoSuchBody`] when the chosen one is not there.
pub fn setup_body(
    rebuilt: &Rebuilt,
    body: Option<FeatureId>,
) -> Result<Cow<'_, Rebuilt>, CamError> {
    let Some(id) = body else {
        return if rebuilt.others.is_empty() {
            Ok(Cow::Borrowed(rebuilt))
        } else {
            Err(CamError::SeveralBodies)
        };
    };
    if rebuilt.first == Some(id) && rebuilt.others.is_empty() {
        return Ok(Cow::Borrowed(rebuilt));
    }
    let mut one = rebuilt.clone();
    one.others.clear();
    if rebuilt.first != Some(id) {
        let other = rebuilt
            .others
            .iter()
            .find(|o| o.feature == id)
            .ok_or(CamError::NoSuchBody(id))?;
        one.body = Some(other.body.clone());
        one.faces.clone_from(&other.faces);
        one.properties = other.properties;
        one.first = Some(id);
    }
    Ok(Cow::Owned(one))
}

/// Finds the machinable features of the part from one setup and suggests an
/// operation for each, without changing the document:
///
/// - **Face** the stock down, when there is stock on that side.
/// - **Contour** the outside profile down to the far face, unless an
///   earlier setup already does.
/// - **Pocket** every flat floor facing the spindle below Z0 that is not
///   part of a hole, shallowest feature first.
/// - **Holes**, when any hole faces the spindle.
/// - **Chamfer** the Z0 face's edges, when the model chamfers them.
///
/// Every suggestion is planned once; one that cannot be machined (no tool
/// fits, say) is left out with a note instead. One the setup already has
/// (the same kind on the same face, whatever its tool) is left out too, so
/// detecting twice adds nothing.
///
/// # Errors
///
/// [`CamError::UnknownSetup`] or [`CamError::NoPart`].
pub fn detect(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_id: u32,
) -> Result<Detected, CamError> {
    let cam = document.cam();
    let position = cam
        .setups
        .iter()
        .position(|e| e.id == setup_id)
        .ok_or(CamError::UnknownSetup(setup_id))?;
    let entry = cam
        .setups
        .get(position)
        .ok_or(CamError::UnknownSetup(setup_id))?;
    let rebuilt = setup_body(rebuilt, entry.setup.body)?;
    let rebuilt = rebuilt.as_ref();
    let world = world(document, rebuilt, kernel, turn_for(&entry.setup))?;
    let (document, rebuilt) = (world.document.as_ref(), world.rebuilt.as_ref());
    let cam = document.cam();
    let setup = Setup::from_def(&entry.setup, rebuilt).ok_or(CamError::NoPart)?;
    let body = rebuilt.body.as_ref().ok_or(CamError::NoPart)?;
    let library = ToolLibrary {
        tools: cam.tools.clone(),
    };
    let mut operations = Vec::new();
    let mut notes = Vec::new();

    // A name for each face that picks out that face alone.
    let unique = |index: usize| -> Option<String> {
        rebuilt
            .faces
            .get(index)?
            .iter()
            .map(ToString::to_string)
            .find(|token| {
                rebuilt
                    .faces
                    .iter()
                    .filter(|names| names.iter().any(|n| n.to_string() == *token))
                    .count()
                    == 1
            })
    };
    // Every flat face square to the spindle: (index, program Z, faces it).
    let mut flats = Vec::new();
    for index in 0..rebuilt.faces.len() {
        let Ok(face) = u32::try_from(index) else {
            continue;
        };
        let Ok((point, normal)) = kernel.face_plane(body, face) else {
            continue;
        };
        if (normal[2].abs() - 1.0).abs() > 1e-9 {
            continue;
        }
        let toward = (normal[2] - setup.facing()).abs() < 1e-9;
        flats.push((index, setup.program_point(point).z, toward));
    }

    if document.cam().stock.is_some() {
        operations.push(OperationDef::Face { tool: None });
    } else {
        notes.push(String::from("no facing: the job has no stock"));
    }

    let contoured = cam
        .setups
        .iter()
        .take(position)
        .flat_map(|e| &e.setup.operations)
        .any(|o| matches!(o.operation, OperationDef::Contour { .. }));
    if !contoured {
        let far = flats
            .iter()
            .filter(|(_, _, toward)| !toward)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .and_then(|(index, _, _)| unique(*index));
        if let Some(face) = far {
            match contour(
                document,
                rebuilt,
                kernel,
                &setup,
                &library,
                &face,
                None,
                None,
                false,
                Approach::default(),
                None,
            ) {
                Ok(_) => operations.push(OperationDef::Contour {
                    tabs: None,
                    lead: Default::default(),
                    lead_size: None,
                    entry: Default::default(),
                    compensation: false,
                    face,
                    tool: None,
                    depth: None,
                }),
                Err(e) => notes.push(format!("no outside contour: {e}")),
            }
        }
    }

    let mut floors: Vec<(u64, String)> = flats
        .iter()
        .filter(|(index, z, toward)| {
            *toward
                && *z < -1e-6
                && rebuilt
                    .faces
                    .get(*index)
                    .is_some_and(|names| names.iter().all(|n| !n.to_string().contains("/hole/")))
        })
        .filter_map(|(index, _, _)| unique(*index))
        .map(|name| (feature_number(&name), name))
        .collect();
    floors.sort();
    for (_, floor) in floors {
        match pocket(
            rebuilt,
            kernel,
            &setup,
            &library,
            &floor,
            PocketOptions::default(),
        ) {
            Ok(_) => operations.push(OperationDef::Pocket {
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                compensation: false,
                floor,
                tool: None,
                finish: None,
                rest: false,
                trochoidal: false,
                adaptive: false,
                step: None,
            }),
            Err(e) => notes.push(format!("no pocket at {floor}: {e}")),
        }
    }

    match hole_program(document, rebuilt, &setup, &library, "detect", false) {
        Ok(planned) if !planned.program.operations.is_empty() => {
            operations.push(OperationDef::Holes);
        }
        Ok(_) | Err(CamError::Nothing) => {}
        Err(e) => notes.push(format!("no holes: {e}")),
    }

    // The Z0 face, and the chamfers the model puts on its edges.
    let top = flats
        .iter()
        .find(|(_, z, toward)| *toward && z.abs() < 1e-6)
        .map(|(index, _, _)| *index);
    if let (Some(index), Some(face)) = (top, top.and_then(unique)) {
        let names: Vec<String> = rebuilt
            .faces
            .get(index)
            .map(|n| n.iter().map(ToString::to_string).collect())
            .unwrap_or_default();
        let on_top = |token: &String| names.contains(token);
        let mut widths: Vec<f64> = document
            .features()
            .iter()
            .filter_map(|e| match &e.feature {
                Feature::Chamfer {
                    edges, distance, ..
                } if edges.iter().any(|edge| match edge {
                    cndt_model::EdgeTarget::Face(f) => on_top(f),
                    cndt_model::EdgeTarget::Between(a, b) => on_top(a) || on_top(b),
                }) =>
                {
                    Some(*distance)
                }
                _ => None,
            })
            .collect();
        widths.sort_by(f64::total_cmp);
        widths.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        if let [width] = widths[..] {
            match chamfer_mill(rebuilt, kernel, &setup, &library, &face, width, None) {
                Ok(_) => operations.push(OperationDef::Chamfer {
                    face,
                    width,
                    tool: None,
                }),
                Err(e) => notes.push(format!("no chamfer milling: {e}")),
            }
        } else if widths.len() > 1 {
            notes.push(String::from(
                "no chamfer milling: the top edges have chamfers of different widths",
            ));
        }
    }
    let same = |a: &OperationDef, b: &OperationDef| match (a, b) {
        (OperationDef::Face { .. }, OperationDef::Face { .. })
        | (OperationDef::Holes, OperationDef::Holes)
        | (OperationDef::Surface { .. }, OperationDef::Surface { .. })
        | (OperationDef::Rough { .. }, OperationDef::Rough { .. })
        | (OperationDef::Waterline { .. }, OperationDef::Waterline { .. })
        | (OperationDef::Pencil { .. }, OperationDef::Pencil { .. }) => true,
        (OperationDef::Engrave { sketch: x, .. }, OperationDef::Engrave { sketch: y, .. }) => {
            x == y
        }
        (OperationDef::Probe { face: x, .. }, OperationDef::Probe { face: y, .. }) => x == y,
        (OperationDef::Contour { face: x, .. }, OperationDef::Contour { face: y, .. })
        | (OperationDef::Chamfer { face: x, .. }, OperationDef::Chamfer { face: y, .. })
        | (OperationDef::Pocket { floor: x, .. }, OperationDef::Pocket { floor: y, .. }) => x == y,
        _ => false,
    };
    operations.retain(|op| {
        !entry
            .setup
            .operations
            .iter()
            .any(|o| same(&o.operation, op))
    });
    Ok(Detected { operations, notes })
}

/// The feature number a face name starts with (`f12/...` gives 12), for
/// ordering suggestions by the timeline.
fn feature_number(name: &str) -> u64 {
    name.strip_prefix('f')
        .and_then(|rest| rest.split('/').next())
        .and_then(|n| n.parse().ok())
        .unwrap_or(u64::MAX)
}

/// Plans every operation of a stored setup (decision 0014).
///
/// # Errors
///
/// [`CamError`] when there are no setups, no such setup, no part, or an
/// operation cannot be planned.
pub fn plan_setup(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_id: Option<u32>,
) -> Result<Planned, CamError> {
    plan_setup_with(document, rebuilt, kernel, setup_id, &|| false)
}

/// [`plan_setup`] that asks `cancel` before each operation: once it says
/// `true` the planning stops with [`CamError::Cancelled`] and returns
/// nothing (decision 0035). Planning only reads the document.
///
/// # Errors
///
/// As [`plan_setup`], and [`CamError::Cancelled`].
pub fn plan_setup_with(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_id: Option<u32>,
    cancel: &dyn Fn() -> bool,
) -> Result<Planned, CamError> {
    let cam = document.cam();
    let entry = match setup_id {
        Some(id) => cam
            .setups
            .iter()
            .find(|e| e.id == id)
            .ok_or(CamError::UnknownSetup(id))?,
        None => cam.setups.first().ok_or(CamError::NoSetups)?,
    };
    let mut planned = plan_entry(document, rebuilt, kernel, entry, cancel)?;
    if let Some(tilt) = entry.setup.tilt.filter(|t| t.table) {
        let mut steps = vec![Step::Event(Event::Home)];
        steps.extend(tilt_steps(tilt));
        planned.program.operations.insert(
            0,
            Operation {
                name: format!("Table to A{} C{}", round3(tilt.a), round3(tilt.c)),
                steps,
            },
        );
    }
    // A side the table turns to: turn it there first, whatever B was.
    if let Some(angle) = entry.setup.index {
        planned.program.operations.insert(
            0,
            Operation {
                name: format!("Table to B{}", round3(angle)),
                steps: vec![
                    Step::Event(Event::Home),
                    Step::Event(Event::Index {
                        axis: String::from("B"),
                        angle,
                    }),
                ],
            },
        );
    }
    Ok(planned)
}

/// Joins several setups into one program, in the order given (decision
/// 0015). Between two setups the spindle and coolant stop and the tool goes
/// home; then, for a setup with a B angle, the table turns it to the
/// spindle, and for one without, the program stops for the operator to turn
/// the part. Each setup keeps its own work offset.
///
/// # Errors
///
/// As [`plan_setup`], and [`CamError::Join`] when a setup is listed twice
/// or two sides the table turns to share a work offset.
pub fn plan_setups(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_ids: &[u32],
) -> Result<Planned, CamError> {
    plan_setups_with(document, rebuilt, kernel, setup_ids, &|| false)
}

/// [`plan_setups`] that can be cancelled, as [`plan_setup_with`].
///
/// # Errors
///
/// As [`plan_setups`], and [`CamError::Cancelled`].
pub fn plan_setups_with(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_ids: &[u32],
    cancel: &dyn Fn() -> bool,
) -> Result<Planned, CamError> {
    let cam = document.cam();
    let mut entries = Vec::new();
    for id in setup_ids {
        if setup_ids.iter().filter(|other| *other == id).count() > 1 {
            return Err(CamError::Join(format!("setup {id} is listed twice")));
        }
        entries.push(
            cam.setups
                .iter()
                .find(|e| e.id == *id)
                .ok_or(CamError::UnknownSetup(*id))?,
        );
    }
    let Some((first, rest)) = entries.split_first() else {
        return Err(CamError::NoSetups);
    };
    if entries
        .iter()
        .any(|e| e.setup.body.or(rebuilt.first) != first.setup.body.or(rebuilt.first))
    {
        return Err(CamError::Join(String::from(
            "they machine different bodies; post each body's setups on their own",
        )));
    }
    for (i, a) in entries.iter().enumerate() {
        for b in &entries[i + 1..] {
            if a.setup.index.is_some()
                && b.setup.index.is_some()
                && a.setup.work_offset == b.setup.work_offset
            {
                return Err(CamError::Join(format!(
                    "{} and {} are both turned to by the table and share G{}; give each side its own work offset",
                    a.setup.name,
                    b.setup.name,
                    53 + u32::from(a.setup.work_offset)
                )));
            }
        }
    }
    let mut planned = plan_setup_with(document, rebuilt, kernel, Some(first.id), cancel)?;
    planned.setup = None;
    let mut names = vec![first.setup.name.clone()];
    for entry in rest {
        let next = plan_entry(document, rebuilt, kernel, entry, cancel)?;
        let def = &entry.setup;
        let mut steps = vec![
            Step::Event(Event::SpindleOff),
            Step::Event(Event::Coolant {
                mode: cndt_cam_core::Coolant::Off,
            }),
            Step::Event(Event::Home),
        ];
        let name = if let Some(angle) = def.index {
            steps.push(Step::Event(Event::Index {
                axis: String::from("B"),
                angle,
            }));
            format!("Table to B{} for {}", round3(angle), def.name)
        } else if let Some(tilt) = def.tilt.filter(|t| t.table) {
            steps.extend(tilt_steps(tilt));
            format!(
                "Table to A{} C{} for {}",
                round3(tilt.a),
                round3(tilt.c),
                def.name
            )
        } else {
            steps.push(Step::Event(Event::Comment {
                text: format!(
                    "Turn the part over, clamp it, set G{} and restart: {}",
                    53 + u32::from(def.work_offset),
                    def.name
                ),
            }));
            steps.push(Step::Event(Event::ProgramStop { optional: false }));
            format!("Turn the part for {}", def.name)
        };
        steps.push(Step::Event(Event::WorkOffset {
            offset: def.work_offset,
        }));
        planned.program.operations.push(Operation { name, steps });
        planned.program.operations.extend(next.program.operations);
        planned
            .notes
            .extend(next.notes.into_iter().map(|n| format!("{}: {n}", def.name)));
        names.push(def.name.clone());
    }
    planned.program.name = format!("{} {}", document.name(), names.join(" + "));
    Ok(planned)
}

/// One stored setup's operations, without any table turn.
fn plan_entry(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    entry: &cndt_model::cam::SetupEntry,
    cancel: &dyn Fn() -> bool,
) -> Result<Planned, CamError> {
    // Planned by their own planners; milling them flat would mislead.
    if entry.setup.wrap.is_some() {
        return Err(CamError::Contour(String::from(
            "a wrapped setup has no flat toolpath to draw or simulate: verify or post it",
        )));
    }
    let rebuilt = setup_body(rebuilt, entry.setup.body)?;
    let rebuilt = rebuilt.as_ref();
    // A side setup is planned on the part turned so that side is on top.
    let world = world(document, rebuilt, kernel, turn_for(&entry.setup))?;
    let (document, rebuilt) = (world.document.as_ref(), world.rebuilt.as_ref());
    let cam = document.cam();
    let setup = Setup::from_def(&entry.setup, rebuilt).ok_or(CamError::NoPart)?;
    let library = ToolLibrary {
        tools: cam.tools.clone(),
    };
    let name = format!("{} {}", document.name(), entry.setup.name);
    let mut program = Program {
        name,
        number: 1000 + entry.id,
        work_offset: setup.work_offset,
        operations: Vec::new(),
    };
    let mut notes = Vec::new();
    let mut taps = Vec::new();
    // Whether an operation before the holes has faced the stock.
    let mut faced = false;
    // The cutter each floor has been pocketed with so far, for rest
    // machining; `None` once it was milled as a slot.
    let mut pocketed: BTreeMap<&str, Option<f64>> = BTreeMap::new();
    for op in &entry.setup.operations {
        if cancel() {
            return Err(CamError::Cancelled);
        }
        match op.operation {
            OperationDef::Chamfer {
                ref face,
                width,
                tool,
            } => {
                program.operations.push(chamfer_mill(
                    rebuilt, kernel, &setup, &library, face, width, tool,
                )?);
            }
            OperationDef::Pocket {
                ref floor,
                tool,
                finish,
                rest,
                trochoidal,
                adaptive,
                step,
                compensation,
                lead,
                lead_size,
                entry: down,
            } => {
                if step.is_some() && !(trochoidal || adaptive) {
                    return Err(CamError::Contour(String::from(
                        "a step is only for trochoidal or adaptive clearing",
                    )));
                }
                let after = if rest {
                    Some(match pocketed.get(floor.as_str()) {
                        Some(Some(diameter)) => *diameter,
                        Some(None) => {
                            return Err(CamError::Contour(String::from(
                                "there is no rest to machine in a slot milled along its centreline",
                            )));
                        }
                        None => {
                            return Err(CamError::Contour(String::from(
                                "rest machining needs a pocket operation on the same floor before it",
                            )));
                        }
                    })
                } else {
                    None
                };
                let planned = pocket(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    floor,
                    PocketOptions {
                        tool,
                        finish: finish.unwrap_or(0.0),
                        raw_top: raw_top(document, &setup, faced),
                        after,
                        trochoidal: trochoidal.then_some(step),
                        adaptive: adaptive.then_some(step),
                        compensation,
                        approach: Approach {
                            lead,
                            size: lead_size,
                            entry: down,
                        },
                    },
                )?;
                if down == EntryStyle::Plunge {
                    notes.push(String::from(
                        "A pocket plunges straight down: its end mill must be able to cut on \
                         its end (centre cutting).",
                    ));
                }
                let used = planned.steps.iter().find_map(|step| match step {
                    Step::Event(Event::ToolChange { number, .. }) => library.tools.get(number),
                    _ => None,
                });
                let slot =
                    planned.name.starts_with("Slot ") || planned.name.starts_with("Trochoidal ");
                pocketed.insert(floor, used.filter(|_| !slot).map(|t| t.diameter));
                program.operations.push(planned);
            }
            OperationDef::Contour {
                ref face,
                tool,
                depth,
                compensation,
                lead,
                lead_size,
                entry: down,
                tabs: held,
            } => {
                program.operations.push(contour(
                    document,
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    face,
                    tool,
                    depth,
                    compensation,
                    Approach {
                        lead,
                        size: lead_size,
                        entry: down,
                    },
                    held,
                )?);
            }
            OperationDef::Surface {
                tool,
                stepover,
                pattern,
                curves,
            } => {
                program.operations.push(surface_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    stepover,
                    raw_top(document, &setup, faced),
                    None,
                    Shape::of(pattern, curves, document),
                )?);
            }
            OperationDef::Rough {
                tool,
                stepover,
                stepdown,
                allowance,
            } => {
                program.operations.push(surface_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    stepover,
                    raw_top(document, &setup, faced),
                    Some(Rough {
                        stepdown,
                        allowance,
                    }),
                    None,
                )?);
            }
            OperationDef::Waterline { tool, stepdown } => {
                let cleared = cleared_in_3d(&program.operations);
                program.operations.push(trace_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    Some(stepdown),
                    raw_top(document, &setup, faced),
                    cleared,
                )?);
            }
            OperationDef::Pencil { tool } => {
                let cleared = cleared_in_3d(&program.operations);
                program.operations.push(trace_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    None,
                    raw_top(document, &setup, faced),
                    cleared,
                )?);
            }
            OperationDef::Engrave {
                sketch,
                depth,
                tool,
            } => {
                let earlier: Vec<&OperationDef> = entry
                    .setup
                    .operations
                    .iter()
                    .take_while(|o| o.id != op.id)
                    .map(|o| &o.operation)
                    .collect();
                program.operations.push(engrave::engrave(
                    document,
                    rebuilt,
                    &setup,
                    &library,
                    sketch,
                    depth,
                    tool,
                    raw_top(document, &setup, faced),
                    &earlier,
                )?);
            }
            OperationDef::Wire { .. } => {
                return Err(CamError::Contour(String::from(
                    "a wire cut belongs in a wire EDM setup",
                )));
            }
            OperationDef::Turn { .. } => {
                return Err(CamError::Contour(String::from(
                    "a turning operation belongs in a lathe setup",
                )));
            }
            OperationDef::Probe {
                ref face,
                set_offset,
                tolerance,
                tool,
            } => {
                program.operations.push(probe::probe(
                    document,
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    face,
                    set_offset,
                    tolerance,
                    tool,
                    raw_top(document, &setup, faced),
                )?);
                if !notes.iter().any(|n: &String| n.starts_with("Probing")) {
                    notes.push(String::from(
                        "Probing calls macros on the control (O9810 to O9833): they must be \
                         installed and the probe calibrated.",
                    ));
                }
            }
            OperationDef::Face { tool } => {
                program
                    .operations
                    .push(face(document, rebuilt, &setup, &library, tool)?);
                faced = true;
            }
            OperationDef::Holes => {
                let planned =
                    hole_program(document, rebuilt, &setup, &library, &program.name, faced)?;
                // Tapping waits until the end of the setup, after any
                // chamfering, so burrs are not pushed into fresh threads.
                for op in planned.program.operations {
                    if op.name.starts_with("Tap ") {
                        taps.push(op);
                    } else {
                        program.operations.push(op);
                    }
                }
                notes.extend(planned.notes);
            }
        }
    }
    program.operations.extend(taps);
    if program.operations.is_empty() {
        return Err(CamError::Nothing);
    }
    if let (Some(angle), Side::Left | Side::Right | Side::Turned) =
        (entry.setup.index, entry.setup.side)
    {
        notes.push(format!(
            "{} is turned to by the table at B{}: check on the machine which way B \
             turns before running it, or the other side comes to the spindle.",
            entry.setup.name,
            round3(angle)
        ));
    }
    if let Some(tilt) = entry.setup.tilt {
        notes.push(format!(
            "{} is tilted A{} C{}. Set {} at the front-left top corner of the turned part and \
             check which way A and C turn on the machine before running it.",
            entry.setup.name,
            round3(tilt.a),
            round3(tilt.c),
            format_args!("G{}", 53 + u32::from(entry.setup.work_offset))
        ));
    }
    if entry.setup.side == Side::Turned && entry.setup.tilt.is_none() {
        notes.push(format!(
            "{} is turned {}° about model Y: its simulation starts from the box round the \
             turned raw stock, not from what the other setups left, so it can show rapids \
             into material that is no longer there.",
            entry.setup.name,
            round3(entry.setup.angle.unwrap_or(0.0))
        ));
    }
    if entry.setup.side.is_lateral() {
        notes.push(format!(
            "{} is a side setup: the stock carried to and from it is kept as \
             columns along three axes, and a hollow inside a column (an \
             undercut) reads as solid, so the simulation can show rapids into \
             material that is no longer there.",
            entry.setup.name
        ));
    }
    Ok(Planned {
        program,
        notes,
        setup: Some(setup),
    })
}

/// How high the raw stock stands above Z0 when nothing in the setup has
/// faced it yet: milled features start above it. `None` once faced.
fn raw_top(document: &Document, setup: &Setup, faced: bool) -> Option<f64> {
    if faced {
        return None;
    }
    document.cam().stock.map(|s| match setup.side {
        Side::Bottom => s.bottom,
        Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => s.top,
    })
}

/// The end mill that bores a hole of `diameter` larger than every drill:
/// the largest that is at least half the hole (so one circle clears its
/// middle) and leaves at least 0.2 mm to its wall. Failing that, the
/// largest smaller one, which bores the hole in rings (decision 0030).
fn boring_mill(library: &ToolLibrary, diameter: f64) -> Result<(u32, &Tool), CamError> {
    library
        .tools
        .iter()
        .filter(|(_, t)| t.kind == ToolKind::EndMill && t.diameter < diameter - 0.2)
        .max_by(|a, b| a.1.diameter.total_cmp(&b.1.diameter).then(b.0.cmp(a.0)))
        .map(|(n, t)| (*n, t))
        .ok_or_else(|| {
            CamError::NoTool(format!(
                "end mill under {} mm to bore the {diameter} mm holes, which no drill is large \
                 enough for",
                diameter - 0.2
            ))
        })
}

/// The radii of the tool centre's circles that bore a hole of `diameter`,
/// inside out; the last one finishes the wall. A tool at least half the hole
/// needs one. A smaller one takes equal radial steps of at most the pocket
/// step-over, so the first circle covers the middle and no ring is left.
fn ring_radii(diameter: f64, tool: f64) -> Vec<f64> {
    let r = tool / 2.0;
    let wall = diameter / 2.0 - r;
    if wall <= r + 1e-9 {
        return vec![round3(wall)];
    }
    let count = (wall / (tool * POCKET_STEPOVER) - 1e-9).ceil() as usize;
    (1..=count)
        .map(|k| round3(wall * k as f64 / count as f64))
        .collect()
}

/// Mills counterbores and bores: for each, a helix down at most 3° per turn
/// to the floor, one flat circle to finish it, then to the centre and out;
/// repeated on each of the [`ring_radii`], inside out. Each helix starts on the hole's face, or at `raw_top` (program Z) when the
/// stock above it has not been faced yet.
fn counterbore_op(
    number: u32,
    tool: &Tool,
    setup: &Setup,
    holes: &[&Hole],
    diameter: f64,
    depth: f64,
    raw_top: Option<f64>,
) -> Operation {
    let r = tool.diameter / 2.0;
    let radii = ring_radii(diameter, tool.diameter);
    let safe = round3(setup.safe_z.max(raw_top.unwrap_or(0.0) + setup.clearance));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if tool.description.is_empty() {
                format!("tool {number}")
            } else {
                tool.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: tool.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for (hole, e) in holes
        .iter()
        .flat_map(|hole| radii.iter().map(move |e| (hole, *e)))
    {
        let circumference = std::f64::consts::TAU * e;
        let pitch = (circumference * RAMP_DEGREES.to_radians().tan()).min(r);
        let c = hole.at;
        let start = |z: f64| Point3::new(round3(c.x + e), round3(c.y), round3(z));
        let center = |z: f64| Point3::new(round3(c.x), round3(c.y), round3(z));
        let floor = c.z - depth;
        let top = raw_top.map_or(c.z, |t| t.max(c.z));
        let length = top - floor;
        let turns = (length / pitch).ceil().max(1.0) as usize;
        steps.push(Step::Move(Move::Rapid { to: start(safe) }));
        steps.push(Step::Move(Move::Rapid {
            to: start(top + 0.5),
        }));
        steps.push(Step::Move(Move::Linear {
            to: start(top),
            feed: tool.feed / 2.0,
        }));
        for turn in 1..=turns {
            let z = top - length * turn as f64 / turns as f64;
            steps.push(Step::Move(Move::Arc {
                to: start(z),
                center: center(z),
                direction: ArcDirection::CounterClockwise,
                feed: tool.feed / 2.0,
            }));
        }
        steps.push(Step::Move(Move::Arc {
            to: start(floor),
            center: center(floor),
            direction: ArcDirection::CounterClockwise,
            feed: tool.feed,
        }));
        steps.push(Step::Move(Move::Linear {
            to: center(floor),
            feed: tool.feed,
        }));
        steps.push(Step::Move(Move::Rapid { to: center(safe) }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: format!("Counterbore {diameter} mm x {depth} mm"),
        steps,
    }
}

/// Mills right-hand internal threads with a single-point cutter (decision
/// 0045): down the middle of the drilled hole, onto the wall on a half
/// circle, up one pitch a turn anticlockwise (climb milling), off on a half
/// circle and out.
fn thread_mill_op(
    number: u32,
    tool: &Tool,
    setup: &Setup,
    holes: &[&Hole],
    size: &threads::ThreadSize,
    raw_top: Option<f64>,
    bottom: f64,
) -> Result<Operation, CamError> {
    let pitch = size.pitch;
    let major = size.major;
    let lead = pitch / 4.0;
    // The tool's centre circles at this radius; half of it for the leads.
    let half = round3((major - tool.diameter) / 4.0);
    let e = 2.0 * half;
    // The programmed feed moves the tool's centre; the tooth, further out,
    // goes faster by this ratio.
    let feed = round3(tool.feed * (major - tool.diameter) / major);
    let safe = round3(setup.safe_z.max(raw_top.unwrap_or(0.0) + setup.clearance));
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if tool.description.is_empty() {
                format!("tool {number}")
            } else {
                tool.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: tool.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for hole in holes {
        let c = hole.at;
        let thread_depth = hole.thread.map_or(0.0, |(_, d)| d);
        let start = round3(c.z - thread_depth);
        let lowest = round3(start - lead);
        // The bottom of the full-diameter hole, or past the part.
        let floor = hole.depth.map_or(bottom - 1.0, |d| c.z - d);
        if lowest < floor - 1e-9 {
            return Err(CamError::Contour(format!(
                "a {} thread {thread_depth} mm deep needs its hole drilled at least {} mm deep",
                size.designation,
                round3(thread_depth + lead)
            )));
        }
        let at = |dx: f64, z: f64| Point3::new(round3(c.x + dx), round3(c.y), round3(z));
        let turns = (((c.z - start) / pitch) - 1e-9).ceil().max(1.0) as usize;
        steps.push(Step::Move(Move::Rapid { to: at(0.0, safe) }));
        steps.push(Step::Move(Move::Linear {
            to: at(0.0, lowest),
            feed: tool.feed,
        }));
        steps.push(Step::Move(Move::Arc {
            to: at(e, start),
            center: at(half, start),
            direction: ArcDirection::CounterClockwise,
            feed,
        }));
        let mut z = start;
        for turn in 1..=turns {
            z = round3(start + pitch * turn as f64);
            steps.push(Step::Move(Move::Arc {
                to: at(e, z),
                center: at(0.0, z),
                direction: ArcDirection::CounterClockwise,
                feed,
            }));
        }
        steps.push(Step::Move(Move::Arc {
            to: at(0.0, z + lead),
            center: at(half, z + lead),
            direction: ArcDirection::CounterClockwise,
            feed,
        }));
        steps.push(Step::Move(Move::Rapid { to: at(0.0, safe) }));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Ok(Operation {
        name: format!("Thread mill {}", size.designation),
        steps,
    })
}

/// One tool's operation: change, spindle, coolant, then each cycle from
/// the safe height.
fn operation(
    name: &str,
    (number, tool): (u32, &Tool),
    setup: &Setup,
    cycles: Vec<(CycleKind, Vec<Point3>, f64, f64)>,
) -> Operation {
    let mut steps = vec![
        Step::Event(Event::ToolChange {
            number,
            description: if tool.description.is_empty() {
                format!("tool {number}")
            } else {
                tool.description.clone()
            },
        }),
        Step::Event(Event::SpindleOn {
            rpm: tool.rpm,
            direction: SpindleDirection::Clockwise,
        }),
        Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ];
    for (kind, holes, bottom, feed) in cycles {
        let Some(first) = holes.first().copied() else {
            continue;
        };
        let top = holes.iter().map(|h| h.z).fold(f64::MIN, f64::max);
        steps.push(Step::Move(Move::Rapid {
            to: Point3::new(first.x, first.y, setup.safe_z.max(top + setup.clearance)),
        }));
        steps.push(Step::Move(Move::Cycle(Cycle {
            kind,
            holes,
            clearance: round3(top + setup.clearance),
            bottom: round3(bottom),
            feed,
        })));
    }
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    Operation {
        name: name.to_owned(),
        steps,
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::panic)]
    use super::*;
    use cndt_cam_core::Move;
    use cndt_kernel::OpenCascade;
    use cndt_model::cam::CamEdit;
    use cndt_model::sketch::{EntityId, Point2};
    use cndt_model::{HoleSpec, Operation as Join, Plane, default_profiles, rebuild};

    /// A 96 × 56 × 20 block with one Ø5 through hole drilled from below at
    /// model (10, 10).
    fn block_with_bottom_hole() -> Document {
        let mut d = Document::new("Block");
        let s = d.add_sketch("", Plane::Xy).unwrap();
        d.edit_sketch(s, |k| {
            let p: Vec<EntityId> = [(0.0, 0.0), (96.0, 0.0), (96.0, 56.0), (0.0, 56.0)]
                .iter()
                .map(|&(x, y)| k.add_point(Point2::new(x, y)))
                .collect::<Result<_, _>>()?;
            for i in 0..4 {
                k.add_line(p[i], p[(i + 1) % 4])?;
            }
            Ok(())
        })
        .unwrap();
        let profiles = default_profiles(&d.sketch(s).unwrap().sketch);
        d.add_feature(Feature::Extrude {
            name: "Body".into(),
            sketch: s,
            profiles,
            distance: 20.0,
            distance_expression: None,
            operation: Join::Join,
            body: None,
        })
        .unwrap();
        let bottom = rebuild(&d, &OpenCascade)
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f0/start/"))
            .unwrap();
        let under = d.add_sketch("", Plane::Face(bottom)).unwrap();
        // On the bottom face, sketch Y is model −Y.
        let point = d
            .edit_sketch(under, |k| k.add_point(Point2::new(10.0, -10.0)))
            .unwrap();
        d.add_feature(Feature::Hole {
            name: "Under".into(),
            sketch: under,
            points: vec![point],
            spec: HoleSpec {
                diameter: 5.0,
                depth: HoleDepth::Through,
                tip_angle: 118.0,
                counterbore: None,
                thread: None,
                fit: None,
            },
        })
        .unwrap();
        d
    }

    fn first_cycle(planned: &Planned) -> Cycle {
        planned
            .program
            .operations
            .iter()
            .flat_map(|op| &op.steps)
            .find_map(|step| match step {
                Step::Move(Move::Cycle(c)) => Some(c.clone()),
                _ => None,
            })
            .unwrap()
    }

    #[test]
    fn the_bottom_setup_sees_the_part_flipped() {
        let mut d = block_with_bottom_hole();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: OperationDef::Holes,
        })
        .unwrap();
        let under = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Bottom,
                work_offset: 2,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: under,
            operation: OperationDef::Holes,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        // From the top the hole does not face the spindle.
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, Some(top)),
            Err(CamError::Nothing)
        );
        // From below it does: flipped about X, model y = 10 is program
        // y = 56 − 10 = 46, and the bottom face is Z0.
        let planned = plan_setup(&d, &r, &OpenCascade, Some(under)).unwrap();
        assert_eq!(planned.program.work_offset, 2);
        let spot = first_cycle(&planned);
        assert_eq!(spot.holes, vec![Point3::new(10.0, 46.0, 0.0)]);
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, Some(9)),
            Err(CamError::UnknownSetup(9))
        );
    }

    #[test]
    fn turned_about_y_the_right_edge_comes_to_the_left() {
        let mut d = block_with_bottom_hole();
        let under = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Bottom,
                work_offset: 2,
                flip_about: FlipAxis::Y,
                index: Some(180.0),
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: under,
            operation: OperationDef::Holes,
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let bounds = r.properties.unwrap().bounds;
        // Model x = 10 is program x = length − 10; y stays.
        let planned = plan_setup(&d, &r, &OpenCascade, Some(under)).unwrap();
        let spot = first_cycle(&planned);
        let x = bounds.max.x - bounds.min.x - 10.0;
        assert_eq!(spot.holes, vec![Point3::new(x, 10.0, 0.0)]);
        // And back again.
        let def = &d.cam().setups[0].setup;
        let setup = Setup::from_def(def, &r).unwrap();
        let p = Point3::new(12.5, -3.0, 7.0);
        let back = setup.model_point(setup.program_point(p));
        assert!((back.x - p.x).abs() < 1e-9 && (back.y - p.y).abs() < 1e-9);
        assert!((back.z - p.z).abs() < 1e-9);
    }

    #[test]
    fn a_cancelled_planning_returns_cancelled_and_changes_nothing() {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        for operation in [
            OperationDef::Face { tool: None },
            OperationDef::Face { tool: None },
        ] {
            d.edit_cam(CamEdit::AddOperation {
                setup: top,
                operation,
            })
            .unwrap();
        }
        let r = rebuild(&d, &OpenCascade);
        let cam_before = d.cam().clone();
        let full = plan_setup(&d, &r, &OpenCascade, Some(top)).unwrap();
        // Cancelled before the first operation.
        assert_eq!(
            plan_setup_with(&d, &r, &OpenCascade, Some(top), &|| true),
            Err(CamError::Cancelled)
        );
        // Cancelled between the two operations.
        let checks = std::cell::Cell::new(0);
        let cancel = || {
            checks.set(checks.get() + 1);
            checks.get() > 1
        };
        assert_eq!(
            plan_setup_with(&d, &r, &OpenCascade, Some(top), &cancel),
            Err(CamError::Cancelled)
        );
        assert_eq!(checks.get(), 2);
        assert_eq!(
            plan_setups_with(&d, &r, &OpenCascade, &[top], &|| true),
            Err(CamError::Cancelled)
        );
        assert_eq!(d.cam(), &cam_before, "the document is unchanged");
        // Never cancelled: identical to the plain call.
        assert_eq!(
            plan_setup_with(&d, &r, &OpenCascade, Some(top), &|| false),
            Ok(full)
        );
    }

    #[test]
    fn facing_covers_the_stock_and_never_plunges_into_it() {
        let mut d = block_with_bottom_hole();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: OperationDef::Face { tool: None },
        })
        .unwrap();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, Some(top)),
            Err(CamError::NoStock)
        );
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let planned = plan_setup(&d, &r, &OpenCascade, Some(top)).unwrap();
        planned.program.validate().unwrap();
        let moves: Vec<(Point3, bool)> = planned.program.operations[0]
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Move(Move::Rapid { to }) => Some((*to, false)),
                Step::Move(Move::Linear { to, .. }) => Some((*to, true)),
                _ => None,
            })
            .collect();
        // Two 1 mm levels, ending at Z0.
        let levels: std::collections::BTreeSet<i64> = moves
            .iter()
            .filter(|(_, cut)| *cut)
            .map(|(p, _)| (p.z * 1000.0) as i64)
            .collect();
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), [0, 1000]);
        // The stock is x −2..98, y −2..58. A 50 mm cutter covers it in rows
        // 35 apart, and every plunge (a feed move down) is outside it.
        let rows: std::collections::BTreeSet<i64> = moves
            .iter()
            .filter(|(_, cut)| *cut)
            .map(|(p, _)| (p.y * 1000.0) as i64)
            .collect();
        let rows: Vec<f64> = rows.into_iter().map(|y| y as f64 / 1000.0).collect();
        assert!(
            rows.first().unwrap() - 25.0 <= -2.0 && rows.last().unwrap() + 25.0 >= 58.0,
            "{rows:?}"
        );
        for pair in moves.windows(2) {
            let ((a, _), (b, cut)) = (pair[0], pair[1]);
            if cut && b.z < a.z - 1e-9 {
                assert!(b.x < -2.0 - 25.0 || b.x > 98.0 + 25.0, "plunge at {b:?}");
            }
        }
        // From below there is 3 mm to take off: three passes.
        let under = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Bottom,
                work_offset: 2,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: under,
            operation: OperationDef::Face { tool: None },
        })
        .unwrap();
        let planned = plan_setup(&d, &r, &OpenCascade, Some(under)).unwrap();
        assert_eq!(planned.program.operations[0].name, "Face 3 mm");
    }

    #[test]
    fn the_outside_contour_climbs_one_radius_out() {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let bottom = r
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f0/start/"))
            .unwrap();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: OperationDef::Contour {
                tabs: None,
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                compensation: false,
                face: bottom,
                tool: None,
                depth: None,
            },
        })
        .unwrap();
        let planned = plan_setup(&d, &r, &OpenCascade, Some(top)).unwrap();
        planned.program.validate().unwrap();
        let op = &planned.program.operations[0];
        assert_eq!(op.name, "Contour 20 mm deep");
        let cuts: Vec<Point3> = op
            .steps
            .iter()
            .filter_map(|s| match s {
                Step::Move(Move::Linear { to, .. } | Move::Arc { to, .. }) => Some(*to),
                _ => None,
            })
            .collect();
        // Two 10 mm levels with the 10 mm end mill.
        let levels: std::collections::BTreeSet<i64> =
            cuts.iter().map(|p| (p.z * 1000.0) as i64).collect();
        assert_eq!(levels.into_iter().collect::<Vec<_>>(), [-20000, -10000]);
        // On the path the cutter's centre is exactly 5 mm outside the
        // 96 × 56 part (a sharp-cornered box here, so corners are R5 arcs).
        let level: Vec<Point3> = cuts
            .iter()
            .copied()
            .filter(|p| (p.z + 10.0).abs() < 1e-9)
            .collect();
        let on_path = &level[1..level.len() - 1];
        for p in on_path {
            let dx = (-p.x).max(p.x - 96.0).max(0.0);
            let dy = (-p.y).max(p.y - 56.0).max(0.0);
            assert!(
                (dx.hypot(dy) - 5.0).abs() < 1e-6,
                "{p:?} is not 5 mm outside the part"
            );
        }
        // Clockwise: the signed area of the path is negative.
        let n = on_path.len();
        let area: f64 = (0..n)
            .map(|i| on_path[i].x * on_path[(i + 1) % n].y - on_path[(i + 1) % n].x * on_path[i].y)
            .sum();
        assert!(area < 0.0, "climb milling runs clockwise");
        // Plunges (feeds downwards) only outside the 2 mm stock allowance.
        let mut last = Point3::new(0.0, 0.0, 100.0);
        for s in &op.steps {
            if let Step::Move(Move::Linear { to, .. }) = s {
                if to.z < last.z - 1e-9 {
                    assert!(
                        to.x < -2.0 - 5.0
                            || to.x > 98.0 + 5.0
                            || to.y < -2.0 - 5.0
                            || to.y > 58.0 + 5.0,
                        "plunge at {to:?}"
                    );
                }
                last = *to;
            } else if let Step::Move(Move::Rapid { to }) = s {
                last = *to;
            }
        }
    }

    #[test]
    fn no_setups_says_so() {
        let d = block_with_bottom_hole();
        let r = rebuild(&d, &OpenCascade);
        assert_eq!(
            plan_setup(&d, &r, &OpenCascade, None),
            Err(CamError::NoSetups)
        );
    }

    /// The block with a top and a bottom setup, both making holes.
    fn two_sided(
        top_index: Option<f64>,
        bottom_index: Option<f64>,
        offsets: (u8, u8),
    ) -> (Document, u32, u32) {
        let mut d = block_with_bottom_hole();
        let add = |d: &mut Document, side, work_offset, index| {
            let id = d
                .edit_cam(CamEdit::AddSetup {
                    name: String::new(),
                    side,
                    work_offset,
                    flip_about: cndt_model::cam::FlipAxis::X,
                    index,
                    angle: None,
                })
                .unwrap()
                .unwrap();
            d.edit_cam(CamEdit::AddOperation {
                setup: id,
                operation: OperationDef::Holes,
            })
            .unwrap();
            id
        };
        let top = add(&mut d, Side::Top, offsets.0, top_index);
        let under = add(&mut d, Side::Bottom, offsets.1, bottom_index);
        (d, top, under)
    }

    #[test]
    fn a_setup_listed_twice_cannot_share_a_program() {
        let (d, _top, under) = two_sided(None, None, (1, 2));
        let r = rebuild(&d, &OpenCascade);
        let got = plan_setups(&d, &r, &OpenCascade, &[under, under]);
        assert!(matches!(got, Err(CamError::Join(ref why)) if why.contains("listed twice")));
        assert_eq!(
            plan_setups(&d, &r, &OpenCascade, &[]),
            Err(CamError::NoSetups)
        );
        assert_eq!(
            plan_setups(&d, &r, &OpenCascade, &[under, 77]),
            Err(CamError::UnknownSetup(77))
        );
    }

    #[test]
    fn two_table_turned_sides_need_their_own_work_offsets() {
        let (d, top, under) = two_sided(Some(0.0), Some(180.0), (1, 1));
        let r = rebuild(&d, &OpenCascade);
        let got = plan_setups(&d, &r, &OpenCascade, &[top, under]);
        assert!(matches!(got, Err(CamError::Join(ref why)) if why.contains("work offset")));
    }

    #[test]
    fn joining_a_setup_with_nothing_to_make_says_so_every_time() {
        let (d, top, under) = two_sided(None, None, (1, 2));
        let r = rebuild(&d, &OpenCascade);
        // The top has no hole facing the spindle, so only the bottom can be
        // planned alone; joined, the failure must name its cause, not vanish.
        let joined = plan_setups(&d, &r, &OpenCascade, &[under]);
        let again = plan_setups(&d, &r, &OpenCascade, &[under]);
        assert_eq!(joined, again);
        assert!(joined.is_ok());
        // Joined with the top, which has nothing to drill, the failure is the
        // top's cause, said plainly, and the same every time.
        let both = plan_setups(&d, &r, &OpenCascade, &[top, under]);
        assert_eq!(both, Err(CamError::Nothing));
        assert_eq!(both, plan_setups(&d, &r, &OpenCascade, &[top, under]));
        // Order does not change the cause.
        let flipped = plan_setups(&d, &r, &OpenCascade, &[under, top]);
        assert_eq!(flipped, Err(CamError::Nothing));
    }

    /// The block faced on both sides: stock set, a Face operation in each
    /// of a top and a bottom setup.
    fn faced_both_sides(bottom_index: Option<f64>) -> (Document, u32, u32) {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let mut add = |side, work_offset, index| {
            let id = d
                .edit_cam(CamEdit::AddSetup {
                    name: String::new(),
                    side,
                    work_offset,
                    flip_about: cndt_model::cam::FlipAxis::X,
                    index,
                    angle: None,
                })
                .unwrap()
                .unwrap();
            d.edit_cam(CamEdit::AddOperation {
                setup: id,
                operation: OperationDef::Face { tool: None },
            })
            .unwrap();
            id
        };
        let top = add(Side::Top, 1, None);
        let under = add(Side::Bottom, 2, bottom_index);
        (d, top, under)
    }

    /// The events of a planned program, in order.
    fn events(planned: &Planned) -> Vec<Event> {
        planned
            .program
            .operations
            .iter()
            .flat_map(|op| &op.steps)
            .filter_map(|step| match step {
                Step::Event(e) => Some(e.clone()),
                Step::Move(_) => None,
            })
            .collect()
    }

    #[test]
    fn a_hand_turned_side_stops_the_program_and_sets_the_next_offset() {
        let (d, top, under) = faced_both_sides(None);
        let r = rebuild(&d, &OpenCascade);
        let planned = plan_setups(&d, &r, &OpenCascade, &[top, under]).unwrap();
        let names: Vec<&str> = planned
            .program
            .operations
            .iter()
            .map(|o| o.name.as_str())
            .collect();
        assert!(
            names.iter().any(|n| n.starts_with("Turn the part for")),
            "{names:?}"
        );
        let all = events(&planned);
        // Spindle and coolant off and home, then the operator's stop, then
        // the new offset, in that order.
        let stop = all
            .iter()
            .position(|e| matches!(e, Event::ProgramStop { optional: false }))
            .expect("a program stop");
        let offset = all
            .iter()
            .position(|e| matches!(e, Event::WorkOffset { offset: 2 }))
            .expect("the bottom's work offset");
        let home = all[..stop]
            .iter()
            .rposition(|e| matches!(e, Event::Home))
            .expect("home before the stop");
        assert!(home < stop && stop < offset, "{all:?}");
        assert!(
            all[..stop].iter().any(|e| matches!(e, Event::SpindleOff)),
            "{all:?}"
        );
        // The comment tells the operator which offset to set.
        assert!(
            all.iter().any(|e| matches!(
                e,
                Event::Comment { text } if text.contains("Turn the part over") && text.contains("G55")
            )),
            "{all:?}"
        );
        // Hand-turned: the table is never asked to move.
        assert!(
            !all.iter().any(|e| matches!(e, Event::Index { .. })),
            "{all:?}"
        );
        // And the same program every time.
        assert_eq!(
            Ok(planned),
            plan_setups(&d, &r, &OpenCascade, &[top, under])
        );
    }

    #[test]
    fn a_table_turned_side_indexes_and_does_not_stop() {
        let (d, top, under) = faced_both_sides(Some(180.0));
        let r = rebuild(&d, &OpenCascade);
        let planned = plan_setups(&d, &r, &OpenCascade, &[top, under]).unwrap();
        let all = events(&planned);
        assert!(
            all.iter().any(|e| matches!(
                e,
                Event::Index { axis, angle } if axis == "B" && (*angle - 180.0).abs() < 1e-9
            )),
            "{all:?}"
        );
        assert!(
            !all.iter().any(|e| matches!(e, Event::ProgramStop { .. })),
            "{all:?}"
        );
        assert!(
            planned
                .program
                .operations
                .iter()
                .any(|o| o.name.starts_with("Table to B180")),
            "{:?}",
            planned
                .program
                .operations
                .iter()
                .map(|o| &o.name)
                .collect::<Vec<_>>()
        );
    }

    /// The block with a stock and one top setup holding `operation`, planned.
    fn plan_one(operation: impl FnOnce(&[String]) -> OperationDef) -> Result<Planned, CamError> {
        let mut d = block_with_bottom_hole();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let top = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let faces: Vec<String> = r.faces.iter().flatten().map(ToString::to_string).collect();
        d.edit_cam(CamEdit::AddOperation {
            setup: top,
            operation: operation(&faces),
        })
        .unwrap();
        plan_setup(&d, &r, &OpenCascade, Some(top))
    }

    fn bottom_face(faces: &[String]) -> String {
        faces
            .iter()
            .find(|n| n.starts_with("f0/start/"))
            .unwrap()
            .clone()
    }

    fn contour_with(face: String, tool: Option<u32>, depth: Option<f64>) -> OperationDef {
        OperationDef::Contour {
            tabs: None,
            lead: Default::default(),
            lead_size: None,
            entry: Default::default(),
            compensation: false,
            face,
            tool,
            depth,
        }
    }

    fn contour_error(tool: Option<u32>, depth: Option<f64>) -> CamError {
        plan_one(|f| contour_with(bottom_face(f), tool, depth)).unwrap_err()
    }

    #[test]
    fn compensation_wraps_each_contour_level_and_leaves_the_path_alone() {
        let plan = |compensation: bool| {
            plan_one(|faces| OperationDef::Contour {
                tabs: None,
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation,
            })
            .unwrap()
        };
        let (plain, compensated) = (plan(false), plan(true));
        compensated.program.validate().unwrap();
        let moves = |p: &Planned| -> Vec<Step> {
            p.program.operations[0]
                .steps
                .iter()
                .filter(|s| matches!(s, Step::Move(_)))
                .cloned()
                .collect()
        };
        assert_eq!(moves(&plain), moves(&compensated));
        let events = events(&compensated);
        let on = Event::CompensationOn {
            side: CompSide::Left,
            register: 11,
        };
        assert_eq!(events.iter().filter(|e| **e == on).count(), 2, "{events:?}");
        assert_eq!(
            events
                .iter()
                .filter(|e| **e == Event::CompensationOff)
                .count(),
            2
        );
    }

    #[test]
    fn pocket_compensation_needs_a_finishing_lap() {
        let pocket = |finish| {
            plan_one(|faces| OperationDef::Pocket {
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                floor: bottom_face(faces),
                tool: None,
                finish,
                rest: false,
                trochoidal: false,
                adaptive: false,
                step: None,
                compensation: true,
            })
        };
        let error = pocket(None).unwrap_err().to_string();
        assert!(error.contains("finishing allowance"), "{error}");
    }

    #[test]
    fn arc_leads_ramps_and_helices_make_valid_toolpaths() {
        for entry in [
            EntryStyle::Auto,
            EntryStyle::Plunge,
            EntryStyle::Ramp,
            EntryStyle::Helix,
        ] {
            let planned = plan_one(|faces| OperationDef::Contour {
                tabs: None,
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation: true,
                lead: LeadStyle::Arc,
                lead_size: Some(4.0),
                entry,
            })
            .unwrap();
            planned.program.validate().unwrap();
            let steps = &planned.program.operations[0].steps;
            let arcs = steps
                .iter()
                .filter(|s| matches!(s, Step::Move(Move::Arc { center, .. }) if center.z < 0.0))
                .count();
            assert!(arcs >= 4, "{entry:?}: {arcs}");
        }
    }

    #[test]
    fn a_lead_that_starts_inside_the_stock_or_is_too_big_is_refused() {
        let contour = |lead, size| {
            plan_one(|faces| OperationDef::Contour {
                tabs: None,
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation: false,
                lead,
                lead_size: Some(size),
                entry: EntryStyle::Auto,
            })
            .unwrap_err()
            .to_string()
        };
        assert!(contour(LeadStyle::Line, 1.0).contains("outside the stock"));
        assert!(contour(LeadStyle::Arc, 900.0).contains("half the side"));
        assert!(contour(LeadStyle::Arc, -1.0).contains("at least"));
    }

    #[test]
    fn a_lead_across_the_path_is_a_gouge() {
        let square: Vec<Piece> = [(0.0, 0.0), (0.0, 10.0), (10.0, 10.0), (10.0, 0.0)]
            .windows(2)
            .map(|w| Piece::Line {
                start: Point3::new(w[0].0, w[0].1, 0.0),
                end: Point3::new(w[1].0, w[1].1, 0.0),
            })
            .chain([Piece::Line {
                start: Point3::new(10.0, 0.0, 0.0),
                end: Point3::new(0.0, 0.0, 0.0),
            }])
            .collect();
        let into = [Piece::Line {
            start: Point3::new(5.0, 5.0, 0.0),
            end: Point3::new(5.0, 10.0, 0.0),
        }];
        assert!(lead::gouges(&into, &square, true));
        assert!(!lead::gouges(&into, &square, false));
    }

    #[test]
    fn tabs_stop_the_cut_at_their_height_and_only_there() {
        let planned = |entry| {
            plan_one(|faces| OperationDef::Contour {
                face: bottom_face(faces),
                tool: None,
                depth: None,
                compensation: true,
                lead: LeadStyle::Line,
                lead_size: None,
                entry,
                tabs: Some(Tabs {
                    count: 4,
                    width: 6.0,
                    height: 2.0,
                }),
            })
            .unwrap()
        };
        for entry in [EntryStyle::Auto, EntryStyle::Ramp] {
            let planned = planned(entry);
            planned.program.validate().unwrap();
            let steps = &planned.program.operations[0].steps;
            // The 20 mm contour's last level: four crossings at -18, each
            // entered and left, and the flat -20 everywhere else.
            let tops = steps
                .iter()
                .filter(|s| {
                    matches!(s, Step::Move(Move::Linear { to, .. }) if (to.z + 18.0).abs() < 1e-9)
                })
                .count();
            assert!(tops >= 8, "{entry:?}: {tops}");
        }
        let error = plan_one(|faces| OperationDef::Contour {
            face: bottom_face(faces),
            tool: None,
            depth: None,
            compensation: false,
            lead: LeadStyle::Line,
            lead_size: None,
            entry: EntryStyle::Auto,
            tabs: Some(Tabs {
                count: 60,
                width: 30.0,
                height: 2.0,
            }),
        })
        .unwrap_err()
        .to_string();
        assert!(error.contains("no room"), "{error}");
    }

    #[test]
    fn engraving_needs_a_machined_surface_and_something_to_follow() {
        let engrave = |sketch, depth| {
            plan_one(|_| OperationDef::Engrave {
                sketch,
                depth,
                tool: None,
            })
            .unwrap_err()
            .to_string()
        };
        assert!(engrave(9, None).contains("no longer exists"));
        // The block's own sketch is on its bottom, 20 mm below the top.
        assert!(engrave(0, None).contains("machine down to it first"));
        assert!(engrave(0, Some(50.0)).contains("half the tool's diameter"));
    }

    #[test]
    fn a_contour_depth_of_zero_or_less_is_refused() {
        for depth in [0.0, -3.0, f64::NAN] {
            let got = contour_error(None, Some(depth));
            assert!(
                matches!(got, CamError::Contour(ref why) if why.contains("more than zero")),
                "{depth}: {got:?}"
            );
        }
    }

    #[test]
    fn a_contour_with_a_tool_that_is_not_in_the_library_names_it() {
        assert_eq!(
            contour_error(Some(999), None),
            CamError::NoTool(String::from("tool 999"))
        );
    }

    #[test]
    fn a_contour_of_a_face_that_is_gone_says_to_pick_it_again() {
        let got = plan_one(|_| contour_with(String::from("f9/nothing/0"), None, None)).unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("no longer exists")),
            "{got:?}"
        );
    }

    #[test]
    fn a_contour_of_a_wall_is_refused_as_not_square_to_the_spindle() {
        // Any named face that is not the bottom or the top is a side wall.
        let got = plan_one(|faces| {
            let wall = faces
                .iter()
                .find(|n| !n.starts_with("f0/start/") && !n.starts_with("f0/end/"))
                .unwrap()
                .clone();
            contour_with(wall, None, None)
        })
        .unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("not square")),
            "{got:?}"
        );
    }

    #[test]
    fn a_chamfer_of_no_width_or_a_width_beyond_the_tool_is_refused() {
        let chamfer = |width: f64, tool: Option<u32>| {
            plan_one(move |f| OperationDef::Chamfer {
                face: bottom_face(f),
                width,
                tool,
            })
            .unwrap_err()
        };
        for width in [0.0, -1.0, f64::INFINITY] {
            let got = chamfer(width, None);
            assert!(
                matches!(got, CamError::Contour(ref why) if why.contains("more than zero")),
                "{width}: {got:?}"
            );
        }
        let got = chamfer(1000.0, None);
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("too wide")),
            "{got:?}"
        );
        assert_eq!(
            chamfer(1.0, Some(999)),
            CamError::NoTool(String::from("tool 999"))
        );
    }

    #[test]
    fn a_chamfer_of_a_face_that_looks_away_from_the_spindle_is_refused() {
        // In a top setup the bottom face looks down, away from the spindle.
        let got = plan_one(|f| OperationDef::Chamfer {
            face: bottom_face(f),
            width: 0.5,
            tool: None,
        })
        .unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("does not face the spindle")),
            "{got:?}"
        );
    }

    /// The block with a square pocket `side` mm wide cut 5 mm into its top,
    /// planned as one top-setup pocket with `tool`.
    fn plan_square_pocket(side: f64, tool: Option<u32>) -> Result<Planned, CamError> {
        let mut d = block_with_bottom_hole();
        let top = rebuild(&d, &OpenCascade)
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f0/end/"))
            .unwrap();
        let s = d.add_sketch("", Plane::Face(top)).unwrap();
        d.edit_sketch(s, |k| {
            let corners = [
                (30.0, 20.0),
                (30.0 + side, 20.0),
                (30.0 + side, 20.0 + side),
                (30.0, 20.0 + side),
            ];
            let p: Vec<EntityId> = corners
                .iter()
                .map(|&(x, y)| k.add_point(Point2::new(x, y)))
                .collect::<Result<_, _>>()?;
            for i in 0..4 {
                k.add_line(p[i], p[(i + 1) % 4])?;
            }
            Ok(())
        })
        .unwrap();
        let profiles = default_profiles(&d.sketch(s).unwrap().sketch);
        d.add_feature(Feature::Extrude {
            name: "Pocket".into(),
            sketch: s,
            profiles,
            distance: -5.0,
            distance_expression: None,
            operation: Join::Cut,
            body: None,
        })
        .unwrap();
        d.edit_cam(CamEdit::SetStock(cndt_model::cam::Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let setup = d
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        let r = rebuild(&d, &OpenCascade);
        let floor = r
            .faces
            .iter()
            .flatten()
            .map(ToString::to_string)
            .find(|n| n.starts_with("f2/") && n.contains("/start/") || n.starts_with("f2/end/"))
            .unwrap_or_else(|| panic!("no pocket floor in {:?}", r.faces));
        d.edit_cam(CamEdit::AddOperation {
            setup,
            operation: OperationDef::Pocket {
                lead: Default::default(),
                lead_size: None,
                entry: Default::default(),
                compensation: false,
                floor,
                tool,
                finish: None,
                rest: false,
                trochoidal: false,
                adaptive: false,
                step: None,
            },
        })
        .unwrap();
        plan_setup(&d, &r, &OpenCascade, Some(setup))
    }

    #[test]
    fn a_tool_wider_than_the_pocket_is_refused_and_a_narrow_one_is_used() {
        // A 6 mm pocket takes the largest end mill that fits: 4 mm, tool 13.
        let planned = plan_square_pocket(6.0, None).unwrap();
        let used = planned
            .program
            .operations
            .iter()
            .flat_map(|op| &op.steps)
            .find_map(|step| match step {
                Step::Event(Event::ToolChange { number, .. }) => Some(*number),
                _ => None,
            });
        assert_eq!(used, Some(13));
        // Asked for by number, the same tool does not fit a 3 mm pocket,
        // and the message names the tool and its size.
        let got = plan_square_pocket(3.0, Some(13)).unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why)
                if why.contains("tool 13") && why.contains("does not fit")),
            "{got:?}"
        );
        // Left to choose, a pocket smaller than every end mill says so.
        let got = plan_square_pocket(0.5, None).unwrap_err();
        assert_eq!(
            got,
            CamError::NoTool(String::from("end mill small enough for the pocket"))
        );
    }

    #[test]
    fn rest_stretches_are_the_parts_far_from_the_cleared_path() {
        let p = |x, y| Point3::new(x, y, 0.0);
        let line = |a, b| Piece::Line { start: a, end: b };
        // A 20 mm square path starting at a corner, with the cleared path a
        // short piece in its middle: everything further than 12 mm from it
        // is the four corners, and the one at the start stays in one piece.
        let square = [
            line(p(0.0, 0.0), p(20.0, 0.0)),
            line(p(20.0, 0.0), p(20.0, 20.0)),
            line(p(20.0, 20.0), p(0.0, 20.0)),
            line(p(0.0, 20.0), p(0.0, 0.0)),
        ];
        let core = [line(p(9.9, 10.0), p(10.1, 10.0))];
        let chains = rest_chains(&square, &core, 12.0).unwrap();
        assert_eq!(chains.len(), 4, "{chains:?}");
        assert!(chains.iter().all(|c| c.len() == 2), "{chains:?}");
        // Nothing far enough: no stretches. Everything far: no safe start.
        assert!(rest_chains(&square, &core, 30.0).unwrap().is_empty());
        assert!(rest_chains(&square, &core, 1.0).is_none());
        // An arc is split into arcs about the same centre.
        let circle = [Piece::Arc {
            start: p(5.0, 0.0),
            end: p(5.0, 0.0),
            center: p(0.0, 0.0),
            ccw: true,
        }];
        let chains = rest_chains(&circle, &[line(p(-5.0, 0.0), p(-5.0, 0.0))], 5.0).unwrap();
        let [chain] = &chains[..] else {
            panic!("{chains:?}");
        };
        let Some(Piece::Arc { start, end, .. }) = chain.first() else {
            panic!("{chain:?}");
        };
        // Further than 5 mm from (-5, 0): the 240 degrees opposite it.
        assert!((start.x + 2.5).abs() < 1e-2 && start.y < 0.0, "{start:?}");
        let last = chain.last().map(|c| c.point_at(1.0)).unwrap();
        assert!(
            (last.x + 2.5).abs() < 1e-2 && last.y > 0.0,
            "{last:?} {end:?}"
        );
    }

    #[test]
    fn rings_cover_the_whole_hole_and_end_on_the_wall() {
        for tool in [4.0, 6.0, 10.0] {
            for tenths in 0..2000 {
                let diameter = tool + 0.3 + f64::from(tenths) / 10.0;
                let radii = ring_radii(diameter, tool);
                let r = tool / 2.0;
                assert!(radii[0] <= r + 1e-3, "{diameter}/{tool}: middle left");
                for pair in radii.windows(2) {
                    let step = pair[1] - pair[0];
                    assert!(step > 0.0, "{diameter}/{tool}: {radii:?}");
                    assert!(step <= tool * POCKET_STEPOVER + 2e-3, "{diameter}/{tool}");
                }
                let wall = radii.last().copied().unwrap() + r;
                assert!((wall - diameter / 2.0).abs() < 1e-3, "{diameter}/{tool}");
                // One circle exactly when the tool is half the hole or more.
                assert_eq!(radii.len() == 1, diameter <= 2.0 * tool + 1e-9);
            }
        }
    }

    #[test]
    fn a_boring_mill_is_the_largest_that_fits_and_its_lack_is_said() {
        let mut library = ToolLibrary::default_aluminium();
        assert_eq!(boring_mill(&library, 18.0).unwrap().0, 11);
        assert_eq!(boring_mill(&library, 60.0).unwrap().0, 11);
        // The 10 mm mill would leave no wall stock: the 6 mm one rings it.
        assert_eq!(boring_mill(&library, 10.1).unwrap().0, 12);
        library.tools.retain(|_, t| t.kind != ToolKind::EndMill);
        let error = boring_mill(&library, 30.0).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("end mill under 29.8 mm to bore the 30 mm holes"),
            "{error}"
        );
    }

    #[test]
    fn a_pocket_of_a_face_that_is_gone_or_has_no_walls_is_refused_with_words() {
        let got = plan_one(|_| OperationDef::Pocket {
            lead: Default::default(),
            lead_size: None,
            entry: Default::default(),
            compensation: false,
            floor: String::from("f9/nothing/0"),
            tool: None,
            finish: None,
            rest: false,
            trochoidal: false,
            adaptive: false,
            step: None,
        })
        .unwrap_err();
        assert!(
            matches!(got, CamError::Contour(ref why) if why.contains("no longer exists")),
            "{got:?}"
        );
        // The block's bottom is the outside of the part, not a pocket floor.
        let got = plan_one(|f| OperationDef::Pocket {
            lead: Default::default(),
            lead_size: None,
            entry: Default::default(),
            compensation: false,
            floor: bottom_face(f),
            tool: None,
            finish: None,
            rest: false,
            trochoidal: false,
            adaptive: false,
            step: None,
        })
        .unwrap_err();
        assert!(got.to_string().len() > 10, "{got:?}");
    }

    #[test]
    fn every_error_says_what_to_do_or_what_is_wrong() {
        for e in [
            CamError::NoPart,
            CamError::NoTool("drill".into()),
            CamError::Nothing,
            CamError::UnknownSetup(3),
            CamError::NoSetups,
            CamError::NoStock,
            CamError::Contour("open".into()),
            CamError::Join("x".into()),
        ] {
            assert!(e.to_string().len() > 10, "{e:?}");
        }
    }
}
