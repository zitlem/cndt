// SPDX-License-Identifier: AGPL-3.0-or-later
//! Commands for the drawing sheet (decision 0068).

use cndt_model::Document;
use cndt_model::drawing::Drawing;
use serde_json::{Map, Value};

use crate::{Command, CommandError};

/// Changes some of the drawing's settings.
#[derive(Debug, Clone)]
pub struct SetDrawing {
    change: Map<String, Value>,
    previous: Option<Drawing>,
}

impl SetDrawing {
    /// Sets the fields named in `change`, as the document stores them; a
    /// scale of 0 goes back to choosing one.
    #[must_use]
    pub const fn new(change: Map<String, Value>) -> Self {
        Self {
            change,
            previous: None,
        }
    }
}

impl Command for SetDrawing {
    fn name(&self) -> &'static str {
        "drawing.set"
    }

    fn label(&self) -> String {
        String::from("Change drawing")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let invalid = |e: String| CommandError::from(cndt_model::ModelError::InvalidFeature(e));
        let mut settings =
            serde_json::to_value(document.drawing()).map_err(|e| invalid(e.to_string()))?;
        if let Some(map) = settings.as_object_mut() {
            for (key, value) in &self.change {
                if key == "scale" && value.as_f64().is_some_and(|v| v.abs() < 1e-12) {
                    map.remove(key);
                } else {
                    map.insert(key.clone(), value.clone());
                }
            }
        }
        let settings: Drawing =
            serde_json::from_value(settings).map_err(|e| invalid(e.to_string()))?;
        self.previous = Some(document.set_drawing(settings).map_err(invalid)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document
            .set_drawing(previous)
            .map_err(|e| CommandError::from(cndt_model::ModelError::InvalidFeature(e)))?;
        Ok(())
    }
}
