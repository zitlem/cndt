// SPDX-License-Identifier: AGPL-3.0-or-later
//! Layer 3: reading and writing CNDT project files (`.cndt`).
//!
//! A project file is a ZIP container:
//!
//! | Entry | Content |
//! | --- | --- |
//! | `manifest.json` | Format name, schema version, writing app version, units |
//! | `design/document.json` | The design document |
//! | `extensions/...` | Data owned by modules; kept as-is even if unknown |
//!
//! The rules it follows (architecture "Files" section, decision 0009):
//! - Every file has a schema version. A newer file is refused with a clear
//!   message; an older one would be migrated.
//! - The same project always produces the same bytes: fixed timestamps,
//!   fixed permissions, sorted entries, stable JSON.
//! - Saving writes a temporary file and renames it over the target, so a
//!   crash never leaves a half-written project.
//! - Reading is bounded, so a malicious file cannot exhaust memory.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};

use cndt_model::{Document, ModelError};
use serde::{Deserialize, Serialize};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, DateTime, ZipArchive, ZipWriter};

/// Identifies a CNDT project in its manifest.
pub const FORMAT_NAME: &str = "cndt-project";

/// The schema version this build writes and the newest it can read.
///
/// - 1: name and parameters.
/// - 2: sketches. A version 1 file reads as a version 2 file without any.
/// - 3: the feature timeline. Older files read as having none.
/// - 4: sketches on faces of the part.
/// - 5: hole features.
/// - 6: chamfer and fillet features.
/// - 7: expressions driving dimensions and extrude distances.
/// - 8: pattern features.
/// - 9: CAM definitions: stock, tools, setups, operations (decision 0014).
/// - 10: facing operations.
/// - 11: contour operations.
/// - 12: pocket operations.
/// - 13: chamfer milling operations.
/// - 14: finishing allowances on pockets.
/// - 15: setups turned about Y, and B table angles (decision 0015).
/// - 16: measured tool assemblies (decision 0016).
/// - 17: imported solids, their files under `design/imports/` (decision 0017).
/// - 18: imported IGES files.
/// - 19: STL reference meshes (decision 0018).
/// - 20: setups on the part's sides (decision 0019).
/// - 21: a vise per setup (decision 0020).
/// - 22: revolve features (decision 0021).
/// - 23: circular pattern features (decision 0022).
/// - 24: mirror features (decision 0023).
/// - 25: shell features (decision 0027).
/// - 26: suppressed features (decision 0028).
/// - 27: reference geometry (decision 0029).
/// - 28: setups turned to any angle about model Y (decision 0032).
/// - 29: model edges projected into sketches (decision 0033).
/// - 30: splines in sketches (decision 0034).
/// - 31: a vise body and floor (decision 0020).
/// - 32: spline end tangent constraints (decision 0034).
/// - 33: extrudes that start or name a body (decision 0036).
/// - 34: combine features (decision 0036).
/// - 35: the body a setup machines (decision 0036).
/// - 36: fixtures in a setup (decision 0038).
/// - 37: thread mills (decision 0045).
/// - 38: loft features (decision 0046).
/// - 39: sweep features (decision 0047).
pub const SCHEMA_VERSION: u32 = 70;

/// The file extension for project files.
pub const EXTENSION: &str = "cndt";

const MANIFEST: &str = "manifest.json";
const DOCUMENT: &str = "design/document.json";
const EXTENSIONS: &str = "extensions/";
/// Imported files, one entry per import feature: `design/imports/<id>.step`
/// or `.igs`.
const IMPORTS: &str = "design/imports/";

/// The largest entry this build will read, after decompression.
const MAX_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
/// The most entries a project may hold.
const MAX_ENTRIES: usize = 10_000;

#[derive(Debug, Serialize, Deserialize)]
struct Manifest {
    format: String,
    schema_version: u32,
    app_version: String,
    units: String,
}

/// A project as stored on disk: the document plus extension data.
#[derive(Debug, Clone, PartialEq)]
pub struct Project {
    /// The design document.
    pub document: Document,
    /// Module data keyed by entry name under `extensions/`. Preserved
    /// byte-for-byte on save, even when no installed module understands it.
    extensions: BTreeMap<String, Vec<u8>>,
}

impl Project {
    /// A project holding `document` and no extension data.
    #[must_use]
    pub const fn new(document: Document) -> Self {
        Self {
            document,
            extensions: BTreeMap::new(),
        }
    }

    /// Extension entries, keyed by their path under `extensions/`.
    #[must_use]
    pub const fn extensions(&self) -> &BTreeMap<String, Vec<u8>> {
        &self.extensions
    }

    /// Adds or replaces an extension entry.
    ///
    /// # Errors
    ///
    /// Returns [`FormatError::BadEntryName`] if `name` is not a safe relative
    /// path.
    pub fn set_extension(&mut self, name: &str, data: Vec<u8>) -> Result<(), FormatError> {
        check_entry_name(name)?;
        self.extensions.insert(name.to_owned(), data);
        Ok(())
    }
}

/// Why a project could not be read or written.
#[derive(Debug)]
pub enum FormatError {
    /// The file system refused.
    Io(io::Error),
    /// The file is not a CNDT project at all.
    NotAProject(String),
    /// The file was written by a newer CNDT.
    NewerVersion {
        /// The schema version in the file.
        found: u32,
        /// The newest version this build reads.
        supported: u32,
    },
    /// The file is a CNDT project but is damaged or malformed.
    Corrupt(String),
    /// The project's content breaks a model rule.
    InvalidContent(ModelError),
    /// An entry name is not a safe relative path.
    BadEntryName(String),
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::NotAProject(reason) => write!(f, "not a CNDT project: {reason}"),
            Self::NewerVersion { found, supported } => write!(
                f,
                "this project was saved by a newer CNDT (file version {found}, \
                 this build reads up to {supported}); update CNDT to open it"
            ),
            Self::Corrupt(reason) => write!(f, "the project file is damaged: {reason}"),
            Self::InvalidContent(error) => write!(f, "the project content is invalid: {error}"),
            Self::BadEntryName(name) => write!(f, "unsafe entry name {name:?}"),
        }
    }
}

impl std::error::Error for FormatError {}

impl From<io::Error> for FormatError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Writes a project to any seekable writer.
///
/// # Errors
///
/// Returns an error if writing fails.
pub fn write<W: Write + Seek>(project: &Project, writer: W) -> Result<(), FormatError> {
    let manifest = Manifest {
        format: String::from(FORMAT_NAME),
        schema_version: SCHEMA_VERSION,
        app_version: String::from(env!("CARGO_PKG_VERSION")),
        units: String::from("mm"),
    };

    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    entries.insert(String::from(MANIFEST), to_json(&manifest)?);
    entries.insert(String::from(DOCUMENT), to_json(&project.document)?);
    for entry in project.document.features() {
        if let cndt_model::Feature::Import { data, .. }
        | cndt_model::Feature::Reference { data, .. } = &entry.feature
        {
            entries.insert(
                import_entry(&entry.feature, entry.id),
                data.0.as_ref().clone(),
            );
        }
    }
    for (name, data) in &project.extensions {
        check_entry_name(name)?;
        entries.insert(format!("{EXTENSIONS}{name}"), data.clone());
    }

    let options = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(6))
        .last_modified_time(DateTime::default())
        .unix_permissions(0o644);
    let mut zip = ZipWriter::new(writer);
    for (name, data) in &entries {
        zip.start_file(name.as_str(), options).map_err(zip_error)?;
        zip.write_all(data)?;
    }
    zip.finish().map_err(zip_error)?;
    Ok(())
}

/// Whether a tapped hole or a tap tool names a Unified thread.
fn uses_unified_thread(document: &Document) -> bool {
    let unified = |name: &str| !name.trim_start().starts_with(['M', 'm']);
    let holes = document.features().iter().any(|e| {
        matches!(&e.feature, cndt_model::Feature::Hole { spec, .. }
            if spec.thread.as_ref().is_some_and(|t| unified(&t.size)))
    });
    let taps =
        document.cam().tools.values().any(
            |t| matches!(&t.kind, cndt_model::cam::ToolKind::Tap { thread } if unified(thread)),
        );
    holes || taps
}

/// Reads a project from any seekable reader.
///
/// # Errors
///
/// Returns an error if the data is not a CNDT project, was written by a
/// newer version, is damaged, or holds an invalid document.
pub fn read<R: Read + Seek>(reader: R) -> Result<Project, FormatError> {
    let mut zip = ZipArchive::new(reader)
        .map_err(|error| FormatError::NotAProject(format!("not a ZIP container ({error})")))?;
    if zip.len() > MAX_ENTRIES {
        return Err(FormatError::Corrupt(format!(
            "{} entries is more than the limit of {MAX_ENTRIES}",
            zip.len()
        )));
    }

    let mut entries: BTreeMap<String, Vec<u8>> = BTreeMap::new();
    for index in 0..zip.len() {
        let mut file = zip.by_index(index).map_err(zip_error)?;
        let name = file.name().map_err(zip_error)?.into_owned();
        if file.is_dir() {
            continue;
        }
        if file.size() > MAX_ENTRY_BYTES {
            return Err(FormatError::Corrupt(format!("{name} is too large")));
        }
        let mut data = Vec::new();
        (&mut file)
            .take(MAX_ENTRY_BYTES + 1)
            .read_to_end(&mut data)?;
        if data.len() as u64 > MAX_ENTRY_BYTES {
            return Err(FormatError::Corrupt(format!("{name} is too large")));
        }
        entries.insert(name, data);
    }

    let manifest_bytes = entries
        .remove(MANIFEST)
        .ok_or_else(|| FormatError::NotAProject(String::from("it has no manifest.json")))?;
    let manifest: Manifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|error| FormatError::NotAProject(format!("unreadable manifest ({error})")))?;
    if manifest.format != FORMAT_NAME {
        return Err(FormatError::NotAProject(format!(
            "the manifest names format {:?}",
            manifest.format
        )));
    }
    if manifest.schema_version > SCHEMA_VERSION {
        return Err(FormatError::NewerVersion {
            found: manifest.schema_version,
            supported: SCHEMA_VERSION,
        });
    }
    if manifest.schema_version == 0 {
        return Err(FormatError::Corrupt(String::from("schema version 0")));
    }
    if manifest.units != "mm" {
        return Err(FormatError::Corrupt(format!(
            "unsupported units {:?}",
            manifest.units
        )));
    }

    let document_bytes = entries
        .remove(DOCUMENT)
        .ok_or_else(|| FormatError::Corrupt(format!("{DOCUMENT} is missing")))?;
    let mut document: Document = serde_json::from_slice(&document_bytes)
        .map_err(|error| FormatError::Corrupt(format!("{DOCUMENT}: {error}")))?;
    // Each import's file is its own entry.
    let imports: Vec<(cndt_model::FeatureId, String)> = document
        .features()
        .iter()
        .filter(|e| {
            matches!(
                e.feature,
                cndt_model::Feature::Import { .. } | cndt_model::Feature::Reference { .. }
            )
        })
        .map(|e| (e.id, import_entry(&e.feature, e.id)))
        .collect();
    for (id, name) in imports {
        let data = entries
            .remove(&name)
            .ok_or_else(|| FormatError::Corrupt(format!("{name} is missing")))?;
        document
            .load_import_data(id, cndt_model::ImportData(std::sync::Arc::new(data)))
            .map_err(FormatError::InvalidContent)?;
    }
    document.validate().map_err(FormatError::InvalidContent)?;
    // Version 26 knew nothing of reference geometry.
    if manifest.schema_version < 27 && !document.references().is_empty() {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain reference geometry",
            manifest.schema_version
        )));
    }
    // Version 25 knew nothing of suppressed features.
    if manifest.schema_version < 26 && document.features().iter().any(|e| e.suppressed) {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain suppressed features",
            manifest.schema_version
        )));
    }
    // Version 47 knew only metric threads.
    if manifest.schema_version < 48 && uses_unified_thread(&document) {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain Unified threads",
            manifest.schema_version
        )));
    }
    // Version 46 knew nothing of inch projects.
    if manifest.schema_version < 47 && document.length_units() == cndt_model::LengthUnits::Inch {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot be in inches",
            manifest.schema_version
        )));
    }
    // Version 69 knew nothing of sheet metal.
    if manifest.schema_version < 70
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::SheetMetal { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain sheet metal",
            manifest.schema_version
        )));
    }
    // Version 68 knew nothing of surfaces.
    if manifest.schema_version < 69
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Surface { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain surfaces",
            manifest.schema_version
        )));
    }
    // Version 67 knew nothing of leaning tools.
    if manifest.schema_version < 68
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| o.operation.leans())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain five-axis operations",
            manifest.schema_version
        )));
    }
    // Version 66 knew nothing of wrapped setups.
    if manifest.schema_version < 67 && document.cam().setups.iter().any(|s| s.setup.wrap.is_some())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain wrapped setups",
            manifest.schema_version
        )));
    }
    // Version 65 knew nothing of tilted setups.
    if manifest.schema_version < 66 && document.cam().setups.iter().any(|s| s.setup.tilt.is_some())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain tilted setups",
            manifest.schema_version
        )));
    }
    // Version 64 knew nothing of wire EDM.
    if manifest.schema_version < 65 && document.cam().setups.iter().any(|s| s.setup.wire.is_some())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain wire EDM setups",
            manifest.schema_version
        )));
    }
    // Version 63 knew nothing of lathes.
    if manifest.schema_version < 64
        && (document
            .cam()
            .setups
            .iter()
            .any(|s| s.setup.lathe.is_some())
            || document.cam().tools.values().any(|t| {
                matches!(
                    t.kind,
                    cndt_model::cam::ToolKind::TurningInsert
                        | cndt_model::cam::ToolKind::GroovingInsert
                        | cndt_model::cam::ToolKind::ThreadingInsert
                )
            }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain lathe setups or tools",
            manifest.schema_version
        )));
    }
    // Version 62 knew nothing of assemblies.
    if manifest.schema_version < 63 && !document.assembly().is_empty() {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain components or joints",
            manifest.schema_version
        )));
    }
    // Version 61 knew nothing of probing.
    if manifest.schema_version < 62
        && (document
            .cam()
            .tools
            .values()
            .any(|t| t.kind == cndt_model::cam::ToolKind::Probe)
            || document
                .cam()
                .setups
                .iter()
                .flat_map(|s| &s.setup.operations)
                .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Probe { .. })))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain probing",
            manifest.schema_version
        )));
    }
    // Version 60 knew nothing of finishing patterns.
    if manifest.schema_version < 61
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Surface { pattern, curves, .. }
                        if !pattern.is_parallel() || curves.is_some()
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain finishing patterns",
            manifest.schema_version
        )));
    }
    // Version 59 knew nothing of section views or dimensions.
    if manifest.schema_version < 60
        && (document.drawing().section.is_some() || !document.drawing().annotations.is_empty())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain drawing dimensions or sections",
            manifest.schema_version
        )));
    }
    // Version 58 knew nothing of drawings.
    if manifest.schema_version < 59 && !document.drawing().is_default() {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain drawing settings",
            manifest.schema_version
        )));
    }
    // Version 57 knew nothing of ribs.
    if manifest.schema_version < 58
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Rib { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain ribs",
            manifest.schema_version
        )));
    }
    // Version 56 knew nothing of drafts.
    if manifest.schema_version < 57
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Draft { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain drafted faces",
            manifest.schema_version
        )));
    }
    // Version 55 knew nothing of engraving.
    if manifest.schema_version < 56
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Engrave { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain engraving",
            manifest.schema_version
        )));
    }
    // Version 54 knew nothing of sketch text.
    if manifest.schema_version < 55
        && document.sketches().iter().any(|(_, record)| {
            record
                .sketch
                .entities()
                .any(|(_, e)| matches!(e.geometry, cndt_model::sketch::Geometry::Text { .. }))
        })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain sketch text",
            manifest.schema_version
        )));
    }
    // Version 53 knew nothing of ellipses.
    if manifest.schema_version < 54
        && document.sketches().iter().any(|(_, record)| {
            record
                .sketch
                .entities()
                .any(|(_, e)| matches!(e.geometry, cndt_model::sketch::Geometry::Ellipse { .. }))
        })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain ellipses",
            manifest.schema_version
        )));
    }
    // Version 52 knew nothing of repeated work offsets.
    if manifest.schema_version < 53
        && document
            .cam()
            .setups
            .iter()
            .any(|s| !s.setup.repeat.is_empty() || s.setup.repeat_by_tool)
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain setups repeated at several work offsets",
            manifest.schema_version
        )));
    }
    // Version 51 knew nothing of materials or flute counts.
    if manifest.schema_version < 52
        && (document.cam().material.is_some()
            || document.cam().tools.values().any(|t| t.flutes.is_some()))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain a stock material or flute counts",
            manifest.schema_version
        )));
    }
    // Version 50 knew nothing of holding tabs.
    if manifest.schema_version < 51
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Contour { tabs: Some(_), .. }
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain holding tabs",
            manifest.schema_version
        )));
    }
    // Version 49 knew nothing of lead styles or entry styles.
    if manifest.schema_version < 50
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| match o.operation {
                cndt_model::cam::OperationDef::Contour {
                    lead,
                    lead_size,
                    entry,
                    ..
                }
                | cndt_model::cam::OperationDef::Pocket {
                    lead,
                    lead_size,
                    entry,
                    ..
                } => !lead.is_line() || lead_size.is_some() || !entry.is_auto(),
                _ => false,
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain lead or entry styles",
            manifest.schema_version
        )));
    }
    // Version 48 knew nothing of cutter compensation.
    if manifest.schema_version < 49
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Contour {
                        compensation: true,
                        ..
                    } | cndt_model::cam::OperationDef::Pocket {
                        compensation: true,
                        ..
                    }
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain cutter compensation",
            manifest.schema_version
        )));
    }
    // Version 45 knew nothing of waterline or pencil passes.
    if manifest.schema_version < 46
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Waterline { .. }
                        | cndt_model::cam::OperationDef::Pencil { .. }
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain waterline or pencil passes",
            manifest.schema_version
        )));
    }
    // Version 44 knew nothing of 3D roughing.
    if manifest.schema_version < 45
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Rough { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain 3D roughing",
            manifest.schema_version
        )));
    }
    // Version 43 knew nothing of 3D surfacing or ball end mills.
    if manifest.schema_version < 44
        && (document
            .cam()
            .tools
            .values()
            .any(|t| t.kind == cndt_model::cam::ToolKind::BallMill)
            || document
                .cam()
                .setups
                .iter()
                .flat_map(|s| &s.setup.operations)
                .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Surface { .. })))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain 3D surfacing or ball end mills",
            manifest.schema_version
        )));
    }
    // Version 42 knew nothing of direct edits.
    if manifest.schema_version < 43
        && document.features().iter().any(|e| {
            matches!(
                e.feature,
                cndt_model::Feature::PressPull { .. } | cndt_model::Feature::DeleteFaces { .. }
            )
        })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain press/pull or deleted faces",
            manifest.schema_version
        )));
    }
    // Version 24 knew nothing of shells.
    if manifest.schema_version < 25
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Shell { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain shell features",
            manifest.schema_version
        )));
    }
    // Version 23 knew nothing of mirrors.
    if manifest.schema_version < 24
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Mirror { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain mirror features",
            manifest.schema_version
        )));
    }
    // Version 22 knew nothing of circular patterns.
    if manifest.schema_version < 23
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::CircularPattern { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain circular pattern features",
            manifest.schema_version
        )));
    }
    // Version 21 knew nothing of revolves.
    if manifest.schema_version < 22
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Revolve { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain revolve features",
            manifest.schema_version
        )));
    }
    // Version 31 knew nothing of spline end tangents.
    if manifest.schema_version < 32
        && document.sketches().values().any(|record| {
            record
                .sketch
                .constraints()
                .any(|(_, c)| matches!(c, cndt_model::sketch::Constraint::SplineTangent { .. }))
        })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain spline end tangents",
            manifest.schema_version
        )));
    }
    // Version 30 knew nothing of a vise's body.
    if manifest.schema_version < 31
        && document
            .cam()
            .setups
            .iter()
            .any(|s| s.setup.vise.is_some_and(|v| v.body.is_some()))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain a vise body",
            manifest.schema_version
        )));
    }
    // Version 29 knew nothing of splines.
    if manifest.schema_version < 30
        && document.sketches().values().any(|record| {
            record
                .sketch
                .entities()
                .any(|(_, e)| matches!(e.geometry, cndt_model::sketch::Geometry::Spline { .. }))
        })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain splines",
            manifest.schema_version
        )));
    }
    // Version 28 knew nothing of projected edges.
    if manifest.schema_version < 29
        && document
            .sketches()
            .values()
            .any(|record| !record.projections.is_empty())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain projected edges",
            manifest.schema_version
        )));
    }
    // Version 27 knew nothing of setups turned to any angle.
    if manifest.schema_version < 28
        && document
            .cam()
            .setups
            .iter()
            .any(|s| s.setup.side == cndt_model::cam::Side::Turned)
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain setups turned to an angle",
            manifest.schema_version
        )));
    }
    // Version 20 knew nothing of vises.
    if manifest.schema_version < 21 && document.cam().setups.iter().any(|s| s.setup.vise.is_some())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain vises",
            manifest.schema_version
        )));
    }
    // Version 19 knew nothing of side setups.
    if manifest.schema_version < 20
        && document
            .cam()
            .setups
            .iter()
            .any(|s| s.setup.side.is_lateral())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain setups on the part's sides",
            manifest.schema_version
        )));
    }
    // Version 18 knew nothing of reference meshes.
    if manifest.schema_version < 19
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Reference { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain reference meshes",
            manifest.schema_version
        )));
    }
    // Version 17 knew nothing of IGES imports.
    if manifest.schema_version < 18
        && document.features().iter().any(|e| {
            matches!(
                e.feature,
                cndt_model::Feature::Import {
                    format: cndt_model::ImportFormat::Iges,
                    ..
                }
            )
        })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain imported IGES files",
            manifest.schema_version
        )));
    }
    // Version 16 knew nothing of imported solids.
    if manifest.schema_version < 17
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Import { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain imported solids",
            manifest.schema_version
        )));
    }
    // Migrations. Version 1 knew nothing of sketches.
    if manifest.schema_version < 2 && !document.sketches().is_empty() {
        return Err(FormatError::Corrupt(String::from(
            "a version 1 file cannot contain sketches",
        )));
    }
    // Version 15 knew nothing of tool assemblies.
    if manifest.schema_version < 16 && document.cam().tools.values().any(|t| t.assembly.is_some()) {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain tool assemblies",
            manifest.schema_version
        )));
    }
    // Version 14 knew nothing of turning about Y or of B angles.
    if manifest.schema_version < 15
        && document
            .cam()
            .setups
            .iter()
            .any(|s| s.setup.flip_about != cndt_model::cam::FlipAxis::X || s.setup.index.is_some())
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain B angles or setups turned about Y",
            manifest.schema_version
        )));
    }
    // Version 41 knew nothing of adaptive clearing.
    if manifest.schema_version < 42
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Pocket { adaptive: true, .. }
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain adaptive clearing",
            manifest.schema_version
        )));
    }
    // Version 40 knew nothing of trochoidal slotting.
    if manifest.schema_version < 41
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Pocket {
                        trochoidal: true,
                        adaptive: false,
                        ..
                    } | cndt_model::cam::OperationDef::Pocket { step: Some(_), .. }
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain trochoidal slotting",
            manifest.schema_version
        )));
    }
    // Version 39 knew nothing of rest machining.
    if manifest.schema_version < 40
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Pocket { rest: true, .. }
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain rest machining",
            manifest.schema_version
        )));
    }
    // Version 13 knew nothing of pocket finishing allowances.
    if manifest.schema_version < 14
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| {
                matches!(
                    o.operation,
                    cndt_model::cam::OperationDef::Pocket {
                        finish: Some(_),
                        ..
                    }
                )
            })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain pocket finishing allowances",
            manifest.schema_version
        )));
    }
    // Version 12 knew nothing of chamfer milling.
    if manifest.schema_version < 13
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Chamfer { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain chamfer milling operations",
            manifest.schema_version
        )));
    }
    // Version 11 knew nothing of pockets.
    if manifest.schema_version < 12
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Pocket { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain pocket operations",
            manifest.schema_version
        )));
    }
    // Version 10 knew nothing of contours.
    if manifest.schema_version < 11
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Contour { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain contour operations",
            manifest.schema_version
        )));
    }
    // Version 9 knew nothing of facing.
    if manifest.schema_version < 10
        && document
            .cam()
            .setups
            .iter()
            .flat_map(|s| &s.setup.operations)
            .any(|o| matches!(o.operation, cndt_model::cam::OperationDef::Face { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain facing operations",
            manifest.schema_version
        )));
    }
    // Version 8 knew nothing of CAM definitions.
    if manifest.schema_version < 9 && !document.cam().is_empty() {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain CAM setups or tools",
            manifest.schema_version
        )));
    }
    // Version 7 knew nothing of patterns.
    if manifest.schema_version < 8
        && document
            .features()
            .iter()
            .any(|e| matches!(e.feature, cndt_model::Feature::Pattern { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain patterns",
            manifest.schema_version
        )));
    }
    // Version 6 knew nothing of expressions.
    let has_expressions = document
        .sketches()
        .values()
        .any(|r| !r.expressions.is_empty())
        || document.features().iter().any(|e| {
            matches!(
                &e.feature,
                cndt_model::Feature::Extrude {
                    distance_expression: Some(_),
                    ..
                }
            )
        });
    if manifest.schema_version < 7 && has_expressions {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain expressions",
            manifest.schema_version
        )));
    }
    // Version 5 knew nothing of chamfers and fillets.
    if manifest.schema_version < 6
        && document.features().iter().any(|entry| {
            matches!(
                entry.feature,
                cndt_model::Feature::Chamfer { .. } | cndt_model::Feature::Fillet { .. }
            )
        })
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain chamfers or fillets",
            manifest.schema_version
        )));
    }
    // Version 4 knew nothing of holes.
    if manifest.schema_version < 5
        && document
            .features()
            .iter()
            .any(|entry| matches!(entry.feature, cndt_model::Feature::Hole { .. }))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain hole features",
            manifest.schema_version
        )));
    }
    // Version 3 knew nothing of sketches on faces.
    if manifest.schema_version < 4
        && document
            .sketches()
            .values()
            .any(|record| matches!(record.plane, cndt_model::Plane::Face(_)))
    {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain sketches on faces",
            manifest.schema_version
        )));
    }
    // Version 2 knew nothing of features.
    if manifest.schema_version < 3 && !document.features().is_empty() {
        return Err(FormatError::Corrupt(format!(
            "a version {} file cannot contain features",
            manifest.schema_version
        )));
    }

    let mut project = Project::new(document);
    for (name, data) in entries {
        let Some(extension) = name.strip_prefix(EXTENSIONS) else {
            // Within one schema version every entry is known. Refusing an
            // unknown one is safer than silently dropping it on the next save.
            return Err(FormatError::Corrupt(format!("unexpected entry {name}")));
        };
        project.set_extension(extension, data)?;
    }
    Ok(project)
}

/// Saves a project to a path, atomically: the data is written to a
/// temporary file next to the target, flushed to disk, then renamed over it.
///
/// # Errors
///
/// Returns an error if any step fails. The target is then left as it was.
pub fn save(project: &Project, path: &Path) -> Result<(), FormatError> {
    let temporary = temporary_path(path);
    let result = (|| {
        let mut file = File::create(&temporary)?;
        write(project, &mut file)?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, path)?;
        Ok(())
    })();
    if result.is_err() {
        // Best effort: the temporary file is useless once saving failed.
        let _ignored = fs::remove_file(&temporary);
    }
    result
}

/// Opens a project file.
///
/// # Errors
///
/// Returns an error if the file cannot be opened or read as a project.
pub fn open(path: &Path) -> Result<Project, FormatError> {
    read(File::open(path)?)
}

/// Where an import feature's file is stored.
fn import_entry(feature: &cndt_model::Feature, id: cndt_model::FeatureId) -> String {
    let extension = match feature {
        cndt_model::Feature::Import { format, .. } => format.extension(),
        cndt_model::Feature::Reference { .. } => "stl",
        _ => "step",
    };
    format!("{IMPORTS}{}.{extension}", id.0)
}

/// Where the crash-recovery snapshot of the project at `path` lives (decision
/// 0026): next to it, with `.recovery` added to the file name.
#[must_use]
pub fn recovery_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".recovery");
    path.with_file_name(name)
}

fn temporary_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".saving");
    path.with_file_name(name)
}

fn to_json<T: Serialize>(value: &T) -> Result<Vec<u8>, FormatError> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|error| FormatError::Corrupt(format!("cannot encode JSON: {error}")))?;
    bytes.push(b'\n');
    Ok(bytes)
}

fn zip_error(error: zip::result::ZipError) -> FormatError {
    match error {
        zip::result::ZipError::Io(error) => FormatError::Io(error),
        other => FormatError::Corrupt(other.to_string()),
    }
}

/// A safe entry name: relative, `/`-separated, no empty, `.` or `..` parts,
/// no backslashes or drive letters.
fn check_entry_name(name: &str) -> Result<(), FormatError> {
    let safe = !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..");
    if safe {
        Ok(())
    } else {
        Err(FormatError::BadEntryName(name.to_owned()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cndt_model::{Parameter, Unit};
    use std::io::Cursor;

    fn sample() -> Project {
        let mut document = Document::new("Bracket-A12");
        document
            .set_parameter("thickness", Parameter::new(12.0, Unit::Millimetre))
            .unwrap();
        document
            .set_parameter("holes", Parameter::new(4.0, Unit::Unitless))
            .unwrap();
        Project::new(document)
    }

    fn to_bytes(project: &Project) -> Vec<u8> {
        let mut buffer = Cursor::new(Vec::new());
        write(project, &mut buffer).unwrap();
        buffer.into_inner()
    }

    /// Builds a ZIP with arbitrary entries, for testing bad input.
    fn raw_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in entries {
            zip.start_file(*name, SimpleFileOptions::default()).unwrap();
            zip.write_all(content.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    fn manifest(version: u32) -> String {
        format!(
            r#"{{"format":"cndt-project","schema_version":{version},"app_version":"9.9.9","units":"mm"}}"#
        )
    }

    #[test]
    fn round_trip() {
        let project = sample();
        let back = read(Cursor::new(to_bytes(&project))).unwrap();
        assert_eq!(back, project);
    }

    #[test]
    fn the_same_project_gives_the_same_bytes() {
        assert_eq!(to_bytes(&sample()), to_bytes(&sample()));
    }

    #[test]
    fn unknown_extension_data_survives_a_round_trip() {
        let mut project = sample();
        project
            .set_extension("future-module/data.bin", vec![0, 1, 2, 255])
            .unwrap();
        let back = read(Cursor::new(to_bytes(&project))).unwrap();
        assert_eq!(
            back.extensions().get("future-module/data.bin"),
            Some(&vec![0, 1, 2, 255])
        );
    }

    #[test]
    fn sketches_round_trip_and_version_1_files_still_open() {
        use cndt_model::Plane;
        use cndt_model::sketch::{Constraint, Point2, SolveOptions};
        let mut document = Document::new("Test block");
        let id = document.add_sketch("", Plane::Xy).unwrap();
        document
            .edit_sketch(id, |s| {
                let a = s.add_point(Point2::new(0.0, 0.0))?;
                let b = s.add_point(Point2::new(96.0, 0.5))?;
                let line = s.add_line(a, b)?;
                s.add_constraint(Constraint::Horizontal { line }, &SolveOptions::default())
            })
            .unwrap();
        document
            .add_feature(cndt_model::Feature::Extrude {
                name: String::from("Extrude1"),
                sketch: id,
                profiles: vec![cndt_model::sketch::ProfileKey(vec![
                    cndt_model::sketch::EntityId(2),
                ])],
                distance: 20.0,
                distance_expression: None,
                operation: cndt_model::Operation::Join,
                body: None,
            })
            .unwrap();
        let project = Project::new(document);
        let bytes = to_bytes(&project);
        assert_eq!(read(Cursor::new(bytes)).unwrap(), project);
        let v2 = raw_zip(&[
            (MANIFEST, &manifest(2)),
            (
                DOCUMENT,
                r#"{"name":"Old","sketches":{"0":{"name":"S","plane":"xy","sketch":{"entities":{},"constraints":{},"next_entity":0,"next_constraint":0}}},"next_sketch":1,"features":[{"id":0,"feature":{"type":"extrude","name":"E","sketch":0,"profiles":[[1]],"distance":1.0,"operation":"join"}}],"next_feature":1}"#,
            ),
        ]);
        assert!(matches!(
            read(Cursor::new(v2)),
            Err(FormatError::Corrupt(_))
        ));

        let v1 = raw_zip(&[
            (MANIFEST, &manifest(1)),
            (DOCUMENT, r#"{"name":"Old","parameters":{}}"#),
        ]);
        assert_eq!(read(Cursor::new(v1)).unwrap().document.name(), "Old");
        let forged = raw_zip(&[
            (MANIFEST, &manifest(1)),
            (
                DOCUMENT,
                r#"{"name":"Old","sketches":{"0":{"name":"S","plane":"xy","sketch":{"entities":{},"constraints":{},"next_entity":0,"next_constraint":0}}},"next_sketch":1}"#,
            ),
        ]);
        assert!(matches!(
            read(Cursor::new(forged)),
            Err(FormatError::Corrupt(_))
        ));
    }

    fn imported(content: &str) -> Document {
        let mut document = Document::new("Imported");
        let data = cndt_model::ImportData(std::sync::Arc::new(content.as_bytes().to_vec()));
        let (bytes, hash) = data.fingerprint();
        document
            .add_feature(cndt_model::Feature::Import {
                name: String::from("Import1"),
                source: String::from("bracket.step"),
                format: cndt_model::ImportFormat::Step,
                operation: cndt_model::Operation::Join,
                bytes,
                hash,
                data,
            })
            .unwrap();
        document
    }

    #[test]
    fn imported_files_are_stored_as_their_own_entries() {
        let content = "ISO-10303-21;\nHEADER;\nENDSEC;\nEND-ISO-10303-21;\n";
        let project = Project::new(imported(content));
        let bytes = to_bytes(&project);
        let back = read(Cursor::new(bytes.clone())).unwrap();
        assert_eq!(back, project);
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut stored = String::new();
        zip.by_name("design/imports/0.step")
            .unwrap()
            .read_to_string(&mut stored)
            .unwrap();
        assert_eq!(stored, content);
        // The JSON holds the fingerprint, never the content.
        let mut json = String::new();
        zip.by_name(DOCUMENT)
            .unwrap()
            .read_to_string(&mut json)
            .unwrap();
        assert!(
            json.contains("bracket.step") && !json.contains("ENDSEC"),
            "{json}"
        );
    }

    #[test]
    fn a_missing_or_changed_import_is_refused() {
        let json = serde_json::to_string(&imported("ISO-10303-21; one")).unwrap();
        let missing = raw_zip(&[(MANIFEST, &manifest(17)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(missing)).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("design/imports/0.step is missing"),
            "{error}"
        );
        let changed = raw_zip(&[
            (MANIFEST, &manifest(17)),
            (DOCUMENT, &json),
            ("design/imports/0.step", "ISO-10303-21; two"),
        ]);
        let error = read(Cursor::new(changed)).unwrap_err();
        assert!(error.to_string().contains("does not match"), "{error}");
        let stray = raw_zip(&[
            (MANIFEST, &manifest(17)),
            (DOCUMENT, &json),
            ("design/imports/0.step", "ISO-10303-21; one"),
            ("design/imports/5.step", "ISO-10303-21; five"),
        ]);
        let error = read(Cursor::new(stray)).unwrap_err();
        assert!(error.to_string().contains("unexpected entry"), "{error}");
    }

    #[test]
    fn iges_imports_need_version_18_and_keep_their_extension() {
        let mut document = imported("ISO-10303-21; one");
        let data = cndt_model::ImportData(std::sync::Arc::new(b"iges".to_vec()));
        let (bytes, hash) = data.fingerprint();
        document
            .add_feature(cndt_model::Feature::Import {
                name: String::from("Import2"),
                source: String::from("plate.igs"),
                format: cndt_model::ImportFormat::Iges,
                operation: cndt_model::Operation::Cut,
                bytes,
                hash,
                data,
            })
            .unwrap();
        let project = Project::new(document.clone());
        let bytes = to_bytes(&project);
        assert_eq!(read(Cursor::new(bytes.clone())).unwrap(), project);
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert!(zip.by_name("design/imports/1.igs").is_ok());
        let json = serde_json::to_string(&document).unwrap();
        let v17 = raw_zip(&[
            (MANIFEST, &manifest(17)),
            (DOCUMENT, &json),
            ("design/imports/0.step", "ISO-10303-21; one"),
            ("design/imports/1.igs", "iges"),
        ]);
        let error = read(Cursor::new(v17)).unwrap_err();
        assert!(error.to_string().contains("IGES"), "{error}");
    }

    #[test]
    fn reference_meshes_are_stored_as_stl_and_need_version_19() {
        let mut document = Document::new("Mesh");
        let data = cndt_model::ImportData(std::sync::Arc::new(vec![0, 1, 2, 255]));
        let (bytes, hash) = data.fingerprint();
        document
            .add_feature(cndt_model::Feature::Reference {
                name: String::from("Mesh1"),
                source: String::from("scan.stl"),
                bytes,
                hash,
                data,
            })
            .unwrap();
        let project = Project::new(document.clone());
        let bytes = to_bytes(&project);
        assert_eq!(read(Cursor::new(bytes.clone())).unwrap(), project);
        let mut zip = ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut stored = Vec::new();
        zip.by_name("design/imports/0.stl")
            .unwrap()
            .read_to_end(&mut stored)
            .unwrap();
        assert_eq!(stored, vec![0, 1, 2, 255], "binary content kept exactly");
        let json = serde_json::to_string(&document).unwrap();
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, content) in [
            (MANIFEST, manifest(18).into_bytes()),
            (DOCUMENT, json.into_bytes()),
        ] {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            zip.write_all(&content).unwrap();
        }
        zip.start_file("design/imports/0.stl", SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&[0, 1, 2, 255]).unwrap();
        let v18 = zip.finish().unwrap().into_inner();
        let error = read(Cursor::new(v18)).unwrap_err();
        assert!(error.to_string().contains("reference meshes"), "{error}");
    }

    #[test]
    fn imports_need_version_17() {
        let json = serde_json::to_string(&imported("ISO-10303-21; one")).unwrap();
        let v16 = raw_zip(&[
            (MANIFEST, &manifest(16)),
            (DOCUMENT, &json),
            ("design/imports/0.step", "ISO-10303-21; one"),
        ]);
        let error = read(Cursor::new(v16)).unwrap_err();
        assert!(error.to_string().contains("imported solids"), "{error}");
    }

    #[test]
    fn tool_assemblies_need_version_16() {
        use cndt_model::cam::{Assembly, CamEdit, Tool, ToolKind};
        let mut document = Document::new("Tools");
        document
            .edit_cam(CamEdit::SetTool {
                number: 3,
                tool: Tool {
                    flutes: None,
                    kind: ToolKind::EndMill,
                    diameter: 10.0,
                    rpm: 8000.0,
                    feed: 1200.0,
                    description: String::new(),
                    assembly: Some(Assembly {
                        flute_length: 22.0,
                        stickout: 40.0,
                        shank_diameter: 10.0,
                        holder_diameter: 50.0,
                        holder_length: 60.0,
                    }),
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v15 = raw_zip(&[(MANIFEST, &manifest(15)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v15)).unwrap_err();
        assert!(error.to_string().contains("tool assemblies"), "{error}");
    }

    #[test]
    fn reference_geometry_needs_version_27() {
        use cndt_model::{OriginPlane, Plane, Reference};
        let mut document = Document::new("Floating");
        let plane = document
            .add_reference(Reference::WorkPlane {
                name: String::new(),
                base: OriginPlane::Xy,
                offset: 12.5,
            })
            .unwrap();
        document
            .add_reference(Reference::WorkAxis {
                name: String::from("Spindle"),
                through: [1.0, 2.0, 3.0],
                direction: [0.0, 0.0, 1.0],
            })
            .unwrap();
        document
            .add_reference(Reference::WorkPoint {
                name: String::new(),
                position: [4.0, 5.0, 6.0],
            })
            .unwrap();
        document.add_sketch("Top", Plane::Work(plane)).unwrap();
        let project = Project::new(document.clone());
        let back = read(Cursor::new(to_bytes(&project))).unwrap();
        assert_eq!(back, project);
        assert_eq!(back.document.references().len(), 3);
        let json = serde_json::to_string(&document).unwrap();
        assert!(json.contains("\"work\":0"), "{json}");
        let v26 = raw_zip(&[(MANIFEST, &manifest(26)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v26)).unwrap_err();
        assert!(error.to_string().contains("reference geometry"), "{error}");
    }

    #[test]
    fn suppressed_features_need_version_26() {
        use cndt_model::sketch::Point2;
        use cndt_model::{Feature, Operation, Plane, default_profiles};
        let mut document = Document::new("Block");
        let sketch = document.add_sketch("Base", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let p: Vec<_> = [(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)]
                    .iter()
                    .map(|&(x, y)| s.add_point(Point2::new(x, y)))
                    .collect::<Result<_, _>>()?;
                for i in 0..4 {
                    s.add_line(p[i], p[(i + 1) % 4])?;
                }
                Ok(())
            })
            .unwrap();
        let profiles = default_profiles(&document.sketch(sketch).unwrap().sketch);
        let id = document
            .add_feature(Feature::Extrude {
                name: String::from("Extrude1"),
                sketch,
                profiles,
                distance: 5.0,
                distance_expression: None,
                operation: Operation::Join,
                body: None,
            })
            .unwrap();
        document.set_suppressed(id, true).unwrap();
        let project = Project::new(document.clone());
        let back = read(Cursor::new(to_bytes(&project))).unwrap();
        assert_eq!(back, project);
        assert!(back.document.features()[0].suppressed);
        let json = serde_json::to_string(&document).unwrap();
        let v25 = raw_zip(&[(MANIFEST, &manifest(25)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v25)).unwrap_err();
        assert!(error.to_string().contains("suppressed"), "{error}");
    }

    #[test]
    fn a_body_choice_round_trips_and_is_left_out_of_single_body_files() {
        use cndt_model::sketch::Point2;
        use cndt_model::{BodyChoice, Feature, Operation, Plane, default_profiles};
        let mut document = Document::new("Two");
        let sketch = document.add_sketch("Base", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let centre = s.add_point(Point2::new(0.0, 0.0))?;
                s.add_circle(centre, 5.0)?;
                Ok(())
            })
            .unwrap();
        let profiles = default_profiles(&document.sketch(sketch).unwrap().sketch);
        let extrude = |body| Feature::Extrude {
            name: String::from("E"),
            sketch,
            profiles: profiles.clone(),
            distance: 5.0,
            distance_expression: None,
            operation: Operation::Join,
            body,
        };
        document.add_feature(extrude(None)).unwrap();
        let json = serde_json::to_string(&document).unwrap();
        assert!(!json.contains("\"body\""), "{json}");
        document
            .add_feature(extrude(Some(BodyChoice::New)))
            .unwrap();
        let project = Project::new(document);
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
    }

    #[test]
    fn shells_need_version_25() {
        use cndt_model::sketch::Point2;
        use cndt_model::{Feature, Operation, Plane, default_profiles};
        let mut document = Document::new("Cover");
        let sketch = document.add_sketch("Base", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let p: Vec<_> = [(0.0, 0.0), (20.0, 0.0), (20.0, 10.0), (0.0, 10.0)]
                    .iter()
                    .map(|&(x, y)| s.add_point(Point2::new(x, y)))
                    .collect::<Result<_, _>>()?;
                for i in 0..4 {
                    s.add_line(p[i], p[(i + 1) % 4])?;
                }
                Ok(())
            })
            .unwrap();
        let profiles = default_profiles(&document.sketch(sketch).unwrap().sketch);
        document
            .add_feature(Feature::Extrude {
                name: String::from("Extrude1"),
                sketch,
                profiles,
                distance: 5.0,
                distance_expression: None,
                operation: Operation::Join,
                body: None,
            })
            .unwrap();
        document
            .add_feature(Feature::Shell {
                name: String::from("Shell1"),
                faces: vec![String::from("f0/end/4-5-6-7")],
                thickness: 1.0,
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v24 = raw_zip(&[(MANIFEST, &manifest(24)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v24)).unwrap_err();
        assert!(error.to_string().contains("shell"), "{error}");
    }

    #[test]
    fn mirrors_need_version_24() {
        use cndt_model::sketch::Point2;
        use cndt_model::{Feature, MirrorPlane, Operation, Plane, default_profiles};
        let mut document = Document::new("Bracket");
        let sketch = document.add_sketch("Boss", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let p: Vec<_> = [(1.0, 0.0), (5.0, 0.0), (5.0, 5.0), (1.0, 5.0)]
                    .iter()
                    .map(|&(x, y)| s.add_point(Point2::new(x, y)))
                    .collect::<Result<_, _>>()?;
                for i in 0..4 {
                    s.add_line(p[i], p[(i + 1) % 4])?;
                }
                Ok(())
            })
            .unwrap();
        let profiles = default_profiles(&document.sketch(sketch).unwrap().sketch);
        let source = document
            .add_feature(Feature::Extrude {
                name: String::from("Extrude1"),
                sketch,
                profiles,
                distance: 5.0,
                distance_expression: None,
                operation: Operation::Join,
                body: None,
            })
            .unwrap();
        document
            .add_feature(Feature::Mirror {
                name: String::from("Mirror1"),
                feature: source,
                plane: MirrorPlane::SketchX,
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v23 = raw_zip(&[(MANIFEST, &manifest(23)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v23)).unwrap_err();
        assert!(error.to_string().contains("mirror"), "{error}");
    }

    #[test]
    fn circular_patterns_need_version_23() {
        use cndt_model::sketch::Point2;
        use cndt_model::{Feature, Operation, Plane, default_profiles};
        let mut document = Document::new("Flange");
        let sketch = document.add_sketch("Boss", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let p: Vec<_> = [(0.0, 0.0), (5.0, 0.0), (5.0, 5.0), (0.0, 5.0)]
                    .iter()
                    .map(|&(x, y)| s.add_point(Point2::new(x, y)))
                    .collect::<Result<_, _>>()?;
                for i in 0..4 {
                    s.add_line(p[i], p[(i + 1) % 4])?;
                }
                Ok(())
            })
            .unwrap();
        let profiles = default_profiles(&document.sketch(sketch).unwrap().sketch);
        let source = document
            .add_feature(Feature::Extrude {
                name: String::from("Extrude1"),
                sketch,
                profiles,
                distance: 5.0,
                distance_expression: None,
                operation: Operation::Join,
                body: None,
            })
            .unwrap();
        document
            .add_feature(Feature::CircularPattern {
                name: String::from("CircularPattern1"),
                feature: source,
                count: 4,
                angle: 360.0,
                center: None,
                axis: None,
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v22 = raw_zip(&[(MANIFEST, &manifest(22)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v22)).unwrap_err();
        assert!(error.to_string().contains("circular pattern"), "{error}");
    }

    #[test]
    fn revolves_need_version_22() {
        use cndt_model::sketch::Point2;
        use cndt_model::{Feature, Operation, Plane, RevolveAxis, default_profiles};
        let mut document = Document::new("Shaft");
        let sketch = document.add_sketch("Half", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let p: Vec<_> = [(0.0, 0.0), (5.0, 0.0), (5.0, 10.0), (0.0, 10.0)]
                    .iter()
                    .map(|&(x, y)| s.add_point(Point2::new(x, y)))
                    .collect::<Result<_, _>>()?;
                for i in 0..4 {
                    s.add_line(p[i], p[(i + 1) % 4])?;
                }
                Ok(())
            })
            .unwrap();
        let profiles = default_profiles(&document.sketch(sketch).unwrap().sketch);
        document
            .add_feature(Feature::Revolve {
                name: String::from("Revolve1"),
                sketch,
                profiles,
                axis: RevolveAxis::SketchY,
                angle: 180.0,
                angle_expression: None,
                operation: Operation::Join,
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v21 = raw_zip(&[(MANIFEST, &manifest(21)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v21)).unwrap_err();
        assert!(error.to_string().contains("revolve"), "{error}");
    }

    #[test]
    fn splines_need_version_30() {
        use cndt_model::Plane;
        use cndt_model::sketch::Point2;
        let mut document = Document::new("Splined");
        let sketch = document.add_sketch("", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let a = s.add_point(Point2::new(0.0, 0.0))?;
                let b = s.add_point(Point2::new(5.0, 4.0))?;
                let c = s.add_point(Point2::new(10.0, 0.0))?;
                s.add_spline(vec![a, b, c], true)
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        assert!(json.contains("\"spline\""), "{json}");
        let v29 = raw_zip(&[(MANIFEST, &manifest(29)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v29)).unwrap_err();
        assert!(error.to_string().contains("splines"), "{error}");
        // A sketch without splines is the same bytes as before.
        let mut plain = Document::new("Plain");
        let sketch = plain.add_sketch("", Plane::Xy).unwrap();
        plain
            .edit_sketch(sketch, |s| s.add_point(Point2::new(1.0, 1.0)))
            .unwrap();
        assert!(!serde_json::to_string(&plain).unwrap().contains("spline"));
    }

    #[test]
    fn spline_end_tangents_need_version_32() {
        use cndt_model::Plane;
        use cndt_model::sketch::{Constraint, Point2, SolveOptions, SplineEnd};
        let mut document = Document::new("Tangent");
        let sketch = document.add_sketch("", Plane::Xy).unwrap();
        document
            .edit_sketch(sketch, |s| {
                let a = s.add_point(Point2::new(0.0, 0.0))?;
                let b = s.add_point(Point2::new(5.0, 4.0))?;
                let c = s.add_point(Point2::new(10.0, 0.0))?;
                let d = s.add_point(Point2::new(-5.0, -5.0))?;
                let spline = s.add_spline(vec![a, b, c], false)?;
                let line = s.add_line(a, d)?;
                s.add_constraint(
                    Constraint::SplineTangent {
                        spline,
                        end: SplineEnd::Start,
                        to: line,
                    },
                    &SolveOptions::default(),
                )
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        assert!(json.contains("spline_tangent"), "{json}");
        let v31 = raw_zip(&[(MANIFEST, &manifest(31)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v31)).unwrap_err();
        assert!(error.to_string().contains("spline end tangents"), "{error}");
    }

    #[test]
    fn projected_edges_need_version_29() {
        use cndt_model::{Plane, Projection};
        let mut document = Document::new("Projected");
        let sketch = document.add_sketch("", Plane::Xy).unwrap();
        let entity = document
            .edit_sketch(sketch, |s| {
                let a = s.add_point(cndt_model::sketch::Point2::new(0.0, 0.0))?;
                let b = s.add_point(cndt_model::sketch::Point2::new(10.0, 0.0))?;
                s.add_line(a, b)
            })
            .unwrap();
        document
            .add_projection(
                sketch,
                Projection {
                    first: String::from("f0/end/1-2-3-4"),
                    second: String::from("f0/side/e1"),
                    entity,
                },
            )
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        assert!(json.contains("\"projections\""), "{json}");
        let v28 = raw_zip(&[(MANIFEST, &manifest(28)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v28)).unwrap_err();
        assert!(error.to_string().contains("projected edges"), "{error}");
        // A sketch without projections writes none, so version 28 builds read it.
        let plain = serde_json::to_string(&Document::new("Plain")).unwrap();
        assert!(!plain.contains("projections"));
    }

    #[test]
    fn turned_setups_need_version_28() {
        use cndt_model::cam::{CamEdit, FlipAxis, Side};
        let mut document = Document::new("Turned");
        document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Turned,
                work_offset: 2,
                flip_about: FlipAxis::X,
                index: Some(45.0),
                angle: Some(45.0),
            })
            .unwrap();
        assert_eq!(document.cam().setups[0].setup.name, "Setup 1 (turned)");
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        assert!(json.contains("\"angle\":45.0"), "{json}");
        let v27 = raw_zip(&[(MANIFEST, &manifest(27)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v27)).unwrap_err();
        assert!(error.to_string().contains("turned to an angle"), "{error}");
        // An angle on any other side, or none on a turned one, is refused.
        let mut bad = Document::new("Bad");
        let refused = bad.edit_cam(CamEdit::AddSetup {
            name: String::new(),
            side: Side::Top,
            work_offset: 1,
            flip_about: FlipAxis::X,
            index: None,
            angle: Some(30.0),
        });
        assert!(refused.is_err());
        let refused = bad.edit_cam(CamEdit::AddSetup {
            name: String::new(),
            side: Side::Turned,
            work_offset: 1,
            flip_about: FlipAxis::X,
            index: None,
            angle: None,
        });
        assert!(refused.is_err());
    }

    #[test]
    fn vises_need_version_21() {
        use cndt_model::cam::{CamEdit, FlipAxis, JawAxis, Side, Vise};
        let mut document = Document::new("Vise");
        let id = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::SetVise {
                setup: id,
                vise: Some(Vise {
                    grip: 8.0,
                    along: JawAxis::Y,
                    jaw: 20.0,
                    body: None,
                }),
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v20 = raw_zip(&[(MANIFEST, &manifest(20)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v20)).unwrap_err();
        assert!(error.to_string().contains("vises"), "{error}");
    }

    #[test]
    fn a_vise_body_needs_version_31() {
        use cndt_model::cam::{CamEdit, FlipAxis, JawAxis, Side, Vise};
        let mut document = Document::new("Body");
        let id = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        let mut set = |body| {
            document
                .edit_cam(CamEdit::SetVise {
                    setup: id,
                    vise: Some(Vise {
                        grip: 8.0,
                        along: JawAxis::X,
                        jaw: 20.0,
                        body,
                    }),
                })
                .unwrap();
            serde_json::to_string(&document).unwrap()
        };
        // Without a body the file is the same as before and old builds read it.
        let plain = set(None);
        assert!(!plain.contains("body"), "{plain}");
        read(Cursor::new(raw_zip(&[
            (MANIFEST, &manifest(30)),
            (DOCUMENT, &plain),
        ])))
        .unwrap();
        let json = set(Some(12.0));
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let v30 = raw_zip(&[(MANIFEST, &manifest(30)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v30)).unwrap_err();
        assert!(error.to_string().contains("vise body"), "{error}");
    }

    #[test]
    fn side_setups_need_version_20() {
        use cndt_model::cam::{CamEdit, FlipAxis, Side};
        let mut document = Document::new("Sides");
        document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Right,
                work_offset: 2,
                flip_about: FlipAxis::X,
                index: Some(90.0),
                angle: None,
            })
            .unwrap();
        assert_eq!(document.cam().setups[0].setup.name, "Setup 1 (right)");
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        assert!(json.contains("\"side\":\"right\""), "{json}");
        let v19 = raw_zip(&[(MANIFEST, &manifest(19)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v19)).unwrap_err();
        assert!(error.to_string().contains("sides"), "{error}");
    }

    #[test]
    fn b_angles_need_version_15() {
        use cndt_model::cam::{CamEdit, FlipAxis, Side};
        let mut document = Document::new("Indexed");
        document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Bottom,
                work_offset: 2,
                flip_about: FlipAxis::Y,
                index: Some(180.0),
                angle: None,
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v14 = raw_zip(&[(MANIFEST, &manifest(14)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v14)).unwrap_err();
        assert!(error.to_string().contains("B angles"), "{error}");
    }

    #[test]
    fn rest_machining_needs_version_40() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Rest");
        let setup = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Pocket {
                    lead: Default::default(),
                    lead_size: None,
                    entry: Default::default(),
                    compensation: false,
                    floor: String::from("f1/end/e0"),
                    tool: None,
                    finish: None,
                    rest: true,
                    trochoidal: false,
                    adaptive: false,
                    step: None,
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v39 = raw_zip(&[(MANIFEST, &manifest(39)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v39)).unwrap_err();
        assert!(error.to_string().contains("rest machining"), "{error}");
    }

    #[test]
    fn a_lathe_setup_needs_version_64() {
        use cndt_model::cam::{CamEdit, LatheSetup};
        let mut document = Document::new("Lathe");
        document
            .edit_cam(CamEdit::AddLatheSetup {
                name: String::new(),
                lathe: LatheSetup {
                    axis: cndt_model::drawing::Axis::Z,
                    stock_diameter: 30.0,
                    face_stock: 1.0,
                    behind: 10.0,
                },
                work_offset: 1,
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v63 = raw_zip(&[(MANIFEST, &manifest(63)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v63)).unwrap_err();
        assert!(error.to_string().contains("lathe"), "{error}");
    }

    #[test]
    fn cutter_compensation_needs_version_49() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Comp");
        let setup = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Contour {
                    tabs: None,
                    lead: Default::default(),
                    lead_size: None,
                    entry: Default::default(),
                    face: String::from("f1/end/e0"),
                    tool: None,
                    depth: None,
                    compensation: true,
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v48 = raw_zip(&[(MANIFEST, &manifest(48)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v48)).unwrap_err();
        assert!(error.to_string().contains("cutter compensation"), "{error}");
    }

    #[test]
    fn trochoidal_slotting_needs_version_41() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Trochoidal");
        let setup = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Pocket {
                    lead: Default::default(),
                    lead_size: None,
                    entry: Default::default(),
                    compensation: false,
                    floor: String::from("f1/end/e0"),
                    tool: None,
                    finish: None,
                    rest: false,
                    trochoidal: true,
                    adaptive: false,
                    step: None,
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v40 = raw_zip(&[(MANIFEST, &manifest(40)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v40)).unwrap_err();
        assert!(error.to_string().contains("trochoidal"), "{error}");
    }

    #[test]
    fn adaptive_clearing_needs_version_42() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Adaptive");
        let setup = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Pocket {
                    lead: Default::default(),
                    lead_size: None,
                    entry: Default::default(),
                    compensation: false,
                    floor: String::from("f1/end/e0"),
                    tool: None,
                    finish: None,
                    rest: false,
                    trochoidal: false,
                    adaptive: true,
                    step: None,
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v41 = raw_zip(&[(MANIFEST, &manifest(41)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v41)).unwrap_err();
        assert!(error.to_string().contains("adaptive"), "{error}");
    }

    #[test]
    fn direct_edits_need_version_43() {
        let mut document = Document::new("Direct");
        document
            .add_feature(cndt_model::Feature::PressPull {
                name: String::from("PressPull1"),
                face: String::from("f0/end/1"),
                distance: 2.0,
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v42 = raw_zip(&[(MANIFEST, &manifest(42)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v42)).unwrap_err();
        assert!(error.to_string().contains("press/pull"), "{error}");
    }

    #[test]
    fn surfacing_needs_version_44() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Surface");
        let setup = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Surface {
                    tilt: None,
                    pattern: Default::default(),
                    curves: None,
                    tool: None,
                    stepover: None,
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v43 = raw_zip(&[(MANIFEST, &manifest(43)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v43)).unwrap_err();
        assert!(error.to_string().contains("surfacing"), "{error}");
    }

    #[test]
    fn roughing_needs_version_45() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Rough");
        let setup = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Rough {
                    tool: None,
                    stepover: None,
                    stepdown: None,
                    allowance: None,
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v44 = raw_zip(&[(MANIFEST, &manifest(44)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v44)).unwrap_err();
        assert!(error.to_string().contains("roughing"), "{error}");
    }

    #[test]
    fn pencil_passes_need_version_46() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Pencil");
        let setup = document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap()
            .unwrap();
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Pencil { tool: None },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v45 = raw_zip(&[(MANIFEST, &manifest(45)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v45)).unwrap_err();
        assert!(error.to_string().contains("pencil"), "{error}");
    }

    #[test]
    fn a_pocket_finish_needs_version_14() {
        use cndt_model::cam::{CamEdit, OperationDef, Side};
        let mut document = Document::new("Finish");
        document
            .edit_cam(CamEdit::AddSetup {
                name: String::new(),
                side: Side::Top,
                work_offset: 1,
                flip_about: cndt_model::cam::FlipAxis::X,
                index: None,
                angle: None,
            })
            .unwrap();
        let setup = document.cam().setups[0].id;
        document
            .edit_cam(CamEdit::AddOperation {
                setup,
                operation: OperationDef::Pocket {
                    lead: Default::default(),
                    lead_size: None,
                    entry: Default::default(),
                    compensation: false,
                    floor: String::from("f1/end/e0"),
                    tool: None,
                    finish: Some(0.2),
                    rest: false,
                    trochoidal: false,
                    adaptive: false,
                    step: None,
                },
            })
            .unwrap();
        let project = Project::new(document.clone());
        assert_eq!(read(Cursor::new(to_bytes(&project))).unwrap(), project);
        let json = serde_json::to_string(&document).unwrap();
        let v13 = raw_zip(&[(MANIFEST, &manifest(13)), (DOCUMENT, &json)]);
        let error = read(Cursor::new(v13)).unwrap_err();
        assert!(error.to_string().contains("finishing"), "{error}");
    }

    #[test]
    fn a_newer_file_is_refused_with_a_clear_message() {
        let bytes = raw_zip(&[(MANIFEST, &manifest(SCHEMA_VERSION + 1))]);
        let error = read(Cursor::new(bytes)).unwrap_err();
        assert!(
            matches!(error, FormatError::NewerVersion { .. }),
            "{error:?}"
        );
        assert!(error.to_string().contains("update CNDT"), "{error}");
    }

    #[test]
    fn other_files_are_not_projects() {
        let not_zip = read(Cursor::new(b"hello".to_vec())).unwrap_err();
        assert!(matches!(not_zip, FormatError::NotAProject(_)));
        let wrong_format = raw_zip(&[(
            MANIFEST,
            r#"{"format":"other","schema_version":1,"app_version":"1","units":"mm"}"#,
        )]);
        assert!(matches!(
            read(Cursor::new(wrong_format)).unwrap_err(),
            FormatError::NotAProject(_)
        ));
    }

    #[test]
    fn damaged_projects_are_refused() {
        let cases = [
            raw_zip(&[(MANIFEST, &manifest(1))]),
            raw_zip(&[(MANIFEST, &manifest(1)), (DOCUMENT, "{not json")]),
            raw_zip(&[
                (MANIFEST, &manifest(1)),
                (DOCUMENT, r#"{"name":"x"}"#),
                ("stray.txt", "?"),
            ]),
        ];
        for bytes in cases {
            let error = read(Cursor::new(bytes)).unwrap_err();
            assert!(matches!(error, FormatError::Corrupt(_)), "{error:?}");
        }
    }

    #[test]
    fn an_invalid_document_is_refused() {
        let bytes = raw_zip(&[
            (MANIFEST, &manifest(1)),
            (
                DOCUMENT,
                r#"{"name":"x","parameters":{"bad name":{"value":1.0,"unit":"millimetre"}}}"#,
            ),
        ]);
        let error = read(Cursor::new(bytes)).unwrap_err();
        assert!(matches!(error, FormatError::InvalidContent(_)), "{error:?}");
    }

    #[test]
    fn unsafe_extension_names_are_refused() {
        let mut project = sample();
        for bad in ["../escape", "/abs", "a//b", "a\\b", "C:x", "", "a/./b"] {
            assert!(project.set_extension(bad, vec![]).is_err(), "{bad:?}");
        }
        let bytes = raw_zip(&[
            (MANIFEST, &manifest(1)),
            (DOCUMENT, r#"{"name":"x"}"#),
            ("extensions/../../evil", "x"),
        ]);
        assert!(matches!(
            read(Cursor::new(bytes)).unwrap_err(),
            FormatError::BadEntryName(_)
        ));
    }

    #[test]
    fn save_is_atomic_and_leaves_no_temporary_file() {
        let dir = std::env::temp_dir().join(format!("cndt-format-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("part.cndt");
        save(&sample(), &path).unwrap();
        save(&sample(), &path).unwrap();
        assert_eq!(open(&path).unwrap(), sample());
        let names: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert_eq!(names, vec![std::ffi::OsString::from("part.cndt")]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
