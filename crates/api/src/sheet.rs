// SPDX-License-Identifier: AGPL-3.0-or-later
//! The flat pattern of a sheet-metal blank as DXF (decision 0079): the
//! release 12 form, millimetres, outline and holes on `OUTLINE`, the middle
//! of each bend on `BEND`.

use std::fmt::Write as _;

use cndt_model::{Feature, FeatureId};

use crate::{Api, ApiError};

impl Api {
    /// The DXF, also written to `path` if given.
    pub(crate) fn save_flat_pattern(
        &self,
        feature: u32,
        path: Option<&std::path::Path>,
    ) -> Result<serde_json::Value, ApiError> {
        let dxf = self.flat_pattern(feature)?;
        if let Some(path) = path {
            std::fs::write(path, &dxf).map_err(|e| {
                ApiError::new("io", format!("cannot write {}: {e}", path.display()))
            })?;
        }
        Ok(serde_json::json!({ "dxf": dxf }))
    }

    fn flat_pattern(&self, feature: u32) -> Result<String, ApiError> {
        let fail = |m: String| ApiError::new("sheet", m);
        let document = self.session.document();
        let Some(Feature::SheetMetal { sketch, sheet, .. }) = document.feature(FeatureId(feature))
        else {
            return Err(fail(format!(
                "feature {feature} is not a sheet-metal blank"
            )));
        };
        let record = document
            .sketch(*sketch)
            .ok_or_else(|| fail(String::from("the blank's sketch is gone")))?;
        let layout = cndt_model::sheet::layout(&record.sketch, sheet).map_err(fail)?;
        let mut out = String::new();
        let mut pair = |code: u32, value: &str| {
            let _ = writeln!(out, "{code:>3}\n{value}");
        };
        let number = |v: f64| format!("{:.4}", if v.abs() < 5e-5 { 0.0 } else { v });
        pair(0, "SECTION");
        pair(2, "HEADER");
        pair(9, "$ACADVER");
        pair(1, "AC1009");
        pair(9, "$INSUNITS");
        pair(70, "4");
        pair(0, "ENDSEC");
        pair(0, "SECTION");
        pair(2, "ENTITIES");
        let outline = layout
            .flat
            .iter()
            .zip(layout.flat.iter().cycle().skip(1))
            .map(|(a, b)| ("OUTLINE", *a, *b));
        let bends = layout.bend_lines.iter().map(|(a, b, _)| ("BEND", *a, *b));
        for (layer, a, b) in outline.chain(bends) {
            pair(0, "LINE");
            pair(8, layer);
            for (code, v) in [(10, a[0]), (20, a[1]), (11, b[0]), (21, b[1])] {
                pair(code, &number(v));
            }
        }
        for (centre, radius) in &layout.holes {
            pair(0, "CIRCLE");
            pair(8, "OUTLINE");
            pair(10, &number(centre[0]));
            pair(20, &number(centre[1]));
            pair(40, &number(*radius));
        }
        pair(0, "ENDSEC");
        pair(0, "EOF");
        Ok(out)
    }
}
