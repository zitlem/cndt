// SPDX-License-Identifier: AGPL-3.0-or-later
//! Cutting speeds and chip loads by stock material (decision 0061), and the
//! spindle speed and feed they give a tool.
//!
//! The figures are round, cautious starting values of the kind printed in
//! machinists' handbooks and cutter makers' general tables. They are not
//! those of any particular cutter: check them against the tool's own data.

use serde::{Deserialize, Serialize};

use crate::cam::{Tool, ToolKind};

/// What a cutting tool is made of.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tooling {
    /// Solid carbide or carbide inserts.
    #[default]
    Carbide,
    /// High speed steel.
    Hss,
}

/// A stock material's cutting data.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Material {
    /// The name commands use.
    pub id: &'static str,
    /// The name shown.
    pub name: &'static str,
    /// Surface speed with carbide, metres per minute.
    pub carbide: f64,
    /// Surface speed with high speed steel.
    pub hss: f64,
    /// A milling chip load per tooth, as a fraction of the diameter.
    pub load: f64,
}

const fn material(
    id: &'static str,
    name: &'static str,
    carbide: f64,
    hss: f64,
    load: f64,
) -> Material {
    Material {
        id,
        name,
        carbide,
        hss,
        load,
    }
}

/// Every material, the usual one first.
pub const MATERIALS: [Material; 9] = [
    material("aluminium", "Aluminium 6061", 250.0, 90.0, 0.005),
    material("brass", "Free-cutting brass", 150.0, 60.0, 0.005),
    material("mild_steel", "Mild steel", 100.0, 28.0, 0.004),
    material("stainless", "Stainless steel 304", 60.0, 15.0, 0.003),
    material("tool_steel", "Tool steel, annealed", 60.0, 18.0, 0.003),
    material("cast_iron", "Grey cast iron", 90.0, 25.0, 0.004),
    material("titanium", "Titanium Ti-6Al-4V", 45.0, 12.0, 0.003),
    material("acetal", "Acetal and similar plastics", 200.0, 100.0, 0.008),
    material("wood", "Hardwood and MDF", 300.0, 150.0, 0.008),
];

/// The material named `id`.
#[must_use]
pub fn find(id: &str) -> Option<&'static Material> {
    MATERIALS.iter().find(|m| m.id == id)
}

/// The heaviest milling chip load asked of any cutter, in millimetres.
const HEAVIEST_LOAD: f64 = 0.15;
/// The heaviest drilling feed per turn, in millimetres.
const HEAVIEST_DRILL_FEED: f64 = 0.3;

/// Cutting teeth where a tool does not say.
#[must_use]
pub const fn usual_flutes(kind: &ToolKind) -> u32 {
    match kind {
        ToolKind::EndMill => 3,
        ToolKind::BallMill | ToolKind::Drill | ToolKind::SpotDrill => 2,
        ToolKind::FaceMill | ToolKind::ChamferMill => 4,
        ToolKind::Reamer => 6,
        ToolKind::ThreadMill { .. }
        | ToolKind::Tap { .. }
        | ToolKind::Probe
        | ToolKind::TurningInsert
        | ToolKind::GroovingInsert
        | ToolKind::ThreadingInsert => 1,
    }
}

/// The spindle speed and feed (mm/min) for `tool` in `material`, no faster
/// than `max_rpm`. `None` for a tap with a thread that is not known.
#[must_use]
pub fn cutting_data(
    material: &Material,
    tooling: Tooling,
    tool: &Tool,
    max_rpm: f64,
) -> Option<(f64, f64)> {
    let d = tool.diameter;
    // A lathe tool's speed depends on the diameter being turned, not its own.
    if matches!(
        tool.kind,
        ToolKind::Probe
            | ToolKind::TurningInsert
            | ToolKind::GroovingInsert
            | ToolKind::ThreadingInsert
    ) || !(d > 0.0 && max_rpm >= 10.0)
    {
        return None;
    }
    let speed = match tooling {
        Tooling::Carbide => material.carbide,
        Tooling::Hss => material.hss,
    };
    // Reamers run at half the speed, taps at a third of the high speed
    // steel figure whatever they are made of.
    let speed = match tool.kind {
        ToolKind::Reamer => speed * 0.5,
        ToolKind::Tap { .. } => material.hss * 0.3,
        _ => speed,
    };
    let rpm = speed * 1000.0 / (std::f64::consts::PI * d);
    // Whole tens, and down, so a limit is never passed.
    let rpm = ((rpm.min(max_rpm) / 10.0).floor() * 10.0).max(10.0);
    let teeth = f64::from(tool.flutes.unwrap_or_else(|| usual_flutes(&tool.kind)));
    let per_turn = match &tool.kind {
        ToolKind::Tap { thread } => crate::threads::thread(thread)?.pitch,
        ToolKind::Drill | ToolKind::SpotDrill => (3.0 * material.load * d).min(HEAVIEST_DRILL_FEED),
        ToolKind::Reamer => (4.0 * material.load * d).min(HEAVIEST_DRILL_FEED),
        _ => teeth * (material.load * d).min(HEAVIEST_LOAD),
    };
    Some((rpm, (rpm * per_turn).floor().max(1.0)))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]
    use super::*;

    fn tool(kind: ToolKind, diameter: f64) -> Tool {
        Tool {
            kind,
            diameter,
            rpm: 0.0,
            feed: 0.0,
            description: String::new(),
            flutes: None,
            assembly: None,
        }
    }

    #[test]
    fn a_ten_millimetre_end_mill_in_aluminium_matches_the_starting_library() {
        let aluminium = find("aluminium").unwrap();
        let (rpm, feed) = cutting_data(
            aluminium,
            Tooling::Carbide,
            &tool(ToolKind::EndMill, 10.0),
            12_000.0,
        )
        .unwrap();
        // 250 m/min at 10 mm, three teeth at 0.05 mm.
        assert_eq!((rpm, feed), (7950.0, 1192.0));
    }

    #[test]
    fn speed_is_capped_and_harder_stock_goes_slower() {
        let small = tool(ToolKind::EndMill, 1.0);
        let aluminium = find("aluminium").unwrap();
        let stainless = find("stainless").unwrap();
        let (rpm, _) = cutting_data(aluminium, Tooling::Carbide, &small, 10_000.0).unwrap();
        assert_eq!(rpm, 10_000.0);
        let big = tool(ToolKind::EndMill, 12.0);
        let soft = cutting_data(aluminium, Tooling::Hss, &big, 20_000.0).unwrap();
        let hard = cutting_data(stainless, Tooling::Hss, &big, 20_000.0).unwrap();
        assert!(hard.0 < soft.0 && hard.1 < soft.1);
    }

    #[test]
    fn a_tap_feeds_one_pitch_a_turn() {
        let tap = tool(
            ToolKind::Tap {
                thread: String::from("M6x1.0"),
            },
            6.0,
        );
        let (rpm, feed) =
            cutting_data(find("mild_steel").unwrap(), Tooling::Carbide, &tap, 8000.0).unwrap();
        assert_eq!(feed, rpm);
    }
}
