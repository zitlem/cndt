// SPDX-License-Identifier: AGPL-3.0-or-later
//! CAM definitions stored with the part (decision 0014): stock, tool
//! library, setups and their operations. Toolpaths are not stored; process
//! modules generate them from these, as the rebuild makes the solid.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What a tool is, for picking the right one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum ToolKind {
    /// A 90° spot drill.
    SpotDrill,
    /// A twist drill.
    Drill,
    /// A machine tap for one thread size.
    Tap {
        /// Such as `M6x1.0`.
        thread: String,
    },
    /// A single-point thread mill, for right-hand internal threads of one
    /// pitch (decision 0045).
    ThreadMill {
        /// Millimetres.
        pitch: f64,
    },
    /// A reamer.
    Reamer,
    /// A flat end mill.
    EndMill,
    /// A ball end mill, for 3D surfacing (decision 0052).
    BallMill,
    /// A face mill.
    FaceMill,
    /// A 90° chamfer mill.
    ChamferMill,
    /// A touch probe; its diameter is the stylus ball's (decision 0071).
    Probe,
    /// A lathe turning and facing tool; its diameter is twice the nose
    /// radius (decision 0073).
    TurningInsert,
    /// A lathe grooving and parting tool; its diameter is its width.
    GroovingInsert,
    /// A lathe threading tool; its diameter is twice the nose radius.
    ThreadingInsert,
}

/// A tool in the library, with its cutting data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tool {
    /// What it is.
    pub kind: ToolKind,
    /// Cutting diameter in millimetres.
    pub diameter: f64,
    /// Spindle speed.
    pub rpm: f64,
    /// Feed in millimetres per minute (for taps, set from the pitch).
    pub feed: f64,
    /// Shown in the program, such as `5.0 mm drill`.
    pub description: String,
    /// Cutting teeth; `None` means the usual number for its kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flutes: Option<u32>,
    /// The tool as it sits in its holder, measured. `None` means typical
    /// sizes are assumed ([`Tool::assembly`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly: Option<Assembly>,
}

/// A tool as it sits in its holder, for collision checks (decision 0016).
/// Lengths are millimetres from the tool's tip.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assembly {
    /// How far up from the tip it cuts.
    pub flute_length: f64,
    /// How far the tool sticks out of the holder: the holder's face is
    /// this far above the tip.
    pub stickout: f64,
    /// The plain shank's diameter, between the flutes and the holder.
    pub shank_diameter: f64,
    /// The holder's diameter.
    pub holder_diameter: f64,
    /// The holder's length, from its face towards the spindle.
    pub holder_length: f64,
}

impl Tool {
    /// The tool's assembly: as measured, or typical for its kind and size.
    #[must_use]
    pub fn assembly(&self) -> Assembly {
        self.assembly
            .unwrap_or_else(|| typical_assembly(&self.kind, self.diameter))
    }
}

/// Typical sizes for a tool nobody has measured: jobber drills, stub
/// length end mills, collet chucks sized to the shank. Made up from common
/// catalogue proportions to make the checks useful; measure the real tools
/// and enter them before trusting a collision check.
#[must_use]
pub fn typical_assembly(kind: &ToolKind, diameter: f64) -> Assembly {
    let d = diameter;
    // A collet chuck that takes the shank: ER20, ER32 or a larger one.
    let holder = |shank: f64| -> (f64, f64) {
        if shank <= 7.0 {
            (35.0, 50.0)
        } else if shank <= 13.0 {
            (50.0, 60.0)
        } else {
            (63.0, 65.0)
        }
    };
    let (flute, stickout, shank, holder_dims) = match kind {
        // An arbor-mounted cutter: short teeth, a body narrower than the
        // teeth, then the arbor.
        ToolKind::FaceMill => (6.0, 45.0, d * 0.8, (d.max(40.0), 40.0)),
        ToolKind::EndMill | ToolKind::BallMill => {
            let flute = (2.5 * d).max(8.0);
            (flute, flute + 1.5 * d + 10.0, d, holder(d))
        }
        ToolKind::Drill => {
            let flute = (10.0 * d).clamp(20.0, 120.0);
            (flute, flute + 15.0, d, holder(d))
        }
        ToolKind::SpotDrill => (2.0 * d, 2.0 * d + 20.0, d, holder(d)),
        ToolKind::Reamer => {
            let flute = 4.0 * d;
            (flute, flute + 30.0, d, holder(d))
        }
        // A tap in a tapping holder.
        ToolKind::Tap { .. } => (2.0 * d, 60.0, d, (40.0, 70.0)),
        // One tooth on a neck.
        ToolKind::ThreadMill { pitch } => (*pitch, 3.0 * d + 15.0, 0.7 * d, holder(d)),
        ToolKind::ChamferMill => (d / 2.0 + 2.0, 30.0, d, holder(d)),
        // A stylus on a probe body; nothing of it cuts, so nothing of it
        // counts as rubbing.
        ToolKind::Probe => (50.0, 50.0, d, (40.0, 80.0)),
        // A lathe tool's holder is not measured this way.
        ToolKind::TurningInsert | ToolKind::GroovingInsert | ToolKind::ThreadingInsert => {
            (10.0, 30.0, 20.0, (25.0, 100.0))
        }
    };
    Assembly {
        flute_length: flute,
        stickout,
        shank_diameter: shank,
        holder_diameter: holder_dims.0,
        holder_length: holder_dims.1,
    }
}

/// The default tool library of decision 0013, with conservative cutting
/// data for 6061 aluminium. Keys are tool numbers (T and H).
#[must_use]
pub fn default_tools() -> BTreeMap<u32, Tool> {
    let tool = |kind, diameter, rpm, feed, description: &str| Tool {
        flutes: None,
        kind,
        diameter,
        rpm,
        feed,
        description: description.to_owned(),
        assembly: None,
    };
    BTreeMap::from([
        (
            1,
            tool(
                ToolKind::SpotDrill,
                10.0,
                3000.0,
                200.0,
                "10 mm 90 deg spot drill",
            ),
        ),
        (2, tool(ToolKind::Drill, 5.0, 2500.0, 250.0, "5.0 mm drill")),
        (3, tool(ToolKind::Drill, 5.5, 2300.0, 250.0, "5.5 mm drill")),
        (4, tool(ToolKind::Drill, 6.6, 2000.0, 250.0, "6.6 mm drill")),
        (5, tool(ToolKind::Drill, 7.8, 1600.0, 220.0, "7.8 mm drill")),
        (
            6,
            tool(
                ToolKind::Tap {
                    thread: String::from("M6x1.0"),
                },
                6.0,
                600.0,
                600.0,
                "M6 x 1.0 tap",
            ),
        ),
        (
            7,
            tool(ToolKind::Reamer, 8.0, 400.0, 120.0, "8 mm H7 reamer"),
        ),
        (
            10,
            tool(ToolKind::FaceMill, 50.0, 6000.0, 1500.0, "50 mm face mill"),
        ),
        (
            11,
            tool(
                ToolKind::EndMill,
                10.0,
                8000.0,
                1200.0,
                "10 mm 3 flute end mill",
            ),
        ),
        (
            12,
            tool(
                ToolKind::EndMill,
                6.0,
                10000.0,
                900.0,
                "6 mm 3 flute end mill",
            ),
        ),
        (
            13,
            tool(
                ToolKind::EndMill,
                4.0,
                12000.0,
                600.0,
                "4 mm 3 flute end mill",
            ),
        ),
        (
            14,
            tool(
                ToolKind::ChamferMill,
                6.0,
                8000.0,
                600.0,
                "6 mm 90 deg chamfer mill",
            ),
        ),
    ])
}

/// The library an inch project starts with (decision 0057): the slots of
/// [`default_tools`] in inch sizes, with drills that match the Unified tap
/// drills and close-fit clearance holes. Lengths are millimetres here too.
#[must_use]
pub fn inch_tools() -> BTreeMap<u32, Tool> {
    let tool = |kind, inches: f64, rpm, feed, description: &str| Tool {
        flutes: None,
        kind,
        diameter: inches * 25.4,
        rpm,
        feed,
        description: description.to_owned(),
        assembly: None,
    };
    let tap = ToolKind::Tap {
        thread: String::from("1/4-20"),
    };
    BTreeMap::from([
        (
            1,
            tool(
                ToolKind::SpotDrill,
                0.375,
                3000.0,
                200.0,
                "3/8 in 90 deg spot drill",
            ),
        ),
        (
            2,
            tool(ToolKind::Drill, 0.201, 2500.0, 250.0, "No. 7 drill"),
        ),
        (
            3,
            tool(ToolKind::Drill, 0.265_625, 2000.0, 250.0, "17/64 in drill"),
        ),
        (4, tool(ToolKind::Drill, 0.257, 2000.0, 250.0, "F drill")),
        (
            5,
            tool(ToolKind::Drill, 0.3125, 1600.0, 220.0, "5/16 in drill"),
        ),
        (6, tool(tap, 0.25, 500.0, 635.0, "1/4-20 UNC tap")),
        (
            7,
            tool(ToolKind::Reamer, 0.3125, 400.0, 120.0, "5/16 in reamer"),
        ),
        (
            10,
            tool(ToolKind::FaceMill, 2.0, 6000.0, 1500.0, "2 in face mill"),
        ),
        (
            11,
            tool(
                ToolKind::EndMill,
                0.5,
                8000.0,
                1200.0,
                "1/2 in 3 flute end mill",
            ),
        ),
        (
            12,
            tool(
                ToolKind::EndMill,
                0.25,
                10000.0,
                900.0,
                "1/4 in 3 flute end mill",
            ),
        ),
        (
            13,
            tool(
                ToolKind::EndMill,
                0.125,
                12000.0,
                500.0,
                "1/8 in 3 flute end mill",
            ),
        ),
        (
            14,
            tool(
                ToolKind::ChamferMill,
                0.25,
                8000.0,
                600.0,
                "1/4 in 90 deg chamfer mill",
            ),
        ),
    ])
}

/// The tools a first lathe setup brings, numbered from 31 so they do not
/// take the mill tools' places. Cautious figures for free-machining steel.
#[must_use]
pub fn default_lathe_tools() -> BTreeMap<u32, Tool> {
    let tool = |kind, diameter, rpm, feed, description: &str| Tool {
        kind,
        diameter,
        rpm,
        feed,
        description: description.to_owned(),
        flutes: None,
        assembly: None,
    };
    BTreeMap::from([
        (
            31,
            tool(
                ToolKind::TurningInsert,
                1.6,
                1200.0,
                240.0,
                "roughing tool, 0.8 nose",
            ),
        ),
        (
            32,
            tool(
                ToolKind::TurningInsert,
                0.8,
                1500.0,
                150.0,
                "finishing tool, 0.4 nose",
            ),
        ),
        (
            33,
            tool(
                ToolKind::GroovingInsert,
                3.0,
                800.0,
                40.0,
                "3 mm grooving and parting tool",
            ),
        ),
        (
            34,
            tool(
                ToolKind::ThreadingInsert,
                0.2,
                500.0,
                500.0,
                "60 degree threading tool",
            ),
        ),
    ])
}

/// The raw stock: the part's bounding box grown by these allowances, in
/// millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stock {
    /// On each of the four sides.
    pub side: f64,
    /// Above the part's top.
    pub top: f64,
    /// Below the part's bottom.
    pub bottom: f64,
}

/// Which side of the part faces the spindle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// As modelled: the spindle looks down model −Z.
    Top,
    /// Turned over: the spindle looks up model +Z. Turned about model X
    /// unless the setup says Y.
    Bottom,
    /// The front (model −Y) faces the spindle: the part turned a quarter
    /// about model X, its top towards program +Y (decision 0019).
    Front,
    /// The back (model +Y) faces the spindle, turned a quarter about X.
    Back,
    /// The left (model −X) faces the spindle: turned a quarter about model
    /// Y, as a horizontal machine's B table turns it.
    Left,
    /// The right (model +X) faces the spindle, turned a quarter about Y.
    Right,
    /// Turned about model Y by the setup's `angle` (decision 0032): a face
    /// at any angle about the upright axis faces the spindle, as a B table
    /// turns it. 0° is the top, 90° the right, 270° the left.
    Turned,
}

impl Side {
    /// Its name in lower case, as files and commands spell it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Front => "front",
            Self::Back => "back",
            Self::Left => "left",
            Self::Right => "right",
            Self::Turned => "turned",
        }
    }

    /// `true` for the four sides reached by a quarter turn.
    #[must_use]
    pub const fn is_lateral(self) -> bool {
        matches!(self, Self::Front | Self::Back | Self::Left | Self::Right)
    }
}

/// The model axis a part turns about to show its bottom to the spindle.
/// Turned over by hand on a vertical machine it is usually X; turned by the
/// B table of a horizontal machine, it is the axis standing upright.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlipAxis {
    /// About model X: the back edge comes to the front.
    #[default]
    X,
    /// About model Y: the right edge comes to the left.
    Y,
}

impl FlipAxis {
    /// `true` for the default, so files only store the other one.
    #[must_use]
    pub fn is_x(&self) -> bool {
        *self == Self::X
    }
}

/// How a finishing cut reaches and leaves the wall (decision 0059).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeadStyle {
    /// A straight line square to the wall.
    #[default]
    Line,
    /// A quarter circle meeting the wall along the direction of travel.
    Arc,
}

impl LeadStyle {
    /// Whether it is the default.
    #[must_use]
    pub fn is_line(&self) -> bool {
        *self == Self::Line
    }
}

/// How the tool gets down to a level (decision 0059).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryStyle {
    /// The operation's own: a contour plunges in the air outside the
    /// stock, a pocket ramps.
    #[default]
    Auto,
    /// Straight down.
    Plunge,
    /// Down along the path, at a shallow angle.
    Ramp,
    /// Down a helix.
    Helix,
}

impl EntryStyle {
    /// Whether it is the default.
    #[must_use]
    pub fn is_auto(&self) -> bool {
        *self == Self::Auto
    }
}

/// Whether a setup at `own` can repeat at `offsets`.
fn repeat_check(own: u8, offsets: &[u8]) -> Result<(), String> {
    for (i, offset) in offsets.iter().enumerate() {
        if !(1..=6).contains(offset) {
            return Err(format!("work offsets are 1 (G54) to 6 (G59), not {offset}"));
        }
        if *offset == own || offsets.iter().take(i).any(|o| o == offset) {
            return Err(format!(
                "G{} is listed twice; each part needs its own work offset",
                53 + u32::from(*offset)
            ));
        }
    }
    Ok(())
}

/// Holding tabs left on a contour (decision 0060).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tabs {
    /// How many, spread evenly round the outline.
    pub count: u32,
    /// Each tab's width at its top, in millimetres.
    #[serde(default = "Tabs::usual_width")]
    pub width: f64,
    /// How high they stand above the bottom of the cut, in millimetres.
    #[serde(default = "Tabs::usual_height")]
    pub height: f64,
}

impl Tabs {
    fn usual_width() -> f64 {
        5.0
    }

    fn usual_height() -> f64 {
        1.5
    }
}

/// The shape of a surfacing operation's passes (decision 0070).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SurfacePattern {
    /// Straight passes along X.
    #[default]
    Parallel,
    /// One spiral out from the middle.
    Spiral,
    /// Spokes from the middle.
    Radial,
    /// A constant distance apart over the surface.
    Scallop,
    /// Changing gradually between two curves of a sketch.
    Morph,
}

impl SurfacePattern {
    /// Whether it is the default.
    #[must_use]
    pub fn is_parallel(&self) -> bool {
        *self == Self::Parallel
    }
}

/// What a lathe operation does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnKind {
    /// Faces the front end.
    Face,
    /// Takes the bulk off the outside in straight cuts.
    Rough,
    /// Follows the outline once.
    Finish,
    /// Cuts the grooves the other operations leave.
    Groove,
    /// Cuts the part off the bar.
    Part,
    /// Drills on the axis.
    Drill,
    /// Cuts an outside thread on a round face.
    Thread,
    /// Drills a hole off the axis with a live tool (mill-turn).
    LiveDrill,
}

/// A lathe setup: the part turns about a model axis through the origin,
/// held behind its far end (decision 0073).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LatheSetup {
    /// The model axis the spindle turns about; the front end is the one
    /// furthest along it.
    pub axis: crate::drawing::Axis,
    /// The bar's diameter.
    pub stock_diameter: f64,
    /// Stock ahead of the front end, to face off.
    pub face_stock: f64,
    /// Bar between the part's far end and the chuck's jaws.
    pub behind: f64,
}

/// The wire of a wire EDM setup (decision 0074).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WireSetup {
    /// The wire's diameter.
    pub diameter: f64,
    /// The spark gap on one side, which the cutting condition gives.
    pub gap: f64,
}

/// A setup turned by a tilting and a rotating table (decision 0075): the
/// part turns `c` degrees about Z, then tilts `a` degrees about X.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tilt {
    /// The A axis.
    pub a: f64,
    /// The C axis.
    pub c: f64,
    /// The machine's table turns there itself, rather than the operator
    /// holding the part that way.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub table: bool,
}

/// A cylinder turned by the A axis, engraved round (decision 0076).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WrapSetup {
    /// The cylinder's radius at its surface.
    pub radius: f64,
}

/// An operation in a setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum OperationDef {
    /// Every hole facing the spindle: spot, drill, tap and ream as needed.
    Holes,
    /// Follows the outline of a flat face with the cutter outside it, down
    /// to that face's depth or `depth`: the outside profile.
    Contour {
        /// The face whose outer boundary is followed, by its persistent name.
        face: String,
        /// The tool; by default the library's first end mill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
        /// Millimetres below Z0; by default the face's own depth.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        depth: Option<f64>,
        /// Cutter compensation with a wear value (decision 0058).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        compensation: bool,
        /// Tabs that keep the part joined to the stock.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tabs: Option<Tabs>,
        /// How the cut reaches and leaves the wall.
        #[serde(default, skip_serializing_if = "LeadStyle::is_line")]
        lead: LeadStyle,
        /// The arc's radius, or the line's length, in millimetres.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead_size: Option<f64>,
        /// How the tool gets down.
        #[serde(default, skip_serializing_if = "EntryStyle::is_auto")]
        entry: EntryStyle,
    },
    /// Clears a pocket, slot or keyway down to its floor: a flat face
    /// facing the spindle whose outer boundary is the pocket's wall.
    Pocket {
        /// The floor, by its persistent name.
        floor: String,
        /// The tool; by default the largest end mill that fits.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
        /// Millimetres the roughing leaves on the walls, taken off after by
        /// one full-depth finishing lap; none by default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        finish: Option<f64>,
        /// Rest machining (decision 0048): cut only what the earlier pocket
        /// operation on this floor could not reach, with a smaller end mill.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        rest: bool,
        /// Trochoidal slotting (decision 0049): clear a slot wider than the
        /// cutter by circles that advance along it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        trochoidal: bool,
        /// Adaptive clearing (decision 0050): hold the width of material
        /// the cutter takes near `step`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        adaptive: bool,
        /// Millimetres each trochoidal circle advances (by default a tenth
        /// of the cutter), or the width adaptive clearing takes (by default
        /// 0.15 of it).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        step: Option<f64>,
        /// Cutter compensation with a wear value on the finishing lap
        /// (decision 0058); needs `finish`.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        compensation: bool,
        /// How the finishing lap reaches and leaves the wall; needs `finish`.
        #[serde(default, skip_serializing_if = "LeadStyle::is_line")]
        lead: LeadStyle,
        /// The arc's radius, or the line's length, in millimetres.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead_size: Option<f64>,
        /// How the tool gets down.
        #[serde(default, skip_serializing_if = "EntryStyle::is_auto")]
        entry: EntryStyle,
    },
    /// Mills the 45° chamfers round every edge of a flat face (its outline
    /// and every hole and opening in it) with a 90° chamfer mill.
    Chamfer {
        /// The face whose edges are chamfered, by its persistent name.
        face: String,
        /// The chamfer's width in millimetres, as modelled.
        width: f64,
        /// The tool; by default the library's first chamfer mill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
    },
    /// Finishes the part's surface from the spindle's side with a ball end
    /// mill in parallel passes, stepping down in shallow levels (decision
    /// 0052).
    Surface {
        /// The ball end mill; by default the library's largest.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
        /// Millimetres between passes; by default a tenth of the cutter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stepover: Option<f64>,
        /// The shape of the passes.
        #[serde(default, skip_serializing_if = "SurfacePattern::is_parallel")]
        pattern: SurfacePattern,
        /// For morph: the sketch holding the two curves.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        curves: Option<u32>,
        /// Degrees the ball end mill leans towards +Y, for five-axis
        /// machines (decision 0077).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tilt: Option<f64>,
    },
    /// Clears the stock above the part, from the spindle's side, with a flat
    /// end mill in parallel passes by levels, leaving material for
    /// finishing (decision 0053).
    Rough {
        /// The end mill; by default the library's largest.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
        /// Millimetres between passes; by default 0.4 of the cutter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stepover: Option<f64>,
        /// The depth of a level; by default half the cutter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stepdown: Option<f64>,
        /// Millimetres left on the part; by default 0.5.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allowance: Option<f64>,
    },
    /// Follows the part's level lines with a ball end mill, for steep walls
    /// (decision 0054). Comes after 3D roughing or surfacing.
    Waterline {
        /// The ball end mill; by default the library's largest.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
        /// Millimetres between levels; by default a tenth of the cutter.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stepdown: Option<f64>,
    },
    /// Runs a ball end mill along the part's inside corners (decision 0054).
    /// Comes after 3D roughing or surfacing.
    Pencil {
        /// The ball end mill; by default the library's smallest.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
    },
    /// Engraves the lines, curves and text of a sketch along their centres
    /// (decision 0065).
    Engrave {
        /// The sketch, by its id. It must lie flat to the spindle.
        sketch: u32,
        /// Millimetres below the sketch's plane; by default 0.2.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        depth: Option<f64>,
        /// The tool; by default the library's first chamfer mill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
    },
    /// Mills a sloped flat wall with the side of a flat end mill, the tool
    /// leaning with the wall (decision 0077). Five axis.
    Swarf {
        /// The wall, by name.
        face: String,
        /// The tool; by default the library's longest-fluted end mill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
    },
    /// A wire EDM cut round one outline of a flat face (decision 0074).
    /// Only in a wire setup.
    Wire {
        /// The face, square to the wire, by name.
        face: String,
        /// Which outline: 0 the outside, 1 onwards its openings.
        #[serde(default)]
        hole: u32,
        /// The lead-in's length in millimetres; 5 by default.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead: Option<f64>,
        /// Degrees the wire leans: positive makes the top larger.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        taper: Option<f64>,
        /// Four-axis: the face whose outline the upper guide follows.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top: Option<String>,
    },
    /// A lathe operation (decision 0073). Only in a lathe setup.
    Turn {
        /// What it does.
        kind: TurnKind,
        /// The tool; by default the library's first that suits.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
        /// Roughing: the depth of a cut on the radius. Drilling: how deep.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cut_depth: Option<f64>,
        /// Roughing: what is left for finishing.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        allowance: Option<f64>,
        /// Threading: the pitch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pitch: Option<f64>,
        /// Threading and live drilling: the round face, by name.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        face: Option<String>,
    },
    /// Measures one face with a touch probe (decision 0071): a flat face
    /// square to X, Y or Z, or the wall of a round hole.
    Probe {
        /// The face, by its persistent name.
        face: String,
        /// Write the measurement into the setup's work offset instead of
        /// checking it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        set_offset: bool,
        /// For a check: the most it may be out, in millimetres; 0.05.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tolerance: Option<f64>,
        /// The probe; by default the library's first.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
    },
    /// Faces the stock down to the part's face on the side machined.
    Face {
        /// The tool; by default the library's first face mill.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<u32>,
    },
}

impl OperationDef {
    /// Whether it leans the tool, which needs five-axis posting and checks.
    #[must_use]
    pub fn leans(&self) -> bool {
        matches!(
            self,
            Self::Swarf { .. } | Self::Surface { tilt: Some(_), .. }
        )
    }
}

/// An operation with its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OperationEntry {
    /// Never reused.
    pub id: u32,
    /// What it does.
    pub operation: OperationDef,
}

/// One setup: how the part sits on the machine, and what is cut there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDef {
    /// Such as `Setup 1 (top)`.
    pub name: String,
    /// Which side is machined.
    pub side: Side,
    /// 1 (G54) to 6 (G59).
    pub work_offset: u8,
    /// Further work offsets the same program runs at, for identical parts
    /// held side by side (decision 0062).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub repeat: Vec<u8>,
    /// Whether each tool does all its work on every part before the next
    /// tool, rather than finishing one part before the next.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub repeat_by_tool: bool,
    /// For the bottom side: the model axis the part is turned about.
    #[serde(default, skip_serializing_if = "FlipAxis::is_x")]
    pub flip_about: FlipAxis,
    /// The rotary table's B angle in degrees for this side, when the part
    /// stays clamped and the table turns it to the spindle. `None` when the
    /// part is clamped by hand for this setup.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<f64>,
    /// For a turned setup: the angle in degrees the part is turned about
    /// model Y to bring its face to the spindle (decision 0032).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<f64>,
    /// The body it machines, by the feature that made it (decision 0036).
    /// Without it, the only body.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<crate::FeatureId>,
    /// The vise holding the part, so the simulation can check that no tool
    /// touches its jaws (decision 0020). `None`: no fixture is checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vise: Option<Vise>,
    /// Clamps and plates beside the vise (decision 0038).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fixtures: Vec<Fixture>,
    /// A lathe setup rather than a milling one (decision 0073).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lathe: Option<LatheSetup>,
    /// A wire EDM setup (decision 0074).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wire: Option<WireSetup>,
    /// Any orientation, for a side set up as `turned` (decision 0075).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tilt: Option<Tilt>,
    /// A wrapped fourth-axis setup (decision 0076).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wrap: Option<WrapSetup>,
    /// In machining order.
    pub operations: Vec<OperationEntry>,
}

/// A machine vise, in the setup's program coordinates: two jaws gripping
/// the stock's faces across one axis, from the stock's bottom up to `grip`
/// (decision 0020).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vise {
    /// How much of the stock's height the jaws hold, in millimetres, from
    /// its bottom up.
    pub grip: f64,
    /// The program axis the jaws run along: `x` (the jaws clamp the front
    /// and back faces) or `y`.
    #[serde(default, skip_serializing_if = "JawAxis::is_x")]
    pub along: JawAxis,
    /// Each jaw's thickness away from the stock, in millimetres.
    #[serde(default = "default_jaw")]
    pub jaw: f64,
    /// How far below the stock's bottom the vise's fixed body stands, in
    /// millimetres: its top is a floor between the parallels, along the
    /// whole simulated area (decision 0020). `None`: no floor is checked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<f64>,
}

/// A clamp, step block or plate, in the setup's program coordinates, solid
/// from its top down (decision 0038). Enter it at least as large as it is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    /// What it is called, unique in its setup.
    pub name: String,
    /// X of its middle.
    pub x: f64,
    /// Y of its middle.
    pub y: f64,
    /// Program Z of its top.
    pub top: f64,
    /// Its outline seen from the spindle.
    pub shape: FixtureShape,
}

/// A fixture's outline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureShape {
    /// A rectangle along X and Y.
    Box {
        /// Its size along X.
        width: f64,
        /// Its size along Y.
        length: f64,
    },
    /// An upright cylinder.
    Cylinder {
        /// Across it.
        diameter: f64,
    },
}

impl Fixture {
    /// Checks the values the editing commands must keep.
    ///
    /// # Errors
    ///
    /// The first broken rule, in words.
    pub fn check(&self) -> Result<(), String> {
        if self.name.trim().is_empty()
            || self.name.len() > 60
            || self.name.chars().any(char::is_control)
        {
            return Err(String::from(
                "a fixture needs a name of at most 60 characters",
            ));
        }
        if ![self.x, self.y, self.top]
            .iter()
            .all(|v| v.is_finite() && v.abs() <= 10_000.0)
        {
            return Err(format!(
                "{}: its position must be within 10000 mm",
                self.name
            ));
        }
        let sizes = match self.shape {
            FixtureShape::Box { width, length } => vec![width, length],
            FixtureShape::Cylinder { diameter } => vec![diameter],
        };
        if !sizes
            .iter()
            .all(|v| v.is_finite() && *v > 0.0 && *v <= 10_000.0)
        {
            return Err(format!("{}: its sizes must be more than zero", self.name));
        }
        Ok(())
    }
}

/// The program axis a vise's jaws run along.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JawAxis {
    /// Along X: the jaws clamp the stock's front and back.
    #[default]
    X,
    /// Along Y: the jaws clamp its left and right.
    Y,
}

impl JawAxis {
    /// `true` for the default, so files only store the other one.
    #[must_use]
    pub fn is_x(&self) -> bool {
        *self == Self::X
    }
}

/// A typical machine vise jaw: 25 mm thick.
pub const DEFAULT_JAW: f64 = 25.0;

/// The stock sits on two parallels under its clamped faces, each this
/// thick, standing against the jaws (decision 0020): a tool going below
/// the stock's bottom over them hits them.
pub const PARALLEL: f64 = 4.0;

const fn default_jaw() -> f64 {
    DEFAULT_JAW
}

impl Vise {
    /// Checks the values are usable.
    ///
    /// # Errors
    ///
    /// A reason when the grip or the jaw is not a positive number in range.
    pub fn check(&self) -> Result<(), String> {
        if !(self.grip.is_finite() && self.grip > 0.0 && self.grip <= 500.0) {
            return Err(format!(
                "the vise's grip must be above 0 and at most 500 mm, not {}",
                self.grip
            ));
        }
        if !(self.jaw.is_finite() && self.jaw >= 1.0 && self.jaw <= 200.0) {
            return Err(format!(
                "a vise jaw must be 1 to 200 mm thick, not {}",
                self.jaw
            ));
        }
        if let Some(body) = self.body
            && !(body.is_finite() && body > 0.0 && body <= 500.0)
        {
            return Err(format!(
                "the vise body must be above 0 and at most 500 mm below the stock, not {body}"
            ));
        }
        Ok(())
    }
}

/// A setup with its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupEntry {
    /// Never reused.
    pub id: u32,
    /// The setup.
    pub setup: SetupDef,
}

/// All CAM definitions of a document.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cam {
    /// The raw stock, if set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stock: Option<Stock>,
    /// The tool library, by tool number.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tools: BTreeMap<u32, Tool>,
    /// The stock material the speeds and feeds were last set for
    /// (decision 0061).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
    /// Setups in machining order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setups: Vec<SetupEntry>,
    #[serde(default)]
    next_setup: u32,
    #[serde(default)]
    next_operation: u32,
}

/// A change to the CAM definitions.
#[derive(Debug, Clone, PartialEq)]
pub enum CamEdit {
    /// Sets the stock allowances.
    SetStock(Stock),
    /// Adds a setup at the end. An empty tool library gets the defaults.
    AddSetup {
        /// Its name; empty gives `Setup N (top)` or `(bottom)`.
        name: String,
        /// Which side.
        side: Side,
        /// 1 (G54) to 6 (G59).
        work_offset: u8,
        /// For the bottom side: the axis it is turned about.
        flip_about: FlipAxis,
        /// The B angle, when the table turns the part to the spindle.
        index: Option<f64>,
        /// For a turned setup: the angle about model Y (decision 0032).
        angle: Option<f64>,
    },
    /// Adds a lathe setup at the end (decision 0073).
    AddLatheSetup {
        /// Its name; empty gives `Setup N (lathe)`.
        name: String,
        /// How the part is held.
        lathe: LatheSetup,
        /// 1 (G54) to 6 (G59).
        work_offset: u8,
    },
    /// Adds a wire EDM setup at the end (decision 0074).
    AddWireSetup {
        /// Its name; empty gives `Setup N (wire)`.
        name: String,
        /// The wire.
        wire: WireSetup,
        /// 1 (G54) to 6 (G59).
        work_offset: u8,
    },
    /// Adds a wrapped fourth-axis setup at the end (decision 0076).
    AddWrapSetup {
        /// Its name; empty gives `Setup N (wrap)`.
        name: String,
        /// The cylinder.
        wrap: WrapSetup,
        /// 1 (G54) to 6 (G59).
        work_offset: u8,
    },
    /// Sets a setup's table orientation (decision 0075), or takes it away.
    SetTilt {
        /// The setup.
        setup: u32,
        /// The orientation.
        tilt: Option<Tilt>,
    },
    /// Removes a setup and its operations.
    RemoveSetup(u32),
    /// Sets the further work offsets a setup repeats at (decision 0062).
    SetRepeat {
        /// The setup.
        setup: u32,
        /// The offsets beside its own, 1 to 6, in the order machined.
        offsets: Vec<u8>,
        /// Tool by tool instead of part by part.
        by_tool: bool,
    },
    /// Adds an operation at the end of a setup.
    AddOperation {
        /// The setup.
        setup: u32,
        /// The operation.
        operation: OperationDef,
    },
    /// Adds several operations at the end of a setup, in order, as one
    /// edit (such as those found by feature detection).
    AddOperations {
        /// The setup.
        setup: u32,
        /// The operations.
        operations: Vec<OperationDef>,
    },
    /// Replaces an operation's definition; it keeps its id and place.
    SetOperation {
        /// The setup.
        setup: u32,
        /// The operation's id.
        operation: u32,
        /// Its new definition.
        definition: OperationDef,
    },
    /// Removes an operation.
    RemoveOperation {
        /// The setup.
        setup: u32,
        /// The operation.
        operation: u32,
    },
    /// Adds or replaces a tool.
    SetTool {
        /// Its number.
        number: u32,
        /// The tool.
        tool: Tool,
    },
    /// Removes a tool.
    RemoveTool(u32),
    /// Sets speeds and feeds for a stock material (decision 0061).
    ApplyMaterial {
        /// The material's id in [`crate::materials::MATERIALS`].
        material: String,
        /// What the tools are made of.
        tooling: crate::materials::Tooling,
        /// One tool, or every tool.
        tool: Option<u32>,
        /// The fastest the spindle turns.
        max_rpm: f64,
    },
    /// Chooses the body a setup machines, or `None` for the only one.
    SetBody {
        /// The setup.
        setup: u32,
        /// The feature that made the body.
        body: Option<crate::FeatureId>,
    },
    /// Adds a fixture to a setup.
    AddFixture {
        /// The setup.
        setup: u32,
        /// The fixture.
        fixture: Fixture,
    },
    /// Removes a setup's fixture by name.
    RemoveFixture {
        /// The setup.
        setup: u32,
        /// Its name.
        name: String,
    },
    /// Sets or removes a setup's vise.
    SetVise {
        /// The setup.
        setup: u32,
        /// The vise, or `None` to remove it.
        vise: Option<Vise>,
    },
}

impl Cam {
    /// Whether nothing is defined.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.stock.is_none() && self.tools.is_empty() && self.setups.is_empty()
    }

    /// One setup.
    #[must_use]
    pub fn setup(&self, id: u32) -> Option<&SetupDef> {
        self.setups.iter().find(|e| e.id == id).map(|e| &e.setup)
    }

    /// Applies an edit. Returns the id of anything it created.
    ///
    /// # Errors
    ///
    /// A readable reason; nothing changes then.
    pub fn apply(&mut self, edit: CamEdit) -> Result<Option<u32>, String> {
        let mut trial = self.clone();
        let created = trial.apply_unchecked(edit)?;
        trial.check()?;
        *self = trial;
        Ok(created)
    }

    fn apply_unchecked(&mut self, edit: CamEdit) -> Result<Option<u32>, String> {
        match edit {
            CamEdit::SetStock(stock) => self.stock = Some(stock),
            CamEdit::AddSetup {
                name,
                side,
                work_offset,
                flip_about,
                index,
                angle,
            } => {
                if self.tools.is_empty() {
                    self.tools = default_tools();
                }
                let id = self.next_setup;
                self.next_setup = self.next_setup.saturating_add(1);
                let name = if name.trim().is_empty() {
                    format!("Setup {} ({})", self.setups.len() + 1, side.name())
                } else {
                    name
                };
                self.setups.push(SetupEntry {
                    id,
                    setup: SetupDef {
                        name,
                        side,
                        work_offset,
                        flip_about,
                        index,
                        angle,
                        wrap: None,
                        tilt: None,
                        wire: None,
                        lathe: None,
                        repeat: Vec::new(),
                        repeat_by_tool: false,
                        vise: None,
                        body: None,
                        fixtures: Vec::new(),
                        operations: Vec::new(),
                    },
                });
                return Ok(Some(id));
            }
            CamEdit::SetBody { setup, body } => {
                self.setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?
                    .setup
                    .body = body;
            }
            CamEdit::AddLatheSetup {
                name,
                lathe,
                work_offset,
            } => {
                let finite = [lathe.stock_diameter, lathe.face_stock, lathe.behind]
                    .iter()
                    .all(|v| v.is_finite());
                if !(finite
                    && lathe.stock_diameter > 0.0
                    && lathe.stock_diameter <= 1000.0
                    && (0.0..=20.0).contains(&lathe.face_stock)
                    && (0.0..=500.0).contains(&lathe.behind))
                {
                    return Err(String::from(
                        "a lathe setup needs a bar up to 1000 mm, up to 20 mm of facing stock \
                         and up to 500 mm behind the part",
                    ));
                }
                if !(1..=6).contains(&work_offset) {
                    return Err(format!(
                        "the work offset is 1 (G54) to 6 (G59), not {work_offset}"
                    ));
                }
                for (number, tool) in default_lathe_tools() {
                    let has = self
                        .tools
                        .values()
                        .any(|t| t.kind == tool.kind && (t.diameter - tool.diameter).abs() < 1e-9);
                    if !has && !self.tools.contains_key(&number) {
                        self.tools.insert(number, tool);
                    }
                }
                let id = self.next_setup;
                self.next_setup = id.saturating_add(1);
                let name = if name.is_empty() {
                    format!("Setup {} (lathe)", self.setups.len() + 1)
                } else {
                    name
                };
                self.setups.push(SetupEntry {
                    id,
                    setup: SetupDef {
                        name,
                        side: Side::Top,
                        work_offset,
                        repeat: Vec::new(),
                        repeat_by_tool: false,
                        flip_about: FlipAxis::X,
                        index: None,
                        angle: None,
                        body: None,
                        vise: None,
                        fixtures: Vec::new(),
                        wrap: None,
                        tilt: None,
                        wire: None,
                        lathe: Some(lathe),
                        operations: Vec::new(),
                    },
                });
                return Ok(Some(id));
            }
            CamEdit::AddWireSetup {
                name,
                wire,
                work_offset,
            } => {
                if !(wire.diameter.is_finite()
                    && (0.02..=0.5).contains(&wire.diameter)
                    && wire.gap.is_finite()
                    && (0.0..=0.2).contains(&wire.gap))
                {
                    return Err(String::from(
                        "a wire is 0.02 to 0.5 mm across, with a spark gap of 0 to 0.2 mm",
                    ));
                }
                if !(1..=6).contains(&work_offset) {
                    return Err(format!(
                        "the work offset is 1 (G54) to 6 (G59), not {work_offset}"
                    ));
                }
                let id = self.next_setup;
                self.next_setup = id.saturating_add(1);
                let name = if name.is_empty() {
                    format!("Setup {} (wire)", self.setups.len() + 1)
                } else {
                    name
                };
                self.setups.push(SetupEntry {
                    id,
                    setup: SetupDef {
                        name,
                        side: Side::Top,
                        work_offset,
                        repeat: Vec::new(),
                        repeat_by_tool: false,
                        flip_about: FlipAxis::X,
                        index: None,
                        angle: None,
                        body: None,
                        vise: None,
                        fixtures: Vec::new(),
                        lathe: None,
                        wrap: None,
                        tilt: None,
                        wire: Some(wire),
                        operations: Vec::new(),
                    },
                });
                return Ok(Some(id));
            }
            CamEdit::AddWrapSetup {
                name,
                wrap,
                work_offset,
            } => {
                if !(wrap.radius.is_finite() && (1.0..=500.0).contains(&wrap.radius)) {
                    return Err(format!(
                        "a cylinder's radius is from 1 to 500 mm, not {}",
                        wrap.radius
                    ));
                }
                if !(1..=6).contains(&work_offset) {
                    return Err(format!(
                        "the work offset is 1 (G54) to 6 (G59), not {work_offset}"
                    ));
                }
                if self.tools.is_empty() {
                    self.tools = default_tools();
                }
                let id = self.next_setup;
                self.next_setup = id.saturating_add(1);
                let name = if name.is_empty() {
                    format!("Setup {} (wrap)", self.setups.len() + 1)
                } else {
                    name
                };
                self.setups.push(SetupEntry {
                    id,
                    setup: SetupDef {
                        name,
                        side: Side::Top,
                        work_offset,
                        repeat: Vec::new(),
                        repeat_by_tool: false,
                        flip_about: FlipAxis::X,
                        index: None,
                        angle: None,
                        body: None,
                        vise: None,
                        fixtures: Vec::new(),
                        wrap: Some(wrap),
                        tilt: None,
                        wire: None,
                        lathe: None,
                        operations: Vec::new(),
                    },
                });
                return Ok(Some(id));
            }
            CamEdit::SetTilt { setup, tilt } => {
                let entry = self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?;
                if let Some(t) = tilt {
                    if !(t.a.is_finite()
                        && t.c.is_finite()
                        && (-120.0..=120.0).contains(&t.a)
                        && (0.0..360.0).contains(&t.c))
                    {
                        return Err(String::from(
                            "A is from -120 to 120 degrees and C from 0 up to 360",
                        ));
                    }
                    if entry.setup.lathe.is_some() || entry.setup.wire.is_some() {
                        return Err(String::from("only a milling setup is tilted"));
                    }
                    entry.setup.side = Side::Turned;
                    entry.setup.angle = None;
                    entry.setup.index = None;
                }
                entry.setup.tilt = tilt;
            }
            CamEdit::RemoveSetup(id) => {
                let before = self.setups.len();
                self.setups.retain(|e| e.id != id);
                if self.setups.len() == before {
                    return Err(format!("there is no setup {id}"));
                }
            }
            CamEdit::AddOperation { setup, operation } => {
                let id = self.next_operation;
                self.next_operation = self.next_operation.saturating_add(1);
                let entry = self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?;
                entry
                    .setup
                    .operations
                    .push(OperationEntry { id, operation });
                return Ok(Some(id));
            }
            CamEdit::AddOperations { setup, operations } => {
                let entry = self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?;
                if operations.is_empty() {
                    return Err(String::from("there are no operations to add"));
                }
                for operation in operations {
                    let id = self.next_operation;
                    self.next_operation = self.next_operation.saturating_add(1);
                    entry
                        .setup
                        .operations
                        .push(OperationEntry { id, operation });
                }
            }
            CamEdit::SetOperation {
                setup,
                operation,
                definition,
            } => {
                self.setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?
                    .setup
                    .operations
                    .iter_mut()
                    .find(|o| o.id == operation)
                    .ok_or_else(|| format!("setup {setup} has no operation {operation}"))?
                    .operation = definition;
            }
            CamEdit::RemoveOperation { setup, operation } => {
                let entry = self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?;
                let before = entry.setup.operations.len();
                entry.setup.operations.retain(|o| o.id != operation);
                if entry.setup.operations.len() == before {
                    return Err(format!("setup {setup} has no operation {operation}"));
                }
            }
            CamEdit::SetTool { number, tool } => {
                self.tools.insert(number, tool);
            }
            CamEdit::ApplyMaterial {
                material,
                tooling,
                tool,
                max_rpm,
            } => {
                let data = crate::materials::find(&material)
                    .ok_or_else(|| format!("there is no material {material:?}"))?;
                if !(max_rpm.is_finite() && max_rpm >= 100.0) {
                    return Err(format!(
                        "the spindle's top speed must be at least 100 rpm, not {max_rpm}"
                    ));
                }
                if let Some(number) = tool
                    && !self.tools.contains_key(&number)
                {
                    return Err(format!("there is no tool {number}"));
                }
                if self.tools.is_empty() {
                    return Err(String::from(
                        "there are no tools yet; add a setup or a tool",
                    ));
                }
                for (number, entry) in &mut self.tools {
                    if tool.is_some_and(|t| t != *number) {
                        continue;
                    }
                    if let Some((rpm, feed)) =
                        crate::materials::cutting_data(data, tooling, entry, max_rpm)
                    {
                        entry.rpm = rpm;
                        entry.feed = feed;
                    }
                }
                self.material = Some(material);
            }
            CamEdit::RemoveTool(number) => {
                if self.tools.remove(&number).is_none() {
                    return Err(format!("there is no tool {number}"));
                }
            }
            CamEdit::AddFixture { setup, fixture } => {
                fixture.check()?;
                let def = &mut self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?
                    .setup;
                if def.fixtures.iter().any(|f| f.name == fixture.name) {
                    return Err(format!("there is already a fixture {:?}", fixture.name));
                }
                def.fixtures.push(fixture);
            }
            CamEdit::RemoveFixture { setup, name } => {
                let def = &mut self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?
                    .setup;
                let before = def.fixtures.len();
                def.fixtures.retain(|f| f.name != name);
                if def.fixtures.len() == before {
                    return Err(format!("there is no fixture {name:?}"));
                }
            }
            CamEdit::SetRepeat {
                setup,
                offsets,
                by_tool,
            } => {
                let entry = self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?;
                repeat_check(entry.setup.work_offset, &offsets)?;
                entry.setup.repeat_by_tool = by_tool && !offsets.is_empty();
                entry.setup.repeat = offsets;
            }
            CamEdit::SetVise { setup, vise } => {
                if let Some(vise) = &vise {
                    vise.check()?;
                }
                let entry = self
                    .setups
                    .iter_mut()
                    .find(|e| e.id == setup)
                    .ok_or_else(|| format!("there is no setup {setup}"))?;
                entry.setup.vise = vise;
            }
        }
        Ok(None)
    }

    /// Checks every rule the edits keep. Used after loading a file too.
    ///
    /// # Errors
    ///
    /// The first broken rule, in words.
    pub fn check(&self) -> Result<(), String> {
        if let Some(stock) = self.stock {
            for (what, value) in [
                ("side", stock.side),
                ("top", stock.top),
                ("bottom", stock.bottom),
            ] {
                if !(value.is_finite() && (0.0..=1000.0).contains(&value)) {
                    return Err(format!(
                        "the stock's {what} allowance must be 0 to 1000 mm, not {value}"
                    ));
                }
            }
        }
        for entry in &self.setups {
            let def = &entry.setup;
            match (def.side, def.angle) {
                (Side::Turned, Some(a)) if a.is_finite() && (-360.0..=360.0).contains(&a) => {}
                (Side::Turned, Some(a)) => {
                    return Err(format!(
                        "{}: the turn must be a number of degrees from -360 to 360, not {a}",
                        def.name
                    ));
                }
                (Side::Turned, None) if def.tilt.is_none() => {
                    return Err(format!("{}: a turned setup needs its angle", def.name));
                }
                (_, Some(_)) => {
                    return Err(format!(
                        "{}: only a turned setup has an angle; this one is on the {}",
                        def.name,
                        def.side.name()
                    ));
                }
                (_, None) => {}
            }
            for fixture in &def.fixtures {
                fixture.check().map_err(|e| format!("{}: {e}", def.name))?;
            }
            if let Some(vise) = &entry.setup.vise {
                vise.check()
                    .map_err(|e| format!("{}: {e}", entry.setup.name))?;
            }
        }
        for (number, tool) in &self.tools {
            if let ToolKind::ThreadMill { pitch } = tool.kind
                && !(pitch.is_finite() && pitch > 0.0 && pitch <= 10.0)
            {
                return Err(format!(
                    "tool {number}'s pitch must be more than 0 and at most 10 mm, not {pitch}"
                ));
            }
            if *number == 0 || *number > 999 {
                return Err(format!("tool numbers run from 1 to 999, not {number}"));
            }
            for (what, value) in [
                ("diameter", tool.diameter),
                ("spindle speed", tool.rpm),
                ("feed", tool.feed),
            ] {
                // A probe never turns, so its spindle speed may be zero.
                let still = tool.kind == ToolKind::Probe && what == "spindle speed";
                if !(value.is_finite() && (value > 0.0 || still && value >= 0.0)) {
                    return Err(format!(
                        "tool {number}'s {what} must be more than zero, not {value}"
                    ));
                }
            }
            if tool.description.chars().any(char::is_control) || tool.description.len() > 200 {
                return Err(format!("tool {number}'s description is not plain text"));
            }
            if let Some(a) = tool.assembly {
                for (what, value) in [
                    ("flute length", a.flute_length),
                    ("stick-out", a.stickout),
                    ("shank diameter", a.shank_diameter),
                    ("holder diameter", a.holder_diameter),
                    ("holder length", a.holder_length),
                ] {
                    if !(value.is_finite() && value > 0.0 && value <= 2000.0) {
                        return Err(format!(
                            "tool {number}'s {what} must be more than zero, not {value}"
                        ));
                    }
                }
                if a.stickout < a.flute_length {
                    return Err(format!(
                        "tool {number} sticks out {} mm but cuts {} mm: the flutes would be inside the holder",
                        a.stickout, a.flute_length
                    ));
                }
            }
        }
        let mut setup_ids = std::collections::BTreeSet::new();
        let mut operation_ids = std::collections::BTreeSet::new();
        for entry in &self.setups {
            if entry.id >= self.next_setup || !setup_ids.insert(entry.id) {
                return Err(format!("setup {} has a damaged id", entry.id));
            }
            let setup = &entry.setup;
            if !(1..=6).contains(&setup.work_offset) {
                return Err(format!(
                    "work offset {} is not between 1 (G54) and 6 (G59)",
                    setup.work_offset
                ));
            }
            if setup.name.trim().is_empty()
                || setup.name.len() > 200
                || setup.name.chars().any(char::is_control)
            {
                return Err(format!("setup {} needs a plain-text name", entry.id));
            }
            if let Some(angle) = setup.index
                && !(angle.is_finite() && (0.0..360.0).contains(&angle))
            {
                return Err(format!(
                    "setup {}'s B angle must be from 0 up to 360 degrees, not {angle}",
                    entry.id
                ));
            }
            for op in &setup.operations {
                if op.id >= self.next_operation || !operation_ids.insert(op.id) {
                    return Err(format!("operation {} has a damaged id", op.id));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn setups_tools_and_operations() {
        let mut cam = Cam::default();
        let top = cam
            .apply(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        assert_eq!(
            cam.tools.len(),
            12,
            "the first setup brings the default library"
        );
        assert_eq!(cam.setup(top).unwrap().name, "Setup 1 (top)");
        let op = cam
            .apply(CamEdit::AddOperation {
                setup: top,
                operation: OperationDef::Holes,
            })
            .unwrap()
            .unwrap();
        cam.apply(CamEdit::SetStock(Stock {
            side: 2.0,
            top: 2.0,
            bottom: 3.0,
        }))
        .unwrap();
        let before = cam.clone();
        for (bad, expected) in [
            (
                CamEdit::AddSetup {
                    name: String::new(),
                    side: Side::Bottom,
                    work_offset: 7,
                    flip_about: FlipAxis::X,
                    index: None,
                    angle: None,
                },
                "work offset",
            ),
            (
                CamEdit::AddSetup {
                    name: String::new(),
                    side: Side::Bottom,
                    work_offset: 2,
                    flip_about: FlipAxis::Y,
                    index: Some(360.0),
                    angle: None,
                },
                "B angle",
            ),
            (
                CamEdit::RemoveOperation {
                    setup: top,
                    operation: op + 5,
                },
                "no operation",
            ),
            (
                CamEdit::SetStock(Stock {
                    side: -1.0,
                    top: 0.0,
                    bottom: 0.0,
                }),
                "allowance",
            ),
            (CamEdit::RemoveTool(99), "no tool"),
            (
                CamEdit::SetTool {
                    number: 20,
                    tool: Tool {
                        flutes: None,
                        kind: ToolKind::EndMill,
                        diameter: 0.0,
                        rpm: 1.0,
                        feed: 1.0,
                        description: String::new(),
                        assembly: None,
                    },
                },
                "diameter",
            ),
        ] {
            let error = cam.apply(bad).unwrap_err();
            assert!(error.contains(expected), "{error}");
        }
        assert_eq!(cam, before, "refused edits change nothing");
        let text = serde_json::to_string(&cam).unwrap();
        let back: Cam = serde_json::from_str(&text).unwrap();
        assert_eq!(back, cam);
        assert_eq!(back.check(), Ok(()));
    }
}
