// SPDX-License-Identifier: AGPL-3.0-or-later
//! Planning a setup's operations into one program.

use super::*;

/// Plans every operation of a stored setup (decision 0014).
///
/// # Errors
///
/// [`CamError`] when there are no setups, no such setup, no part, or an
/// operation cannot be planned.
pub fn plan_setup(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_id: Option<u32>,
) -> Result<Planned, CamError> {
    plan_setup_with(document, rebuilt, kernel, setup_id, &|| false)
}

/// [`plan_setup`] that asks `cancel` before each operation: once it says
/// `true` the planning stops with [`CamError::Cancelled`] and returns
/// nothing (decision 0035). Planning only reads the document.
///
/// # Errors
///
/// As [`plan_setup`], and [`CamError::Cancelled`].
pub fn plan_setup_with(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_id: Option<u32>,
    cancel: &dyn Fn() -> bool,
) -> Result<Planned, CamError> {
    let cam = document.cam();
    let entry = match setup_id {
        Some(id) => cam
            .setups
            .iter()
            .find(|e| e.id == id)
            .ok_or(CamError::UnknownSetup(id))?,
        None => cam.setups.first().ok_or(CamError::NoSetups)?,
    };
    let mut planned = plan_entry(document, rebuilt, kernel, entry, cancel)?;
    if let Some(tilt) = entry.setup.tilt.filter(|t| t.table) {
        let mut steps = vec![Step::Event(Event::Home)];
        steps.extend(tilt_steps(tilt));
        planned.program.operations.insert(
            0,
            Operation {
                name: format!("Table to A{} C{}", round3(tilt.a), round3(tilt.c)),
                steps,
            },
        );
    }
    // A side the table turns to: turn it there first, whatever B was.
    if let Some(angle) = entry.setup.index {
        planned.program.operations.insert(
            0,
            Operation {
                name: format!("Table to B{}", round3(angle)),
                steps: vec![
                    Step::Event(Event::Home),
                    Step::Event(Event::Index {
                        axis: String::from("B"),
                        angle,
                    }),
                ],
            },
        );
    }
    Ok(planned)
}

/// Joins several setups into one program, in the order given (decision
/// 0015). Between two setups the spindle and coolant stop and the tool goes
/// home; then, for a setup with a B angle, the table turns it to the
/// spindle, and for one without, the program stops for the operator to turn
/// the part. Each setup keeps its own work offset.
///
/// # Errors
///
/// As [`plan_setup`], and [`CamError::Join`] when a setup is listed twice
/// or two sides the table turns to share a work offset.
pub fn plan_setups(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_ids: &[u32],
) -> Result<Planned, CamError> {
    plan_setups_with(document, rebuilt, kernel, setup_ids, &|| false)
}

/// [`plan_setups`] that can be cancelled, as [`plan_setup_with`].
///
/// # Errors
///
/// As [`plan_setups`], and [`CamError::Cancelled`].
pub fn plan_setups_with(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    setup_ids: &[u32],
    cancel: &dyn Fn() -> bool,
) -> Result<Planned, CamError> {
    let cam = document.cam();
    let mut entries = Vec::new();
    for id in setup_ids {
        if setup_ids.iter().filter(|other| *other == id).count() > 1 {
            return Err(CamError::Join(format!("setup {id} is listed twice")));
        }
        entries.push(
            cam.setups
                .iter()
                .find(|e| e.id == *id)
                .ok_or(CamError::UnknownSetup(*id))?,
        );
    }
    let Some((first, rest)) = entries.split_first() else {
        return Err(CamError::NoSetups);
    };
    if entries
        .iter()
        .any(|e| e.setup.body.or(rebuilt.first) != first.setup.body.or(rebuilt.first))
    {
        return Err(CamError::Join(String::from(
            "they machine different bodies; post each body's setups on their own",
        )));
    }
    for (i, a) in entries.iter().enumerate() {
        for b in &entries[i + 1..] {
            if a.setup.index.is_some()
                && b.setup.index.is_some()
                && a.setup.work_offset == b.setup.work_offset
            {
                return Err(CamError::Join(format!(
                    "{} and {} are both turned to by the table and share G{}; give each side its own work offset",
                    a.setup.name,
                    b.setup.name,
                    53 + u32::from(a.setup.work_offset)
                )));
            }
        }
    }
    let mut planned = plan_setup_with(document, rebuilt, kernel, Some(first.id), cancel)?;
    planned.setup = None;
    let mut names = vec![first.setup.name.clone()];
    for entry in rest {
        let next = plan_entry(document, rebuilt, kernel, entry, cancel)?;
        let def = &entry.setup;
        let mut steps = vec![
            Step::Event(Event::SpindleOff),
            Step::Event(Event::Coolant {
                mode: cndt_cam_core::Coolant::Off,
            }),
            Step::Event(Event::Home),
        ];
        let name = if let Some(angle) = def.index {
            steps.push(Step::Event(Event::Index {
                axis: String::from("B"),
                angle,
            }));
            format!("Table to B{} for {}", round3(angle), def.name)
        } else if let Some(tilt) = def.tilt.filter(|t| t.table) {
            steps.extend(tilt_steps(tilt));
            format!(
                "Table to A{} C{} for {}",
                round3(tilt.a),
                round3(tilt.c),
                def.name
            )
        } else {
            steps.push(Step::Event(Event::Comment {
                text: format!(
                    "Turn the part over, clamp it, set G{} and restart: {}",
                    53 + u32::from(def.work_offset),
                    def.name
                ),
            }));
            steps.push(Step::Event(Event::ProgramStop { optional: false }));
            format!("Turn the part for {}", def.name)
        };
        steps.push(Step::Event(Event::WorkOffset {
            offset: def.work_offset,
        }));
        planned.program.operations.push(Operation { name, steps });
        planned.program.operations.extend(next.program.operations);
        planned
            .notes
            .extend(next.notes.into_iter().map(|n| format!("{}: {n}", def.name)));
        names.push(def.name.clone());
    }
    planned.program.name = format!("{} {}", document.name(), names.join(" + "));
    Ok(planned)
}

/// One stored setup's operations, without any table turn.
pub(super) fn plan_entry(
    document: &Document,
    rebuilt: &Rebuilt,
    kernel: &dyn cndt_kernel::Kernel,
    entry: &cndt_model::cam::SetupEntry,
    cancel: &dyn Fn() -> bool,
) -> Result<Planned, CamError> {
    // Planned by their own planners; milling them flat would mislead.
    if entry.setup.wrap.is_some() {
        return Err(CamError::Contour(String::from(
            "a wrapped setup has no flat toolpath to draw or simulate: verify or post it",
        )));
    }
    let rebuilt = setup_body(rebuilt, entry.setup.body)?;
    let rebuilt = rebuilt.as_ref();
    // A side setup is planned on the part turned so that side is on top.
    let world = world(document, rebuilt, kernel, turn_for(&entry.setup))?;
    let (document, rebuilt) = (world.document.as_ref(), world.rebuilt.as_ref());
    let cam = document.cam();
    let setup = Setup::from_def(&entry.setup, rebuilt).ok_or(CamError::NoPart)?;
    let library = ToolLibrary {
        tools: cam.tools.clone(),
    };
    let name = format!("{} {}", document.name(), entry.setup.name);
    let mut program = Program {
        name,
        number: 1000 + entry.id,
        work_offset: setup.work_offset,
        operations: Vec::new(),
    };
    let mut notes = Vec::new();
    let mut taps = Vec::new();
    // Whether an operation before the holes has faced the stock.
    let mut faced = false;
    // The cutter each floor has been pocketed with so far, for rest
    // machining; `None` once it was milled as a slot.
    let mut pocketed: BTreeMap<&str, Option<f64>> = BTreeMap::new();
    for op in &entry.setup.operations {
        if cancel() {
            return Err(CamError::Cancelled);
        }
        match op.operation {
            OperationDef::Chamfer {
                ref face,
                width,
                tool,
            } => {
                program.operations.push(chamfer_mill(
                    rebuilt, kernel, &setup, &library, face, width, tool,
                )?);
            }
            OperationDef::Pocket {
                ref floor,
                tool,
                finish,
                rest,
                trochoidal,
                adaptive,
                step,
                compensation,
                lead,
                lead_size,
                entry: down,
            } => {
                if step.is_some() && !(trochoidal || adaptive) {
                    return Err(CamError::Contour(String::from(
                        "a step is only for trochoidal or adaptive clearing",
                    )));
                }
                let after = if rest {
                    Some(match pocketed.get(floor.as_str()) {
                        Some(Some(diameter)) => *diameter,
                        Some(None) => {
                            return Err(CamError::Contour(String::from(
                                "there is no rest to machine in a slot milled along its centreline",
                            )));
                        }
                        None => {
                            return Err(CamError::Contour(String::from(
                                "rest machining needs a pocket operation on the same floor before it",
                            )));
                        }
                    })
                } else {
                    None
                };
                let planned = pocket(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    floor,
                    PocketOptions {
                        tool,
                        finish: finish.unwrap_or(0.0),
                        raw_top: raw_top(document, &setup, faced),
                        after,
                        trochoidal: trochoidal.then_some(step),
                        adaptive: adaptive.then_some(step),
                        compensation,
                        approach: Approach {
                            lead,
                            size: lead_size,
                            entry: down,
                        },
                    },
                )?;
                if down == EntryStyle::Plunge {
                    notes.push(String::from(
                        "A pocket plunges straight down: its end mill must be able to cut on \
                         its end (centre cutting).",
                    ));
                }
                let used = planned.steps.iter().find_map(|step| match step {
                    Step::Event(Event::ToolChange { number, .. }) => library.tools.get(number),
                    _ => None,
                });
                let slot =
                    planned.name.starts_with("Slot ") || planned.name.starts_with("Trochoidal ");
                pocketed.insert(floor, used.filter(|_| !slot).map(|t| t.diameter));
                program.operations.push(planned);
            }
            OperationDef::Contour {
                ref face,
                tool,
                depth,
                compensation,
                lead,
                lead_size,
                entry: down,
                tabs: held,
            } => {
                program.operations.push(contour(
                    document,
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    face,
                    tool,
                    depth,
                    compensation,
                    Approach {
                        lead,
                        size: lead_size,
                        entry: down,
                    },
                    held,
                )?);
            }
            OperationDef::Swarf { ref face, tool } => {
                program
                    .operations
                    .push(lean::swarf(rebuilt, kernel, &setup, &library, face, tool)?);
            }
            OperationDef::Surface {
                tool,
                stepover,
                pattern,
                curves,
                tilt,
            } => {
                let upright = surface_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    stepover,
                    raw_top(document, &setup, faced),
                    None,
                    Shape::of(pattern, curves, document),
                )?;
                program.operations.push(match tilt {
                    Some(degrees) => lean::tilted(upright, &library, degrees)?,
                    None => upright,
                });
            }
            OperationDef::Rough {
                tool,
                stepover,
                stepdown,
                allowance,
            } => {
                program.operations.push(surface_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    stepover,
                    raw_top(document, &setup, faced),
                    Some(Rough {
                        stepdown,
                        allowance,
                    }),
                    None,
                )?);
            }
            OperationDef::Waterline { tool, stepdown } => {
                let cleared = cleared_in_3d(&program.operations);
                program.operations.push(trace_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    Some(stepdown),
                    raw_top(document, &setup, faced),
                    cleared,
                )?);
            }
            OperationDef::Pencil { tool } => {
                let cleared = cleared_in_3d(&program.operations);
                program.operations.push(trace_op(
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    tool,
                    None,
                    raw_top(document, &setup, faced),
                    cleared,
                )?);
            }
            OperationDef::Engrave {
                sketch,
                depth,
                tool,
            } => {
                let earlier: Vec<&OperationDef> = entry
                    .setup
                    .operations
                    .iter()
                    .take_while(|o| o.id != op.id)
                    .map(|o| &o.operation)
                    .collect();
                program.operations.push(engrave::engrave(
                    document,
                    rebuilt,
                    &setup,
                    &library,
                    sketch,
                    depth,
                    tool,
                    raw_top(document, &setup, faced),
                    &earlier,
                )?);
            }
            OperationDef::Wire { .. } => {
                return Err(CamError::Contour(String::from(
                    "a wire cut belongs in a wire EDM setup",
                )));
            }
            OperationDef::Turn { .. } => {
                return Err(CamError::Contour(String::from(
                    "a turning operation belongs in a lathe setup",
                )));
            }
            OperationDef::Probe {
                ref face,
                set_offset,
                tolerance,
                tool,
            } => {
                program.operations.push(probe::probe(
                    document,
                    rebuilt,
                    kernel,
                    &setup,
                    &library,
                    face,
                    set_offset,
                    tolerance,
                    tool,
                    raw_top(document, &setup, faced),
                )?);
                if !notes.iter().any(|n: &String| n.starts_with("Probing")) {
                    notes.push(String::from(
                        "Probing calls macros on the control (O9810 to O9833): they must be \
                         installed and the probe calibrated.",
                    ));
                }
            }
            OperationDef::Face { tool } => {
                program
                    .operations
                    .push(face(document, rebuilt, &setup, &library, tool)?);
                faced = true;
            }
            OperationDef::Holes => {
                let planned =
                    hole_program(document, rebuilt, &setup, &library, &program.name, faced)?;
                // Tapping waits until the end of the setup, after any
                // chamfering, so burrs are not pushed into fresh threads.
                for op in planned.program.operations {
                    if op.name.starts_with("Tap ") {
                        taps.push(op);
                    } else {
                        program.operations.push(op);
                    }
                }
                notes.extend(planned.notes);
            }
        }
    }
    program.operations.extend(taps);
    if program.operations.is_empty() {
        return Err(CamError::Nothing);
    }
    if let (Some(angle), Side::Left | Side::Right | Side::Turned) =
        (entry.setup.index, entry.setup.side)
    {
        notes.push(format!(
            "{} is turned to by the table at B{}: check on the machine which way B \
             turns before running it, or the other side comes to the spindle.",
            entry.setup.name,
            round3(angle)
        ));
    }
    if let Some(tilt) = entry.setup.tilt {
        notes.push(format!(
            "{} is tilted A{} C{}. Set {} at the front-left top corner of the turned part and \
             check which way A and C turn on the machine before running it.",
            entry.setup.name,
            round3(tilt.a),
            round3(tilt.c),
            format_args!("G{}", 53 + u32::from(entry.setup.work_offset))
        ));
    }
    if entry.setup.side == Side::Turned && entry.setup.tilt.is_none() {
        notes.push(format!(
            "{} is turned {}° about model Y: its simulation starts from the box round the \
             turned raw stock, not from what the other setups left, so it can show rapids \
             into material that is no longer there.",
            entry.setup.name,
            round3(entry.setup.angle.unwrap_or(0.0))
        ));
    }
    if entry.setup.side.is_lateral() {
        notes.push(format!(
            "{} is a side setup: the stock carried to and from it is kept as \
             columns along three axes, and a hollow inside a column (an \
             undercut) reads as solid, so the simulation can show rapids into \
             material that is no longer there.",
            entry.setup.name
        ));
    }
    Ok(Planned {
        program,
        notes,
        setup: Some(setup),
    })
}

/// How high the raw stock stands above Z0 when nothing in the setup has
/// faced it yet: milled features start above it. `None` once faced.
pub(super) fn raw_top(document: &Document, setup: &Setup, faced: bool) -> Option<f64> {
    if faced {
        return None;
    }
    document.cam().stock.map(|s| match setup.side {
        Side::Bottom => s.bottom,
        Side::Top | Side::Front | Side::Back | Side::Left | Side::Right | Side::Turned => s.top,
    })
}
