// SPDX-License-Identifier: AGPL-3.0-or-later
//! Timeline commands: add, change and delete solid features.

use cndt_model::sketch::{EntityId, Geometry, ProfileKey};
use cndt_model::{
    BodyChoice, CombineOperation, Document, EdgeTarget, Feature, FeatureEntry, FeatureId, HoleSpec,
    ImportData, ImportFormat, MirrorPlane, ModelError, Operation, ReferenceId, RevolveAxis,
    SketchId, default_profiles,
};

use crate::{Command, CommandError};

/// Adds an extrusion at the end of the timeline.
#[derive(Debug, Clone)]
pub struct AddExtrude {
    sketch: SketchId,
    profiles: Option<Vec<ProfileKey>>,
    distance: f64,
    expression: Option<String>,
    operation: Operation,
    name: Option<String>,
    body: Option<BodyChoice>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddExtrude {
    /// Extrudes `profiles` of `sketch`, or when `None`, every region that is
    /// material when the sketch is read as a part outline.
    #[must_use]
    pub const fn new(
        sketch: SketchId,
        profiles: Option<Vec<ProfileKey>>,
        distance: f64,
        operation: Operation,
        name: Option<String>,
    ) -> Self {
        Self {
            sketch,
            profiles,
            distance,
            expression: None,
            operation,
            name,
            body: None,
            created: None,
            undone: None,
        }
    }
}

impl AddExtrude {
    /// Makes the distance follow an expression of the parameters, such as
    /// `thickness`, instead of the plain number.
    #[must_use]
    pub fn with_expression(mut self, expression: Option<String>) -> Self {
        self.expression = expression;
        self
    }

    /// Says which body it adds to or cuts (decision 0036).
    #[must_use]
    pub const fn with_body(mut self, body: Option<BodyChoice>) -> Self {
        self.body = body;
        self
    }
}

impl Command for AddExtrude {
    fn name(&self) -> &'static str {
        "feature.extrude"
    }

    fn label(&self) -> String {
        String::from(match self.operation {
            Operation::Join => "Extrude",
            Operation::Cut => "Extrude cut",
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let record = document
            .sketch(self.sketch)
            .ok_or(ModelError::UnknownSketch(self.sketch))?;
        let profiles = match &self.profiles {
            Some(p) => p.clone(),
            None => default_profiles(&record.sketch),
        };
        if profiles.is_empty() {
            return Err(ModelError::InvalidFeature(format!(
                "{} has no closed profile to extrude; close the outline first",
                record.name
            ))
            .into());
        }
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Extrude"),
        };
        let distance = match &self.expression {
            Some(text) => document.evaluate(text)?,
            None => self.distance,
        };
        let feature = Feature::Extrude {
            name,
            sketch: self.sketch,
            profiles,
            distance,
            distance_expression: self.expression.clone(),
            operation: self.operation,
            body: self.body,
        };
        self.created = Some(document.add_feature(feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a sweep at the end of the timeline (decision 0047).
#[derive(Debug, Clone)]
pub struct AddSweep {
    sketch: SketchId,
    path: SketchId,
    operation: Operation,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddSweep {
    /// Sweeps the one outline of `sketch` along the path drawn in `path`.
    #[must_use]
    pub const fn new(
        sketch: SketchId,
        path: SketchId,
        operation: Operation,
        name: Option<String>,
    ) -> Self {
        Self {
            sketch,
            path,
            operation,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddSweep {
    fn name(&self) -> &'static str {
        "feature.sweep"
    }

    fn label(&self) -> String {
        String::from("Sweep")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let record = document
            .sketch(self.sketch)
            .ok_or(ModelError::UnknownSketch(self.sketch))?;
        let found = default_profiles(&record.sketch);
        let [one] = found.as_slice() else {
            return Err(ModelError::InvalidFeature(format!(
                "{} must have exactly one closed outline to sweep",
                record.name
            ))
            .into());
        };
        let profiles = vec![one.clone()];
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Sweep"),
        };
        self.created = Some(document.add_feature(Feature::Sweep {
            name,
            sketch: self.sketch,
            profiles,
            path: self.path,
            operation: self.operation,
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a loft through sketches at the end of the timeline (decision 0046).
#[derive(Debug, Clone)]
pub struct AddLoft {
    sketches: Vec<SketchId>,
    operation: Operation,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddLoft {
    /// Lofts the one outline of each sketch, in order.
    #[must_use]
    pub const fn new(sketches: Vec<SketchId>, operation: Operation, name: Option<String>) -> Self {
        Self {
            sketches,
            operation,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddLoft {
    fn name(&self) -> &'static str {
        "feature.loft"
    }

    fn label(&self) -> String {
        String::from("Loft")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let mut profiles = Vec::new();
        for sketch in &self.sketches {
            let record = document
                .sketch(*sketch)
                .ok_or(ModelError::UnknownSketch(*sketch))?;
            let found = default_profiles(&record.sketch);
            let [one] = found.as_slice() else {
                return Err(ModelError::InvalidFeature(format!(
                    "{} must have exactly one closed outline to loft through",
                    record.name
                ))
                .into());
            };
            profiles.push(one.clone());
        }
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Loft"),
        };
        self.created = Some(document.add_feature(Feature::Loft {
            name,
            sketches: self.sketches.clone(),
            profiles,
            operation: self.operation,
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a combine of bodies at the end of the timeline (decision 0036).
#[derive(Debug, Clone)]
pub struct AddCombine {
    target: FeatureId,
    tools: Vec<FeatureId>,
    operation: CombineOperation,
    keep_tools: bool,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddCombine {
    /// Puts the `tools` bodies to the `target` body.
    #[must_use]
    pub const fn new(
        target: FeatureId,
        tools: Vec<FeatureId>,
        operation: CombineOperation,
        keep_tools: bool,
        name: Option<String>,
    ) -> Self {
        Self {
            target,
            tools,
            operation,
            keep_tools,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddCombine {
    fn name(&self) -> &'static str {
        "feature.combine"
    }

    fn label(&self) -> String {
        String::from("Combine")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        for body in std::iter::once(&self.target).chain(&self.tools) {
            if document.feature(*body).is_none() {
                return Err(ModelError::UnknownFeature(*body).into());
            }
        }
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Combine"),
        };
        self.created = Some(document.add_feature(Feature::Combine {
            name,
            target: self.target,
            tools: self.tools.clone(),
            operation: self.operation,
            keep_tools: self.keep_tools,
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a revolve at the end of the timeline (decision 0021).
#[derive(Debug, Clone)]
pub struct AddRevolve {
    sketch: SketchId,
    profiles: Option<Vec<ProfileKey>>,
    axis: RevolveAxis,
    angle: f64,
    expression: Option<String>,
    operation: Operation,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddRevolve {
    /// Turns `profiles` of `sketch` (by default every region that is
    /// material) `angle` degrees about `axis`.
    #[must_use]
    pub const fn new(
        sketch: SketchId,
        profiles: Option<Vec<ProfileKey>>,
        axis: RevolveAxis,
        angle: f64,
        operation: Operation,
        name: Option<String>,
    ) -> Self {
        Self {
            sketch,
            profiles,
            axis,
            angle,
            expression: None,
            operation,
            name,
            created: None,
            undone: None,
        }
    }

    /// Makes the angle follow an expression of the parameters.
    #[must_use]
    pub fn with_expression(mut self, expression: Option<String>) -> Self {
        self.expression = expression;
        self
    }
}

impl Command for AddRevolve {
    fn name(&self) -> &'static str {
        "feature.revolve"
    }

    fn label(&self) -> String {
        String::from(match self.operation {
            Operation::Join => "Revolve",
            Operation::Cut => "Revolve cut",
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let record = document
            .sketch(self.sketch)
            .ok_or(ModelError::UnknownSketch(self.sketch))?;
        let profiles = match &self.profiles {
            Some(p) => p.clone(),
            None => default_profiles(&record.sketch),
        };
        if profiles.is_empty() {
            return Err(ModelError::InvalidFeature(format!(
                "{} has no closed profile to revolve; close the outline first",
                record.name
            ))
            .into());
        }
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Revolve"),
        };
        let angle = match &self.expression {
            Some(text) => document.evaluate(text)?,
            None => self.angle,
        };
        let feature = Feature::Revolve {
            name,
            sketch: self.sketch,
            profiles,
            axis: self.axis,
            angle,
            angle_expression: self.expression.clone(),
            operation: self.operation,
        };
        self.created = Some(document.add_feature(feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Changes a revolve's angle, axis, operation or profiles.
#[derive(Debug, Clone)]
pub struct EditRevolve {
    id: FeatureId,
    angle: Option<f64>,
    expression: Option<String>,
    axis: Option<RevolveAxis>,
    operation: Option<Operation>,
    profiles: Option<Vec<ProfileKey>>,
    previous: Option<Feature>,
}

impl EditRevolve {
    /// Changes whichever of the values are given.
    #[must_use]
    pub const fn new(
        id: FeatureId,
        angle: Option<f64>,
        axis: Option<RevolveAxis>,
        operation: Option<Operation>,
        profiles: Option<Vec<ProfileKey>>,
    ) -> Self {
        Self {
            id,
            angle,
            expression: None,
            axis,
            operation,
            profiles,
            previous: None,
        }
    }

    /// Makes the angle follow an expression instead.
    #[must_use]
    pub fn with_expression(mut self, expression: Option<String>) -> Self {
        self.expression = expression;
        self
    }
}

impl Command for EditRevolve {
    fn name(&self) -> &'static str {
        "feature.edit_revolve"
    }

    fn label(&self) -> String {
        String::from("Edit revolve")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        let Feature::Revolve {
            angle,
            angle_expression,
            axis,
            operation,
            profiles,
            ..
        } = &mut feature
        else {
            return Err(
                ModelError::InvalidFeature(String::from("that feature is not a revolve")).into(),
            );
        };
        // A plain number replaces an expression; an expression sets both.
        if let Some(text) = &self.expression {
            *angle = document.evaluate(text)?;
            *angle_expression = Some(text.clone());
        } else if let Some(a) = self.angle {
            *angle = a;
            *angle_expression = None;
        }
        if let Some(a) = self.axis {
            *axis = a;
        }
        if let Some(o) = self.operation {
            *operation = o;
        }
        if let Some(p) = &self.profiles {
            p.clone_into(profiles);
        }
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// Adds a solid read from a STEP or IGES file at the end of the timeline (decision
/// 0017). The file's content goes into the document, so the project opens
/// without the original file.
#[derive(Debug, Clone)]
pub struct AddImport {
    source: String,
    content: String,
    operation: Operation,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddImport {
    /// Imports `content`, the STEP or IGES text of a file called `source`;
    /// which one is told from the content.
    #[must_use]
    pub const fn new(
        source: String,
        content: String,
        operation: Operation,
        name: Option<String>,
    ) -> Self {
        Self {
            source,
            content,
            operation,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddImport {
    fn name(&self) -> &'static str {
        "feature.import"
    }

    fn label(&self) -> String {
        format!("Import {}", self.source)
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let source = self
            .source
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if source.is_empty() {
            return Err(
                ModelError::InvalidFeature(String::from("an imported file needs a name")).into(),
            );
        }
        let Some(format) = ImportFormat::sniff(&self.content) else {
            return Err(ModelError::InvalidFeature(format!(
                "{source} is not a STEP or IGES file: it neither starts with ISO-10303-21 \
                 nor has IGES's start section"
            ))
            .into());
        };
        let data = ImportData(std::sync::Arc::new(self.content.as_bytes().to_vec()));
        let (bytes, hash) = data.fingerprint();
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Import"),
        };
        let feature = Feature::Import {
            name,
            source,
            format,
            operation: self.operation,
            bytes,
            hash,
            data,
        };
        self.created = Some(document.add_feature(feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a reference mesh read from an STL file at the end of the timeline
/// (decision 0018): shown and measured, never joined to the solid.
#[derive(Debug, Clone)]
pub struct AddReference {
    source: String,
    content: std::sync::Arc<Vec<u8>>,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddReference {
    /// Adds `content`, the bytes of an STL file called `source`.
    #[must_use]
    pub fn new(source: String, content: Vec<u8>, name: Option<String>) -> Self {
        Self {
            source,
            content: std::sync::Arc::new(content),
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddReference {
    fn name(&self) -> &'static str {
        "feature.reference"
    }

    fn label(&self) -> String {
        format!("Mesh {}", self.source)
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let source = self
            .source
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default()
            .trim()
            .to_owned();
        if source.is_empty() {
            return Err(ModelError::InvalidFeature(String::from(
                "a reference mesh needs a file name",
            ))
            .into());
        }
        // Refuse what cannot be read now, not on every rebuild.
        cndt_geom::stl::read(&self.content)
            .map_err(|reason| ModelError::InvalidFeature(format!("{source}: {reason}")))?;
        let data = ImportData(self.content.clone());
        let (bytes, hash) = data.fingerprint();
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Mesh"),
        };
        let feature = Feature::Reference {
            name,
            source,
            bytes,
            hash,
            data,
        };
        self.created = Some(document.add_feature(feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Changes an extrusion's values.
#[derive(Debug, Clone)]
pub struct EditExtrude {
    id: FeatureId,
    distance: Option<f64>,
    expression: Option<String>,
    operation: Option<Operation>,
    profiles: Option<Vec<ProfileKey>>,
    previous: Option<Feature>,
}

impl EditExtrude {
    /// Changes whichever of the values are given.
    #[must_use]
    pub const fn new(
        id: FeatureId,
        distance: Option<f64>,
        operation: Option<Operation>,
        profiles: Option<Vec<ProfileKey>>,
    ) -> Self {
        Self {
            id,
            distance,
            expression: None,
            operation,
            profiles,
            previous: None,
        }
    }
}

impl EditExtrude {
    /// Makes the distance follow an expression instead.
    #[must_use]
    pub fn with_expression(mut self, expression: Option<String>) -> Self {
        self.expression = expression;
        self
    }
}

impl Command for EditExtrude {
    fn name(&self) -> &'static str {
        "feature.edit_extrude"
    }

    fn label(&self) -> String {
        String::from("Edit extrude")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        let Feature::Extrude {
            distance,
            distance_expression,
            operation,
            profiles,
            ..
        } = &mut feature
        else {
            return Err(
                ModelError::InvalidFeature(String::from("that feature is not an extrude")).into(),
            );
        };
        // A plain number replaces an expression; an expression sets both.
        if let Some(text) = &self.expression {
            *distance = document.evaluate(text)?;
            *distance_expression = Some(text.clone());
        } else if let Some(d) = self.distance {
            *distance = d;
            *distance_expression = None;
        }
        if let Some(o) = self.operation {
            *operation = o;
        }
        if let Some(p) = &self.profiles {
            p.clone_into(profiles);
        }
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// The points a new hole uses when none are picked: the sketch's free-standing
/// points, the ones no line, circle or arc is drawn from.
fn standalone_points(document: &Document, sketch: SketchId) -> Vec<EntityId> {
    let Some(record) = document.sketch(sketch) else {
        return Vec::new();
    };
    let used: Vec<EntityId> = record
        .sketch
        .entities()
        .flat_map(|(_, e)| e.geometry.points())
        .collect();
    record
        .sketch
        .entities()
        .filter(|(id, e)| {
            matches!(e.geometry, Geometry::Point { .. }) && !e.construction && !used.contains(id)
        })
        .map(|(id, _)| id)
        .collect()
}

/// Adds a hole feature at the end of the timeline.
#[derive(Debug, Clone)]
pub struct AddHole {
    sketch: SketchId,
    points: Option<Vec<EntityId>>,
    spec: HoleSpec,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddHole {
    /// Holes at `points` of `sketch`, or when `None`, at every free-standing
    /// point of it.
    #[must_use]
    pub const fn new(
        sketch: SketchId,
        points: Option<Vec<EntityId>>,
        spec: HoleSpec,
        name: Option<String>,
    ) -> Self {
        Self {
            sketch,
            points,
            spec,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddHole {
    fn name(&self) -> &'static str {
        "feature.hole"
    }

    fn label(&self) -> String {
        String::from("Hole")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let record = document
            .sketch(self.sketch)
            .ok_or(ModelError::UnknownSketch(self.sketch))?;
        let points = match &self.points {
            Some(p) => p.clone(),
            None => standalone_points(document, self.sketch),
        };
        if points.is_empty() {
            return Err(ModelError::InvalidFeature(format!(
                "{} has no points to put holes at; add points to the sketch first",
                record.name
            ))
            .into());
        }
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Hole"),
        };
        let feature = Feature::Hole {
            name,
            sketch: self.sketch,
            points,
            spec: self.spec.clone(),
        };
        self.created = Some(document.add_feature(feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Changes a hole's size and type, keeping its points.
#[derive(Debug, Clone)]
pub struct EditHole {
    id: FeatureId,
    spec: HoleSpec,
    previous: Option<Feature>,
}

impl EditHole {
    /// Gives hole feature `id` a new size and type.
    #[must_use]
    pub const fn new(id: FeatureId, spec: HoleSpec) -> Self {
        Self {
            id,
            spec,
            previous: None,
        }
    }
}

impl Command for EditHole {
    fn name(&self) -> &'static str {
        "feature.edit_hole"
    }

    fn label(&self) -> String {
        String::from("Edit hole")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        let Feature::Hole { spec, .. } = &mut feature else {
            return Err(
                ModelError::InvalidFeature(String::from("that feature is not a hole")).into(),
            );
        };
        *spec = self.spec.clone();
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// Chamfer or fillet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlendKind {
    /// A 45° bevel.
    Chamfer,
    /// A round.
    Fillet,
}

/// Adds a chamfer or fillet at the end of the timeline.
#[derive(Debug, Clone)]
pub struct AddBlend {
    kind: BlendKind,
    edges: Vec<EdgeTarget>,
    size: f64,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddBlend {
    /// Blends `edges` by `size` millimetres (chamfer distance or radius).
    #[must_use]
    pub const fn new(
        kind: BlendKind,
        edges: Vec<EdgeTarget>,
        size: f64,
        name: Option<String>,
    ) -> Self {
        Self {
            kind,
            edges,
            size,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddBlend {
    fn name(&self) -> &'static str {
        match self.kind {
            BlendKind::Chamfer => "feature.chamfer",
            BlendKind::Fillet => "feature.fillet",
        }
    }

    fn label(&self) -> String {
        String::from(match self.kind {
            BlendKind::Chamfer => "Chamfer",
            BlendKind::Fillet => "Fillet",
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let prefix = self.label();
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| document.next_feature_name(&prefix));
        let edges = self.edges.clone();
        let feature = match self.kind {
            BlendKind::Chamfer => Feature::Chamfer {
                name,
                edges,
                distance: self.size,
            },
            BlendKind::Fillet => Feature::Fillet {
                name,
                edges,
                radius: self.size,
            },
        };
        self.created = Some(document.add_feature(feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Changes a chamfer's distance or a fillet's radius.
#[derive(Debug, Clone)]
pub struct EditBlend {
    id: FeatureId,
    size: f64,
    previous: Option<Feature>,
}

impl EditBlend {
    /// Gives blend feature `id` a new size.
    #[must_use]
    pub const fn new(id: FeatureId, size: f64) -> Self {
        Self {
            id,
            size,
            previous: None,
        }
    }
}

impl Command for EditBlend {
    fn name(&self) -> &'static str {
        "feature.edit_blend"
    }

    fn label(&self) -> String {
        String::from("Edit blend")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        match &mut feature {
            Feature::Chamfer { distance: size, .. } | Feature::Fillet { radius: size, .. } => {
                *size = self.size
            }
            _ => {
                return Err(ModelError::InvalidFeature(String::from(
                    "that feature is not a chamfer or fillet",
                ))
                .into());
            }
        }
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// Adds a press/pull at the end of the timeline (decision 0051).
#[derive(Debug, Clone)]
pub struct AddPressPull {
    face: String,
    distance: f64,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddPressPull {
    /// Moves `face` by `distance` millimetres along its outward normal.
    #[must_use]
    pub const fn new(face: String, distance: f64, name: Option<String>) -> Self {
        Self {
            face,
            distance,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddPressPull {
    fn name(&self) -> &'static str {
        "feature.press_pull"
    }

    fn label(&self) -> String {
        String::from("Press/Pull")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| document.next_feature_name("PressPull"));
        self.created = Some(document.add_feature(Feature::PressPull {
            name,
            face: self.face.clone(),
            distance: self.distance,
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a face deletion at the end of the timeline (decision 0051).
#[derive(Debug, Clone)]
pub struct AddDeleteFaces {
    faces: Vec<String>,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddDeleteFaces {
    /// Removes `faces`, letting their neighbours close the gap.
    #[must_use]
    pub const fn new(faces: Vec<String>, name: Option<String>) -> Self {
        Self {
            faces,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddDeleteFaces {
    fn name(&self) -> &'static str {
        "feature.delete_faces"
    }

    fn label(&self) -> String {
        String::from("Delete faces")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| document.next_feature_name("DeleteFaces"));
        self.created = Some(document.add_feature(Feature::DeleteFaces {
            name,
            faces: self.faces.clone(),
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a rib at the end of the timeline (decision 0067).
#[derive(Debug, Clone)]
pub struct AddRib {
    sketch: SketchId,
    thickness: f64,
    flip: bool,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddRib {
    /// A web `thickness` wide from `sketch`'s chain to the part.
    #[must_use]
    pub const fn new(sketch: SketchId, thickness: f64, flip: bool, name: Option<String>) -> Self {
        Self {
            sketch,
            thickness,
            flip,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddRib {
    fn name(&self) -> &'static str {
        "feature.rib"
    }

    fn label(&self) -> String {
        String::from("Rib")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| document.next_feature_name("Rib"));
        self.created = Some(document.add_feature(Feature::Rib {
            name,
            sketch: self.sketch,
            thickness: self.thickness,
            flip: self.flip,
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Changes a rib's thickness and side.
#[derive(Debug, Clone)]
pub struct EditRib {
    id: FeatureId,
    thickness: f64,
    flip: bool,
    previous: Option<Feature>,
}

impl EditRib {
    /// Gives rib feature `id` a new thickness and side.
    #[must_use]
    pub const fn new(id: FeatureId, thickness: f64, flip: bool) -> Self {
        Self {
            id,
            thickness,
            flip,
            previous: None,
        }
    }
}

impl Command for EditRib {
    fn name(&self) -> &'static str {
        "feature.edit_rib"
    }

    fn label(&self) -> String {
        String::from("Edit rib")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        match &mut feature {
            Feature::Rib {
                thickness, flip, ..
            } => (*thickness, *flip) = (self.thickness, self.flip),
            _ => {
                return Err(
                    ModelError::InvalidFeature(String::from("that feature is not a rib")).into(),
                );
            }
        }
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// Adds a draft at the end of the timeline (decision 0066).
#[derive(Debug, Clone)]
pub struct AddDraft {
    faces: Vec<String>,
    neutral: String,
    angle: f64,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddDraft {
    /// Slopes `faces` by `angle` degrees about the `neutral` face's plane.
    #[must_use]
    pub const fn new(
        faces: Vec<String>,
        neutral: String,
        angle: f64,
        name: Option<String>,
    ) -> Self {
        Self {
            faces,
            neutral,
            angle,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddDraft {
    fn name(&self) -> &'static str {
        "feature.draft"
    }

    fn label(&self) -> String {
        String::from("Draft")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| document.next_feature_name("Draft"));
        self.created = Some(document.add_feature(Feature::Draft {
            name,
            faces: self.faces.clone(),
            neutral: self.neutral.clone(),
            angle: self.angle,
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Changes a draft's angle.
#[derive(Debug, Clone)]
pub struct EditDraft {
    id: FeatureId,
    angle: f64,
    previous: Option<Feature>,
}

impl EditDraft {
    /// Gives draft feature `id` a new angle.
    #[must_use]
    pub const fn new(id: FeatureId, angle: f64) -> Self {
        Self {
            id,
            angle,
            previous: None,
        }
    }
}

impl Command for EditDraft {
    fn name(&self) -> &'static str {
        "feature.edit_draft"
    }

    fn label(&self) -> String {
        String::from("Edit draft")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        match &mut feature {
            Feature::Draft { angle, .. } => *angle = self.angle,
            _ => {
                return Err(ModelError::InvalidFeature(String::from(
                    "that feature is not a draft",
                ))
                .into());
            }
        }
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// Changes a press/pull's distance.
#[derive(Debug, Clone)]
pub struct EditPressPull {
    id: FeatureId,
    distance: f64,
    previous: Option<Feature>,
}

impl EditPressPull {
    /// Gives press/pull feature `id` a new distance.
    #[must_use]
    pub const fn new(id: FeatureId, distance: f64) -> Self {
        Self {
            id,
            distance,
            previous: None,
        }
    }
}

impl Command for EditPressPull {
    fn name(&self) -> &'static str {
        "feature.edit_press_pull"
    }

    fn label(&self) -> String {
        String::from("Edit press/pull")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        match &mut feature {
            Feature::PressPull { distance, .. } => *distance = self.distance,
            _ => {
                return Err(ModelError::InvalidFeature(String::from(
                    "that feature is not a press/pull",
                ))
                .into());
            }
        }
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// Adds a shell at the end of the timeline (decision 0027).
#[derive(Debug, Clone)]
pub struct AddShell {
    faces: Vec<String>,
    thickness: f64,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddShell {
    /// Hollows the part to a wall of `thickness` millimetres, leaving
    /// `faces` open.
    #[must_use]
    pub const fn new(faces: Vec<String>, thickness: f64, name: Option<String>) -> Self {
        Self {
            faces,
            thickness,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddShell {
    fn name(&self) -> &'static str {
        "feature.shell"
    }

    fn label(&self) -> String {
        String::from("Shell")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let name = self
            .name
            .clone()
            .unwrap_or_else(|| document.next_feature_name("Shell"));
        self.created = Some(document.add_feature(Feature::Shell {
            name,
            faces: self.faces.clone(),
            thickness: self.thickness,
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Changes a shell's wall thickness.
#[derive(Debug, Clone)]
pub struct EditShell {
    id: FeatureId,
    thickness: f64,
    previous: Option<Feature>,
}

impl EditShell {
    /// Gives shell feature `id` a new wall thickness.
    #[must_use]
    pub const fn new(id: FeatureId, thickness: f64) -> Self {
        Self {
            id,
            thickness,
            previous: None,
        }
    }
}

impl Command for EditShell {
    fn name(&self) -> &'static str {
        "feature.edit_shell"
    }

    fn label(&self) -> String {
        String::from("Edit shell")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let mut feature = document
            .feature(self.id)
            .cloned()
            .ok_or(ModelError::UnknownFeature(self.id))?;
        match &mut feature {
            Feature::Shell { thickness, .. } => *thickness = self.thickness,
            _ => {
                return Err(ModelError::InvalidFeature(String::from(
                    "that feature is not a shell",
                ))
                .into());
            }
        }
        self.previous = Some(document.replace_feature(self.id, feature)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let previous = self.previous.take().ok_or(CommandError::NotApplied)?;
        document.replace_feature(self.id, previous)?;
        Ok(())
    }
}

/// A pattern's grid: copies and spacing along sketch X and Y.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Grid {
    /// Copies along X, counting the original.
    pub count_x: u32,
    /// Millimetres between them.
    pub spacing_x: f64,
    /// Copies along Y, counting the original.
    pub count_y: u32,
    /// Millimetres between them.
    pub spacing_y: f64,
}

/// Adds a pattern of an earlier feature, or with `id`, changes one's grid.
#[derive(Debug, Clone)]
pub struct SetPattern {
    id: Option<FeatureId>,
    source: FeatureId,
    grid: Grid,
    name: Option<String>,
    before: Option<Box<Document>>,
}

impl SetPattern {
    /// A new pattern repeating `source`.
    #[must_use]
    pub const fn add(source: FeatureId, grid: Grid, name: Option<String>) -> Self {
        Self {
            id: None,
            source,
            grid,
            name,
            before: None,
        }
    }

    /// A new grid for pattern `id`.
    #[must_use]
    pub const fn edit(id: FeatureId, grid: Grid) -> Self {
        Self {
            id: Some(id),
            source: FeatureId(0),
            grid,
            name: None,
            before: None,
        }
    }
}

impl Command for SetPattern {
    fn name(&self) -> &'static str {
        if self.id.is_some() {
            "feature.edit_pattern"
        } else {
            "feature.pattern"
        }
    }

    fn label(&self) -> String {
        String::from(if self.id.is_some() {
            "Edit pattern"
        } else {
            "Pattern"
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = document.clone();
        let Grid {
            count_x,
            spacing_x,
            count_y,
            spacing_y,
        } = self.grid;
        match self.id {
            Some(id) => {
                let Some(Feature::Pattern { name, feature, .. }) = document.feature(id).cloned()
                else {
                    return Err(ModelError::InvalidFeature(String::from(
                        "that feature is not a pattern",
                    ))
                    .into());
                };
                let pattern = Feature::Pattern {
                    name,
                    feature,
                    count_x,
                    spacing_x,
                    count_y,
                    spacing_y,
                };
                document.replace_feature(id, pattern)?;
            }
            None => {
                match document.feature(self.source) {
                    Some(Feature::Extrude { .. } | Feature::Hole { .. }) => {}
                    Some(_) => {
                        return Err(ModelError::InvalidFeature(String::from(
                            "only extrudes and holes can be patterned for now",
                        ))
                        .into());
                    }
                    None => return Err(ModelError::UnknownFeature(self.source).into()),
                }
                let name = self
                    .name
                    .clone()
                    .unwrap_or_else(|| document.next_feature_name("Pattern"));
                let pattern = Feature::Pattern {
                    name,
                    feature: self.source,
                    count_x,
                    spacing_x,
                    count_y,
                    spacing_y,
                };
                document.add_feature(pattern)?;
            }
        }
        self.before = Some(Box::new(before));
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = self.before.take().ok_or(CommandError::NotApplied)?;
        *document = *before;
        Ok(())
    }
}

/// Adds a circular pattern of an earlier feature, or with `id`, changes one's
/// count, angle and centre (decision 0022).
#[derive(Debug, Clone)]
pub struct SetCircularPattern {
    id: Option<FeatureId>,
    source: FeatureId,
    count: u32,
    angle: f64,
    center: Option<EntityId>,
    axis: Option<ReferenceId>,
    name: Option<String>,
    before: Option<Box<Document>>,
}

impl SetCircularPattern {
    /// A new circular pattern repeating `source`.
    #[must_use]
    pub const fn add(
        source: FeatureId,
        count: u32,
        angle: f64,
        center: Option<EntityId>,
        axis: Option<ReferenceId>,
        name: Option<String>,
    ) -> Self {
        Self {
            id: None,
            source,
            count,
            angle,
            center,
            axis,
            name,
            before: None,
        }
    }

    /// New values for circular pattern `id`.
    #[must_use]
    pub const fn edit(
        id: FeatureId,
        count: u32,
        angle: f64,
        center: Option<EntityId>,
        axis: Option<ReferenceId>,
    ) -> Self {
        Self {
            id: Some(id),
            source: FeatureId(0),
            count,
            angle,
            center,
            axis,
            name: None,
            before: None,
        }
    }
}

impl Command for SetCircularPattern {
    fn name(&self) -> &'static str {
        if self.id.is_some() {
            "feature.edit_circular_pattern"
        } else {
            "feature.circular_pattern"
        }
    }

    fn label(&self) -> String {
        String::from(if self.id.is_some() {
            "Edit circular pattern"
        } else {
            "Circular pattern"
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = document.clone();
        let (count, angle, center, axis) = (self.count, self.angle, self.center, self.axis);
        match self.id {
            Some(id) => {
                let Some(Feature::CircularPattern { name, feature, .. }) =
                    document.feature(id).cloned()
                else {
                    return Err(ModelError::InvalidFeature(String::from(
                        "that feature is not a circular pattern",
                    ))
                    .into());
                };
                let pattern = Feature::CircularPattern {
                    name,
                    feature,
                    count,
                    angle,
                    center,
                    axis,
                };
                document.replace_feature(id, pattern)?;
            }
            None => {
                match document.feature(self.source) {
                    Some(
                        Feature::Extrude { .. } | Feature::Hole { .. } | Feature::Revolve { .. },
                    ) => {}
                    Some(_) => {
                        return Err(ModelError::InvalidFeature(String::from(
                            "only extrudes, holes and revolves can be patterned",
                        ))
                        .into());
                    }
                    None => return Err(ModelError::UnknownFeature(self.source).into()),
                }
                let name = self
                    .name
                    .clone()
                    .unwrap_or_else(|| document.next_feature_name("CircularPattern"));
                let pattern = Feature::CircularPattern {
                    name,
                    feature: self.source,
                    count,
                    angle,
                    center,
                    axis,
                };
                document.add_feature(pattern)?;
            }
        }
        self.before = Some(Box::new(before));
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = self.before.take().ok_or(CommandError::NotApplied)?;
        *document = *before;
        Ok(())
    }
}

/// Adds a mirror of an earlier feature, or with `id`, changes one's plane
/// (decision 0023).
#[derive(Debug, Clone)]
pub struct SetMirror {
    id: Option<FeatureId>,
    source: FeatureId,
    plane: MirrorPlane,
    name: Option<String>,
    before: Option<Box<Document>>,
}

impl SetMirror {
    /// A new mirror of `source` in `plane`.
    #[must_use]
    pub const fn add(source: FeatureId, plane: MirrorPlane, name: Option<String>) -> Self {
        Self {
            id: None,
            source,
            plane,
            name,
            before: None,
        }
    }

    /// A new plane for mirror `id`.
    #[must_use]
    pub const fn edit(id: FeatureId, plane: MirrorPlane) -> Self {
        Self {
            id: Some(id),
            source: FeatureId(0),
            plane,
            name: None,
            before: None,
        }
    }
}

impl Command for SetMirror {
    fn name(&self) -> &'static str {
        if self.id.is_some() {
            "feature.edit_mirror"
        } else {
            "feature.mirror"
        }
    }

    fn label(&self) -> String {
        String::from(if self.id.is_some() {
            "Edit mirror"
        } else {
            "Mirror"
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = document.clone();
        let plane = self.plane;
        match self.id {
            Some(id) => {
                let Some(Feature::Mirror { name, feature, .. }) = document.feature(id).cloned()
                else {
                    return Err(ModelError::InvalidFeature(String::from(
                        "that feature is not a mirror",
                    ))
                    .into());
                };
                document.replace_feature(
                    id,
                    Feature::Mirror {
                        name,
                        feature,
                        plane,
                    },
                )?;
            }
            None => {
                match document.feature(self.source) {
                    Some(
                        Feature::Extrude { .. } | Feature::Hole { .. } | Feature::Revolve { .. },
                    ) => {}
                    Some(_) => {
                        return Err(ModelError::InvalidFeature(String::from(
                            "only extrudes, holes and revolves can be mirrored",
                        ))
                        .into());
                    }
                    None => return Err(ModelError::UnknownFeature(self.source).into()),
                }
                let name = self
                    .name
                    .clone()
                    .unwrap_or_else(|| document.next_feature_name("Mirror"));
                document.add_feature(Feature::Mirror {
                    name,
                    feature: self.source,
                    plane,
                })?;
            }
        }
        self.before = Some(Box::new(before));
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = self.before.take().ok_or(CommandError::NotApplied)?;
        *document = *before;
        Ok(())
    }
}

/// Deletes a feature from the timeline.
#[derive(Debug, Clone)]
pub struct DeleteFeature {
    id: FeatureId,
    removed: Option<(usize, FeatureEntry)>,
}

impl DeleteFeature {
    /// Deletes feature `id`.
    #[must_use]
    pub const fn new(id: FeatureId) -> Self {
        Self { id, removed: None }
    }
}

impl Command for DeleteFeature {
    fn name(&self) -> &'static str {
        "feature.delete"
    }

    fn label(&self) -> String {
        String::from("Delete feature")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        self.removed = Some(document.remove_feature(self.id)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let (index, entry) = self.removed.take().ok_or(CommandError::NotApplied)?;
        document.restore_feature(index, entry);
        Ok(())
    }
}

/// Suppresses or unsuppresses a feature (decision 0028).
#[derive(Debug, Clone)]
pub struct SuppressFeature {
    id: FeatureId,
    suppressed: bool,
    before: Option<bool>,
}

impl SuppressFeature {
    /// Sets whether feature `id` is suppressed.
    #[must_use]
    pub const fn new(id: FeatureId, suppressed: bool) -> Self {
        Self {
            id,
            suppressed,
            before: None,
        }
    }
}

impl Command for SuppressFeature {
    fn name(&self) -> &'static str {
        "feature.suppress"
    }

    fn label(&self) -> String {
        String::from(if self.suppressed {
            "Suppress feature"
        } else {
            "Unsuppress feature"
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        self.before = Some(document.set_suppressed(self.id, self.suppressed)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = self.before.take().ok_or(CommandError::NotApplied)?;
        document.set_suppressed(self.id, before)?;
        Ok(())
    }
}

/// Moves a feature to another place in the timeline (decision 0028).
#[derive(Debug, Clone)]
pub struct MoveFeature {
    id: FeatureId,
    to: usize,
    from: Option<usize>,
}

impl MoveFeature {
    /// Moves feature `id` to position `to`, counting from 0.
    #[must_use]
    pub const fn new(id: FeatureId, to: usize) -> Self {
        Self { id, to, from: None }
    }
}

impl Command for MoveFeature {
    fn name(&self) -> &'static str {
        "feature.move"
    }

    fn label(&self) -> String {
        String::from("Reorder feature")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        self.from = Some(document.move_feature(self.id, self.to)?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let from = self.from.take().ok_or(CommandError::NotApplied)?;
        document.move_feature(self.id, from)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::{EditSketch, Session, SketchEdit};
    use cndt_model::Plane;
    use cndt_model::sketch::Point2;

    fn with_rectangle() -> (Session, SketchId) {
        let mut document = Document::default();
        let id = document.add_sketch("", Plane::Xy).unwrap();
        let mut session = Session::new(document);
        let rectangle = SketchEdit::AddRectangle {
            from: Point2::new(0.0, 0.0),
            to: Point2::new(9.0, 5.0),
        };
        session
            .execute(Box::new(EditSketch::new(id, rectangle)))
            .unwrap();
        (session, id)
    }

    #[test]
    fn extrude_edit_delete_with_undo_and_redo() {
        let (mut session, sketch) = with_rectangle();
        session
            .execute(Box::new(AddExtrude::new(
                sketch,
                None,
                10.0,
                Operation::Join,
                None,
            )))
            .unwrap();
        let added = session.document().clone();
        let Feature::Extrude { name, profiles, .. } = &added.features()[0].feature else {
            panic!()
        };
        assert_eq!(name, "Extrude1");
        assert_eq!(profiles.len(), 1);
        session
            .execute(Box::new(EditExtrude::new(
                FeatureId(0),
                Some(25.0),
                None,
                None,
            )))
            .unwrap();
        session
            .execute(Box::new(DeleteFeature::new(FeatureId(0))))
            .unwrap();
        assert!(session.document().features().is_empty());
        session.undo().unwrap();
        session.undo().unwrap();
        assert_eq!(session.document(), &added);
        session.undo().unwrap();
        assert!(session.document().features().is_empty());
        session.redo().unwrap();
        assert_eq!(
            session.document(),
            &added,
            "redo restores the same id and name"
        );
    }

    #[test]
    fn holes_default_to_free_standing_points() {
        let (mut session, sketch) = with_rectangle();
        session
            .execute(Box::new(AddExtrude::new(
                sketch,
                None,
                10.0,
                Operation::Join,
                None,
            )))
            .unwrap();
        let spec = HoleSpec {
            diameter: 3.0,
            depth: cndt_model::HoleDepth::Through,
            tip_angle: 118.0,
            counterbore: None,
            thread: None,
            fit: None,
        };
        // The rectangle's corners are not free-standing: nothing to drill yet.
        let error = session
            .execute(Box::new(AddHole::new(sketch, None, spec.clone(), None)))
            .unwrap_err();
        assert!(error.to_string().contains("no points"), "{error}");
        let add = SketchEdit::AddPoint(Point2::new(4.5, 2.5));
        session
            .execute(Box::new(EditSketch::new(sketch, add)))
            .unwrap();
        session
            .execute(Box::new(AddHole::new(sketch, None, spec.clone(), None)))
            .unwrap();
        let Feature::Hole { name, points, .. } = &session.document().features()[1].feature else {
            panic!()
        };
        assert_eq!((name.as_str(), points.len()), ("Hole1", 1));
        let bigger = HoleSpec {
            diameter: 4.0,
            ..spec
        };
        session
            .execute(Box::new(EditHole::new(FeatureId(1), bigger)))
            .unwrap();
        session.undo().unwrap();
        let Feature::Hole { spec, .. } = &session.document().features()[1].feature else {
            panic!()
        };
        assert!((spec.diameter - 3.0).abs() < 1e-12);
    }

    #[test]
    fn an_open_sketch_cannot_be_extruded() {
        let mut document = Document::default();
        let id = document.add_sketch("", Plane::Xy).unwrap();
        let mut session = Session::new(document);
        let error = session
            .execute(Box::new(AddExtrude::new(
                id,
                None,
                10.0,
                Operation::Join,
                None,
            )))
            .unwrap_err();
        assert!(error.to_string().contains("no closed profile"), "{error}");
        let bad = EditExtrude::new(FeatureId(3), Some(1.0), None, None);
        assert!(session.execute(Box::new(bad)).is_err());
    }
}

/// Changes the CAM definitions (decision 0014). Undo restores the document
/// exactly.
#[derive(Debug, Clone)]
pub struct EditCam {
    name: &'static str,
    edit: cndt_model::cam::CamEdit,
    before: Option<Box<Document>>,
}

impl EditCam {
    /// A command registered as `name` that applies `edit`.
    #[must_use]
    pub const fn new(name: &'static str, edit: cndt_model::cam::CamEdit) -> Self {
        Self {
            name,
            edit,
            before: None,
        }
    }
}

impl Command for EditCam {
    fn name(&self) -> &'static str {
        self.name
    }

    fn label(&self) -> String {
        use cndt_model::cam::CamEdit as E;
        String::from(match self.edit {
            E::SetStock(_) => "Set stock",
            E::AddSetup { .. } => "Add setup",
            E::AddLatheSetup { .. } => "Add lathe setup",
            E::AddWireSetup { .. } => "Add wire setup",
            E::SetTilt { .. } => "Tilt setup",
            E::AddWrapSetup { .. } => "Add wrap setup",
            E::RemoveSetup(_) => "Delete setup",
            E::SetRepeat { .. } => "Repeat setup",
            E::AddOperation { .. } => "Add operation",
            E::AddOperations { .. } => "Add operations",
            E::SetOperation { .. } => "Change operation",
            E::RemoveOperation { .. } => "Delete operation",
            E::SetTool { .. } => "Set tool",
            E::RemoveTool(_) => "Delete tool",
            E::ApplyMaterial { .. } => "Set speeds and feeds",
            E::SetBody { .. } => "Choose setup body",
            E::AddFixture { .. } => "Add fixture",
            E::RemoveFixture { .. } => "Delete fixture",
            E::SetVise { vise: Some(_), .. } => "Set vise",
            E::SetVise { vise: None, .. } => "Remove vise",
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = document.clone();
        document.edit_cam(self.edit.clone())?;
        self.before = Some(Box::new(before));
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let before = self.before.take().ok_or(CommandError::NotApplied)?;
        *document = *before;
        Ok(())
    }
}

/// Adds a surface feature (decision 0078).
#[derive(Debug)]
pub struct AddSurface {
    surface: cndt_model::SurfaceOp,
    name: Option<String>,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
}

impl AddSurface {
    /// A surface feature, named `SurfaceN` unless a name is given.
    #[must_use]
    pub fn new(surface: cndt_model::SurfaceOp, name: Option<String>) -> Self {
        Self {
            surface,
            name,
            created: None,
            undone: None,
        }
    }
}

impl Command for AddSurface {
    fn name(&self) -> &'static str {
        "feature.surface"
    }

    fn label(&self) -> String {
        String::from("Surface")
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        if let Some((index, entry)) = self.undone.take() {
            document.restore_feature(index, entry);
            return Ok(());
        }
        let name = match &self.name {
            Some(name) => name.clone(),
            None => document.next_feature_name("Surface"),
        };
        self.created = Some(document.add_feature(Feature::Surface {
            name,
            surface: self.surface.clone(),
        })?);
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        let id = self.created.ok_or(CommandError::NotApplied)?;
        self.undone = Some(document.remove_feature(id)?);
        Ok(())
    }
}

/// Adds a sheet-metal blank, or a fold to one (decision 0079).
#[derive(Debug)]
pub struct SheetMetal {
    change: SheetChange,
    created: Option<FeatureId>,
    undone: Option<(usize, FeatureEntry)>,
    before: Option<cndt_model::Feature>,
}

/// What a sheet-metal command does.
#[derive(Debug, Clone)]
pub enum SheetChange {
    /// A new blank from a sketch.
    Base {
        /// The blank's sketch.
        sketch: SketchId,
        /// Thickness, radius and K-factor.
        sheet: cndt_model::sheet::SheetSpec,
    },
    /// A flange or bend on an existing sheet.
    Fold {
        /// The feature that made it.
        sheet: FeatureId,
        /// The fold.
        fold: cndt_model::sheet::Fold,
    },
}

impl SheetMetal {
    /// The command for one change.
    #[must_use]
    pub const fn new(change: SheetChange) -> Self {
        Self {
            change,
            created: None,
            undone: None,
            before: None,
        }
    }
}

impl Command for SheetMetal {
    fn name(&self) -> &'static str {
        match self.change {
            SheetChange::Base { .. } => "sheet.base",
            SheetChange::Fold {
                fold: cndt_model::sheet::Fold::Flange { .. },
                ..
            } => "sheet.flange",
            SheetChange::Fold { .. } => "sheet.bend",
        }
    }

    fn label(&self) -> String {
        String::from(match self.name() {
            "sheet.base" => "Sheet blank",
            "sheet.flange" => "Flange",
            _ => "Bend",
        })
    }

    fn apply(&mut self, document: &mut Document) -> Result<(), CommandError> {
        match &self.change {
            SheetChange::Base { sketch, sheet } => {
                if let Some((index, entry)) = self.undone.take() {
                    document.restore_feature(index, entry);
                    return Ok(());
                }
                let record = document
                    .sketch(*sketch)
                    .ok_or(ModelError::UnknownSketch(*sketch))?;
                cndt_model::sheet::layout(&record.sketch, sheet)
                    .map_err(ModelError::InvalidFeature)?;
                let name = document.next_feature_name("Sheet");
                self.created = Some(document.add_feature(Feature::SheetMetal {
                    name,
                    sketch: *sketch,
                    sheet: sheet.clone(),
                })?);
            }
            SheetChange::Fold { sheet: id, fold } => {
                let feature = document
                    .feature(*id)
                    .ok_or(ModelError::UnknownFeature(*id))?
                    .clone();
                let mut changed = feature.clone();
                let Feature::SheetMetal { sketch, sheet, .. } = &mut changed else {
                    return Err(ModelError::InvalidFeature(String::from(
                        "that feature is not a sheet-metal blank",
                    ))
                    .into());
                };
                sheet.folds.push(*fold);
                let record = document
                    .sketch(*sketch)
                    .ok_or(ModelError::UnknownSketch(*sketch))?;
                cndt_model::sheet::layout(&record.sketch, sheet)
                    .map_err(ModelError::InvalidFeature)?;
                document.replace_feature(*id, changed)?;
                self.before = Some(feature);
            }
        }
        Ok(())
    }

    fn undo(&mut self, document: &mut Document) -> Result<(), CommandError> {
        match &self.change {
            SheetChange::Base { .. } => {
                let id = self.created.ok_or(CommandError::NotApplied)?;
                self.undone = Some(document.remove_feature(id)?);
            }
            SheetChange::Fold { sheet, .. } => {
                let before = self.before.clone().ok_or(CommandError::NotApplied)?;
                document.replace_feature(*sheet, before)?;
            }
        }
        Ok(())
    }
}
