// SPDX-License-Identifier: AGPL-3.0-or-later
//! Linear static stress on the part (decision 0081).

use serde::Deserialize;
use serde_json::Value;

use crate::{Api, ApiError};

/// A force on a face.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceLoad {
    /// The face, by name.
    pub face: String,
    /// The total force on it, newtons, in model X, Y and Z.
    pub force: [f64; 3],
}

/// Room-temperature figures from common handbooks: id, name, Young's modulus
/// (MPa), Poisson's ratio and yield strength (MPa). Real stock varies.
const PROPERTIES: [(&str, &str, f64, f64, f64); 6] = [
    ("aluminium", "Aluminium 6061-T6", 68_900.0, 0.33, 276.0),
    ("mild_steel", "Mild steel", 200_000.0, 0.29, 250.0),
    ("stainless", "Stainless steel 304", 193_000.0, 0.29, 215.0),
    ("brass", "Free-cutting brass", 97_000.0, 0.31, 124.0),
    ("titanium", "Titanium Ti-6Al-4V", 113_800.0, 0.34, 880.0),
    ("acetal", "Acetal", 2_900.0, 0.35, 65.0),
];

impl Api {
    /// Solves one case and replies with the largest stress and movement.
    pub(crate) fn stress(
        &self,
        fixed: &[String],
        loads: &[FaceLoad],
        material: Option<&str>,
        cell: Option<f64>,
    ) -> Result<Value, ApiError> {
        let bad = |why: String| ApiError::new("stress", why);
        let body = self
            .rebuilt
            .body
            .as_ref()
            .ok_or_else(|| bad(String::from("there is no part")))?;
        let face = |name: &str| {
            self.rebuilt
                .faces
                .iter()
                .position(|names| names.iter().any(|n| n.to_string() == name))
                .and_then(|i| u32::try_from(i).ok())
                .ok_or_else(|| bad(format!("the face {name} no longer exists")))
        };
        let asked = material
            .or(self.session.document().cam().material.as_deref())
            .unwrap_or("aluminium");
        let &(_, name, modulus, poisson, yields) = PROPERTIES
            .iter()
            .find(|p| p.0 == asked)
            .ok_or_else(|| bad(format!("there are no strength figures for {asked}")))?;
        let case = cndt_sim::Case {
            fixed: fixed.iter().map(|f| face(f)).collect::<Result<_, _>>()?,
            loads: loads
                .iter()
                .map(|l| Ok((face(&l.face)?, l.force)))
                .collect::<Result<_, ApiError>>()?,
        };
        if loads.iter().any(|l| l.force.iter().any(|v| !v.is_finite())) {
            return Err(bad(String::from("a force must be a number")));
        }
        let mesh = self
            .kernel
            .mesh(body, 0.05)
            .map_err(|e| bad(e.to_string()))?;
        let result = cndt_sim::solve_stress(
            &mesh,
            cndt_sim::Elastic { modulus, poisson },
            &case,
            cell,
            &|| self.control.is_cancelled(),
        )
        .map_err(bad)?;
        Ok(serde_json::json!({
            "material": name,
            "von_mises": result.von_mises,
            "at": result.at,
            "displacement": result.displacement,
            "yield": yields,
            "factor": yields / result.von_mises,
            "elements": result.elements,
            "cell": result.cell,
            "notes": [
                "Linear, small movements, one material, faces held fully still. Not a \
                 certified analysis: do not rely on it for anything that can hurt someone.",
                "The stress at a held edge or a sharp inside corner depends on the element \
                 size. Run it again with smaller elements and compare.",
                "Curved and sloping surfaces are stepped into bricks.",
            ],
        }))
    }
}
