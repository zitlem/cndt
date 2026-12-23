// SPDX-License-Identifier: AGPL-3.0-or-later
//! Tools, the setup's placement, and the part and stock as it sees them.

use super::*;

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

    pub(super) fn find(&self, wanted: impl Fn(&Tool) -> bool) -> Option<(u32, &Tool)> {
        self.tools
            .iter()
            .find(|(_, tool)| wanted(tool))
            .map(|(n, t)| (*n, t))
    }

    pub(super) fn drill(&self, diameter: f64) -> Option<(u32, &Tool)> {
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

pub use cndt_geom::trig::table_angles as tilt_to;

/// The table turns that put a tilted setup to the spindle.
pub(super) fn tilt_steps(tilt: cndt_model::cam::Tilt) -> [Step; 2] {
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

pub(super) fn apply(rows: &Rows, v: [f64; 3]) -> [f64; 3] {
    rows.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2])
}

pub(super) fn apply_inverse(rows: &Rows, v: [f64; 3]) -> [f64; 3] {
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
pub(super) fn angled_stock(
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
    pub(super) const fn facing(&self) -> f64 {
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
