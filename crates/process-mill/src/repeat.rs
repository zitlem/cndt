// SPDX-License-Identifier: AGPL-3.0-or-later
//! Running one setup's program at several work offsets, for identical parts
//! fixtured side by side (decision 0062).
//!
//! Between offsets the spindle stops and the tool goes home, so it never
//! crosses from one part to the next at a height that was only ever safe
//! for the first: each offset may have its own Z.

use cndt_cam_core::{Coolant, Event, Operation, Program, Step};
use cndt_model::cam::SetupDef;

/// The steps that leave one part for the one at `offset`.
fn move_to(offset: u8) -> Operation {
    Operation {
        name: format!("The part at G{}", 53 + u32::from(offset)),
        steps: vec![
            Step::Event(Event::SpindleOff),
            Step::Event(Event::Coolant { mode: Coolant::Off }),
            Step::Event(Event::Home),
            Step::Event(Event::WorkOffset { offset }),
        ],
    }
}

/// `program`, one part's, as `setup` asks for it: at its own work offset
/// and at each it repeats at, part by part or tool by tool. A setup that
/// does not repeat is unchanged.
#[must_use]
pub fn repeated(program: Program, setup: &SetupDef) -> Program {
    if setup.repeat.is_empty() {
        return program;
    }
    let offsets: Vec<u8> = std::iter::once(setup.work_offset)
        .chain(setup.repeat.iter().copied())
        .collect();
    // What runs at one offset before moving on: the whole program, or one
    // operation with those after it that keep its tool.
    let mut groups: Vec<Vec<Operation>> = Vec::new();
    for operation in &program.operations {
        let changes = operation
            .steps
            .iter()
            .any(|s| matches!(s, Step::Event(Event::ToolChange { .. })));
        match groups.last_mut() {
            Some(group) if !(setup.repeat_by_tool && changes) => group.push(operation.clone()),
            _ => groups.push(vec![operation.clone()]),
        }
    }
    let mut operations = Vec::new();
    let mut at = setup.work_offset;
    for group in groups {
        for (i, &offset) in offsets.iter().enumerate() {
            if offset != at {
                operations.push(move_to(offset));
                at = offset;
            }
            let mut copy = group.clone();
            // By tool, the tool is already in the spindle for the further
            // parts.
            if setup.repeat_by_tool && i > 0 {
                for operation in &mut copy {
                    operation
                        .steps
                        .retain(|s| !matches!(s, Step::Event(Event::ToolChange { .. })));
                }
            }
            operations.extend(copy);
        }
    }
    Program {
        operations,
        ..program
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use cndt_model::cam::{FlipAxis, Side};

    fn setup(repeat: Vec<u8>, repeat_by_tool: bool) -> SetupDef {
        SetupDef {
            wrap: None,
            tilt: None,
            wire: None,
            lathe: None,
            name: String::from("Setup"),
            side: Side::Top,
            work_offset: 1,
            repeat,
            repeat_by_tool,
            flip_about: FlipAxis::X,
            index: None,
            angle: None,
            body: None,
            vise: None,
            fixtures: Vec::new(),
            operations: Vec::new(),
        }
    }

    fn program() -> Program {
        let op = |name: &str, tool| Operation {
            name: String::from(name),
            steps: vec![Step::Event(Event::ToolChange {
                number: tool,
                description: String::new(),
            })],
        };
        Program {
            name: String::from("p"),
            number: 1,
            work_offset: 1,
            operations: vec![op("a", 1), op("b", 2)],
        }
    }

    fn outline(p: &Program) -> Vec<String> {
        p.operations
            .iter()
            .map(|o| {
                let tool = o
                    .steps
                    .iter()
                    .any(|s| matches!(s, Step::Event(Event::ToolChange { .. })));
                format!("{}{}", o.name, if tool { "+T" } else { "" })
            })
            .collect()
    }

    #[test]
    fn a_setup_without_repeats_is_unchanged() {
        assert_eq!(repeated(program(), &setup(Vec::new(), false)), program());
    }

    #[test]
    fn part_by_part_runs_everything_at_each_offset() {
        let done = repeated(program(), &setup(vec![2], false));
        assert_eq!(
            outline(&done),
            ["a+T", "b+T", "The part at G55", "a+T", "b+T"]
        );
        // The spindle is stopped and the tool home before the offset changes.
        let steps = &done.operations[2].steps;
        assert_eq!(steps[0], Step::Event(Event::SpindleOff));
        assert_eq!(steps[2], Step::Event(Event::Home));
        assert_eq!(steps[3], Step::Event(Event::WorkOffset { offset: 2 }));
    }

    #[test]
    fn tool_by_tool_changes_each_tool_once() {
        let done = repeated(program(), &setup(vec![2], true));
        assert_eq!(
            outline(&done),
            [
                "a+T",
                "The part at G55",
                "a",
                "The part at G54",
                "b+T",
                "The part at G55",
                "b"
            ]
        );
    }
}
