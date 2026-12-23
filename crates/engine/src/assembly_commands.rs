// SPDX-License-Identifier: AGPL-3.0-or-later
//! Commands for components and joints (decision 0072).

use cndt_model::assembly::{Assembly, Component, Joint};
use cndt_model::{Document, FeatureId, ModelError};

use crate::{Command, CommandError};

/// One change to the assembly.
#[derive(Debug, Clone)]
pub enum AssemblyChange {
    /// A new component.
    Add {
        /// Empty gives `Part N`.
        name: String,
        /// Its bodies.
        bodies: Vec<FeatureId>,
    },
    /// Moves a component.
    Place {
        /// Which.
        component: u32,
        /// Millimetres.
        translate: [f64; 3],
        /// Degrees.
        rotate: [f64; 3],
    },
    /// Deletes a component and its joints.
    Remove {
        /// Which.
        component: u32,
    },
    /// A new joint; its number is chosen here.
    Joint(Joint),
    /// Turns or slides a joint.
    SetJoint {
        /// Which.
        joint: u32,
        /// Degrees or millimetres.
        value: f64,
    },
    /// Deletes a joint.
    RemoveJoint {
        /// Which.
        joint: u32,
    },
}

impl AssemblyChange {
    fn apply(&self, document: &Document, assembly: &mut Assembly) -> Result<(), String> {
        let missing = |id: u32| format!("there is no component {id}");
        match self {
            Self::Add { name, bodies } => {
                for body in bodies {
                    if document.feature(*body).is_none() {
                        return Err(format!("there is no feature {body}"));
                    }
                }
                let id = assembly.next;
                assembly.next = id.saturating_add(1);
                let name = if name.is_empty() {
                    format!("Part {}", assembly.components.len() + 1)
                } else {
                    name.clone()
                };
                assembly.components.push(Component {
                    id,
                    name,
                    bodies: bodies.clone(),
                    translate: [0.0; 3],
                    rotate: [0.0; 3],
                });
            }
            Self::Place {
                component,
                translate,
                rotate,
            } => {
                let found = assembly
                    .components
                    .iter_mut()
                    .find(|c| c.id == *component)
                    .ok_or_else(|| missing(*component))?;
                (found.translate, found.rotate) = (*translate, *rotate);
            }
            Self::Remove { component } => {
                let before = assembly.components.len();
                assembly.components.retain(|c| c.id != *component);
                if assembly.components.len() == before {
                    return Err(missing(*component));
                }
                assembly
                    .joints
                    .retain(|j| j.parent != *component && j.child != *component);
            }
            Self::Joint(joint) => {
                let id = assembly.next;
                assembly.next = id.saturating_add(1);
                assembly.joints.push(Joint {
                    id,
                    ..joint.clone()
                });
            }
            Self::SetJoint { joint, value } => {
                assembly
                    .joints
                    .iter_mut()
                    .find(|j| j.id == *joint)
                    .ok_or_else(|| format!("there is no joint {joint}"))?
                    .value = *value;
            }
            Self::RemoveJoint { joint } => {
                let before = assembly.joints.len();
                assembly.joints.retain(|j| j.id != *joint);
                if assembly.joints.len() == before {
                    return Err(format!("there is no joint {joint}"));
                }
            }
        }
        Ok(())
    }
}

/// Makes one [`AssemblyChange`].
#[derive(Debug, Clone)]
pub struct EditAssembly {
    change: AssemblyChange,
    previous: Option<Assembly>,
}

impl EditAssembly {
    /// A command that makes `change`.
    #[must_use]
    pub const fn new(change: AssemblyChange) -> Self {
        Self {
            change,
            previous: None,
        }
    }
}

impl Command for EditAssembly {
    fn name(&self) -> &'static str {
        match self.change {
            AssemblyChange::Add { .. } => "assembly.add",
            AssemblyChange::Place { .. } => "assembly.place",
            AssemblyChange::Remove { .. } => "assembly.remove",
            AssemblyChange::Joint(_) => "assembly.joint",
            AssemblyChange::SetJoint { .. } => "assembly.set_joint",
            AssemblyChange::RemoveJoint { .. } => "assembly.remove_joint",
        }
    }

    fn label(&self) -> String {
        String::from(match self.change {
            AssemblyChange::Add { .. } => "Add component",
            AssemblyChange::Place { .. } => "Move component",
            AssemblyChange::Remove { .. } => "Delete component",
            AssemblyChange::Joint(_) => "Add joint",
            AssemblyChange::SetJoint { .. } => "Move joint",
            AssemblyChange::RemoveJoint { .. } => "Delete joint",
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let invalid = |e: String| CommandError::from(ModelError::InvalidFeature(e));
        let mut assembly = document.assembly().clone();
        self.change
            .apply(document, &mut assembly)
            .map_err(invalid)?;
        self.previous = Some(document.set_assembly(assembly).map_err(invalid)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document
            .set_assembly(previous)
            .map_err(|e| CommandError::from(ModelError::InvalidFeature(e)))?;
        Ok(())
    }
}
