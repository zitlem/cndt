// SPDX-License-Identifier: AGPL-3.0-or-later
//! The drawing sheet: computed from the part on request, and written to a
//! file (decision 0068).

use std::path::Path;

use cndt_drawing::{Sheet, to_dxf, to_pdf, to_svg};
use serde_json::Value;

use crate::{Api, ApiError};

impl Api {
    pub(crate) fn drawing_sheet(&self) -> Result<Sheet, ApiError> {
        let body = self
            .rebuilt
            .body
            .as_ref()
            .ok_or_else(|| ApiError::new("no_body", "there is no solid to draw yet"))?;
        let faces: Vec<Vec<String>> = self
            .rebuilt
            .faces
            .iter()
            .map(|names| names.iter().map(ToString::to_string).collect())
            .collect();
        let mut sheet =
            cndt_drawing::draw(self.session.document(), self.kernel.as_ref(), body, &faces)
                .map_err(|e| ApiError::new("drawing", e))?;
        if !self.rebuilt.others.is_empty() {
            sheet
                .notes
                .push(String::from("Only the first body is drawn."));
        }
        Ok(sheet)
    }

    pub(crate) fn export_drawing(&self, path: &Path) -> Result<Value, ApiError> {
        let ending = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        let sheet = self.drawing_sheet()?;
        let bytes = match ending.as_str() {
            "pdf" => to_pdf(&sheet),
            "svg" => to_svg(&sheet).into_bytes(),
            "dxf" => to_dxf(&sheet).into_bytes(),
            _ => {
                return Err(ApiError::new(
                    "bad_request",
                    "a drawing is written as .pdf, .svg or .dxf",
                ));
            }
        };
        std::fs::write(path, bytes)
            .map_err(|e| ApiError::new("io", format!("cannot write {}: {e}", path.display())))?;
        Ok(serde_json::json!({ "format": ending, "notes": sheet.notes }))
    }
}
