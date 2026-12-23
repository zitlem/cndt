// SPDX-License-Identifier: AGPL-3.0-or-later
//! Commands for the drawing sheet (decision 0068).

use cndt_model::Document;
use cndt_model::drawing::{Annotation, AnnotationEntry, Drawing};
use serde_json::{Map, Value};

use crate::{Command, CommandError};

/// Adds or removes a dimension, callout or note.
#[derive(Debug, Clone)]
pub struct EditAnnotation {
    add: Option<Annotation>,
    remove: Option<u32>,
    previous: Option<Drawing>,
}

impl EditAnnotation {
    /// Writes `annotation` on the sheet.
    #[must_use]
    pub const fn add(annotation: Annotation) -> Self {
        Self {
            add: Some(annotation),
            remove: None,
            previous: None,
        }
    }

    /// Takes annotation `id` off.
    #[must_use]
    pub const fn remove(id: u32) -> Self {
        Self {
            add: None,
            remove: Some(id),
            previous: None,
        }
    }
}

impl Command for EditAnnotation {
    fn name(&self) -> &'static str {
        if self.add.is_some() {
            "drawing.annotate"
        } else {
            "drawing.remove"
        }
    }

    fn label(&self) -> String {
        String::from(if self.add.is_some() {
            "Add to drawing"
        } else {
            "Delete from drawing"
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let invalid = |e: String| CommandError::from(cndt_model::ModelError::InvalidFeature(e));
        let mut drawing = document.drawing().clone();
        if let Some(annotation) = &self.add {
            let id = drawing.next_annotation;
            drawing.next_annotation = id.saturating_add(1);
            drawing.annotations.push(AnnotationEntry {
                id,
                annotation: annotation.clone(),
            });
        }
        if let Some(id) = self.remove {
            let before = drawing.annotations.len();
            drawing.annotations.retain(|a| a.id != id);
            if drawing.annotations.len() == before {
                return Err(invalid(format!("the drawing has no annotation {id}")));
            }
        }
        self.previous = Some(document.set_drawing(drawing).map_err(invalid)?);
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
                if value.is_null()
                    || key == "scale" && value.as_f64().is_some_and(|v| v.abs() < 1e-12)
                {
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
