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

/// One of the sheet's views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ViewName {
    /// Looking along +Y.
    Front,
    /// Looking down.
    Top,
    /// Looking along −X.
    Right,
    /// The section, when there is one.
    Section,
}

/// A model axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// X: the section is seen as the right view is.
    X,
    /// Y: seen as the front view is.
    Y,
    /// Z: seen as the top view is.
    Z,
}

/// Where the part is cut for the section view.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    /// The axis the cutting plane is square to.
    pub axis: Axis,
    /// Where it is, in model millimetres along that axis.
    pub at: f64,
}

/// Something written on the sheet. Faces are named, so it follows the design.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Annotation {
    /// The part's whole width or height in a view.
    Overall {
        /// The view.
        view: ViewName,
        /// Up the sheet instead of across it.
        #[serde(default)]
        vertical: bool,
    },
    /// Between two parallel flat faces seen edge on.
    Distance {
        /// The view.
        view: ViewName,
        /// One face.
        from: String,
        /// The other.
        to: String,
    },
    /// The diameter of a round face.
    Diameter {
        /// The view.
        view: ViewName,
        /// The face.
        face: String,
    },
    /// A hole's size, depth, counterbore and thread, from the feature that
    /// made it.
    HoleCallout {
        /// The view.
        view: ViewName,
        /// The hole's wall.
        face: String,
    },
    /// Words anywhere on the sheet.
    Note {
        /// Sheet millimetres from the left.
        x: f64,
        /// Sheet millimetres from the bottom.
        y: f64,
        /// The words.
        text: String,
    },
}

impl Annotation {
    fn check(&self) -> Result<(), String> {
        let face = |name: &str| {
            if name.is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
                Err(String::from("a face is named by a damaged face name"))
            } else {
                Ok(())
            }
        };
        match self {
            Self::Overall { .. } => Ok(()),
            Self::Distance { from, to, .. } => {
                face(from)?;
                face(to)?;
                if from == to {
                    return Err(String::from("a distance needs two different faces"));
                }
                Ok(())
            }
            Self::Diameter { face: name, .. } | Self::HoleCallout { face: name, .. } => face(name),
            Self::Note { x, y, text } => {
                if !(x.is_finite() && y.is_finite()) {
                    return Err(String::from("a note's place must be a number"));
                }
                if text.trim().is_empty() || text.chars().count() > 200 {
                    return Err(String::from("a note is 1 to 200 characters"));
                }
                Ok(())
            }
        }
    }
}

/// An annotation and its number.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AnnotationEntry {
    /// Stays with it while it exists.
    pub id: u32,
    /// What it says.
    pub annotation: Annotation,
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
    /// The section view, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<Section>,
    /// Dimensions, callouts and notes.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<AnnotationEntry>,
    /// The next annotation's number.
    #[serde(skip_serializing_if = "is_zero")]
    pub next_annotation: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde passes fields by reference
const fn is_zero(value: &u32) -> bool {
    *value == 0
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
        if let Some(section) = self.section
            && !section.at.is_finite()
        {
            return Err(String::from("a section's place must be a number"));
        }
        if self.annotations.len() > 500 {
            return Err(String::from("a drawing holds at most 500 annotations"));
        }
        for entry in &self.annotations {
            entry.annotation.check()?;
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
