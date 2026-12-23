// SPDX-License-Identifier: AGPL-3.0-or-later
//! Golden files and read-back for the lathe posts (decision 0073).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};

use cndt_cam_core::{Coolant, Event, Move, Operation, Program, SpindleDirection, Step};
use cndt_geom::Point3;
use cndt_post::{LathePost, PostError};

const APP_VERSION: &str = "0.0.0-golden";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn load(id: &str) -> LathePost {
    let text = std::fs::read_to_string(root().join(format!("posts/{id}.toml"))).unwrap();
    LathePost::from_toml(&text).unwrap()
}

fn to(x: f64, z: f64) -> Point3 {
    Point3::new(x, 0.0, z)
}

fn rapid(x: f64, z: f64) -> Step {
    Step::Move(Move::Rapid { to: to(x, z) })
}

fn cut(x: f64, z: f64, feed: f64) -> Step {
    Step::Move(Move::Linear { to: to(x, z), feed })
}

fn event(e: Event) -> Step {
    Step::Event(e)
}

fn tool(number: u32, rpm: f64) -> Vec<Step> {
    vec![
        event(Event::Home),
        event(Event::ToolChange {
            number,
            description: format!("tool {number}"),
        }),
        event(Event::SpindleOn {
            rpm,
            direction: SpindleDirection::Clockwise,
        }),
        event(Event::Coolant {
            mode: Coolant::Flood,
        }),
    ]
}

/// A turning pass and a one-pass thread.
fn turning() -> Program {
    let mut steps = tool(31, 1200.0);
    steps.extend([
        rapid(20.0, 5.0),
        rapid(12.0, 3.0),
        cut(12.0, -30.0, 240.0),
        cut(12.5, -29.5, 240.0),
        rapid(20.0, 5.0),
        event(Event::Coolant { mode: Coolant::Off }),
        event(Event::SpindleOff),
    ]);
    steps.extend(tool(34, 500.0));
    steps.extend([
        rapid(20.0, 5.0),
        rapid(11.4, 5.0),
        event(Event::ThreadOn { pitch: 1.5 }),
        cut(11.4, -20.0, 750.0),
        event(Event::ThreadOff),
        rapid(14.0, -20.0),
        rapid(20.0, 5.0),
        event(Event::Coolant { mode: Coolant::Off }),
        event(Event::SpindleOff),
        event(Event::Home),
    ]);
    Program {
        name: String::from("Pin"),
        number: 2001,
        work_offset: 1,
        operations: vec![Operation {
            name: String::from("Turn"),
            steps,
        }],
    }
}

/// A face hole drilled with a live tool at C90.
fn live() -> Program {
    Program {
        name: String::from("Flange"),
        number: 2002,
        work_offset: 1,
        operations: vec![Operation {
            name: String::from("Live drill"),
            steps: vec![
                event(Event::Home),
                event(Event::ToolChange {
                    number: 5,
                    description: String::from("drill"),
                }),
                rapid(30.0, 5.0),
                event(Event::CAxis { angle: 90.0 }),
                rapid(20.0, 2.0),
                event(Event::LiveSpindle { rpm: 2000.0 }),
                cut(20.0, -6.0, 100.0),
                rapid(20.0, 2.0),
                event(Event::LiveSpindle { rpm: 0.0 }),
                rapid(30.0, 5.0),
                event(Event::Home),
            ],
        }],
    }
}

fn golden(id: &str, file: &str, program: &Program) -> String {
    let output = load(id).run(program, APP_VERSION, &[]).unwrap();
    let path = root().join(format!("crates/post/tests/golden/{file}.nc"));
    if std::env::var_os("CNDT_UPDATE_GOLDEN").is_some() {
        std::fs::write(&path, &output).unwrap();
    } else {
        let expected = std::fs::read_to_string(&path).unwrap_or_default();
        assert_eq!(output, expected, "{file}");
    }
    output
}

#[test]
fn turning_and_threading_match_golden_and_read_back() {
    for id in ["fanuc-lathe", "haas-lathe"] {
        let program = turning();
        let output = golden(id, id, &program);
        // Diameters, a geared thread and the way home.
        assert!(output.contains("X24. Z3."), "{output}");
        assert!(output.contains("G32 Z-20. F1.5"), "{output}");
        assert!(output.contains("G28 U0. W0."));
        assert_eq!(load(id).differs(&program, &output), None, "{id}");
    }
}

#[test]
fn a_changed_program_is_noticed() {
    let post = load("fanuc-lathe");
    let program = turning();
    let output = post.run(&program, APP_VERSION, &[]).unwrap();
    for (from, to) in [
        ("X24. Z3.", "X23. Z3."),
        ("F240.", "F420."),
        ("F1.5", "F2."),
        ("T3434", "T3333"),
        ("S500", "S900"),
    ] {
        let tampered = output.replacen(from, to, 1);
        assert_ne!(tampered, output, "{from}");
        assert!(
            post.differs(&program, &tampered).is_some(),
            "{from} -> {to}"
        );
    }
}

#[test]
fn live_tooling_is_written_only_by_a_post_that_has_it() {
    let output = golden("haas-lathe", "haas-lathe-live", &live());
    assert!(output.contains("M154") && output.contains("M133 P2000") && output.contains("M155"));
    assert_eq!(load("haas-lathe").differs(&live(), &output), None);
    let error = load("fanuc-lathe")
        .run(&live(), APP_VERSION, &[])
        .unwrap_err();
    assert!(matches!(error, PostError::Unsupported(_)), "{error}");
}

/// Every return home is by incremental words to zero, and every tool change
/// follows one with no move between.
#[test]
fn every_lathe_golden_program_goes_home_before_a_tool_change() {
    let mut checked = 0;
    for entry in std::fs::read_dir(root().join("crates/post/tests/golden")).unwrap() {
        let path = entry.unwrap().path();
        if !path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().contains("-lathe"))
        {
            continue;
        }
        let gcode = std::fs::read_to_string(&path).unwrap();
        let mut home = false;
        for line in gcode.lines() {
            let words: Vec<&str> = line
                .split_whitespace()
                .filter(|w| !w.starts_with('N'))
                .collect();
            if line.starts_with('(') {
                continue;
            }
            if words.contains(&"G28") {
                assert_eq!(words, ["G28", "U0.", "W0."], "{}: {line}", path.display());
                home = true;
            } else if words.iter().any(|w| w.starts_with('T')) {
                assert!(home, "{}: {line}", path.display());
            } else if words
                .iter()
                .any(|w| w.starts_with('X') || w.starts_with('Z'))
            {
                home = false;
            }
        }
        checked += 1;
    }
    assert!(checked >= 3, "only {checked} lathe golden files");
}
