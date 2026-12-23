// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a drawing sheet shows (decision 0068). The views themselves are not
//! stored: they are computed from the part each time.

use serde::{Deserialize, Serialize};

/// A sheet size, landscape.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SheetSize {
    /// 297 by 210 mm.
    #[default]
    A4,
    /// 420 by 297 mm.
    A3,
    /// 11 by 8.5 inches.
    Letter,
    /// 17 by 11 inches.
    Tabloid,
}

impl SheetSize {
    /// Width and height in millimetres.
    #[must_use]
    pub const fn size(self) -> (f64, f64) {
        match self {
            Self::A4 => (297.0, 210.0),
            Self::A3 => (420.0, 297.0),
            Self::Letter => (279.4, 215.9),
            Self::Tabloid => (431.8, 279.4),
        }
    }

    /// The name shown in the title block.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::A4 => "A4",
            Self::A3 => "A3",
            Self::Letter => "Letter",
            Self::Tabloid => "Tabloid",
        }
    }
}

/// The settings of the drawing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Drawing {
    /// The paper.
    pub sheet: SheetSize,
    /// Sheet millimetres per part millimetre; chosen to fit when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    /// Leave out the edges behind the part.
    pub no_hidden: bool,
    /// The title; the document's name when empty.
    pub title: String,
    /// The drawing or part number.
    pub number: String,
    /// The revision.
    pub revision: String,
    /// Who drew it.
    pub drawn_by: String,
    /// As the user writes it: CNDT reads no clock.
    pub date: String,
    /// The material.
    pub material: String,
}

impl Drawing {
    /// Whether nothing has been changed.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Checks every rule the edits keep.
    ///
    /// # Errors
    ///
    /// The first broken rule, in words.
    pub fn check(&self) -> Result<(), String> {
        if let Some(scale) = self.scale
            && !(scale.is_finite() && (0.001..=1000.0).contains(&scale))
        {
            return Err(format!(
                "a drawing scale is from 0.001 to 1000, not {scale}"
            ));
        }
        let fields = [
            &self.title,
            &self.number,
            &self.revision,
            &self.drawn_by,
            &self.date,
            &self.material,
        ];
        if fields
            .iter()
            .any(|f| f.chars().count() > 60 || f.chars().any(char::is_control))
        {
            return Err(String::from(
                "a title block entry is at most 60 characters on one line",
            ));
        }
        Ok(())
    }
}
