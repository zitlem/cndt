// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3: turning (decision 0073). Operations on a lathe setup become the
//! neutral toolpath, with X the radius and Z along the spindle axis. Feeds
//! are millimetres per minute at a fixed spindle speed.

mod profile;

use cndt_cam_core::{Coolant, Event, Move, Operation, Program, SpindleDirection, Step};
use cndt_geom::Point3;
use cndt_kernel::Kernel;
use cndt_model::cam::{LatheSetup, OperationDef, SetupEntry, Tool, ToolKind, TurnKind};
use cndt_model::drawing::Axis;
use cndt_model::{Document, Rebuilt};

pub use profile::{Profile, STATION, turned};

/// Room kept between a rapid and the stock.
pub const CLEAR: f64 = 2.0;
/// The default depth of a roughing cut, on the radius.
const CUT_DEPTH: f64 = 2.0;
/// The default stock left on a roughed diameter for finishing.
const ALLOWANCE: f64 = 0.4;
/// The most a facing cut takes.
const FACE_DEPTH: f64 = 1.0;
/// Thread depth of an external ISO metric thread, in pitches (ISO 68-1).
const THREAD_DEPTH: f64 = 0.613_4;

/// A planned turning program.
#[derive(Debug, Clone)]
pub struct Turned {
    /// The toolpath.
    pub program: Program,
    /// Things the user should know.
    pub notes: Vec<String>,
    /// The part's outline it was planned from.
    pub profile: Profile,
    /// The lathe setup.
    pub setup: LatheSetup,
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Rounded away from the part.
fn up(v: f64) -> f64 {
    (v * 1000.0 - 1e-6).ceil() / 1000.0
}

fn at(x: f64, z: f64) -> Point3 {
    Point3::new(round3(x), 0.0, round3(z))
}

fn rapid(steps: &mut Vec<Step>, x: f64, z: f64) {
    steps.push(Step::Move(Move::Rapid { to: at(x, z) }));
}

fn feed_to(steps: &mut Vec<Step>, x: f64, z: f64, feed: f64) {
    steps.push(Step::Move(Move::Linear { to: at(x, z), feed }));
}

/// Where the tool waits, clear of the stock in both directions.
fn safe_point(setup: &LatheSetup) -> (f64, f64) {
    (setup.stock_diameter / 2.0 + 5.0, setup.face_stock + 5.0)
}

fn start(number: u32, tool: &Tool, spin: bool) -> Vec<Step> {
    let mut steps = vec![
        Step::Event(Event::Home),
        Step::Event(Event::ToolChange {
            number,
            description: if tool.description.is_empty() {
                format!("tool {number}")
            } else {
                tool.description.clone()
            },
        }),
    ];
    if spin {
        steps.push(Step::Event(Event::SpindleOn {
            rpm: tool.rpm,
            direction: SpindleDirection::Clockwise,
        }));
        steps.push(Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }));
    }
    steps
}

fn finish_steps(steps: &mut Vec<Step>) {
    steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
    steps.push(Step::Event(Event::SpindleOff));
}

/// The nose centre's radius at each station when a nose of radius `nose`
/// follows `outline` with `extra` left on, the two-dimensional drop cutter.
/// Ahead of the part there is nothing; behind it the last radius goes on.
fn nose_path(outline: &[f64], nose: f64, extra: f64) -> Vec<f64> {
    // A station is as wide as a step's face can be placed: each takes its
    // neighbours' radius, so the straight move up a shoulder stands off it.
    let widened: Vec<f64> = (0..outline.len())
        .map(|i| {
            outline
                .get(i.saturating_sub(1)..(i + 2).min(outline.len()))
                .unwrap_or_default()
                .iter()
                .copied()
                .fold(0.0, f64::max)
        })
        .collect();
    let outline = widened.as_slice();
    let reach = (nose / STATION).floor() as usize;
    (0..outline.len())
        .map(|i| {
            let mut best = 0.0_f64;
            for k in 0..=reach {
                let dz = k as f64 * STATION;
                let lift = (nose * nose - dz * dz).max(0.0).sqrt();
                for j in [i.checked_sub(k), Some(i + k)].into_iter().flatten() {
                    let r = outline.get(j).or_else(|| outline.last()).copied();
                    if let Some(r) = r {
                        best = best.max(r + extra + lift);
                    }
                }
            }
            best
        })
        .collect()
}

/// Points of `(x, z)` with those on a straight line between their
/// neighbours left out.
fn straightened(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut from = 0;
    while let Some(&a) = points.get(from) {
        out.push(a);
        let mut to = from + 1;
        while let Some(&b) = points.get(to + 1) {
            let (dx, dz) = (b.0 - a.0, b.1 - a.1);
            let l2 = dx * dx + dz * dz;
            let straight = l2 > 1e-12
                && points
                    .get(from + 1..=to)
                    .unwrap_or_default()
                    .iter()
                    .all(|p| {
                        let t = ((p.0 - a.0) * dx + (p.1 - a.1) * dz) / l2;
                        (p.0 - a.0 - dx * t).hypot(p.1 - a.1 - dz * t) <= 0.002
                    });
            if !straight {
                break;
            }
            to += 1;
        }
        from = to;
    }
    out
}

/// The grooves of a part: stretches of stations where it dips below what a
/// tool from the front can follow.
fn grooves(profile: &Profile) -> Vec<(usize, usize)> {
    let rising = profile.rising();
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut open: Option<usize> = None;
    for (i, (&r, &m)) in profile.radius.iter().zip(&rising).enumerate() {
        match (m - r > 0.05, open) {
            (true, None) => open = Some(i),
            (false, Some(first)) => {
                out.push((first, i - 1));
                open = None;
            }
            _ => {}
        }
    }
    out
}

struct Context<'a> {
    document: &'a Document,
    profile: &'a Profile,
    setup: LatheSetup,
    notes: Vec<String>,
}

impl Context<'_> {
    fn tool(
        &self,
        wanted: Option<u32>,
        kind: &ToolKind,
        name: &str,
    ) -> Result<(u32, Tool), String> {
        let tools = &self.document.cam().tools;
        let found = match wanted {
            Some(n) => tools.get(&n).map(|t| (n, t)),
            None => tools
                .iter()
                .find(|(_, t)| t.kind == *kind)
                .map(|(n, t)| (*n, t)),
        };
        match found {
            Some((n, t)) if t.kind == *kind => Ok((n, t.clone())),
            Some((n, _)) => Err(format!("tool {n} is not a {name}")),
            None => Err(format!("there is no {name} in the tool library")),
        }
    }

    fn face(&mut self, tool: Option<u32>) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::TurningInsert, "turning tool")?;
        let nose = t.diameter / 2.0;
        let (x_safe, z_safe) = safe_point(&self.setup);
        let outer = self.setup.stock_diameter / 2.0 + CLEAR;
        let mut steps = start(n, &t, true);
        rapid(&mut steps, x_safe, z_safe);
        let cuts = (self.setup.face_stock / FACE_DEPTH).ceil().max(1.0) as usize;
        for k in 1..=cuts {
            let z = up(self.setup.face_stock * (cuts - k) as f64 / cuts as f64);
            rapid(&mut steps, outer, z + 0.5);
            feed_to(&mut steps, outer, z, t.feed);
            // Past the centre by the nose, so no pip is left.
            feed_to(&mut steps, -nose - 0.1, z, t.feed);
            feed_to(&mut steps, -nose - 0.1, z + 0.5, t.feed);
            rapid(&mut steps, outer, z + 0.5);
        }
        rapid(&mut steps, x_safe, z_safe);
        finish_steps(&mut steps);
        Ok(Operation {
            name: String::from("Face"),
            steps,
        })
    }

    fn rough(
        &mut self,
        tool: Option<u32>,
        depth: Option<f64>,
        allowance: Option<f64>,
    ) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::TurningInsert, "turning tool")?;
        let nose = t.diameter / 2.0;
        let depth = depth.unwrap_or(CUT_DEPTH);
        let allowance = allowance.unwrap_or(ALLOWANCE);
        if !(depth.is_finite() && (0.05..=10.0).contains(&depth)) {
            return Err(format!(
                "a roughing cut is from 0.05 to 10 mm deep, not {depth}"
            ));
        }
        if !(allowance.is_finite() && (0.0..=5.0).contains(&allowance)) {
            return Err(format!("the stock left is from 0 to 5 mm, not {allowance}"));
        }
        let centre = nose_path(&self.profile.rising(), nose, allowance);
        // The smallest tip radius any pass needs to reach.
        let least = centre.first().copied().unwrap_or(0.0) - nose;
        let stock = self.setup.stock_diameter / 2.0;
        let (x_safe, z_safe) = safe_point(&self.setup);
        let z_start = self.setup.face_stock + CLEAR;
        let mut steps = start(n, &t, true);
        rapid(&mut steps, x_safe, z_safe);
        let cuts = ((stock - least.max(0.0)) / depth).ceil().max(0.0) as usize;
        if cuts > 2000 {
            return Err(String::from("roughing would take over 2000 passes"));
        }
        for k in 1..=cuts {
            let x = up((stock - depth * k as f64).max(least.max(0.0)));
            // As far back as the nose at this radius clears the part.
            let reached = centre.iter().take_while(|&&c| c <= x + nose + 1e-9).count();
            if reached == 0 {
                continue;
            }
            let end = self.profile.z(reached - 1) - nose;
            if end >= z_start {
                continue;
            }
            rapid(&mut steps, x, z_start);
            feed_to(&mut steps, x, end, t.feed);
            feed_to(&mut steps, x + 0.5, end + 0.5, t.feed);
            rapid(&mut steps, x + 0.5, z_start);
        }
        rapid(&mut steps, x_safe, z_safe);
        finish_steps(&mut steps);
        Ok(Operation {
            name: format!(
                "Rough {} mm cuts, {} mm left",
                round3(depth),
                round3(allowance)
            ),
            steps,
        })
    }

    fn finish(&mut self, tool: Option<u32>) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::TurningInsert, "turning tool")?;
        let nose = t.diameter / 2.0;
        // Ahead of the part too, so the nose rounds the front corner.
        let ahead = (nose / STATION).ceil() as usize;
        let mut outline = vec![0.0; ahead];
        outline.extend(self.profile.rising());
        let centre = nose_path(&outline, nose, 0.0);
        let points: Vec<(f64, f64)> = centre
            .iter()
            .enumerate()
            .map(|(i, &c)| {
                let z = if i < ahead {
                    (ahead - i) as f64 * STATION
                } else {
                    self.profile.z(i - ahead)
                };
                (up(c - nose), z - nose)
            })
            .collect();
        let kept = straightened(&points);
        let Some(&(x0, z0)) = kept.first() else {
            return Err(String::from("there is nothing to finish"));
        };
        let (x_safe, z_safe) = safe_point(&self.setup);
        let mut steps = start(n, &t, true);
        rapid(&mut steps, x_safe, z_safe);
        rapid(&mut steps, x0.max(0.0), self.setup.face_stock + CLEAR);
        feed_to(&mut steps, x0.max(0.0), z0, t.feed);
        for &(x, z) in kept.iter().skip(1) {
            feed_to(&mut steps, x.max(0.0), z, t.feed);
        }
        let out = self.setup.stock_diameter / 2.0 + CLEAR;
        if let Some(&(_, z)) = kept.last() {
            feed_to(&mut steps, out, z, t.feed);
            rapid(&mut steps, x_safe, z);
        }
        rapid(&mut steps, x_safe, z_safe);
        finish_steps(&mut steps);
        Ok(Operation {
            name: String::from("Finish"),
            steps,
        })
    }

    fn groove(&mut self, tool: Option<u32>) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::GroovingInsert, "grooving tool")?;
        let width = t.diameter;
        let span = (width / STATION).round() as usize;
        let found = grooves(self.profile);
        let rising = self.profile.rising();
        let (x_safe, z_safe) = safe_point(&self.setup);
        let mut steps = start(n, &t, true);
        rapid(&mut steps, x_safe, z_safe);
        let out = self.setup.stock_diameter / 2.0 + CLEAR;
        let mut cut = false;
        for (first, last) in found {
            if last - first + 1 < span {
                self.notes.push(format!(
                    "A groove {} mm wide at Z{} is narrower than the {} mm tool and is left.",
                    round3((last - first) as f64 * STATION),
                    round3(self.profile.z(first)),
                    round3(width)
                ));
                continue;
            }
            // Plunges side by side, the tool named by its chuck-side corner.
            let mut at_station = first;
            loop {
                let end = (at_station + span).min(last);
                let begin = end.saturating_sub(span).max(first);
                let floor = self
                    .profile
                    .radius
                    .get(begin..=end)
                    .unwrap_or_default()
                    .iter()
                    .copied()
                    .fold(0.0, f64::max);
                let z = self.profile.z(end);
                let entry = rising.get(begin).copied().unwrap_or(out) + CLEAR;
                rapid(&mut steps, out, z);
                rapid(&mut steps, entry.min(out), z);
                feed_to(&mut steps, up(floor), z, t.feed);
                feed_to(&mut steps, entry.min(out), z, t.feed * 2.0);
                rapid(&mut steps, out, z);
                cut = true;
                if end >= last {
                    break;
                }
                at_station += (span * 4 / 5).max(1);
            }
        }
        if !cut {
            return Err(String::from("the part has no groove this tool fits"));
        }
        rapid(&mut steps, x_safe, z_safe);
        finish_steps(&mut steps);
        Ok(Operation {
            name: format!("Groove {} mm tool", round3(width)),
            steps,
        })
    }

    fn part_off(&mut self, tool: Option<u32>) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::GroovingInsert, "grooving tool")?;
        let width = t.diameter;
        if self.setup.behind < width + 1.0 {
            return Err(format!(
                "parting with a {width} mm tool needs at least {} mm between the part and \
                 the chuck",
                width + 1.0
            ));
        }
        // The tool's chuck-side corner: its other corner at the part's end.
        let z = -self.profile.length - width;
        let out = self.setup.stock_diameter / 2.0 + CLEAR;
        let (x_safe, z_safe) = safe_point(&self.setup);
        let mut steps = start(n, &t, true);
        rapid(&mut steps, x_safe, z_safe);
        rapid(&mut steps, out, z);
        feed_to(&mut steps, -0.5, z, t.feed / 2.0);
        rapid(&mut steps, out, z);
        rapid(&mut steps, x_safe, z_safe);
        finish_steps(&mut steps);
        self.notes.push(String::from(
            "Parting off drops the part: have a catcher or be ready for it.",
        ));
        Ok(Operation {
            name: String::from("Part off"),
            steps,
        })
    }

    /// Whether drilling `depth` deep along the axis would take material the
    /// part keeps.
    fn solid_on_axis(
        &self,
        rebuilt: &Rebuilt,
        kernel: &dyn Kernel,
        diameter: f64,
        depth: f64,
    ) -> Result<bool, String> {
        let body = rebuilt.body.as_ref().ok_or("there is no part to turn")?;
        // Just inside the drill, at its middle and round its edge.
        let r = (diameter / 2.0 - 0.05).max(0.0);
        let across = [(0.0, 0.0), (r, 0.0), (-r, 0.0), (0.0, r), (0.0, -r)];
        let steps = (depth / 0.5).ceil().max(1.0) as usize;
        for k in 0..=steps {
            let z = -(0.05 + (depth - 0.1).max(0.0) * k as f64 / steps as f64);
            let along = self.profile.front + z;
            for (u, v) in across {
                let p = match self.setup.axis {
                    Axis::X => Point3::new(along, u, v),
                    Axis::Y => Point3::new(v, along, u),
                    Axis::Z => Point3::new(u, v, along),
                };
                if kernel
                    .solid_at(body, p)
                    .map_err(|e| e.to_string())?
                    .is_some()
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    fn drill(
        &mut self,
        tool: Option<u32>,
        depth: Option<f64>,
        rebuilt: &Rebuilt,
        kernel: &dyn Kernel,
    ) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::Drill, "drill")?;
        let depth = depth.ok_or("drilling needs a depth")?;
        if !(depth.is_finite() && depth > 0.0 && depth < self.profile.length + self.setup.behind) {
            return Err(format!(
                "a drilling depth of {depth} mm goes into the chuck or is none"
            ));
        }
        if self.solid_on_axis(rebuilt, kernel, t.diameter, depth)? {
            return Err(format!(
                "the part is solid where a {} mm drill {depth} mm deep would go: it drills \
                 only where the part has a hole",
                round3(t.diameter)
            ));
        }
        let (x_safe, z_safe) = safe_point(&self.setup);
        let mut steps = start(n, &t, true);
        rapid(&mut steps, x_safe, z_safe);
        let above = self.setup.face_stock + CLEAR;
        rapid(&mut steps, 0.0, above);
        // Pecks of one diameter.
        let pecks = (depth / t.diameter).ceil().max(1.0) as usize;
        let mut reached = above;
        for k in 1..=pecks {
            let z = -depth * k as f64 / pecks as f64;
            rapid(
                &mut steps,
                0.0,
                reached.min(above) + if k == 1 { 0.0 } else { 0.5 },
            );
            feed_to(&mut steps, 0.0, z, t.feed);
            rapid(&mut steps, 0.0, above);
            reached = z;
        }
        rapid(&mut steps, x_safe, z_safe);
        finish_steps(&mut steps);
        Ok(Operation {
            name: format!("Drill {} mm deep", round3(depth)),
            steps,
        })
    }

    fn thread(
        &mut self,
        tool: Option<u32>,
        rebuilt: &Rebuilt,
        kernel: &dyn Kernel,
        face: Option<&str>,
        pitch: Option<f64>,
    ) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::ThreadingInsert, "threading tool")?;
        let face = face.ok_or("a thread needs the round face it is cut on")?;
        let pitch = pitch.ok_or("a thread needs a pitch")?;
        if !(pitch.is_finite() && (0.2..=8.0).contains(&pitch)) {
            return Err(format!("a thread pitch is from 0.2 to 8 mm, not {pitch}"));
        }
        let body = rebuilt.body.as_ref().ok_or("there is no part to turn")?;
        let index = rebuilt
            .faces
            .iter()
            .position(|names| names.iter().any(|f| f.to_string() == face))
            .and_then(|i| u32::try_from(i).ok())
            .ok_or_else(|| format!("the face {face} no longer exists; pick it again"))?;
        let round = kernel
            .face_cylinder(body, index)
            .map_err(|_| String::from("a thread is cut on a round face"))?;
        let axis = self.setup.axis;
        let direction = turned(axis, round.axis);
        let p = turned(axis, [round.point.x, round.point.y, round.point.z]);
        if direction[0].abs() < 1.0 - 1e-9 || p[1].hypot(p[2]) > 1e-6 {
            return Err(String::from("the face is not round the spindle axis"));
        }
        let radius = round.radius;
        // The face's extent along the axis.
        let mesh = kernel.mesh(body, 0.01).map_err(|e| e.to_string())?;
        let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
        for (t_index, f) in mesh.triangle_faces.iter().enumerate() {
            if *f != index {
                continue;
            }
            for k in 0..3 {
                let Some(&v) = mesh.indices.get(3 * t_index + k) else {
                    continue;
                };
                let Some(c) = mesh.positions.get(3 * v as usize..3 * v as usize + 3) else {
                    continue;
                };
                let q = turned(axis, [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])]);
                let z = q[0] - self.profile.front;
                near = near.max(z);
                far = far.min(z);
            }
        }
        // It must be an outside thread: nothing of the part beyond it here.
        let middle = ((-(near + far) / 2.0) / STATION).round().max(0.0) as usize;
        if self
            .profile
            .radius
            .get(middle)
            .is_some_and(|&r| r > radius + 0.05)
        {
            return Err(String::from("only outside threads are turned so far"));
        }
        let height = THREAD_DEPTH * pitch;
        let passes = (height / 0.12).ceil().clamp(4.0, 30.0) as usize;
        // Up to speed before the thread, and short of whatever follows it.
        let z_from = near + 2.0 * pitch;
        let z_to = far + pitch / 2.0;
        if z_to >= near {
            return Err(String::from("the face is shorter than the thread needs"));
        }
        let (x_safe, z_safe) = safe_point(&self.setup);
        let out = radius + CLEAR;
        let mut steps = start(n, &t, true);
        rapid(&mut steps, x_safe, z_safe);
        rapid(&mut steps, out, z_from.max(self.setup.face_stock + CLEAR));
        let z_from = z_from.max(self.setup.face_stock + CLEAR);
        let along = pitch * t.rpm;
        for k in 1..=passes + 1 {
            // Equal areas, then one spring pass.
            let deep = height * ((k.min(passes)) as f64 / passes as f64).sqrt();
            let x = radius - deep;
            rapid(&mut steps, x, z_from);
            steps.push(Step::Event(Event::ThreadOn { pitch }));
            feed_to(&mut steps, x, z_to, along);
            steps.push(Step::Event(Event::ThreadOff));
            rapid(&mut steps, out, z_to);
            rapid(&mut steps, out, z_from);
        }
        rapid(&mut steps, x_safe, z_safe);
        finish_steps(&mut steps);
        self.notes.push(String::from(
            "Threading relies on the spindle encoder: keep the speed and feed override at 100%.",
        ));
        Ok(Operation {
            name: format!("Thread {} x {}", round3(2.0 * radius), round3(pitch)),
            steps,
        })
    }

    fn live_drill(
        &mut self,
        tool: Option<u32>,
        rebuilt: &Rebuilt,
        kernel: &dyn Kernel,
        face: Option<&str>,
    ) -> Result<Operation, String> {
        let (n, t) = self.tool(tool, &ToolKind::Drill, "drill")?;
        let face = face.ok_or("live drilling needs the hole's wall")?;
        let body = rebuilt.body.as_ref().ok_or("there is no part to turn")?;
        let index = rebuilt
            .faces
            .iter()
            .position(|names| names.iter().any(|f| f.to_string() == face))
            .and_then(|i| u32::try_from(i).ok())
            .ok_or_else(|| format!("the face {face} no longer exists; pick it again"))?;
        let round = kernel
            .face_cylinder(body, index)
            .map_err(|_| String::from("pick the wall of a hole"))?;
        let axis = self.setup.axis;
        if turned(axis, round.axis)[0].abs() < 1.0 - 1e-9 {
            return Err(String::from(
                "only holes along the spindle axis are drilled so far",
            ));
        }
        if (2.0 * round.radius - t.diameter).abs() > 0.05 {
            return Err(format!(
                "the drill is {} mm and the hole {} mm",
                round3(t.diameter),
                round3(2.0 * round.radius)
            ));
        }
        let p = turned(axis, [round.point.x, round.point.y, round.point.z]);
        let out_from_axis = p[1].hypot(p[2]);
        if out_from_axis < round.radius {
            return Err(String::from(
                "that hole is on the axis: drill it with the spindle",
            ));
        }
        let angle = round3(p[2].atan2(p[1]).to_degrees().rem_euclid(360.0));
        let mesh = kernel.mesh(body, 0.01).map_err(|e| e.to_string())?;
        let (mut near, mut far) = (f64::NEG_INFINITY, f64::INFINITY);
        for (t_index, f) in mesh.triangle_faces.iter().enumerate() {
            if *f != index {
                continue;
            }
            for k in 0..3 {
                let Some(&v) = mesh.indices.get(3 * t_index + k) else {
                    continue;
                };
                let Some(c) = mesh.positions.get(3 * v as usize..3 * v as usize + 3) else {
                    continue;
                };
                let q = turned(axis, [f64::from(c[0]), f64::from(c[1]), f64::from(c[2])]);
                near = near.max(q[0] - self.profile.front);
                far = far.min(q[0] - self.profile.front);
            }
        }
        if near < -0.01 {
            return Err(String::from("the hole does not open on the front face"));
        }
        let depth = -far;
        let (x_safe, z_safe) = safe_point(&self.setup);
        let above = self.setup.face_stock + CLEAR;
        let mut steps = start(n, &t, false);
        steps.push(Step::Event(Event::Coolant {
            mode: Coolant::Flood,
        }));
        rapid(&mut steps, x_safe, z_safe);
        steps.push(Step::Event(Event::CAxis { angle }));
        rapid(&mut steps, out_from_axis, above);
        steps.push(Step::Event(Event::LiveSpindle { rpm: t.rpm }));
        let pecks = (depth / t.diameter).ceil().max(1.0) as usize;
        for k in 1..=pecks {
            let z = -depth * k as f64 / pecks as f64;
            if k > 1 {
                rapid(
                    &mut steps,
                    out_from_axis,
                    -depth * (k - 1) as f64 / pecks as f64 + 0.5,
                );
            }
            feed_to(&mut steps, out_from_axis, z, t.feed);
            rapid(&mut steps, out_from_axis, above);
        }
        steps.push(Step::Event(Event::LiveSpindle { rpm: 0.0 }));
        rapid(&mut steps, x_safe, z_safe);
        steps.push(Step::Event(Event::Coolant { mode: Coolant::Off }));
        self.notes.push(String::from(
            "Live tooling: check which way the C axis counts on the machine before running.",
        ));
        Ok(Operation {
            name: format!("Live drill {} mm at C{angle}", round3(t.diameter)),
            steps,
        })
    }
}

/// Plans one lathe setup.
///
/// # Errors
///
/// A reason in words when the setup is not a lathe's or an operation cannot
/// be made safely.
pub fn plan(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn Kernel,
    entry: &SetupEntry,
) -> Result<Turned, String> {
    let setup = entry.setup.lathe.ok_or("that is not a lathe setup")?;
    let body = rebuilt.body.as_ref().ok_or("there is no part to turn")?;
    let mesh = kernel.mesh(body, 0.005).map_err(|e| e.to_string())?;
    let profile = Profile::from_mesh(&mesh, setup.axis)?;
    if setup.stock_diameter / 2.0 < profile.widest() - 1e-3 {
        return Err(format!(
            "the bar is {} mm and the part {} mm across",
            round3(setup.stock_diameter),
            round3(2.0 * profile.widest())
        ));
    }
    let mut context = Context {
        document,
        profile: &profile,
        setup,
        notes: Vec::new(),
    };
    let mut operations = Vec::new();
    for op in &entry.setup.operations {
        let OperationDef::Turn {
            kind,
            tool,
            cut_depth,
            allowance,
            pitch,
            ref face,
        } = op.operation
        else {
            return Err(String::from("a lathe setup takes turning operations only"));
        };
        let face = face.as_deref();
        let operation = match kind {
            TurnKind::Face => context.face(tool),
            TurnKind::Rough => context.rough(tool, cut_depth, allowance),
            TurnKind::Finish => context.finish(tool),
            TurnKind::Groove => context.groove(tool),
            TurnKind::Part => context.part_off(tool),
            TurnKind::Drill => context.drill(tool, cut_depth, rebuilt, kernel),
            TurnKind::Thread => context.thread(tool, rebuilt, kernel, face, pitch),
            TurnKind::LiveDrill => context.live_drill(tool, rebuilt, kernel, face),
        }?;
        operations.push(operation);
    }
    if operations.is_empty() {
        return Err(String::from("the setup has no operations yet"));
    }
    // Home once more at the end.
    if let Some(last) = operations.last_mut() {
        last.steps.push(Step::Event(Event::Home));
    }
    let mut notes = context.notes;
    notes.dedup();
    Ok(Turned {
        program: Program {
            name: format!("{} {}", document.name(), entry.setup.name),
            number: 2000 + entry.id,
            work_offset: entry.setup.work_offset,
            operations,
        },
        notes,
        profile,
        setup,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_nose_on_a_step_touches_without_entering() {
        // Radius 5 for 2 mm, then radius 10.
        let outline: Vec<f64> = (0..200).map(|i| if i < 100 { 5.0 } else { 10.0 }).collect();
        let centre = nose_path(&outline, 0.8, 0.0);
        assert!((centre[0] - 5.8).abs() < 1e-9);
        // It starts up a station early, and at the step rides the corner.
        assert!((centre[100] - 10.8).abs() < 1e-9);
        for (i, &c) in centre.iter().enumerate() {
            for (j, &r) in outline.iter().enumerate() {
                let dz = (i as f64 - j as f64) * STATION;
                assert!(dz.hypot(c - r) >= 0.8 - 1e-6 || c - r >= 0.8);
            }
        }
    }

    #[test]
    fn grooves_are_where_the_part_dips() {
        let profile = Profile {
            front: 0.0,
            length: 1.0,
            radius: vec![10.0, 10.0, 8.0, 8.0, 10.0, 12.0, 11.0, 12.0],
        };
        assert_eq!(grooves(&profile), [(2, 3), (6, 6)]);
    }
}
